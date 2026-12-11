// SPDX-License-Identifier: GPL-3.0-only
use serylane_backup_preview_display::{
    BackupPreview, DiffTypes, Edit, FileCounts, TargetSample, BOUNDARY, BUTTONS, TITLE,
};

#[test]
fn no_diff_without_explicit_intent_even_after_inspection() {
    let mut panel = BackupPreview::default();
    let pristine = panel.view();
    assert_eq!(pristine.notice, "尚未生成示例。");
    assert!(!panel.enabled(Edit::ShowReadOnlyDiff));
    panel.edit(Edit::ShowReadOnlyDiff);
    assert_eq!(panel.view(), pristine);
    panel.edit(Edit::InspectExample);
    assert!(panel.enabled(Edit::ShowReadOnlyDiff));
    let inspected = panel.view();
    assert_eq!(
        inspected.files,
        Some(FileCounts {
            files: 6,
            directory_entries: 1,
            profiles: 2
        })
    );
    assert_eq!(
        inspected.file_line().as_deref(),
        Some("示例文件 6 项 · 目录 1 项 · 配置文件 2 项")
    );
    assert!(inspected.diff.is_none());
    assert_eq!(
        inspected.notice,
        "已检查合成归档结构；需另选「查看只读差异」。"
    );
}

#[test]
fn explicit_preview_only_projects_bounded_diff_kinds_from_sealed_flow() {
    let mut panel = BackupPreview::default();
    panel.edit(Edit::InspectExample);
    panel.edit(Edit::ShowReadOnlyDiff);
    let viewed = panel.view();
    assert_eq!(
        viewed.diff,
        Some(DiffTypes {
            add: 1,
            replace: 1,
            same_marker: 3,
            keep_destination: 1
        })
    );
    assert_eq!(
        viewed.diff_line().as_deref(),
        Some("新增候选 1 · 替换候选 1 · 标记相同 3 · 保留目标独有 1")
    );
    assert_eq!(viewed.notice, "目标设置保留；没有执行恢复。");
    assert!(!panel.enabled(Edit::ShowReadOnlyDiff));
    assert_eq!(
        BUTTONS.map(|(label, _)| label),
        [
            "目标：正常快照",
            "目标：证据冲突",
            "目标：保护状态未知",
            "生成合成示例",
            "查看只读差异",
            "清除预览"
        ]
    );
    assert_eq!(TITLE, "备份预览 · 合成数据");
    assert_eq!(
        BOUNDARY,
        "只在内存生成示例，不读取文件、不上传，也不执行恢复。"
    );
    let rendered = format!(
        "{viewed:?} {:?} {:?}",
        viewed.file_line(),
        viewed.diff_line()
    );
    for denied in [
        "profiles/",
        "fixture-number",
        "theme_mode",
        "config.yaml",
        "WebDAV",
        "PK",
    ] {
        assert!(!rendered.contains(denied), "display leaked {denied}");
    }
}

#[test]
fn rebuilding_or_clearing_drops_prior_review_and_requires_new_explicit_preview() {
    let mut panel = BackupPreview::default();
    for _ in 0..2 {
        panel.edit(Edit::InspectExample);
        assert!(panel.view().diff.is_none());
        panel.edit(Edit::ShowReadOnlyDiff);
        assert_eq!(panel.view().diff.unwrap().add, 1);
    }
    panel.edit(Edit::ClearPreview);
    assert_eq!(panel.view(), BackupPreview::default().view());
    assert!(!panel.enabled(Edit::ClearPreview));
    panel.edit(Edit::ShowReadOnlyDiff);
    assert_eq!(panel.view(), BackupPreview::default().view());
}

