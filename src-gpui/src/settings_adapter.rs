// SPDX-License-Identifier: GPL-3.0-only
//! GPUI-facing type handoff; callers inject observations, never real native effects.
#![forbid(unsafe_code)]

use serylane_appearance_projection::{
    NativeDefaults, NavigationIcons, Notice, Palette, Rgb, Scheme,
};
use serylane_hotkey_apply_fixture::{Command, InjectedOutcome, Progress};
use serylane_hotkey_data_preview::Action;
use serylane_settings_application_facade::{
    Completion, Draft, Error, InjectedPersistOutcome, PersistIntent, PortableBinding,
    SettingsFacade, State,
};
use serylane_settings_transaction_fixture::{AppearanceChoice, MemoryStore};

/// Matches the existing integer color fields of the preview's `theme::Palette`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteTokens {
    pub bg: u32,
    pub panel: u32,
    pub soft: u32,
    pub text: u32,
    pub muted: u32,
    pub line: u32,
    pub accent: u32,
    pub success: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidColor(pub &'static str);

impl TryFrom<PaletteTokens> for Palette {
    type Error = InvalidColor;

    fn try_from(raw: PaletteTokens) -> Result<Self, Self::Error> {
        let color = |value, field| Rgb::new(value).ok_or(InvalidColor(field));
        Ok(Palette {
            bg: color(raw.bg, "bg")?,
            panel: color(raw.panel, "panel")?,
            soft: color(raw.soft, "soft")?,
            text: color(raw.text, "text")?,
            muted: color(raw.muted, "muted")?,
            line: color(raw.line, "line")?,
            accent: color(raw.accent, "accent")?,
            success: color(raw.success, "success")?,
        })
    }
}

impl From<Palette> for PaletteTokens {
    fn from(p: Palette) -> Self {
        Self {
            bg: p.bg.value(),
            panel: p.panel.value(),
            soft: p.soft.value(),
            text: p.text.value(),
            muted: p.muted.value(),
            line: p.line.value(),
            accent: p.accent.value(),
            success: p.success.value(),
        }
    }
}

pub fn native_defaults(
    light: PaletteTokens,
    dark: PaletteTokens,
    purple: PaletteTokens,
    icons: NavigationIcons,
) -> Result<NativeDefaults, InvalidColor> {
    Ok(NativeDefaults {
        light: light.try_into()?,
        dark: dark.try_into()?,
        purple: purple.try_into()?,
        navigation_icons: icons,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsFrame {
    pub revision: u64,
    pub saved_appearance: AppearanceChoice,
    pub painted_scheme: Scheme,
    pub palette: PaletteTokens,
    pub icons: NavigationIcons,
    pub notices: Vec<Notice>,
    pub saved_shortcuts: Vec<PortableBinding>,
    pub state: State,
    pub completion: Option<Completion>,
}

/// Opaque predecessor tokens travel with the request. The adapter does not execute it.
#[must_use]
pub enum UiRequest {
    ShortcutModel(Command),
    PersistModel(PersistIntent),
}

pub struct SettingsAdapter(SettingsFacade);

impl SettingsAdapter {
    pub fn from_fixture(store: MemoryStore) -> Result<Self, Error> {
        SettingsFacade::from_fixture(store).map(Self)
    }

    /// The rendered frame is the last published fixture, not the editor's draft.
    pub fn frame(&self) -> SettingsFrame {
        let settings = self.0.saved_fixture();
        let painted = self.0.current_appearance();
        let saved_shortcuts = Action::ALL
            .into_iter()
            .filter_map(|action| {
                settings
                    .shortcut(action)
                    .map(|chord| PortableBinding { action, chord })
            })
            .collect();
        SettingsFrame {
            revision: self.0.revision(),
            saved_appearance: settings.appearance(),
            painted_scheme: painted.effective_scheme,
            palette: painted.palette.into(),
            icons: painted.navigation_icons,
            notices: painted.notices,
            saved_shortcuts,
            state: self.0.state(),
            completion: self.0.completion(),
        }
    }

    pub fn observe_window_scheme(&mut self, scheme: Scheme) {
        self.0.observe_window_scheme(scheme);
    }

    pub fn begin_edit(&self) -> Result<Draft, Error> {
        self.0.begin()
    }

    /// The UI must deliberately choose Apply before calling this method.
    pub fn submit_edit(&mut self, draft: Draft, observed_revision: u64) -> Result<(), Error> {
        self.0.start(draft, observed_revision)
    }

    /// At most one typed request, without any native or durable work.
    /// After an error, consult `frame().state`; a stale revision may require inverse requests.
    pub fn next_request(&mut self, observed_revision: u64) -> Result<Option<UiRequest>, Error> {
        match self.0.state() {
            State::Hotkeys(Progress::Forward | Progress::RollingBack) => {
                Ok(self.0.issue().map(UiRequest::ShortcutModel))
            }
            State::Hotkeys(Progress::AwaitingPublish) => self
                .0
                .request_persist(observed_revision)
                .map(|intent| intent.map(UiRequest::PersistModel)),
            State::Idle
            | State::AwaitingPersistOutcome
            | State::NeedsIndependentReadback(_)
            | State::Hotkeys(
                Progress::Idle | Progress::AwaitingOutcome(_) | Progress::NeedsIndependentReadback,
            ) => Ok(None),
        }
    }

    pub fn observe_shortcut(
        &mut self,
        command: &Command,
        injected: InjectedOutcome,
    ) -> Result<(), Error> {
        self.0.acknowledge_effect(command, injected)
    }

    pub fn observe_persist(
        &mut self,
        intent: &PersistIntent,
        injected: InjectedPersistOutcome,
    ) -> Result<(), Error> {
        self.0.acknowledge_persist(intent, injected)
    }

    pub fn cancel_submitted(&mut self) -> Result<(), Error> {
        self.0.cancel()
    }
}
