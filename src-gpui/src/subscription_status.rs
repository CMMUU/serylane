// SPDX-License-Identifier: GPL-3.0-only
//! Closed fixture-only details for the existing native subscription list.
//! No callbacks, external IDs, raw text, runtime, clock, activation or reload.
#![forbid(unsafe_code)]

// Keep the old list iteration semantics in both feature modes: the passed
// visible order is authoritative and unknown entries are not rendered.
pub(super) fn in_display_order<'a, K: Eq + 'a, T: 'a>(
    order: &'a [K],
    samples: &'a [T],
    key: impl Fn(&T) -> K + 'a,
) -> impl Iterator<Item = &'a T> + 'a {
    order
        .iter()
        .filter_map(move |id| samples.iter().find(|row| key(row) == *id))
}

#[cfg(feature = "subscription-status-fixture")]
#[path = "subscription_precise_notes.rs"]
mod precise_notes;

#[cfg(feature = "subscription-status-fixture")]
mod closed {
    use super::precise_notes::{Notes, local_notes, remote_notes};
    use serylane_subscription_display_fixture::{
        LatestValidation, Versions,
        precise::{FailureClass, HttpStatus, Observation, Observations, Stamp, display_status},
    };

    const SEED_SECOND: i64 = 1_700_000_020;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum FixtureCard {
        A,
        B,
        Local,
    }

    fn stamp(seconds: i64, nanos: u32) -> Stamp {
        Stamp::from_utc_parts(seconds, nanos).expect("fixed fixture instant")
    }

    fn same_second(nanos: u32) -> Option<Stamp> {
        Some(stamp(SEED_SECOND, nanos))
    }

    struct RemoteFacts {
        versions: Versions,
        latest_stored: Option<Stamp>,
        observations: Observations,
    }

    impl FixtureCard {
        fn sample(self) -> Option<RemoteFacts> {
            let (latest_stored, config, quota) = match self {
                Self::A => (
                    Some(stamp(SEED_SECOND - 18, 56)),
                    Observation {
                        started: same_second(100),
                        checked: same_second(400),
                        last_success: same_second(200),
                        failure: Some(FailureClass::Unclassified),
                    },
                    Observation {
                        started: same_second(500),
                        checked: same_second(800),
                        last_success: same_second(800),
                        failure: None,
                    },
                ),
                Self::B => (
                    same_second(56),
                    Observation {
                        started: same_second(35),
                        checked: same_second(40),
                        last_success: same_second(20),
                        failure: Some(FailureClass::Http(
                            HttpStatus::new(503).expect("fixture status"),
                        )),
                    },
                    Observation {
                        started: same_second(70),
                        checked: same_second(81),
                        last_success: same_second(81),
                        failure: None,
                    },
                ),
                Self::Local => return None,
            };
            Some(RemoteFacts {
                versions: Versions {
                    count: Some(1),
                    validation: LatestValidation::Validated,
                },
                latest_stored,
                observations: Observations {
                    config: Some(config),
                    quota: Some(quota),
                    legacy_unattributed_failure: None,
                },
            })
        }

