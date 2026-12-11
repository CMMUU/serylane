// SPDX-License-Identifier: GPL-3.0-only
use serylane_subscription_display_fixture::*;
use std::num::{NonZeroU16, NonZeroU64};

fn key(n: u16) -> FixtureKey {
    FixtureKey::sample(NonZeroU16::new(n).unwrap())
}
fn secs(n: u64) -> UnixSeconds {
    UnixSeconds::new(n).unwrap()
}
fn at(n: u64) -> Option<UnixSeconds> {
    Some(secs(n))
}
fn versions(count: u32) -> Versions {
    Versions {
        count: Some(count),
        validation: LatestValidation::Unreported,
    }
}
fn remote() -> Remote {
    Remote {
        versions: versions(3),
        latest_fetched_at: at(1_000),
        config: None,
        legacy: LegacyObservation::default(),
    }
}
fn observe(
    checked: Option<UnixSeconds>,
    last_success: Option<UnixSeconds>,
    failed: bool,
) -> Option<ConfigObservation> {
    Some(ConfigObservation {
        checked_at: checked,
        last_success_at: last_success,
        failed,
    })
}
fn policy(now: u64, threshold: u64) -> AgePolicy {
    AgePolicy::At {
        as_of: secs(now),
        stale_after_seconds: NonZeroU64::new(threshold).unwrap(),
    }
}
fn one(data: Remote, age: AgePolicy) -> DisplayRow {
    inspect(
        &[Candidate {
            key: key(1),
            source: CandidateSource::Remote(data),
        }],
        &[key(1)],
        None,
        SnapshotKind::Observed,
        age,
    )
    .unwrap()
    .rows()[0]
}
fn catalog() -> [Candidate; 3] {
    [
        Candidate {
            key: key(2),
            source: CandidateSource::LocalYaml(Versions::unknown()),
        },
        Candidate {
            key: key(3),
            source: CandidateSource::Remote(Remote {
                latest_fetched_at: at(950),
                config: observe(at(980), None, true),
                ..remote()
            }),
        },
        Candidate {
            key: key(1),
            source: CandidateSource::Remote(Remote {
                latest_fetched_at: at(970),
                config: observe(at(999), at(999), false),
                ..remote()
            }),
        },
    ]
}

#[test]
fn exact_stable_profile_row_kind_subset() {
    assert_eq!(stable_row_role("remote"), Some(StableRowRole::Remote));
    assert_eq!(stable_row_role("local"), Some(StableRowRole::Local));
    for excluded in [
        "script", "merge", "rules", "sequence", "REMOTE", " local", "", "unknown",
    ] {
        assert_eq!(stable_row_role(excluded), None, "{excluded:?}");
    }
}

#[test]
fn authorized_display_order_wins_over_recency_kind_health_and_active() {
    let before = catalog();
    for order in [
        [1, 2, 3],
        [1, 3, 2],
        [2, 1, 3],
        [2, 3, 1],
        [3, 1, 2],
        [3, 2, 1],
    ] {
        let requested = order.map(key);
        let view = inspect(
            &before,
            &requested,
            Some(key(3)),
            SnapshotKind::Observed,
            policy(1_000, 30),
        )
        .unwrap();
        let large: Vec<_> = view
            .rows()
            .iter()
            .map(|r| r.caption.sample_number().get())
            .collect();
        let compact: Vec<_> = view
            .compact_rows()
            .map(|r| r.caption.sample_number().get())
            .collect();
        assert_eq!(large, order);
        assert_eq!(compact, order);
        assert_eq!(
            view.rows()
                .iter()
                .filter(|r| r.selected.remote_highlight())
                .count(),
            1
        );
        assert_eq!(view.disposition(), PreviewDisposition::NoActiveStateChange);
    }
    assert_eq!(before, catalog());
}

#[test]
fn missing_old_order_member_is_omitted_and_new_cands_not_appended() {
    let view = inspect(
        &catalog(),
        &[key(9), key(2)],
        Some(key(1)),
        SnapshotKind::Cached,
        AgePolicy::Unspecified,
    )
    .unwrap();
    assert_eq!(view.omitted_unknown_order_keys(), 1);
    assert_eq!(view.omitted_unordered_candidates(), 2);
    assert_eq!(view.snapshot(), SnapshotKind::Cached);
    assert_eq!(view.rows()[0].caption.sample_number().get(), 2);
    assert_eq!(view.rows()[0].selected, Selected::NotCurrent);
}

#[test]
fn duplicate_candidate_and_order_rejected_not_silently_sorted() {
    let [a, b, _] = catalog();
    for (rows, order, error) in [
        (vec![a, a], vec![a.key], InvalidSnapshot::DuplicateCandidate),
        (
            vec![a, b],
            vec![a.key, a.key],
            InvalidSnapshot::DuplicateOrder,
        ),
        (
            vec![a, b],
            vec![key(9), key(9)],
            InvalidSnapshot::DuplicateOrder,
        ),
    ] {
        assert_eq!(
            inspect(
                &rows,
                &order,
                None,
                SnapshotKind::Observed,
                AgePolicy::Unspecified
            ),
            Err(error)
        );
    }
}

