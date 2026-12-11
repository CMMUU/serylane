// SPDX-License-Identifier: GPL-3.0-only
//! Synthetic export-to-review consumer. No file descriptors, extraction, or restore.
#![forbid(unsafe_code)]

use serylane_backup_metadata_preview::{preview_stored_layout, Rejection as InspectionError};
use serylane_export_fixture_writer::{
    export_fixture, ExportError, ExportFixture, ExportReceipt, FixtureBytes, FixtureZip,
    SettingsFixture, MAX_FIXTURE_PROFILES,
};
use serylane_restore_dryrun_model::{
    CounterError, DestinationDataset, DryRun, FileSet, FileSetPreview, Fixture, Marker,
    Observation, ProfileId, Rejection, Slot, SourceManifest,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowError {
    Export(ExportError),
    Inspection(InspectionError),
    InspectorDisagreement,
    ManifestProjection,
    SourceEvidenceMismatch,
    SourceBytesChanged,
    Counter(CounterError),
    Review(Rejection),
    WrongIntent,
    StaleIntent,
    NotStarted,
    AlreadyStarted,
    Cancelled,
    SourceInvalidated,
}

pub struct SourceEvidence(Observation);
pub struct DestinationEvidence(Observation);

/// An explicit preview-only selection scoped to one owner and destination revision.
/// It is not created by obtaining a metadata receipt and is never authority to restore.
///
/// ```compile_fail
/// use serylane_backup_metadata_preview::LayoutPreview;
/// use serylane_backup_flow_fixture::PreviewIntent;
/// fn intent(summary: LayoutPreview) -> PreviewIntent { summary }
/// ```
///
/// ```compile_fail
/// use serylane_backup_metadata_preview::LayoutPreview;
/// use serylane_backup_flow_fixture::SourceEvidence;
/// fn evidence(summary: LayoutPreview) -> SourceEvidence { summary }
/// ```
pub struct PreviewIntent {
    flow: Arc<()>,
    destination: Arc<()>,
    destination_revision: u64,
}

pub struct Destination {
    identity: Arc<()>,
    fixture: Fixture<DestinationDataset>,
}

impl Destination {
    pub fn from_fixture(dataset: DestinationDataset) -> Self {
        Self {
            identity: Arc::new(()),
            fixture: Fixture::new(dataset),
        }
    }

    pub fn state(&self) -> &DestinationDataset {
        self.fixture.state()
    }

    pub const fn revision(&self) -> u64 {
        self.fixture.revision()
    }

    pub fn observe(&mut self) -> Result<DestinationEvidence, FlowError> {
        self.fixture
            .observe()
            .map(DestinationEvidence)
            .map_err(FlowError::Counter)
    }

    /// The harness alone may simulate a change to its synthetic destination;
    /// the flow never calls this or reads a real configuration.
    pub fn replace_fixture(&mut self, dataset: DestinationDataset) -> Result<(), FlowError> {
        self.fixture
            .replace_fixture(dataset)
            .map_err(FlowError::Counter)
    }
}

enum Phase {
    Exported,
    Reviewing(DryRun),
    Cancelled,
    SourceInvalidated,
}

pub struct BackupFlow {
    identity: Arc<()>,
    archive: FixtureZip,
    source: Fixture<SourceManifest>,
    theme: SettingsFixture,
    phase: Phase,
}

impl BackupFlow {
    pub fn export(input: ExportFixture<'_>) -> Result<Self, FlowError> {
        let authored = project(&input)?;
        let theme = input.settings;
        let archive = export_fixture(input).map_err(FlowError::Export)?;
        let layout = preview_stored_layout(archive.bytes()).map_err(FlowError::Inspection)?;
        if layout != archive.receipt().layout {
            return Err(FlowError::InspectorDisagreement);
        }
        Ok(Self {
            identity: Arc::new(()),
            archive,
            source: Fixture::new(authored),
            theme,
            phase: Phase::Exported,
        })
    }

    pub fn authored_bytes(&self) -> &[u8] {
        self.archive.bytes()
    }

    pub const fn inspection(&self) -> ExportReceipt {
        self.archive.receipt()
    }

    /// Explicit caller choice to show a read-only diff for this destination.
    pub fn request_preview_only(
        &self,
        destination: &Destination,
    ) -> Result<PreviewIntent, FlowError> {
        self.check_open()?;
        if !matches!(self.phase, Phase::Exported) {
            return Err(FlowError::AlreadyStarted);
        }
        Ok(PreviewIntent {
            flow: Arc::clone(&self.identity),
            destination: Arc::clone(&destination.identity),
            destination_revision: destination.revision(),
        })
    }

    /// Compare a separately supplied typed authoring observation and the
    /// presented archive with the retained original. Do not inspect or extract
    /// any supplied bytes. Only identical self-authored bytes may proceed.
    pub fn observe_source(
        &mut self,
        presented: &[u8],
        independently_authored: &ExportFixture<'_>,
    ) -> Result<SourceEvidence, FlowError> {
        self.check_bytes(presented)?;
        let projected = match project(independently_authored) {
            Ok(projected) => projected,
            Err(error) => {
                self.phase = Phase::SourceInvalidated;
                return Err(error);
            }
        };
        if independently_authored.settings != self.theme || &projected != self.source.state() {
            self.phase = Phase::SourceInvalidated;
            return Err(FlowError::SourceEvidenceMismatch);
        }
        self.source
            .observe()
            .map(SourceEvidence)
            .map_err(FlowError::Counter)
    }

    pub fn start_review(
        &mut self,
        presented: &[u8],
        source: &SourceEvidence,
        target: &Destination,
        target_seen: &DestinationEvidence,
        intent: PreviewIntent,
    ) -> Result<(), FlowError> {
        self.check_bytes(presented)?;
        if !matches!(self.phase, Phase::Exported) {
            return Err(FlowError::AlreadyStarted);
        }
        if !Arc::ptr_eq(&intent.flow, &self.identity)
            || !Arc::ptr_eq(&intent.destination, &target.identity)
        {
            return Err(FlowError::WrongIntent);
        }
        if intent.destination_revision != target.revision() {
            return Err(FlowError::StaleIntent);
        }
        let plan = DryRun::plan(&self.source, &source.0, &target.fixture, &target_seen.0)
            .map_err(FlowError::Review)?;
        self.phase = Phase::Reviewing(plan);
        Ok(())
    }

    pub fn view(
        &mut self,
        presented: &[u8],
        target: &Destination,
    ) -> Result<&FileSetPreview, FlowError> {
        self.check_bytes(presented)?;
        match &self.phase {
            Phase::Reviewing(plan) => plan
                .view(&self.source, &target.fixture)
                .map_err(FlowError::Review),
            _ => Err(FlowError::NotStarted),
        }
    }

    pub fn suspend(&mut self, presented: &[u8], target: &Destination) -> Result<(), FlowError> {
        self.check_bytes(presented)?;
        match &mut self.phase {
            Phase::Reviewing(plan) => plan
                .suspend(&self.source, &target.fixture)
                .map_err(FlowError::Review),
            _ => Err(FlowError::NotStarted),
        }
    }

    pub fn reopen_review(
        &mut self,
        presented: &[u8],
        source: &SourceEvidence,
        target: &Destination,
        target_seen: &DestinationEvidence,
    ) -> Result<(), FlowError> {
        self.check_bytes(presented)?;
        match &mut self.phase {
            Phase::Reviewing(plan) => plan
                .reopen_review(&self.source, &source.0, &target.fixture, &target_seen.0)
                .map_err(FlowError::Review),
            _ => Err(FlowError::NotStarted),
        }
    }

    pub fn cancel(&mut self) {
        if let Phase::Reviewing(plan) = &mut self.phase {
            plan.cancel();
        }
        self.phase = Phase::Cancelled;
    }

    fn check_open(&self) -> Result<(), FlowError> {
        match self.phase {
            Phase::Cancelled => Err(FlowError::Cancelled),
            Phase::SourceInvalidated => Err(FlowError::SourceInvalidated),
            Phase::Exported | Phase::Reviewing(_) => Ok(()),
        }
    }

    fn check_bytes(&mut self, presented: &[u8]) -> Result<(), FlowError> {
        self.check_open()?;
        if self.archive.bytes() != presented {
            self.phase = Phase::SourceInvalidated;
            return Err(FlowError::SourceBytesChanged);
        }
        Ok(())
    }
}

fn marker(payload: FixtureBytes<'_>) -> Result<Marker, FlowError> {
    // Adapter for a verified private-constructor payload. The complete canonical
    // integer value fits into a model marker without collisions in this schema.
    std::str::from_utf8(payload.bytes())
        .ok()
        .and_then(|text| text.strip_prefix("fixture-number: "))
        .and_then(|text| text.strip_suffix('\n'))
        .and_then(|text| text.parse::<u32>().ok())
        .map(|number| Marker(u64::from(number)))
        .ok_or(FlowError::ManifestProjection)
}

fn project(input: &ExportFixture<'_>) -> Result<SourceManifest, FlowError> {
    if input.profiles.len() > MAX_FIXTURE_PROFILES {
        return Err(FlowError::Export(ExportError::ProfileLimit));
    }
    let mut slots = Vec::with_capacity(input.profiles.len() + 3);
    slots.push((Slot::GlobalConfig, marker(input.config)?));
    slots.push((Slot::ProfileIndex, marker(input.profile_index)?));
    if let Some(dns) = input.dns {
        slots.push((Slot::DnsConfig, marker(dns)?));
    }
    for profile in input.profiles {
        slots.push((
            Slot::Profile(ProfileId(profile.id.0)),
            marker(profile.body)?,
        ));
    }
    let files =
        FileSet::from_pairs(slots).map_err(|_| FlowError::Export(ExportError::DuplicateProfile))?;
    Ok(SourceManifest {
        files,
        mixed_settings_listed: true,
    })
}
