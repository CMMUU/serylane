use serylane_app_update_display_fixture::{
    Card, CheckReply, FailureView, InfoFixture, Invalid, Phase, Rejection, Source, Stage,
    StatusFeed, StatusFixture, Target, PREVIEW_LABEL,
};

const TARGET: Target = Target::MacArm64;
const CUR: &str = "0.7.54";
const LATEST: &str = "v0.7.55";

fn newer() -> InfoFixture<'static> {
    InfoFixture {
        current_version: CUR,
        latest_version: LATEST,
        available: true,
        ahead: false,
        source: "github",
    }
}

fn snapshot<'a>(
    phase: &'a str,
    stage: &'a str,
    info: Option<InfoFixture<'a>>,
) -> StatusFixture<'a> {
    StatusFixture {
        phase,
        stage,
        info,
        downloaded_bytes: 0,
        total_bytes: 0,
        retry_install: false,
    }
}

fn available() -> StatusFixture<'static> {
    snapshot("available", "", Some(newer()))
}

fn ready() -> StatusFixture<'static> {
    snapshot("ready", "verified", Some(newer()))
}

fn transferring(bytes: u64, total: u64) -> StatusFixture<'static> {
    StatusFixture {
        downloaded_bytes: bytes,
        total_bytes: total,
        ..snapshot("downloading", "download", Some(newer()))
    }
}

fn feed_with_update() -> StatusFeed {
    let mut feed = StatusFeed::new(TARGET);
    let request = feed.observe_check();
    feed.complete_check(&request, CheckReply::Snapshot(available()))
        .unwrap();
    feed
}

#[test]
fn all_ten_manifest_keys_only_windows_unqualified_aliases_are_nsis() {
    for (key, target) in [
        ("windows-x86_64", Target::WindowsX64Nsis),
        ("windows-x86_64-nsis", Target::WindowsX64Nsis),
        ("windows-aarch64", Target::WindowsArm64Nsis),
        ("windows-aarch64-nsis", Target::WindowsArm64Nsis),
        ("windows-x86_64-msi", Target::WindowsX64Msi),
        ("windows-aarch64-msi", Target::WindowsArm64Msi),
        ("darwin-x86_64", Target::MacX64),
        ("darwin-aarch64", Target::MacArm64),
        ("linux-x86_64", Target::LinuxX64),
        ("linux-aarch64", Target::LinuxArm64),
    ] {
        assert_eq!(Target::from_fixture_key(key), Ok(target));
        assert_eq!(
            Card::from_fixture(target, available()).unwrap().target(),
            target
        );
    }
    for key in [
        "windows-x64",
        "windows-arm64",
        " windows-x86_64-msi",
        "darwin-arm64",
        "linux-armv7",
        "linux-riscv64",
        "linux-amd64",
        "Stable",
        "alpha",
        "darwin-x86_64-nsis",
        "",
    ] {
        assert_eq!(Target::from_fixture_key(key), Err(Invalid::Target), "{key}");
    }
}

#[test]
fn actual_source_label_not_route_or_url() {
    for (key, source, label) in [
        ("github", Source::Github, "GitHub 直连"),
        ("github_accelerator", Source::Accelerator, "GitHub 加速代理"),
        (
            "github_proxy",
            Source::GithubExistingProxy,
            "GitHub（Serylane 代理）",
        ),
        ("hk", Source::DownloadCenter, "下载中心"),
    ] {
        let card = Card::from_fixture(
            TARGET,
            snapshot(
                "available",
                "",
                Some(InfoFixture {
                    source: key,
                    ..newer()
                }),
            ),
        )
        .unwrap();
        assert_eq!(card.release().unwrap().source, source);
        assert_eq!(source.label(), label);
    }
    for source in ["auto", "gitee", "https://redacted.invalid", "<b>", "hk\n"] {
        let status = snapshot("available", "", Some(InfoFixture { source, ..newer() }));
        assert_eq!(Card::from_fixture(TARGET, status), Err(Invalid::Source));
    }
}