#[test]
fn an_unknown_current_key_does_not_fake_inactive() {
    assert_eq!(
        inspect(
            &catalog(),
            &[key(2)],
            Some(key(8)),
            SnapshotKind::Observed,
            AgePolicy::Unspecified
        ),
        Err(InvalidSnapshot::MissingCurrentCandidate)
    );
}

#[test]
fn a_local_current_row_has_no_remote_highlight_or_refresh() {
    let view = inspect(
        &catalog(),
        &[key(2), key(1)],
        Some(key(2)),
        SnapshotKind::Observed,
        policy(3_000, 1),
    )
    .unwrap();
    let [local, remote] = view.rows() else {
        panic!("two rows");
    };
    assert_eq!(local.source, SourceLabel::LocalYaml);
    assert_eq!(local.selected, Selected::CurrentLocal);
    assert!(!local.selected.remote_highlight());
    assert_eq!(local.health.status, RefreshStatus::NoRemoteRefresh);
    assert_eq!(local.health.freshness, Freshness::NotApplicable);
    assert_eq!(remote.selected, Selected::NotCurrent);
}

#[test]
fn inline_preserves_s_native_kind_without_pretending_upstream_importable() {
    let view = inspect(
        &[Candidate {
            key: key(1),
            source: CandidateSource::InlineConfig(versions(1)),
        }],
        &[key(1)],
        None,
        SnapshotKind::Observed,
        AgePolicy::Unspecified,
    )
    .unwrap();
    let row = view.compact_rows().next().unwrap();
    assert_eq!(row.origin, SourceLabel::InlineConfig);
    assert_eq!(row.status, RefreshStatus::NoRemoteRefresh);
    assert_eq!(row.last_update, None);
    assert_eq!(row.versions.count, Some(1));
    assert_eq!(stable_row_role("inline"), None);
}

#[test]
fn stored_revision_and_latest_success_are_distinct() {
    let row = one(
        Remote {
            config: observe(at(1_100), at(1_100), false),
            ..remote()
        },
        policy(1_101, 100),
    );
    assert_eq!(row.latest_stored_at, at(1_000));
    assert_eq!(
        row.health.evidence,
        Some(RefreshEvidence::ConfigObservation(secs(1_100)))
    );
    assert_eq!(row.health.status, RefreshStatus::Confirmed);
    assert_eq!(row.health.freshness, Freshness::Recent);
    assert_eq!(row.versions.count, Some(3));
}

#[test]
fn newer_stored_version_does_not_imply_observed_success() {
    let row = one(
        Remote {
            config: observe(at(970), at(960), false),
            ..remote()
        },
        AgePolicy::Unspecified,
    );
    assert_eq!(
        row.health.evidence,
        Some(RefreshEvidence::StoredRevision(secs(1_000)))
    );
    assert_eq!(row.health.status, RefreshStatus::CheckedUnconfirmed);
    assert_eq!(row.health.freshness, Freshness::Unknown);
}

#[test]
fn newer_failure_retains_the_last_stored_candidate_without_revalidating_it() {
    let row = one(
        Remote {
            config: observe(at(1_050), at(1_000), true),
            versions: Versions {
                count: Some(3),
                validation: LatestValidation::Validated,
            },
            ..remote()
        },
        policy(1_060, 100),
    );
    assert_eq!(row.health.status, RefreshStatus::Failed);
    assert_eq!(row.health.checked_at, at(1_050));
    assert_eq!(row.health.freshness, Freshness::RetainedAfterFailure);
    assert_eq!(row.versions.validation, LatestValidation::Validated);
    assert_eq!(
        row.compact().last_update,
        Some(RefreshEvidence::ConfigObservation(secs(1_000)))
    );
}

#[test]
fn previous_failed_check_not_called_a_retained_config_without_version() {
    let row = one(
        Remote {
            versions: versions(0),
            latest_fetched_at: None,
            config: observe(at(1_030), None, true),
            legacy: LegacyObservation::default(),
        },
        policy(1_100, 25),
    );
    assert_eq!(row.health.status, RefreshStatus::Failed);
    assert_eq!(row.health.freshness, Freshness::Unknown);
    assert_eq!(row.health.evidence, None);
}

#[test]
fn newer_candidate_not_marked_retained_after_older_failed_check() {
    let row = one(
        Remote {
            config: observe(at(970), at(940), true),
            ..remote()
        },
        policy(1_005, 100),
    );
    assert_eq!(row.health.status, RefreshStatus::Failed);
    assert_eq!(row.health.freshness, Freshness::Recent);
    assert_eq!(
        row.health.evidence,
        Some(RefreshEvidence::StoredRevision(secs(1_000)))
    );
}

