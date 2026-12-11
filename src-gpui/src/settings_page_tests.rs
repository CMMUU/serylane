// SPDX-License-Identifier: GPL-3.0-only
use super::settings_page::{BUTTONS, Edit, FixtureSettings};
use super::theme::Theme;
use serylane_appearance_projection::{
    Field, Preference, ProjectedAppearance, SavedMode, Scheme, ThemeMode,
};

#[test]
fn settings_controls_offer_a_real_conflict_and_reject_combined_apply() {
    use serylane_hotkey_data_preview::{Action, DraftBinding, Issue, Target, preview_assignments};
    for target in Target::ALL {
        let alias = match target {
            Target::MacOs => "Cmd+L",
            Target::Windows | Target::Linux => "Ctrl+L",
        };
        let diagnostic = preview_assignments(
            target,
            &[
                DraftBinding {
                    action: Action::OpenOrCloseDashboard,
                    chord: alias,
                },
                DraftBinding {
                    action: Action::EntryLightweightMode,
                    chord: "CmdOrCtrl+KeyL",
                },
            ],
        )
        .unwrap_err();
        assert_eq!(diagnostic.len(), 1);
        assert_eq!(diagnostic[0].reason, Issue::Conflict);
        assert_eq!(
            (diagnostic[0].row, diagnostic[0].prior_row),
            (Some(1), Some(0))
        );
    }

    let conflict = BUTTONS
        .iter()
        .find(|(label, _)| *label == "CmdOrCtrl + L（冲突样例）")
        .map(|(_, edit)| *edit)
        .expect("no collision case is reachable from actual Settings controls");
    let mut settings = FixtureSettings::new();
    let before = settings.presentation();
    let before_bg = settings.palette().bg;
    settings.edit(Edit::Mode(ThemeMode::Purple));
    settings.edit(conflict);
    assert!(settings.selected(conflict));
    let draft = settings.presentation();
    assert!(draft.notice.contains("轻量模式") && draft.notice.contains("冲突"));
    assert!(draft.draft.starts_with("未应用草稿：深紫"));
    assert_eq!(draft.saved, before.saved);

    settings.edit(Edit::Apply);
    let rejected = settings.presentation();
    assert!(rejected.notice.contains("未应用主题或快捷键"));
    assert_eq!(rejected.saved, before.saved);
    assert_eq!(rejected.draft, draft.draft);
    assert_eq!(settings.palette().bg, before_bg);
    assert!(settings.selected(conflict));

    settings.edit(Edit::Cancel);
    assert_eq!(settings.presentation().saved, before.saved);
    assert!(settings.selected(Edit::Alternate(false)));
    assert!(!settings.selected(conflict));
}

#[test]
fn collision_does_not_consume_injected_registration_failure_and_valid_retry_is_atomic() {
    let mut settings = FixtureSettings::new();
    let before = settings.presentation().saved;
    settings.edit(Edit::Mode(ThemeMode::Dark));
    settings.edit(Edit::ConflictSample);
    settings.edit(Edit::RejectNext);
    assert!(settings.presentation().notice.contains("固定样例冲突"));
    settings.edit(Edit::Apply);
    assert_eq!(settings.presentation().saved, before);
    assert!(settings.selected(Edit::RejectNext));

    settings.edit(Edit::Alternate(true));
    assert_eq!(settings.presentation().notice, "草稿未应用。");
    settings.edit(Edit::Apply);
    assert!(!settings.selected(Edit::RejectNext));
    assert_eq!(settings.presentation().saved, before);
    assert!(settings.presentation().notice.contains("模拟登记被拒绝"));

    settings.edit(Edit::Apply);
    assert_eq!(
        settings.presentation().saved,
        "预览已用：深色 · CmdOrCtrl+KeyM · 主题默认强调色 · 版本 1"
    );
}

const FOLLOW_NO_HINT: &str = "预览已用：跟随系统（无提示，浅色回退） · CmdOrCtrl+KeyK · 主题默认强调色 · 版本 0";