        // The existing active badge remains owned by the subscription page.
        pub(crate) fn notes(self, _existing_active: bool) -> Notes {
            if let Some(facts) = self.sample() {
                let typed = Some(facts.observations);
                remote_notes(
                    facts.versions,
                    typed,
                    display_status(facts.versions, facts.latest_stored, typed),
                )
            } else {
                local_notes()
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serylane_subscription_display_fixture::{Freshness, RefreshStatus, precise::Evidence};

        #[test]
        fn failures_in_same_second_do_not_erase_quota_or_switch_the_existing_active_badge() {
            for card in [FixtureCard::A, FixtureCard::B, FixtureCard::Local] {
                assert_eq!(card.notes(true), card.notes(false));
            }
            for card in [FixtureCard::A, FixtureCard::B] {
                let facts = card.sample().unwrap();
                let view = display_status(
                    facts.versions,
                    facts.latest_stored,
                    Some(facts.observations),
                );
                assert_eq!(view.configuration, RefreshStatus::Failed);
                assert_eq!(view.quota, RefreshStatus::Confirmed);
                assert_eq!(
                    view.freshness,
                    if card == FixtureCard::A {
                        Freshness::RetainedAfterFailure
                    } else {
                        Freshness::Unknown
                    }
                );
                let evidence = if card == FixtureCard::A {
                    Evidence::ConfigObservation(stamp(SEED_SECOND, 200))
                } else {
                    Evidence::StoredRevision(stamp(SEED_SECOND, 56))
                };
                assert_eq!(view.update_evidence, Some(evidence));
            }
        }

        #[test]
        fn original_compact_note_pair_shows_retained_or_new_revision_and_separate_quota() {
            assert_eq!(
                FixtureCard::A.notes(true),
                Notes {
                    headline: "样例 · 配置检查失败，保留旧版",
                    detail: "1 个版本 · 用量已确认".into(),
                }
            );
            assert_eq!(
                FixtureCard::B.notes(false),
                Notes {
                    headline: "样例 · 配置检查失败，同秒有新修订",
                    detail: "1 个版本 · 用量已确认".into(),
                }
            );
            assert_eq!(
                FixtureCard::Local.notes(false),
                Notes {
                    headline: "样例 · 本地配置，无远程更新",
                    detail: "版本未记录".into(),
                }
            );
        }

        #[test]
        fn empty_or_failed_quota_has_its_own_note_and_never_relables_config() {
            let mut a = FixtureCard::A.sample().unwrap();
            a.observations.quota = Some(Observation {
                started: same_second(500),
                checked: same_second(800),
                last_success: None,
                failure: Some(FailureClass::Timeout),
            });
            let failed = Some(a.observations);
            let first = remote_notes(
                a.versions,
                failed,
                display_status(a.versions, a.latest_stored, failed),
            );
            assert_eq!(first.headline, "样例 · 配置检查失败，保留旧版");
            assert_eq!(first.detail, "1 个版本 · 用量检查失败");
            let missing = remote_notes(
                Versions::unknown(),
                None,
                display_status(Versions::unknown(), None, None),
            );
            assert_eq!(missing.headline, "样例 · 尚无配置检查记录");
            assert_eq!(missing.detail, "版本未记录 · 尚无用量记录");
        }

        #[test]
        fn note_projection_preserves_every_original_display_order() {
            let cards = [
                (1, FixtureCard::A, true),
                (2, FixtureCard::B, false),
                (3, FixtureCard::Local, false),
            ];
            for order in [
                [1, 2, 3],
                [1, 3, 2],
                [2, 1, 3],
                [2, 3, 1],
                [3, 1, 2],
                [3, 2, 1],
            ] {
                let rows: Vec<_> = super::super::in_display_order(&order, &cards, |row| row.0)
                    .map(|row| (row.0, row.1.notes(row.2)))
                    .collect();
                assert_eq!(rows.iter().map(|(key, _)| *key).collect::<Vec<_>>(), order);
                assert!(
                    rows.iter()
                        .all(|(_, notes)| notes.headline.starts_with("样例"))
                );
            }
        }
    }
}

#[cfg(feature = "subscription-status-fixture")]
pub(super) use {closed::FixtureCard, precise_notes::Notes};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_order_unknown_slots_and_duplicate_visible_slots_preserved() {
        let rows = [(1, "A", true), (2, "B", false), (3, "local", false)];
        let shown: Vec<_> = in_display_order(&[2, 9, 3, 1, 2], &rows, |row| row.0)
            .copied()
            .collect();
        assert_eq!(shown, [rows[1], rows[2], rows[0], rows[1]]);
        assert_eq!(shown.iter().filter(|row| row.2).count(), 1);
        assert_eq!(rows, [(1, "A", true), (2, "B", false), (3, "local", false)]);
    }
}