#[test]
fn legacy_precedence_matches_existing_webview_without_exposing_raw_errors() {
    for (known_config, explicit, generic, quota, expected) in [
        (
            false,
            true,
            true,
            true,
            RefreshStatus::LegacyFailureUnattributed,
        ),
        (
            false,
            false,
            true,
            false,
            RefreshStatus::LegacyFailureUnattributed,
        ),
        (false, false, true, true, RefreshStatus::NotRecorded),
        (false, false, false, false, RefreshStatus::NotRecorded),
        (true, true, true, true, RefreshStatus::Confirmed),
    ] {
        let row = one(
            Remote {
                config: if known_config {
                    observe(at(1_000), at(1_000), false)
                } else {
                    None
                },
                legacy: LegacyObservation {
                    legacy_failure: explicit,
                    unscoped_failure: generic,
                    quota_channel_present: quota,
                },
                ..remote()
            },
            AgePolicy::Unspecified,
        );
        assert_eq!(row.health.status, expected);
        assert_eq!(row.latest_stored_at, at(1_000));
    }
}

#[test]
fn stale_uses_only_explicit_boundary_and_injected_clock() {
    for (now, expected) in [
        (999, Freshness::ClockSkew),
        (1_000, Freshness::Recent),
        (1_099, Freshness::Recent),
        (1_100, Freshness::StaleByPolicy),
        (1_101, Freshness::StaleByPolicy),
    ] {
        let row = one(remote(), policy(now, 100));
        assert_eq!(row.health.freshness, expected);
        assert_eq!(row.health.status, RefreshStatus::NotRecorded);
    }
    assert_eq!(
        one(remote(), AgePolicy::Unspecified).health.freshness,
        Freshness::Unknown
    );
}

#[test]
fn inconsistent_check_and_success_timestamps_are_not_confirmed() {
    for obs in [
        observe(at(1_000), at(1_001), false),
        observe(at(1_000), at(1_000), true),
    ] {
        let row = one(
            Remote {
                config: obs,
                ..remote()
            },
            policy(1_100, 100),
        );
        assert_eq!(row.health.status, RefreshStatus::InconsistentTimestamps);
        assert_eq!(row.health.checked_at, None);
        assert_eq!(row.health.freshness, Freshness::Unknown);
        assert_eq!(
            row.health.evidence,
            Some(RefreshEvidence::StoredRevision(secs(1_000)))
        );
    }
}

#[test]
fn cached_snapshot_not_silently_relabelled_a_live_update() {
    let view = inspect(
        &catalog(),
        &[key(1), key(3)],
        None,
        SnapshotKind::Cached,
        policy(1_000, 40),
    )
    .unwrap();
    assert_eq!(view.snapshot(), SnapshotKind::Cached);
    let [ready, failed] = view.rows() else {
        panic!("two rows");
    };
    assert_eq!(ready.health.status, RefreshStatus::Confirmed);
    assert_eq!(failed.health.status, RefreshStatus::Failed);
}

#[test]
fn known_zero_versions_cannot_claim_validation_or_fetch() {
    for source in [
        CandidateSource::Remote(Remote {
            versions: versions(0),
            ..remote()
        }),
        CandidateSource::LocalYaml(Versions {
            count: Some(0),
            validation: LatestValidation::Validated,
        }),
    ] {
        let row = Candidate {
            key: key(1),
            source,
        };
        assert_eq!(
            inspect(
                &[row],
                &[key(1)],
                None,
                SnapshotKind::Observed,
                AgePolicy::Unspecified
            ),
            Err(InvalidSnapshot::InconsistentVersionFacts)
        );
    }
}

#[test]
fn source_time_is_bounded_epoch_seconds_and_list_is_bounded() {
    assert_eq!(UnixSeconds::new(0), None);
    assert_eq!(UnixSeconds::new(1_700_000_000_000), None);
    assert_eq!(
        UnixSeconds::new(253_402_300_799).unwrap().get(),
        253_402_300_799
    );
    assert_eq!(UnixSeconds::new(u64::MAX), None);
    let rows = vec![catalog()[0]; MAX_FIXTURE_ROWS + 1];
    let order = vec![key(1); MAX_FIXTURE_ROWS + 1];
    assert_eq!(
        inspect(
            &rows,
            &[],
            None,
            SnapshotKind::Observed,
            AgePolicy::Unspecified
        ),
        Err(InvalidSnapshot::TooManyRows)
    );
    assert_eq!(
        inspect(
            &[],
            &order,
            None,
            SnapshotKind::Observed,
            AgePolicy::Unspecified
        ),
        Err(InvalidSnapshot::TooManyRows)
    );
}