#[test]
fn visible_purple_draft_and_cancel_never_publish() {
    let mut settings = FixtureSettings::new();
    assert_eq!(settings.presentation().saved, FOLLOW_NO_HINT);
    assert!(settings.selected(Edit::Mode(ThemeMode::System)));
    settings.toggle_draft();
    assert!(settings.selected(Edit::Mode(ThemeMode::Light)));
    settings.edit(Edit::Mode(ThemeMode::Purple));
    settings.edit(Edit::Alternate(true));
    let before = settings.presentation();
    assert_eq!(
        before.draft,
        "未应用草稿：深紫 · CmdOrCtrl+KeyM · 主题默认强调色"
    );
    assert_eq!(before.notice, "草稿未应用。");
    assert_eq!(settings.palette().accent, Theme::Light.colors().accent);
    settings.edit(Edit::Cancel);
    assert_eq!(settings.presentation().draft, "没有待应用更改");
    assert_eq!(settings.presentation().notice, "草稿已取消；预览保持不变。");
    assert_eq!(settings.presentation().saved, before.saved);
}

#[test]
fn applying_both_fields_commits_once_and_explains_fallback() {
    let mut settings = FixtureSettings::new();
    settings.edit(Edit::Mode(ThemeMode::Light));
    settings.edit(Edit::White(true));
    settings.edit(Edit::Alternate(true));
    settings.edit(Edit::Apply);
    let output = settings.presentation();
    assert_eq!(
        output.saved,
        "预览已用：浅色 · CmdOrCtrl+KeyM · 主题默认强调色（白色回退） · 版本 1"
    );
    assert_eq!(
        output.notice,
        "已应用到本次预览；没有写入设置或注册系统快捷键。"
    );
    assert!(output.contrast_fallback);
    assert_eq!(settings.palette().accent, Theme::Light.colors().accent);
    settings.edit(Edit::Apply);
    assert_eq!(settings.presentation().saved, output.saved);
    assert_eq!(settings.presentation().notice, "没有更改；预览保持不变。");
}

#[test]
fn injected_registration_failure_keeps_saved_system_and_purple_draft() {
    let mut settings = FixtureSettings::new();
    settings.edit(Edit::Mode(ThemeMode::Purple));
    settings.edit(Edit::Alternate(true));
    settings.edit(Edit::RejectNext);
    assert!(settings.selected(Edit::RejectNext));
    settings.edit(Edit::Apply);
    let rejected = settings.presentation();
    assert_eq!(rejected.saved, FOLLOW_NO_HINT);
    assert_eq!(
        rejected.draft,
        "未应用草稿：深紫 · CmdOrCtrl+KeyM · 主题默认强调色"
    );
    assert_eq!(rejected.notice, "模拟登记被拒绝；已恢复预览，草稿可修改。");
    assert!(!settings.selected(Edit::RejectNext));
    assert_eq!(settings.palette().bg, Theme::Light.colors().bg);
    settings.edit(Edit::Apply);
    assert_eq!(
        settings.presentation().saved,
        "预览已用：深紫 · CmdOrCtrl+KeyM · 主题默认强调色 · 版本 1"
    );
    assert_eq!(settings.palette().accent, Theme::Purple.colors().accent);
}

#[test]
fn explicit_system_hints_are_samples_only_and_do_not_change_preference() {
    for (hint, skin, marker) in [
        (None, Theme::Light, "无提示，浅色回退"),
        (Some(Scheme::Light), Theme::Light, "注入浅色样例"),
        (Some(Scheme::Dark), Theme::Dark, "注入深色样例"),
    ] {
        let mut settings = FixtureSettings::with_appearance(ThemeMode::System, hint);
        assert!(settings.selected(Edit::Mode(ThemeMode::System)));
        assert_eq!(settings.saved_theme(), ThemeMode::System);
        assert_eq!(settings.palette().bg, skin.colors().bg);
        assert!(settings.presentation().saved.contains(marker));
        assert!(settings.theme_boundary().contains("强调色仅为样例"));
        settings.edit(Edit::Mode(ThemeMode::Purple));
        settings.edit(Edit::Apply);
        assert_eq!(settings.saved_theme(), ThemeMode::Purple);
        assert_eq!(settings.palette().bg, Theme::Purple.colors().bg);
        settings.edit(Edit::Mode(ThemeMode::System));
        settings.edit(Edit::Apply);
        assert_eq!(settings.saved_theme(), ThemeMode::System);
        assert_eq!(settings.palette().bg, skin.colors().bg);
    }
}

