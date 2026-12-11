// SPDX-License-Identifier: GPL-3.0-only
//! Read-only native row projection of explicit synthetic display facts.
//! No raw document, identity, names, error payloads, selector calls, or time source.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU16, NonZeroU64};

pub const MAX_FIXTURE_ROWS: usize = 2_000;

/// Private-scope fixture number, never a UUID or provider/account identifier.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FixtureKey(NonZeroU16);

impl FixtureKey {
    pub const fn sample(number: NonZeroU16) -> Self {
        Self(number)
    }
}

/// Positive seconds through the end of UTC year 9999. No clock is read here.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct UnixSeconds(NonZeroU64);

impl UnixSeconds {
    pub const fn new(value: u64) -> Option<Self> {
        if value > 253_402_300_799 {
            return None;
        }
        match NonZeroU64::new(value) {
            Some(second) => Some(Self(second)),
            None => None,
        }
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

/// Upstream profile *rows* admit only these two exact stable role markers.
/// Script, Merge, missing, and unknown types are deliberately not row roles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StableRowRole {
    Remote,
    Local,
}

pub fn stable_row_role(value: &str) -> Option<StableRowRole> {
    match value {
        "remote" => Some(StableRowRole::Remote),
        "local" => Some(StableRowRole::Local),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceLabel {
    RemoteSubscription,
    LocalYaml,
    InlineConfig,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LatestValidation {
    Unreported,
    Validated,
    FailedValidation,
}

/// Stored candidate version facts, never schema version, IDs, checksum, or contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Versions {
    pub count: Option<u32>,
    pub validation: LatestValidation,
}

impl Versions {
    pub const fn unknown() -> Self {
        Self {
            count: None,
            validation: LatestValidation::Unreported,
        }
    }
}

/// Independent Serylane configuration observation, not quota transport status.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfigObservation {
    pub checked_at: Option<UnixSeconds>,
    pub last_success_at: Option<UnixSeconds>,
    pub failed: bool,
}

/// Coarse adapter boundary for old readers. The legacy string never enters.
/// `unscoped_failure` corresponds to old generic `lastError`; `legacy_failure`
/// is the explicitly saved `legacyLastError`. Do not infer a config failure.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LegacyObservation {
    pub legacy_failure: bool,
    pub unscoped_failure: bool,
    pub quota_channel_present: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Remote {
    pub versions: Versions,
    pub latest_fetched_at: Option<UnixSeconds>,
    pub config: Option<ConfigObservation>,
    pub legacy: LegacyObservation,
}

/// Local and inline records have no remote fields by construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidateSource {
    Remote(Remote),
    LocalYaml(Versions),
    InlineConfig(Versions),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub key: FixtureKey,
    pub source: CandidateSource,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotKind {
    Observed,
    Cached,
}

/// Threshold is fixture/application policy, not an upstream provider timer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgePolicy {
    Unspecified,
    At {
        as_of: UnixSeconds,
        stale_after_seconds: NonZeroU64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Caption(FixtureKey);

impl Caption {
    /// A fixed localized “Sample configuration” label can precede this ordinal.
    pub const fn sample_number(self) -> NonZeroU16 {
        self.0 .0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Selected {
    NotCurrent,
    CurrentRemote,
    CurrentLocal,
}

impl Selected {
    /// Match Serylane subscription list styling: local never uses remote emphasis.
    pub const fn remote_highlight(self) -> bool {
        matches!(self, Self::CurrentRemote)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefreshStatus {
    NoRemoteRefresh,
    NotRecorded,
    CheckedUnconfirmed,
    Confirmed,
    Failed,
    LegacyFailureUnattributed,
    InconsistentTimestamps,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Freshness {
    NotApplicable,
    Unknown,
    Recent,
    StaleByPolicy,
    RetainedAfterFailure,
    ClockSkew,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefreshEvidence {
    ConfigObservation(UnixSeconds),
    StoredRevision(UnixSeconds),
}

impl RefreshEvidence {
    const fn time(self) -> UnixSeconds {
        match self {
            Self::ConfigObservation(at) | Self::StoredRevision(at) => at,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Health {
    pub status: RefreshStatus,
    pub checked_at: Option<UnixSeconds>,
    pub evidence: Option<RefreshEvidence>,
    pub freshness: Freshness,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayRow {
    pub caption: Caption,
    pub source: SourceLabel,
    pub selected: Selected,
    pub latest_stored_at: Option<UnixSeconds>,
    pub versions: Versions,
    pub health: Health,
}

/// UI may localize enums and format the timestamps without inspecting raw data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompactRow {
    pub caption: Caption,
    pub origin: SourceLabel,
    pub selected: Selected,
    pub status: RefreshStatus,
    pub freshness: Freshness,
    pub last_update: Option<RefreshEvidence>,
    pub versions: Versions,
}

impl DisplayRow {
    pub const fn compact(self) -> CompactRow {
        CompactRow {
            caption: self.caption,
            origin: self.source,
            selected: self.selected,
            status: self.health.status,
            freshness: self.health.freshness,
            last_update: self.health.evidence,
            versions: self.versions,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewDisposition {
    NoActiveStateChange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadOnlyPreview {
    rows: Vec<DisplayRow>,
    snapshot: SnapshotKind,
    omitted_unknown_order_keys: usize,
    omitted_unordered_candidates: usize,
}

impl ReadOnlyPreview {
    pub fn rows(&self) -> &[DisplayRow] {
        &self.rows
    }

    pub fn compact_rows(&self) -> impl ExactSizeIterator<Item = CompactRow> + '_ {
        self.rows.iter().copied().map(DisplayRow::compact)
    }

    pub const fn snapshot(&self) -> SnapshotKind {
        self.snapshot
    }

    pub const fn omitted_unknown_order_keys(&self) -> usize {
        self.omitted_unknown_order_keys
    }

    pub const fn omitted_unordered_candidates(&self) -> usize {
        self.omitted_unordered_candidates
    }

    pub const fn disposition(&self) -> PreviewDisposition {
        PreviewDisposition::NoActiveStateChange
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InvalidSnapshot {
    TooManyRows,
    DuplicateCandidate,
    DuplicateOrder,
    MissingCurrentCandidate,
    InconsistentVersionFacts,
}

/// `ordered` is the authoritative *display* order from the caller. Unknown
/// keys are omitted like the current GPUI fixture; unsupplied rows aren't
/// appended. The candidate input may be in any order. Never reorder by source,
/// age, current row, version count, or refresh failure.
///
/// ```compile_fail
/// use serylane_subscription_display_fixture::ReadOnlyPreview;
/// fn not_an_action(preview: ReadOnlyPreview) { preview.reload(); }
/// ```
/// ```compile_fail
/// use serylane_subscription_display_fixture::DisplayRow;
/// fn no_raw_source(row: DisplayRow) { let _ = row.url; }
/// ```
/// ```compile_fail
/// use serylane_subscription_display_fixture::DisplayRow;
/// fn no_nodes(row: DisplayRow) { let _ = row.nodes; }
/// ```
pub fn inspect(
    input: &[Candidate],
    ordered: &[FixtureKey],
    current: Option<FixtureKey>,
    snapshot: SnapshotKind,
    age: AgePolicy,
) -> Result<ReadOnlyPreview, InvalidSnapshot> {
    if input.len() > MAX_FIXTURE_ROWS || ordered.len() > MAX_FIXTURE_ROWS {
        return Err(InvalidSnapshot::TooManyRows);
    }
    let mut by_key = BTreeMap::new();
    for &candidate in input {
        validate_versions(candidate.source)?;
        if by_key.insert(candidate.key, candidate.source).is_some() {
            return Err(InvalidSnapshot::DuplicateCandidate);
        }
    }
    if current.is_some_and(|key| !by_key.contains_key(&key)) {
        return Err(InvalidSnapshot::MissingCurrentCandidate);
    }
    let mut visited = BTreeSet::new();
    let mut rows = Vec::with_capacity(input.len().min(ordered.len()));
    let mut omitted_unknown_order_keys = 0;
    for &key in ordered {
        if !visited.insert(key) {
            return Err(InvalidSnapshot::DuplicateOrder);
        }
        let Some(&source) = by_key.get(&key) else {
            omitted_unknown_order_keys += 1;
            continue;
        };
        rows.push(project(key, source, current == Some(key), age));
    }
    let omitted_unordered_candidates = input.len() - rows.len();
    Ok(ReadOnlyPreview {
        rows,
        snapshot,
        omitted_unknown_order_keys,
        omitted_unordered_candidates,
    })
}

fn validate_versions(source: CandidateSource) -> Result<(), InvalidSnapshot> {
    let (version, stored) = match source {
        CandidateSource::Remote(data) => (data.versions, data.latest_fetched_at),
        CandidateSource::LocalYaml(data) | CandidateSource::InlineConfig(data) => (data, None),
    };
    if version.count == Some(0)
        && (stored.is_some() || version.validation != LatestValidation::Unreported)
    {
        return Err(InvalidSnapshot::InconsistentVersionFacts);
    }
    Ok(())
}

fn project(key: FixtureKey, source: CandidateSource, current: bool, age: AgePolicy) -> DisplayRow {
    let (source, versions, latest_stored_at, health) = match source {
        CandidateSource::Remote(remote) => (
            SourceLabel::RemoteSubscription,
            remote.versions,
            remote.latest_fetched_at,
            observed_health(remote, age),
        ),
        CandidateSource::LocalYaml(versions) => {
            (SourceLabel::LocalYaml, versions, None, no_remote())
        }
        CandidateSource::InlineConfig(versions) => {
            (SourceLabel::InlineConfig, versions, None, no_remote())
        }
    };
    let selected = match (current, source) {
        (false, _) => Selected::NotCurrent,
        (true, SourceLabel::RemoteSubscription) => Selected::CurrentRemote,
        (true, _) => Selected::CurrentLocal,
    };
    DisplayRow {
        caption: Caption(key),
        source,
        selected,
        latest_stored_at,
        versions,
        health,
    }
}

fn no_remote() -> Health {
    Health {
        status: RefreshStatus::NoRemoteRefresh,
        checked_at: None,
        evidence: None,
        freshness: Freshness::NotApplicable,
    }
}

fn observed_health(remote: Remote, age: AgePolicy) -> Health {
    let stored = remote
        .latest_fetched_at
        .map(RefreshEvidence::StoredRevision);
    let (status, checked_at, evidence) = if let Some(obs) = remote.config {
        let incoherent = matches!((obs.checked_at, obs.last_success_at), (Some(check), Some(success)) if success > check || (success == check && obs.failed));
        if incoherent {
            (RefreshStatus::InconsistentTimestamps, None, stored)
        } else {
            let status = if obs.failed {
                RefreshStatus::Failed
            } else if obs.last_success_at.is_some()
                && (obs.checked_at.is_none() || obs.checked_at == obs.last_success_at)
            {
                RefreshStatus::Confirmed
            } else if obs.checked_at.is_some() {
                RefreshStatus::CheckedUnconfirmed
            } else {
                RefreshStatus::NotRecorded
            };
            let confirmed = obs.last_success_at.map(RefreshEvidence::ConfigObservation);
            let evidence = match (confirmed, stored) {
                (Some(confirmed), Some(stored)) if stored.time() > confirmed.time() => Some(stored),
                (Some(confirmed), _) => Some(confirmed),
                (None, stored) => stored,
            };
            (status, obs.checked_at, evidence)
        }
    } else {
        let legacy = remote.legacy;
        let status = if legacy.legacy_failure
            || (!legacy.quota_channel_present && legacy.unscoped_failure)
        {
            RefreshStatus::LegacyFailureUnattributed
        } else {
            RefreshStatus::NotRecorded
        };
        (status, None, stored)
    };
    let has_stored_version =
        remote.latest_fetched_at.is_some() || remote.versions.count.is_some_and(|count| count > 0);
    let freshness = if status == RefreshStatus::Failed
        && has_stored_version
        && checked_at.is_none_or(|check| evidence.is_none_or(|proof| proof.time() <= check))
    {
        Freshness::RetainedAfterFailure
    } else if status == RefreshStatus::InconsistentTimestamps {
        Freshness::Unknown
    } else if let (
        Some(evidence),
        AgePolicy::At {
            as_of,
            stale_after_seconds,
        },
    ) = (evidence, age)
    {
        match as_of.get().checked_sub(evidence.time().get()) {
            None => Freshness::ClockSkew,
            Some(elapsed) if elapsed >= stale_after_seconds.get() => Freshness::StaleByPolicy,
            Some(_) => Freshness::Recent,
        }
    } else {
        Freshness::Unknown
    };
    Health {
        status,
        checked_at,
        evidence,
        freshness,
    }
}

// Additive precise-status contract; old compact DTO remains unchanged.
pub mod precise;
