// SPDX-License-Identifier: GPL-3.0-only
use crate::settings_adapter::{
    InvalidColor, PaletteTokens, SettingsAdapter, UiRequest, native_defaults,
};
use crate::theme::Theme;
use serylane_appearance_projection::{NavigationIcons, Notice, Palette, Rgb, Scheme, ThemeMode};
use serylane_hotkey_apply_fixture::{InjectedOutcome, Progress};
use serylane_hotkey_data_preview::{Action, DraftBinding, Target};
use serylane_settings_application_facade::{Error, InjectedPersistOutcome, State};
use serylane_settings_transaction_fixture::{AppearanceChoice, MemoryStore};

const DASH: Action = Action::OpenOrCloseDashboard;

// Mirrors the previously inspected preview Theme::colors output; fixture-only.
const LIGHT: PaletteTokens = PaletteTokens {
    bg: 0xe8edfa,
    panel: 0xf6f8fd,
    soft: 0xffffff,
    text: 0x192231,
    muted: 0x58647a,
    line: 0xc9d2e2,
    accent: 0x2057d5,
    success: 0x176542,
};
const DARK: PaletteTokens = PaletteTokens {
    bg: 0x141925,
    panel: 0x242c3a,
    soft: 0x2b3444,
    text: 0xedf1f7,
    muted: 0xb2bdcf,
    line: 0x434e63,
    accent: 0x8eb6ff,
    success: 0x8ed9ab,
};

fn adapter() -> SettingsAdapter {
    let store = MemoryStore::new(
        native_defaults(
            LIGHT,
            DARK,
            Theme::Purple.colors().into(),
            NavigationIcons::Hidden,
        )
        .unwrap(),
        Target::MacOs,
        AppearanceChoice {
            mode: Some(ThemeMode::Dark),
            ..Default::default()
        },
        &[DraftBinding {
            action: DASH,
            chord: "CmdOrCtrl+A",
        }],
        Some(Scheme::Dark),
        Some(ThemeMode::Dark),
    )
    .unwrap();
    SettingsAdapter::from_fixture(store).unwrap()
}

fn draft_typed(app: &mut SettingsAdapter) {
    let mut draft = app.begin_edit().unwrap();
    draft
        .stage_appearance(AppearanceChoice {
            mode: Some(ThemeMode::Light),
            accent: Rgb::new(0xffffff),
            navigation_icons: Some(NavigationIcons::BundledMonochrome),
        })
        .unwrap();
    draft.stage_shortcut(DASH, "CommandOrControl+B").unwrap();
    app.submit_edit(draft, app.frame().revision).unwrap();
}

#[test]
fn existing_gpui_palettes_round_trip_exact_tokens_and_invalid_alpha_fails() {
    let purple = PaletteTokens::from(Theme::Purple.colors());
    let defaults = native_defaults(LIGHT, DARK, purple, NavigationIcons::Hidden).unwrap();
    assert_eq!(PaletteTokens::from(defaults.light), LIGHT);
    assert_eq!(PaletteTokens::from(defaults.dark), DARK);
    assert_eq!(PaletteTokens::from(defaults.purple), purple);
    assert_eq!(
        Palette::try_from(PaletteTokens {
            accent: 0xff001122,
            ..LIGHT
        }),
        Err(InvalidColor("accent"))
    );
    let frame = adapter().frame();
    assert_eq!(frame.palette, DARK);
    assert_eq!(frame.painted_scheme, Scheme::Dark);
    assert_eq!(frame.state, State::Idle);
}

#[test]
fn thin_adapter_matches_opaque_requests_to_fixture_replies_and_separates_paint_from_intent() {
    let mut app = adapter();
    assert!(app.next_request(0).unwrap().is_none());
    draft_typed(&mut app);
    for _ in 0..2 {
        let Some(UiRequest::ShortcutModel(command)) = app.next_request(0).unwrap() else {
            panic!("expected the facade's exact opaque shortcut token");
        };
        assert_eq!(app.frame().painted_scheme, Scheme::Dark);
        assert!(app.next_request(0).unwrap().is_none());
        app.observe_shortcut(&command, InjectedOutcome::ConfirmedApplied)
            .unwrap();
    }

    let Some(UiRequest::PersistModel(intent)) = app.next_request(0).unwrap() else {
        panic!("expected the facade's exact opaque persist token");
    };
    assert_eq!(app.frame().state, State::AwaitingPersistOutcome);
    assert_eq!(app.frame().revision, 0);
    assert_eq!(app.frame().palette, DARK);
    assert_eq!(intent.desired().compare_revision, 0);
    assert_eq!(
        intent.desired().shortcuts[0].chord.canonical(),
        "CmdOrCtrl+KeyB"
    );
    assert_eq!(intent.desired().appearance.accent, Rgb::new(0xffffff));
    app.observe_persist(&intent, InjectedPersistOutcome::AcceptedAt(0))
        .unwrap();

    let frame = app.frame();
    assert_eq!(frame.revision, 1);
    assert_eq!(frame.painted_scheme, Scheme::Light);
    assert_eq!(frame.saved_appearance.accent, Rgb::new(0xffffff));
    assert_eq!(frame.palette, LIGHT);
    assert_eq!(frame.notices, [Notice::LowContrast]);
    assert_eq!(frame.icons, NavigationIcons::BundledMonochrome);
    assert_eq!(frame.saved_shortcuts[0].chord.canonical(), "CmdOrCtrl+KeyB");
}

#[test]
fn after_stale_compare_the_adapter_exposes_inverse_requests_not_another_persist_intent() {
    let mut app = adapter();
    draft_typed(&mut app);
    for _ in 0..2 {
        let Some(UiRequest::ShortcutModel(command)) = app.next_request(0).unwrap() else {
            panic!("expected a shortcut model request");
        };
        app.observe_shortcut(&command, InjectedOutcome::ConfirmedApplied)
            .unwrap();
    }
    assert_eq!(
        app.next_request(7).err(),
        Some(Error::StaleCas {
            expected: 0,
            observed: 7
        })
    );
    assert_eq!(app.frame().state, State::Hotkeys(Progress::RollingBack));
    for _ in 0..2 {
        let Some(UiRequest::ShortcutModel(command)) = app.next_request(7).unwrap() else {
            panic!("caller must keep pumping inverse requests after a stale compare");
        };
        app.observe_shortcut(&command, InjectedOutcome::ConfirmedApplied)
            .unwrap();
    }
    assert!(app.next_request(7).unwrap().is_none());
    assert_eq!(app.frame().state, State::Idle);
    assert_eq!(app.frame().palette, DARK);
    assert_eq!(app.frame().revision, 0);
}