#[test]
fn distinct_dark_and_purple_paint_stores_a_typed_fixture_revision() {
    let mut settings = FixtureSettings::with_appearance(ThemeMode::Dark, Some(Scheme::Light));
    assert_eq!(settings.palette().bg, Theme::Dark.colors().bg);
    settings.edit(Edit::Mode(ThemeMode::Purple));
    settings.edit(Edit::Apply);
    assert_eq!(settings.saved_theme(), ThemeMode::Purple);
    assert_eq!(
        settings.presentation().saved,
        "预览已用：深紫 · CmdOrCtrl+KeyK · 主题默认强调色 · 版本 1"
    );
    let colors = settings.palette();
    assert_eq!(
        (colors.bg, colors.panel, colors.soft, colors.accent),
        (0x191522, 0x2b223a, 0x372b49, 0xd0b2ff)
    );
    settings.edit(Edit::White(true));
    settings.edit(Edit::Apply);
    assert_eq!(settings.saved_theme(), ThemeMode::Purple);
    assert!(!settings.presentation().contrast_fallback);
    assert_eq!(settings.palette().accent, 0xffffff);
    assert_eq!(settings.palette().bg, 0x191522);
}

#[test]
fn choices_and_keyboard_cycle_use_the_same_closed_app_enum() {
    assert_eq!(
        BUTTONS[..4]
            .iter()
            .map(|(label, _)| *label)
            .collect::<Vec<_>>(),
        ["浅色", "深色", "深紫", "跟随系统"]
    );
    for (&(_, edit), theme) in BUTTONS[..4].iter().zip(ThemeMode::ALL) {
        assert!(edit == Edit::Mode(theme));
    }
    assert_eq!(BUTTONS[6].0, "CmdOrCtrl + L（冲突样例）");
    assert_eq!(BUTTONS[BUTTONS.len() - 2].0, "应用（仅预览）");
    assert_eq!(BUTTONS[BUTTONS.len() - 1].0, "取消草稿");
    let mut settings = FixtureSettings::new();
    for mode in ThemeMode::ALL {
        settings.toggle_draft();
        assert!(settings.selected(Edit::Mode(mode)));
        assert_eq!(settings.saved_theme(), ThemeMode::System);
    }
    assert_eq!(
        Theme::resolve(ThemeMode::Purple, Some(Scheme::Light)),
        Theme::Purple
    );
}

#[test]
fn app_theme_normalization_does_not_change_the_original_upstream_parser() {
    for (raw, known) in [
        ("light", ThemeMode::Light),
        ("dark", ThemeMode::Dark),
        ("purple", ThemeMode::Purple),
        ("system", ThemeMode::System),
    ] {
        let mode = ThemeMode::normalize_app_theme(Some(raw));
        assert_eq!(mode, known);
        assert_eq!(mode.app_key(), raw);
    }
    for raw in [
        None,
        Some("PURPLE"),
        Some(" dark"),
        Some(""),
        Some("opaque-fixture-marker"),
    ] {
        assert_eq!(ThemeMode::normalize_app_theme(raw), ThemeMode::System);
    }
    assert_eq!(
        Preference::read(ProjectedAppearance {
            theme_mode: Field::Text("purple"),
            ..Default::default()
        })
        .saved_mode(),
        SavedMode::Invalid
    );
}

#[test]
fn live_window_observation_repaints_system_without_overwriting_draft_or_revision() {
    let mut settings = FixtureSettings::for_window_scheme(Scheme::Dark);
    assert!(settings.theme_boundary().contains("GPUI"));
    assert_eq!(
        settings.presentation().saved,
        "预览已用：跟随系统（窗口深色） · CmdOrCtrl+KeyK · 主题默认强调色 · 版本 0"
    );
    assert_eq!(settings.palette().bg, Theme::Dark.colors().bg);

    settings.edit(Edit::White(true));
    settings.edit(Edit::Apply);
    assert_eq!(settings.palette().accent, 0xffffff);
    assert!(!settings.presentation().contrast_fallback);

    settings.edit(Edit::Mode(ThemeMode::Purple));
    settings.edit(Edit::Alternate(true));
    settings.edit(Edit::RejectNext);
    let before = settings.presentation();
    assert!(settings.observe_window_scheme(Scheme::Light));
    assert!(!settings.observe_window_scheme(Scheme::Light));
    let changed = settings.presentation();
    assert_eq!(
        changed.saved,
        "预览已用：跟随系统（窗口浅色） · CmdOrCtrl+KeyK · 主题默认强调色（白色回退） · 版本 1"
    );
    assert_eq!(changed.draft, before.draft);
    assert_eq!(changed.notice, before.notice);
    assert!(changed.contrast_fallback);
    assert!(settings.selected(Edit::RejectNext));
    assert_eq!(settings.palette().bg, Theme::Light.colors().bg);
    assert_eq!(settings.palette().accent, Theme::Light.colors().accent);

    settings.edit(Edit::Apply);
    assert_eq!(settings.presentation().saved, changed.saved);
    assert!(settings.presentation().notice.contains("模拟登记被拒绝"));
    settings.edit(Edit::Cancel);
    assert_eq!(settings.presentation().saved, changed.saved);
    assert_eq!(settings.saved_theme(), ThemeMode::System);
    assert!(settings.selected(Edit::White(true)));
}