#[test]
fn ready_conflict_and_unsupported_are_distinct_in_the_same_panel_and_drop_old_diff() {
    let mut p = BackupPreview::default();
    assert!(p.selected(Edit::SelectTarget(TargetSample::Verified)));
    p.edit(Edit::InspectExample);
    p.edit(Edit::ShowReadOnlyDiff);
    let ready = p.view();
    assert!(ready.diff.is_some());
    p.edit(Edit::SelectTarget(TargetSample::Verified));
    assert_eq!(p.view(), ready, "selecting the same target is a no-op");
    for (sample, expected) in [
        (
            TargetSample::ConflictingEvidence,
            "目标快照证据冲突；未生成差异，也未修改目标。",
        ),
        (
            TargetSample::ProtectionUnknown,
            "无法核对目标受保护状态；不支持本次差异预览，未修改目标。",
        ),
    ] {
        p.edit(Edit::SelectTarget(sample));
        assert!(p.selected(Edit::SelectTarget(sample)));
        assert!(p.view().diff.is_none());
        assert_eq!(p.view().files, ready.files);
        if sample == TargetSample::ProtectionUnknown {
            assert_eq!(
                p.view().notice,
                expected,
                "known blocker is visible before a request"
            );
            assert!(!p.enabled(Edit::ShowReadOnlyDiff));
        } else {
            assert!(p.enabled(Edit::ShowReadOnlyDiff));
        }
        p.edit(Edit::ShowReadOnlyDiff);
        assert_eq!(p.view().notice, expected);
        assert!(p.view().diff.is_none());
        assert_eq!(p.view().files, ready.files);
        assert!(!p.enabled(Edit::ShowReadOnlyDiff));
    }
    p.edit(Edit::SelectTarget(TargetSample::Verified));
    assert!(
        p.view().diff.is_none(),
        "cannot resurrect an older successful preview"
    );
    p.edit(Edit::ShowReadOnlyDiff);
    assert_eq!(p.view(), ready);
}

#[test]
fn selecting_target_before_generation_does_not_inspect_or_make_a_diff() {
    let mut p = BackupPreview::default();
    p.edit(Edit::SelectTarget(TargetSample::ConflictingEvidence));
    assert!(p.selected(Edit::SelectTarget(TargetSample::ConflictingEvidence)));
    assert_eq!(p.view(), BackupPreview::default().view());
    assert!(!p.enabled(Edit::ShowReadOnlyDiff));
    p.edit(Edit::InspectExample);
    assert!(p.view().files.is_some());
    assert!(p.view().diff.is_none());
    p.edit(Edit::ClearPreview);
    assert_eq!(p.view(), BackupPreview::default().view());
}

#[test]
fn unknown_protection_stops_before_diff_request_and_can_recover_explicitly() {
    let mut panel = BackupPreview::default();
    panel.edit(Edit::SelectTarget(TargetSample::ProtectionUnknown));
    assert_eq!(panel.view(), BackupPreview::default().view());

    panel.edit(Edit::InspectExample);
    let blocked = panel.view();
    assert_eq!(
        blocked.files,
        Some(FileCounts {
            files: 6,
            directory_entries: 1,
            profiles: 2,
        }),
        "already verified source layout remains visible"
    );
    assert!(
        !panel.enabled(Edit::ShowReadOnlyDiff),
        "unknown target protection must block the difference action at preflight"
    );
    assert_eq!(
        blocked.notice,
        "无法核对目标受保护状态；不支持本次差异预览，未修改目标。"
    );
    assert!(blocked.diff.is_none());
    panel.edit(Edit::ShowReadOnlyDiff);
    assert_eq!(
        panel.view(),
        blocked,
        "a blocked click cannot request a diff"
    );

    panel.edit(Edit::SelectTarget(TargetSample::Verified));
    assert_eq!(panel.view().files, blocked.files);
    assert!(panel.view().diff.is_none());
    assert!(panel.enabled(Edit::ShowReadOnlyDiff));
    panel.edit(Edit::ShowReadOnlyDiff);
    assert_eq!(panel.view().diff.unwrap().replace, 1);
}