#[test]
fn every_native_phase_maps_to_static_copy_without_effect_actions() {
    let equal = InfoFixture {
        latest_version: "v0.7.54",
        available: false,
        ..newer()
    };
    let ahead = InfoFixture {
        latest_version: "v0.7.53",
        available: false,
        ahead: true,
        ..newer()
    };
    let phases = [
        (snapshot("idle", "", None), Phase::Idle, "尚未检查"),
        (
            snapshot("checking", "", Some(newer())),
            Phase::Checking,
            "等待样例检查结果",
        ),
        (
            snapshot("current", "", Some(equal)),
            Phase::Current,
            "样例：版本一致",
        ),
        (
            snapshot("ahead", "", Some(ahead)),
            Phase::Ahead,
            "样例：当前构建高于发行版",
        ),
        (available(), Phase::Available, "样例：发现较新版本"),
        (transferring(5, 10), Phase::Downloading, "样例：下载状态"),
        (ready(), Phase::Ready, "样例：待确认（未实际验证）"),
        (
            snapshot("installing", "restarting", Some(newer())),
            Phase::Installing,
            "样例：安装阶段（未运行）",
        ),
        (
            snapshot("cancelled", "retrying", Some(newer())),
            Phase::Cancelled,
            "样例：下载取消",
        ),
        (
            snapshot("failed", "", None),
            Phase::Failed,
            "样例：更新未完成",
        ),
    ];
    for (raw, phase, label) in phases {
        let view = Card::from_fixture(TARGET, raw).unwrap();
        assert_eq!(view.phase(), phase);
        assert_eq!(view.heading(), label);
        assert_eq!(view.preview_label(), PREVIEW_LABEL);
    }
    let ready = Card::from_fixture(TARGET, ready()).unwrap();
    assert!(ready.detail().contains("不代表包、摘要或签名已验证"));
    assert_eq!(
        Card::from_fixture(TARGET, snapshot("checking", "", Some(newer())))
            .unwrap()
            .release(),
        None
    );
}

#[test]
fn versions_are_stable_numeric_prefixes_and_availability_must_agree() {
    for number in [
        "v0.7.55",
        "00.7.54",
        "0.7.54.0",
        "0.7.54-alpha",
        "0.7.54+4",
        "+0.7.54",
        "0.７.54",
        " 0.7.54",
        "0..54",
        "0.7.",
        "18446744073709551616.0.0",
        "",
    ] {
        let bad = InfoFixture {
            current_version: number,
            ..newer()
        };
        assert_eq!(
            Card::from_fixture(TARGET, snapshot("available", "", Some(bad))),
            Err(Invalid::Version),
            "{number}"
        );
    }
    let bounded = InfoFixture {
        latest_version: "v18446744073709551615.18446744073709551615.18446744073709551615",
        ..newer()
    };
    assert!(Card::from_fixture(TARGET, snapshot("available", "", Some(bounded))).is_ok());
    let latest = InfoFixture {
        latest_version: "0.7.55",
        ..newer()
    };
    assert_eq!(
        Card::from_fixture(TARGET, snapshot("available", "", Some(latest))),
        Err(Invalid::Version)
    );
    let numeric = InfoFixture {
        current_version: "0.7.9",
        latest_version: "v0.7.10",
        ..newer()
    };
    let label = Card::from_fixture(TARGET, snapshot("available", "", Some(numeric)))
        .unwrap()
        .release()
        .unwrap();
    assert_eq!(label.latest.to_string(), "0.7.10");
    let wrong = InfoFixture {
        available: false,
        ..numeric
    };
    assert_eq!(
        Card::from_fixture(TARGET, snapshot("available", "", Some(wrong))),
        Err(Invalid::Availability)
    );
    assert_eq!(
        Card::from_fixture(TARGET, snapshot("ahead", "", Some(numeric))),
        Err(Invalid::PhaseMetadata)
    );
    let duplicate = InfoFixture {
        ahead: true,
        ..numeric
    };
    assert_eq!(
        Card::from_fixture(TARGET, snapshot("available", "", Some(duplicate))),
        Err(Invalid::Availability)
    );
    assert_eq!(
        Card::from_fixture(TARGET, snapshot("ready", "verified", None)),
        Err(Invalid::RequiredInfo)
    );
}

#[test]
fn unknown_or_impossible_phase_and_stage_fail_closed() {
    let wrong = [
        (snapshot("completed", "", None), Invalid::Phase),
        (
            snapshot("idle", "https://redacted.invalid", None),
            Invalid::Stage,
        ),
        (
            snapshot("downloading", "replacing", Some(newer())),
            Invalid::PhaseMetadata,
        ),
        (
            snapshot("ready", "verify", Some(newer())),
            Invalid::PhaseMetadata,
        ),
        (
            snapshot("failed", "verified", Some(newer())),
            Invalid::PhaseMetadata,
        ),
        (
            snapshot("available", "download", Some(newer())),
            Invalid::PhaseMetadata,
        ),
    ];
    for (raw, error) in wrong {
        assert_eq!(Card::from_fixture(TARGET, raw), Err(error));
    }
}

#[test]
fn every_native_transfer_stage_remains_pending() {
    for (raw, stage) in [
        ("download", Stage::Download),
        ("retrying", Stage::Retrying),
        ("recovering", Stage::Recovering),
        ("verify", Stage::Verify),
    ] {
        let card = Card::from_fixture(TARGET, snapshot("downloading", raw, Some(newer()))).unwrap();
        assert_eq!((card.phase(), card.stage()), (Phase::Downloading, stage));
        assert_eq!(card.failure(), None);
        assert_ne!(card.heading(), "样例：待确认（未实际验证）");
    }
}