#[test]
fn explicit_modes_ignore_window_events_and_follow_system_reuses_the_latest_observation() {
    for (mode, paint) in [
        (ThemeMode::Light, Theme::Light),
        (ThemeMode::Dark, Theme::Dark),
        (ThemeMode::Purple, Theme::Purple),
    ] {
        let mut settings = FixtureSettings::for_window_scheme(Scheme::Dark);
        settings.edit(Edit::Mode(mode));
        settings.edit(Edit::Apply);
        let explicit = settings.presentation();
        assert_eq!(settings.palette().bg, paint.colors().bg);
        assert_eq!(settings.palette().accent, paint.colors().accent);

        assert!(settings.observe_window_scheme(Scheme::Light));
        assert_eq!(settings.presentation().saved, explicit.saved);
        assert_eq!(settings.palette().bg, paint.colors().bg);
        assert_eq!(settings.palette().accent, paint.colors().accent);
        assert_eq!(
            settings.temporary_palette(ThemeMode::System).bg,
            Theme::Light.colors().bg
        );
        assert!(settings.observe_window_scheme(Scheme::Dark));
        assert_eq!(settings.presentation().saved, explicit.saved);
        assert_eq!(settings.palette().bg, paint.colors().bg);
        assert_eq!(
            settings.temporary_palette(ThemeMode::System).bg,
            Theme::Dark.colors().bg
        );
        assert!(settings.observe_window_scheme(Scheme::Light));

        settings.edit(Edit::Mode(ThemeMode::System));
        assert_eq!(settings.palette().bg, paint.colors().bg);
        settings.edit(Edit::Apply);
        assert_eq!(
            settings.presentation().saved,
            "预览已用：跟随系统（窗口浅色） · CmdOrCtrl+KeyK · 主题默认强调色 · 版本 2"
        );
        assert_eq!(settings.palette().bg, Theme::Light.colors().bg);
        assert!(settings.observe_window_scheme(Scheme::Dark));
        assert_eq!(
            settings.presentation().saved,
            "预览已用：跟随系统（窗口深色） · CmdOrCtrl+KeyK · 主题默认强调色 · 版本 2"
        );
    }
}

#[test]
fn keyboard_rejection_switch_announces_both_states_during_a_conflicting_draft() {
    // Use the same inputs and constructor as the actual native Settings
    // listener; that listener forwards its notice to a GPUI Status node.
    let action = |label| {
        BUTTONS
            .iter()
            .find(|(button, _)| *button == label)
            .map(|(_, edit)| *edit)
            .expect("keyboard-focusable button from Settings")
    };
    let conflict = action("CmdOrCtrl + L（冲突样例）");
    let switch = action("模拟登记失败");
    let apply = action("应用（仅预览）");
    let mut settings = FixtureSettings::for_window_scheme(Scheme::Light);
    let saved = settings.presentation().saved;
    settings.edit(conflict);
    let before = settings.presentation();
    assert!(before.notice.contains("固定样例冲突"));

    settings.edit(switch);
    assert!(settings.selected(switch));
    let on = settings.presentation();
    assert_ne!(
        on.notice, before.notice,
        "the switch action was masked by the conflict notice"
    );
    assert!(on.notice.contains("固定样例冲突") && on.notice.contains("请选择其他组合"));
    assert!(
        on.notice
            .contains("冲突解除后的下次快捷键变更将模拟登记被拒绝")
    );
    assert_eq!(on.draft, before.draft);

    settings.edit(switch);
    assert!(!settings.selected(switch));
    let off = settings.presentation();
    assert_ne!(off.notice, on.notice);
    assert!(off.notice.contains("固定样例冲突") && off.notice.contains("请选择其他组合"));
    assert!(off.notice.contains("模拟登记失败已关闭"));
    assert_eq!(off.draft, before.draft);

    settings.edit(apply);
    let rejected = settings.presentation();
    assert_eq!(rejected.saved, saved);
    assert_eq!(rejected.draft, before.draft);
    assert!(rejected.notice.contains("未应用主题或快捷键"));
    assert!(!settings.selected(switch));
}

