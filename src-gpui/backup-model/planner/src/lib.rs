// SPDX-License-Identifier: GPL-3.0-only
//! Test-only dry-run file-set model. No ZIP input, payloads, paths, or restore operations.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProfileId(pub NonZeroU16);

/// A finite synthetic slot, not a local path. Mixed app settings are deliberately
/// not in this allow-list, so no change candidate can address them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    GlobalConfig,
    ProfileIndex,
    DnsConfig,
    Profile(ProfileId),
}

/// Opaque fixture equality marker. Not a real digest, byte claim, or setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker(pub u64);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileSet(BTreeMap<Slot, Marker>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DuplicateSlot(pub Slot);

impl FileSet {
    pub fn from_pairs(
        input: impl IntoIterator<Item = (Slot, Marker)>,
    ) -> Result<Self, DuplicateSlot> {
        let mut files = BTreeMap::new();
        for (slot, marker) in input {
            if files.insert(slot, marker).is_some() {
                return Err(DuplicateSlot(slot));
            }
        }
        Ok(Self(files))
    }

    pub fn marker(&self, slot: Slot) -> Option<Marker> {
        self.0.get(&slot).copied()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceManifest {
    pub files: FileSet,
    /// Presence only. No value or contents of the mixed settings document.
    pub mixed_settings_listed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectedWebDav {
    KnownAbsent,
    KnownPresent(Marker),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestinationDataset {
    pub files: FileSet,
    pub mixed_settings: Option<Marker>,
    pub protected_webdav: ProtectedWebDav,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterError {
    Exhausted,
}

/// Owned synthetic state for a test harness. No connection to any host resource.
pub struct Fixture<T> {
    identity: Arc<()>,
    revision: u64,
    sequence: u64,
    value: T,
}

impl<T> Fixture<T> {
    pub fn new(value: T) -> Self {
        Self {
            identity: Arc::new(()),
            revision: 0,
            sequence: 0,
            value,
        }
    }

    pub fn state(&self) -> &T {
        &self.value
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Simulate external test-fixture replacement, even when the new value is equal.
    pub fn replace_fixture(&mut self, value: T) -> Result<(), CounterError> {
        let next = increment(self.revision)?;
        self.value = value;
        self.revision = next;
        Ok(())
    }

    /// Issue fresh evidence of the current in-memory revision, not authorization.
    pub fn observe(&mut self) -> Result<Observation, CounterError> {
        self.sequence = increment(self.sequence)?;
        Ok(Observation {
            identity: Arc::clone(&self.identity),
            revision: self.revision,
            sequence: self.sequence,
        })
    }

    fn observe_after(
        &self,
        observation: &Observation,
        sequence_floor: u64,
        role: Role,
    ) -> Result<(), Rejection> {
        if !Arc::ptr_eq(&self.identity, &observation.identity) {
            return Err(Rejection::Foreign(role));
        }
        if self.revision != observation.revision {
            return Err(Rejection::Stale(role));
        }
        if observation.sequence <= sequence_floor || observation.sequence != self.sequence {
            return Err(Rejection::FreshEvidenceRequired(role));
        }
        Ok(())
    }
}

fn increment(value: u64) -> Result<u64, CounterError> {
    value.checked_add(1).ok_or(CounterError::Exhausted)
}

/// No externally supplied revision numbers or snapshot identities.
pub struct Observation {
    identity: Arc<()>,
    revision: u64,
    sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Source,
    Destination,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    Foreign(Role),
    Stale(Role),
    FreshEvidenceRequired(Role),
    UnknownDestinationWebDav,
    Suspended,
    Cancelled,
    NotSuspended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    AddCandidate,
    ReplaceCandidate,
    SameMarkerOnly,
    RetainDestinationOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    pub slot: Slot,
    pub comparison: Comparison,
}

/// Mixed settings and the destination WebDAV configuration are never change candidates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectedDisposition {
    RetainEntireDestinationSettings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSetPreview {
    pub items: Vec<Difference>,
    pub source_mixed_settings_listed: bool,
    pub protected: ProtectedDisposition,
}

enum Phase {
    Viewing,
    Suspended {
        source_floor: u64,
        destination_floor: u64,
    },
    Cancelled,
}

struct Identity {
    owner: Arc<()>,
    revision: u64,
}

impl Identity {
    fn from_fixture<T>(fixture: &Fixture<T>) -> Self {
        Self {
            owner: Arc::clone(&fixture.identity),
            revision: fixture.revision,
        }
    }

    fn must_match<T>(&self, fixture: &Fixture<T>, role: Role) -> Result<(), Rejection> {
        if !Arc::ptr_eq(&self.owner, &fixture.identity) {
            return Err(Rejection::Foreign(role));
        }
        if self.revision != fixture.revision {
            return Err(Rejection::Stale(role));
        }
        Ok(())
    }
}

/// Read-only display lifecycle. There is intentionally no apply, execute, extract, or resume-restore API.
pub struct DryRun {
    source: Identity,
    destination: Identity,
    phase: Phase,
    preview: FileSetPreview,
}

impl DryRun {
    pub fn plan(
        source: &Fixture<SourceManifest>,
        source_seen: &Observation,
        destination: &Fixture<DestinationDataset>,
        destination_seen: &Observation,
    ) -> Result<Self, Rejection> {
        source.observe_after(source_seen, 0, Role::Source)?;
        destination.observe_after(destination_seen, 0, Role::Destination)?;
        if destination.value.protected_webdav == ProtectedWebDav::Unknown {
            return Err(Rejection::UnknownDestinationWebDav);
        }
        Ok(Self {
            source: Identity::from_fixture(source),
            destination: Identity::from_fixture(destination),
            phase: Phase::Viewing,
            preview: compare(&source.value, &destination.value),
        })
    }

    pub fn view(
        &self,
        source: &Fixture<SourceManifest>,
        destination: &Fixture<DestinationDataset>,
    ) -> Result<&FileSetPreview, Rejection> {
        match self.phase {
            Phase::Suspended { .. } => return Err(Rejection::Suspended),
            Phase::Cancelled => return Err(Rejection::Cancelled),
            Phase::Viewing => (),
        }
        self.check_same(source, destination)?;
        Ok(&self.preview)
    }

    pub fn suspend(
        &mut self,
        source: &Fixture<SourceManifest>,
        destination: &Fixture<DestinationDataset>,
    ) -> Result<(), Rejection> {
        self.view(source, destination)?;
        self.phase = Phase::Suspended {
            source_floor: source.sequence,
            destination_floor: destination.sequence,
        };
        Ok(())
    }

    /// Reopen review, not restore, after both current observations were issued
    /// after the pause. Changed fixtures need a new plan and review.
    pub fn reopen_review(
        &mut self,
        source: &Fixture<SourceManifest>,
        source_seen: &Observation,
        destination: &Fixture<DestinationDataset>,
        destination_seen: &Observation,
    ) -> Result<(), Rejection> {
        let (source_floor, destination_floor) = match self.phase {
            Phase::Suspended {
                source_floor,
                destination_floor,
            } => (source_floor, destination_floor),
            Phase::Cancelled => return Err(Rejection::Cancelled),
            Phase::Viewing => return Err(Rejection::NotSuspended),
        };
        self.check_same(source, destination)?;
        source.observe_after(source_seen, source_floor, Role::Source)?;
        destination.observe_after(destination_seen, destination_floor, Role::Destination)?;
        self.phase = Phase::Viewing;
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.phase = Phase::Cancelled;
    }

    fn check_same(
        &self,
        source: &Fixture<SourceManifest>,
        destination: &Fixture<DestinationDataset>,
    ) -> Result<(), Rejection> {
        self.source.must_match(source, Role::Source)?;
        self.destination
            .must_match(destination, Role::Destination)?;
        Ok(())
    }
}

fn compare(source: &SourceManifest, destination: &DestinationDataset) -> FileSetPreview {
    let slots: BTreeSet<_> = source
        .files
        .0
        .keys()
        .chain(destination.files.0.keys())
        .copied()
        .collect();
    let items = slots
        .into_iter()
        .map(|slot| {
            let comparison = match (source.files.marker(slot), destination.files.marker(slot)) {
                (Some(source), Some(target)) if source == target => Comparison::SameMarkerOnly,
                (Some(_), Some(_)) => Comparison::ReplaceCandidate,
                (Some(_), None) => Comparison::AddCandidate,
                (None, _) => Comparison::RetainDestinationOnly,
            };
            Difference { slot, comparison }
        })
        .collect();
    FileSetPreview {
        items,
        source_mixed_settings_listed: source.mixed_settings_listed,
        protected: ProtectedDisposition::RetainEntireDestinationSettings,
    }
}