#[test]
fn progress_handles_unknown_zero_overshoot_and_max_without_fake_completion() {
    const CAP: u64 = 256 * 1024 * 1024;
    for (downloaded, total, expected) in [
        (0, 0, None),
        (6, 0, None),
        (0, 5, Some(0)),
        (1, 3, Some(33)),
        (20, 10, Some(100)),
        (CAP, CAP, Some(100)),
    ] {
        let card = Card::from_fixture(TARGET, transferring(downloaded, total)).unwrap();
        assert_eq!(card.progress_percent(), expected);
        assert_eq!(card.phase(), Phase::Downloading);
    }
    assert_eq!(
        Card::from_fixture(TARGET, transferring(0, CAP + 1)),
        Err(Invalid::TransferSize)
    );
    assert_eq!(
        Card::from_fixture(TARGET, transferring(u64::MAX, CAP)),
        Err(Invalid::TransferSize)
    );
    let stale = StatusFixture {
        total_bytes: CAP,
        downloaded_bytes: CAP,
        ..ready()
    };
    assert_eq!(
        Card::from_fixture(TARGET, stale)
            .unwrap()
            .progress_percent(),
        None
    );
}

#[test]
fn failure_distinguishes_preflight_retention_and_non_inferred_recovery() {
    let raw = snapshot("failed", "preflight", Some(newer()));
    let failure = Card::from_fixture(TARGET, raw).unwrap();
    assert_eq!(failure.failure(), Some(FailureView::Preflight));
    let retained = Card::from_fixture(
        TARGET,
        StatusFixture {
            retry_install: true,
            ..raw
        },
    )
    .unwrap();
    assert_eq!(
        retained.failure(),
        Some(FailureView::PreflightWithRetainedFixture)
    );
    assert!(retained.detail().contains("不能重试安装"));
    for stage in ["stopping", "services", "replacing", "restarting"] {
        let raw = snapshot("failed", stage, Some(newer()));
        let failed = Card::from_fixture(TARGET, raw).unwrap();
        assert_eq!(failed.failure(), Some(FailureView::AfterPreflight));
        assert!(failed.detail().contains("不能据此推断回退或恢复结果"));
        assert_eq!(
            Card::from_fixture(
                TARGET,
                StatusFixture {
                    retry_install: true,
                    ..raw
                }
            ),
            Err(Invalid::Retry)
        );
    }
    let unrelated = StatusFixture {
        retry_install: true,
        ..snapshot("failed", "preflight", None)
    };
    assert_eq!(Card::from_fixture(TARGET, unrelated), Err(Invalid::Retry));
}

#[test]
fn no_op_restores_last_settled_view_even_after_check_replacement() {
    let mut feed = feed_with_update();
    let before = feed.card();
    let old = feed.observe_check();
    assert_eq!(feed.card().phase(), Phase::Checking);
    assert_eq!(feed.card().release(), None);
    let active = feed.observe_check();
    assert_eq!(
        feed.complete_check(&old, CheckReply::NoChange),
        Err(Rejection::Stale)
    );
    feed.complete_check(&active, CheckReply::NoChange).unwrap();
    assert_eq!(feed.card(), before);
    assert_eq!(
        feed.complete_check(&active, CheckReply::NoChange),
        Err(Rejection::Stale)
    );
}

#[test]
fn ready_noop_background_check_preserves_pending_display_and_ignores_late_transfer() {
    let mut feed = feed_with_update();
    let transfer = feed.observe_download().unwrap();
    let poll = feed.next_poll(&transfer).unwrap();
    feed.complete_download(&transfer, ready()).unwrap();
    let before = feed.card();
    assert_eq!(before.phase(), Phase::Ready);
    let check = feed.observe_check();
    feed.complete_check(&check, CheckReply::NoChange).unwrap();
    assert_eq!(feed.card(), before);
    assert_eq!(
        feed.accept_poll(&poll, transferring(5, 10)),
        Err(Rejection::Stale)
    );
}