fn summary_control(label: &str) -> Edit {
    BUTTONS
        .iter()
        .find(|(name, _)| *name == label)
        .map(|&(_, edit)| edit)
        .expect("actual settings button")
}

#[test]
fn summary_marks_only_pending_differences_in_the_actual_settings_view_model() {
    let mut settings = FixtureSettings::for_window_scheme(Scheme::Light);
    let initial = settings.presentation();
    assert_eq!(initial.draft, "没有待应用更改");
    assert!(initial.saved.contains("主题默认强调色"));

    settings.edit(summary_control("深紫"));
    assert_eq!(
        settings.presentation().draft,
        "未应用草稿：深紫 · CmdOrCtrl+KeyK · 主题默认强调色"
    );
    assert_eq!(settings.presentation().saved, initial.saved);
    assert_eq!(settings.palette().bg, Theme::Light.colors().bg);
    settings.edit(summary_control("跟随系统"));
    assert_eq!(settings.presentation().draft, "没有待应用更改");

    settings.edit(summary_control("深紫"));
    settings.edit(summary_control("应用（仅预览）"));
    let after_apply = settings.presentation();
    assert_eq!(after_apply.draft, "没有待应用更改");
    assert!(after_apply.saved.contains("深紫") && after_apply.saved.ends_with("版本 1"));
    assert_eq!(settings.palette().bg, Theme::Purple.colors().bg);

    settings.edit(summary_control("浅色"));
    settings.edit(summary_control("取消草稿"));
    assert_eq!(settings.presentation().draft, "没有待应用更改");
    assert_eq!(settings.presentation().saved, after_apply.saved);
    assert_eq!(settings.palette().bg, Theme::Purple.colors().bg);
}

#[test]
fn summary_separates_effective_white_or_contrast_fallback_from_the_pending_choice() {
    let mut settings = FixtureSettings::for_window_scheme(Scheme::Light);
    let original = settings.presentation().saved;
    settings.edit(summary_control("示例强调色：白色"));
    let staged = settings.presentation();
    assert_eq!(staged.saved, original);
    assert!(staged.draft.ends_with("样例白色强调色"));
    assert!(!staged.contrast_fallback);

    settings.edit(summary_control("应用（仅预览）"));
    let fallback = settings.presentation();
    assert!(fallback.saved.contains("主题默认强调色（白色回退）"));
    assert!(!fallback.saved.contains("样例白色强调色"));
    assert!(fallback.saved.ends_with("版本 1"));
    assert_eq!(fallback.draft, "没有待应用更改");
    assert!(fallback.contrast_fallback);
    assert_eq!(settings.palette().accent, Theme::Light.colors().accent);
    assert!(settings.selected(summary_control("示例强调色：白色")));

    assert!(settings.observe_window_scheme(Scheme::Dark));
    let white = settings.presentation();
    assert!(white.saved.contains("样例白色强调色"));
    assert!(white.saved.ends_with("版本 1"));
    assert_eq!(white.draft, "没有待应用更改");
    assert!(!white.contrast_fallback);
    assert_eq!(settings.palette().accent, 0xffffff);

    settings.edit(summary_control("示例强调色：默认"));
    settings.edit(summary_control("CmdOrCtrl + M"));
    settings.edit(summary_control("模拟登记失败"));
    settings.edit(summary_control("应用（仅预览）"));
    let rejected = settings.presentation();
    assert_eq!(rejected.saved, white.saved);
    assert!(rejected.draft.starts_with("未应用草稿"));
    assert!(rejected.draft.ends_with("主题默认强调色"));
    assert!(rejected.notice.contains("模拟登记被拒绝"));
    assert_eq!(settings.palette().accent, 0xffffff);
    settings.edit(summary_control("取消草稿"));
    assert_eq!(settings.presentation().draft, "没有待应用更改");
    assert_eq!(settings.presentation().saved, white.saved);
}
