// SPDX-License-Identifier: GPL-3.0-only
use serylane_subscription_display_fixture::{
    precise::*, Freshness, LatestValidation, RefreshStatus, Versions,
};
fn when(seconds: i64, nanos: u32) -> Stamp {
    Stamp::from_utc_parts(seconds, nanos).unwrap()
}
fn versions(count: u32) -> Versions {
    Versions {
        count: Some(count),
        validation: LatestValidation::Unreported,
    }
}
fn channel(
    start: Option<Stamp>,
    checked: Option<Stamp>,
    last_success: Option<Stamp>,
    failure: Option<FailureClass>,
) -> Observation {
    Observation {
        started: start,
        checked,
        last_success,
        failure,
    }
}

#[test]
fn exact_subsecond_order_preserves_real_failure_and_independent_quota_success() {
    let old = when(100, 300);
    let check = when(100, 800);
    let quota = when(100, 900);
    let stored = when(99, 0);
    let facts = Observations {
        config: Some(channel(
            Some(when(100, 700)),
            Some(check),
            Some(old),
            Some(FailureClass::Timeout),
        )),
        quota: Some(channel(
            Some(when(100, 850)),
            Some(quota),
            Some(quota),
            None,
        )),
        legacy_unattributed_failure: None,
    };
    assert_eq!(
        display_status(versions(1), Some(stored), Some(facts)),
        PreciseStatus {
            configuration: RefreshStatus::Failed,
            quota: RefreshStatus::Confirmed,
            update_evidence: Some(Evidence::ConfigObservation(old)),
            freshness: Freshness::RetainedAfterFailure,
        }
    );
}

#[test]
fn same_second_newer_revision_is_not_older_revision_retention() {
    let prior = when(100, 200);
    let check = when(100, 300);
    let newer = when(100, 500);
    let facts = Observations {
        config: Some(channel(
            Some(when(100, 250)),
            Some(check),
            Some(prior),
            Some(FailureClass::General),
        )),
        ..Observations::default()
    };
    let result = display_status(versions(2), Some(newer), Some(facts));
    assert_eq!(result.configuration, RefreshStatus::Failed);
    assert_eq!(
        result.update_evidence,
        Some(Evidence::StoredRevision(newer))
    );
    assert_eq!(result.freshness, Freshness::Unknown);
}

#[test]
fn a_later_unconfirmed_check_is_not_success_from_the_same_second() {
    let prior = when(100, 2);
    let check = when(100, 3);
    let facts = Observations {
        config: Some(channel(Some(check), Some(check), Some(prior), None)),
        ..Observations::default()
    };
    let view = display_status(versions(1), None, Some(facts));
    assert_eq!(view.configuration, RefreshStatus::CheckedUnconfirmed);
    assert_eq!(
        view.update_evidence,
        Some(Evidence::ConfigObservation(prior))
    );
    assert_eq!(view.quota, RefreshStatus::NotRecorded);
    assert_eq!(view.freshness, Freshness::Unknown);
}

#[test]
fn failure_at_same_actual_success_instant_keeps_conflict_without_calling_quota_failed() {
    let when = when(100, 100);
    let facts = Observations {
        config: Some(channel(
            None,
            Some(when),
            Some(when),
            Some(FailureClass::Conflict),
        )),
        quota: Some(channel(None, Some(when), Some(when), None)),
        ..Observations::default()
    };
    let view = display_status(versions(0), None, Some(facts));
    assert_eq!(view.configuration, RefreshStatus::InconsistentTimestamps);
    assert_eq!(view.quota, RefreshStatus::Confirmed);
    assert_eq!(view.update_evidence, None);
    assert_eq!(view.freshness, Freshness::Unknown);
}

#[test]
fn unknown_or_missing_time_does_not_make_stored_retention_up() {
    let facts = Observations {
        config: Some(channel(None, None, None, Some(FailureClass::Transport))),
        ..Observations::default()
    };
    let view = display_status(versions(1), Some(when(100, 1)), Some(facts));
    assert_eq!(view.configuration, RefreshStatus::Failed);
    assert_eq!(view.freshness, Freshness::Unknown);
    assert_eq!(
        view.update_evidence,
        Some(Evidence::StoredRevision(when(100, 1)))
    );
}

#[test]
fn negative_and_leap_stamps_roundtrip_without_seconds_truncation_or_overflow() {
    let leap = when(-1, 1_000_000_001);
    assert_eq!(leap.seconds(), -1);
    assert_eq!(leap.nanoseconds(), 1_000_000_001);
    assert!(when(-1, 999_999_999) < leap && leap < when(0, 0));
    assert!(Stamp::from_utc_parts(-2, 1_000_000_000).is_none());
    assert!(Stamp::from_utc_parts(-1, 2_000_000_000).is_none());
    assert!(Stamp::from_utc_parts(i64::MAX, 123).is_some());
    assert_eq!(HttpStatus::new(403).unwrap().get(), 403);
    assert!(HttpStatus::new(99).is_none() && HttpStatus::new(600).is_none());
}

#[test]
fn quota_error_and_unattributed_history_never_become_config_success() {
    let at = when(100, 30);
    let facts = Observations {
        quota: Some(channel(
            None,
            Some(at),
            None,
            Some(FailureClass::Http(HttpStatus::new(503).unwrap())),
        )),
        legacy_unattributed_failure: Some(FailureClass::Unclassified),
        ..Observations::default()
    };
    let view = display_status(versions(0), None, Some(facts));
    assert_eq!(view.configuration, RefreshStatus::LegacyFailureUnattributed);
    assert_eq!(view.quota, RefreshStatus::Failed);
    assert_eq!(view.update_evidence, None);
}