#[test]
fn wrong_phase_or_new_version_poll_cannot_advance_current_observation() {
    let mut feed = feed_with_update();
    let transfer = feed.observe_download().unwrap();
    let poll = feed.next_poll(&transfer).unwrap();
    let initial = feed.card();
    let later = InfoFixture {
        latest_version: "v0.7.56",
        ..newer()
    };
    let wrong = snapshot("downloading", "download", Some(later));
    assert_eq!(
        feed.accept_poll(&poll, ready()),
        Err(Rejection::UnexpectedReply)
    );
    assert_eq!(
        feed.accept_poll(&poll, wrong),
        Err(Rejection::UnexpectedReply)
    );
    assert_eq!(
        feed.complete_download(&transfer, snapshot("ready", "verified", Some(later))),
        Err(Rejection::UnexpectedReply)
    );
    assert_eq!(feed.card(), initial);
    feed.accept_poll(&poll, transferring(5, 10)).unwrap();
    assert_eq!(feed.card().progress_percent(), Some(50));
}

#[test]
fn out_of_order_poll_and_replay_cannot_regress_or_resurrect() {
    let mut feed = feed_with_update();
    let transfer = feed.observe_download().unwrap();
    let first = feed.next_poll(&transfer).unwrap();
    let second = feed.next_poll(&transfer).unwrap();
    feed.accept_poll(&second, transferring(8, 10)).unwrap();
    assert_eq!(
        feed.accept_poll(&first, transferring(2, 10)),
        Err(Rejection::Stale)
    );
    assert_eq!(
        feed.accept_poll(&second, transferring(1, 10)),
        Err(Rejection::Stale)
    );
    assert_eq!(feed.card().progress_percent(), Some(80));
    let old = feed.next_poll(&transfer).unwrap();
    let cancelled = snapshot("cancelled", "recovering", Some(newer()));
    feed.complete_download(&transfer, cancelled).unwrap();
    assert_eq!(feed.card().phase(), Phase::Cancelled);
    let next = feed.observe_download().unwrap();
    assert_eq!(
        feed.accept_poll(&old, transferring(9, 10)),
        Err(Rejection::Stale)
    );
    assert_eq!(
        feed.complete_download(&transfer, ready()),
        Err(Rejection::Stale)
    );
    feed.complete_download(&next, ready()).unwrap();
    assert_eq!(feed.card().phase(), Phase::Ready);
}

#[test]
fn display_accepts_fallback_source_and_new_progress_attempt_without_asset_claim() {
    let mut feed = feed_with_update();
    let transfer = feed.observe_download().unwrap();
    let poll = feed.next_poll(&transfer).unwrap();
    feed.accept_poll(&poll, transferring(90, 100)).unwrap();
    let next = feed.next_poll(&transfer).unwrap();
    let new_attempt = StatusFixture {
        stage: "retrying",
        ..transferring(1, 100)
    };
    feed.accept_poll(&next, new_attempt).unwrap();
    assert_eq!(feed.card().progress_percent(), Some(1));
    let fallback = InfoFixture {
        source: "hk",
        ..newer()
    };
    feed.complete_download(&transfer, snapshot("ready", "verified", Some(fallback)))
        .unwrap();
    assert_eq!(
        feed.card().release().unwrap().source,
        Source::DownloadCenter
    );
    assert!(feed.card().detail().contains("不代表"));
}

#[test]
fn foreign_ticket_and_other_phase_replies_never_modify_a_feed() {
    let mut a = feed_with_update();
    let mut b = feed_with_update();
    let ar = a.observe_download().unwrap();
    let br = b.observe_download().unwrap();
    let ap = a.next_poll(&ar).unwrap();
    let before = b.card();
    assert_eq!(
        b.accept_poll(&ap, transferring(1, 10)),
        Err(Rejection::Stale)
    );
    assert_eq!(b.complete_download(&ar, ready()), Err(Rejection::Stale));
    assert_eq!(
        b.complete_check(&br, CheckReply::NoChange),
        Err(Rejection::UnexpectedReply)
    );
    assert_eq!(b.card(), before);
}

#[test]
fn failed_check_clears_previous_release_and_no_new_release_is_inert() {
    let mut feed = feed_with_update();
    let request = feed.observe_check();
    let failed = snapshot("failed", "", None);
    assert_eq!(
        feed.complete_check(&request, CheckReply::Snapshot(ready())),
        Err(Rejection::UnexpectedReply)
    );
    feed.complete_check(&request, CheckReply::Snapshot(failed))
        .unwrap();
    assert_eq!(
        (feed.card().phase(), feed.card().release()),
        (Phase::Failed, None)
    );
    assert!(matches!(
        feed.observe_download(),
        Err(Rejection::NoNewRelease)
    ));
    let no_update = InfoFixture {
        latest_version: "v0.7.54",
        available: false,
        ..newer()
    };
    let request = feed.observe_check();
    feed.complete_check(
        &request,
        CheckReply::Snapshot(snapshot("current", "", Some(no_update))),
    )
    .unwrap();
    assert_eq!(feed.card().phase(), Phase::Current);
    assert!(matches!(
        feed.observe_download(),
        Err(Rejection::NoNewRelease)
    ));
}
