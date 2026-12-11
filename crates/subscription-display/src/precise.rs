// SPDX-License-Identifier: GPL-3.0-only
//! Additive presentation contract for already redacted subscription facts.
//! No raw error, identifier, storage, timer, transport, or activation interface.

use super::{Freshness, RefreshStatus, Versions};

/// UTC timestamp parts; lexicographic order preserves full temporal order.
/// Chrono-style leap second tails are accepted only on second 59 of a minute.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Stamp {
    seconds: i64,
    nanoseconds: u32,
}

impl Stamp {
    pub const fn from_utc_parts(seconds: i64, nanoseconds: u32) -> Option<Self> {
        if nanoseconds < 1_000_000_000
            || (nanoseconds < 2_000_000_000 && seconds.rem_euclid(60) == 59)
        {
            Some(Self {
                seconds,
                nanoseconds,
            })
        } else {
            None
        }
    }

    pub const fn seconds(self) -> i64 {
        self.seconds
    }

    pub const fn nanoseconds(self) -> u32 {
        self.nanoseconds
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HttpStatus(u16);

impl HttpStatus {
    pub const fn new(value: u16) -> Option<Self> {
        if value >= 100 && value <= 599 {
            Some(Self(value))
        } else {
            None
        }
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureClass {
    Http(HttpStatus),
    Timeout,
    Transport,
    ConfigurationOrApply,
    LocalData,
    Conflict,
    InvalidInput,
    General,
    Unclassified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observation {
    pub started: Option<Stamp>,
    pub checked: Option<Stamp>,
    pub last_success: Option<Stamp>,
    pub failure: Option<FailureClass>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Observations {
    pub config: Option<Observation>,
    pub quota: Option<Observation>,
    pub legacy_unattributed_failure: Option<FailureClass>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Evidence {
    ConfigObservation(Stamp),
    StoredRevision(Stamp),
}

impl Evidence {
    pub const fn instant(self) -> Stamp {
        match self {
            Self::ConfigObservation(at) | Self::StoredRevision(at) => at,
        }
    }
}

/// Same display-status vocabulary, with independent channels and exact
/// evidence. It does not expose a producer name, internal row, or write identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreciseStatus {
    pub configuration: RefreshStatus,
    pub quota: RefreshStatus,
    pub update_evidence: Option<Evidence>,
    pub freshness: Freshness,
}

fn for_channel(observation: Option<Observation>) -> RefreshStatus {
    let Some(record) = observation else {
        return RefreshStatus::NotRecorded;
    };
    if matches!((record.started, record.checked), (Some(start), Some(check)) if start > check)
        || matches!((record.last_success, record.checked), (Some(success), Some(check)) if success > check || (success == check && record.failure.is_some()))
    {
        return RefreshStatus::InconsistentTimestamps;
    }
    if record.failure.is_some() {
        return RefreshStatus::Failed;
    }
    if record.last_success.is_some()
        && (record.checked.is_none() || record.checked == record.last_success)
    {
        return RefreshStatus::Confirmed;
    }
    if record.checked.is_some() {
        RefreshStatus::CheckedUnconfirmed
    } else {
        RefreshStatus::NotRecorded
    }
}

/// Project the existing subscription status vocabulary without reducing time
/// precision or inventing a freshness threshold. Original channel facts are
/// kept by caller alongside this display view. Only a *known* previous stored
/// revision can qualify as retained after failure.
///
/// ```compile_fail
/// use serylane_subscription_display_fixture::precise::PreciseStatus;
/// fn not_a_write_handle(view: PreciseStatus) { view.refresh(); }
/// ```
/// ```compile_fail
/// use serylane_subscription_display_fixture::precise::Observation;
/// fn no_raw_error_or_credentials(view: Observation) { let _ = view.raw_error; }
/// ```
pub fn display_status(
    versions: Versions,
    latest_stored_at: Option<Stamp>,
    observations: Option<Observations>,
) -> PreciseStatus {
    let facts = observations.unwrap_or_default();
    let mut configuration = for_channel(facts.config);
    if facts.config.is_none() && facts.legacy_unattributed_failure.is_some() {
        configuration = RefreshStatus::LegacyFailureUnattributed;
    }
    let quota = for_channel(facts.quota);
    let confirmed = if configuration == RefreshStatus::InconsistentTimestamps {
        None
    } else {
        facts
            .config
            .and_then(|record| record.last_success)
            .map(Evidence::ConfigObservation)
    };
    let stored = latest_stored_at.map(Evidence::StoredRevision);
    let update_evidence = match (confirmed, stored) {
        (Some(done), Some(file)) if file.instant() > done.instant() => Some(file),
        (Some(done), _) => Some(done),
        (None, file) => file,
    };
    let has_version = match versions.count {
        Some(count) => count > 0,
        None => latest_stored_at.is_some(),
    };
    let failed_after_stored = match (
        facts.config.and_then(|record| record.checked),
        latest_stored_at,
    ) {
        (Some(check), Some(stored)) => {
            stored <= check && update_evidence.is_some_and(|item| item.instant() <= check)
        }
        _ => false,
    };
    let freshness = if configuration == RefreshStatus::Failed && has_version && failed_after_stored
    {
        Freshness::RetainedAfterFailure
    } else {
        Freshness::Unknown
    };
    PreciseStatus {
        configuration,
        quota,
        update_evidence,
        freshness,
    }
}
