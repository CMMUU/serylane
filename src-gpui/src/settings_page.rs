// SPDX-License-Identifier: GPL-3.0-only
//! In-memory Settings. Window appearance is a typed paint input, not a settings edit.
use super::settings_adapter::{SettingsAdapter, SettingsFrame, UiRequest, native_defaults};
use super::theme::{Palette, Theme};
use serylane_appearance_projection::{NavigationIcons, Notice, Rgb, Scheme, ThemeMode};
use serylane_hotkey_apply_fixture::{InjectedOutcome, Kind, Progress};
use serylane_hotkey_data_preview::{Action, DraftBinding, Issue, Target, preview_assignments};
use serylane_settings_application_facade::{
    Completion, Error as FacadeError, InjectedPersistOutcome, State,
};
use serylane_settings_transaction_fixture::{AppearanceChoice, MemoryStore, TransactionError};

const DEMO: Action = Action::OpenOrCloseDashboard;
const OCCUPIED_DEMO: Action = Action::EntryLightweightMode;
const OCCUPIED_CHORD: &str = "CmdOrCtrl+KeyL";
const DRAFT_CONFLICT: &str = "快捷键与「轻量模式」固定样例冲突；请选择其他组合。";
const REJECT_SIMULATION_ON: &str = "下次快捷键变更将模拟登记被拒绝。";
const REJECT_SIMULATION_OFF: &str = "模拟登记失败已关闭。";
const DRAFT_CONFLICT_REJECT_ON: &str = "快捷键与「轻量模式」固定样例冲突；请选择其他组合。冲突解除后的下次快捷键变更将模拟登记被拒绝。";
const DRAFT_CONFLICT_REJECT_OFF: &str =
    "快捷键与「轻量模式」固定样例冲突；请选择其他组合。模拟登记失败已关闭。";
const BLOCKED_CONFLICT: &str = "快捷键与「轻量模式」固定样例冲突；未应用主题或快捷键草稿。";
const APPLY_UNCONFIRMED: &str = "模拟结果未确认，没有发布新设置。";
const ORIGINAL_CHORD: &str = "CmdOrCtrl+KeyK";
const ALTERNATE_CHORD: &str = "CmdOrCtrl+KeyM";
const APPLY_BUDGET: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Mode(ThemeMode),
    Alternate(bool),
    ConflictSample,
    White(bool),
    RejectNext,
    Apply,
    Cancel,
}

const fn theme_button(mode: ThemeMode) -> (&'static str, Edit) {
    (mode_label(mode), Edit::Mode(mode))
}

pub const BUTTONS: [(&str, Edit); 12] = [
    theme_button(ThemeMode::ALL[0]),
    theme_button(ThemeMode::ALL[1]),
    theme_button(ThemeMode::ALL[2]),
    theme_button(ThemeMode::ALL[3]),
    ("CmdOrCtrl + K", Edit::Alternate(false)),
    ("CmdOrCtrl + M", Edit::Alternate(true)),
    ("CmdOrCtrl + L（冲突样例）", Edit::ConflictSample),
    ("示例强调色：默认", Edit::White(false)),
    ("示例强调色：白色", Edit::White(true)),
    ("模拟登记失败", Edit::RejectNext),
    ("应用（仅预览）", Edit::Apply),
    ("取消草稿", Edit::Cancel),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShortcutChoice {
    Original,
    Alternate,
    ConflictSample,
}

impl ShortcutChoice {
    fn from_alternate(alternate: bool) -> Self {
        if alternate {
            Self::Alternate
        } else {
            Self::Original
        }
    }

    fn chord(self, target: Target) -> &'static str {
        match self {
            Self::Original => ORIGINAL_CHORD,
            Self::Alternate => ALTERNATE_CHORD,
            // Different spelling that the original parser must resolve, not a string comparison.
            Self::ConflictSample => match target {
                Target::MacOs => "Cmd+L",
                Target::Windows | Target::Linux => "Ctrl+L",
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Choices {
    mode: ThemeMode,
    shortcut: ShortcutChoice,
    white: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SystemAppearance {
    #[cfg(test)]
    Injected(Option<Scheme>),
    Window(Scheme),
}

impl SystemAppearance {
    fn scheme(self) -> Option<Scheme> {
        match self {
            #[cfg(test)]
            Self::Injected(hint) => hint,
            Self::Window(scheme) => Some(scheme),
        }
    }
}

pub struct FixtureSettings {
    adapter: SettingsAdapter,
    system_appearance: SystemAppearance,
    draft: Choices,
    reject: bool,
    notice: &'static str,
}

pub struct Presentation {
    pub saved: String,
    pub draft: String,
    pub notice: &'static str,
    pub contrast_fallback: bool,
}

impl FixtureSettings {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_appearance(ThemeMode::normalize_app_theme(None), None)
    }

    #[cfg(test)]
    pub fn with_appearance(mode: ThemeMode, injected_system_hint: Option<Scheme>) -> Self {
        Self::from_appearance(mode, SystemAppearance::Injected(injected_system_hint))
    }

    pub fn for_window_scheme(scheme: Scheme) -> Self {
        Self::from_appearance(ThemeMode::default(), SystemAppearance::Window(scheme))
    }

    fn from_appearance(mode: ThemeMode, system_appearance: SystemAppearance) -> Self {
        let options = native_defaults(
            Theme::Light.colors().into(),
            Theme::Dark.colors().into(),
            Theme::Purple.colors().into(),
            NavigationIcons::Hidden,
        )
        .expect("static preview palette is opaque RGB");
        let fixture_rows = fixture_shortcuts(ORIGINAL_CHORD);
        let store = MemoryStore::new(
            options,
            platform_label(),
            AppearanceChoice {
                mode: Some(mode),
                ..Default::default()
            },
            &fixture_rows,
            system_appearance.scheme(),
            None,
        )
        .expect("static fixture settings are valid");
        let adapter =
            SettingsAdapter::from_fixture(store).expect("static fixture adapter is valid");
        let mut view = Self {
            adapter,
            system_appearance,
            draft: Choices {
                mode,
                shortcut: ShortcutChoice::Original,
                white: false,
            },
            reject: false,
            notice: "更改只在应用后进入本次内存预览。",
        };
        view.draft = view.saved();
        view
    }

    pub fn palette(&self) -> Palette {
        self.adapter.frame().palette.into()
    }

    pub fn saved_theme(&self) -> ThemeMode {
        self.saved().mode
    }

    pub fn temporary_palette(&self, theme: ThemeMode) -> Palette {
        Theme::resolve(theme, self.system_appearance.scheme()).colors()
    }

    /// Feed framework observations through the same paint model as Apply.
    /// The latest scheme is retained even while an explicit theme is selected.
    pub fn observe_window_scheme(&mut self, scheme: Scheme) -> bool {
        let observation = SystemAppearance::Window(scheme);
        if self.system_appearance == observation {
            return false;
        }
        self.system_appearance = observation;
        self.adapter.observe_window_scheme(scheme);
        true
    }

    pub fn theme_boundary(&self) -> &'static str {
        match self.system_appearance {
            #[cfg(test)]
            SystemAppearance::Injected(None) => {
                "不读取系统外观；无提示时跟随系统以浅色预览。强调色仅为样例，不是产品设置。"
            }
            #[cfg(test)]
            SystemAppearance::Injected(Some(Scheme::Light)) => {
                "使用注入的浅色系统样例，不是当前系统外观。强调色仅为样例，不是产品设置。"
            }
            #[cfg(test)]
            SystemAppearance::Injected(Some(Scheme::Dark)) => {
                "使用注入的深色系统样例，不是当前系统外观。强调色仅为样例，不是产品设置。"
            }
            SystemAppearance::Window(_) => {
                "仅在「跟随系统」时按 GPUI 提供的窗口外观调整。强调色仅为样例，不是产品设置。"
            }
        }
    }

    fn saved(&self) -> Choices {
        Self::saved_choices(&self.adapter.frame())
    }

    fn saved_choices(current: &SettingsFrame) -> Choices {
        Choices {
            mode: current.saved_appearance.mode.unwrap_or_default(),
            shortcut: ShortcutChoice::from_alternate(
                current
                    .saved_shortcuts
                    .iter()
                    .any(|row| row.action == DEMO && row.chord.canonical() == ALTERNATE_CHORD),
            ),
            white: current.saved_appearance.accent.is_some(),
        }
    }

    pub fn toggle_draft(&mut self) {
        self.edit(Edit::Mode(self.draft.mode.next()));
    }

    pub fn selected(&self, edit: Edit) -> bool {
        match edit {
            Edit::Mode(value) => self.draft.mode == value,
            Edit::Alternate(value) => self.draft.shortcut == ShortcutChoice::from_alternate(value),
            Edit::ConflictSample => self.draft.shortcut == ShortcutChoice::ConflictSample,
            Edit::White(value) => self.draft.white == value,
            Edit::RejectNext => self.reject,
            Edit::Apply | Edit::Cancel => false,
        }
    }

    pub fn presentation(&self) -> Presentation {
        let frame = self.adapter.frame();
        let saved = Self::saved_choices(&frame);
        let current_mode = match (saved.mode, self.system_appearance) {
            #[cfg(test)]
            (ThemeMode::System, SystemAppearance::Injected(None)) => "跟随系统（无提示，浅色回退）",
            #[cfg(test)]
            (ThemeMode::System, SystemAppearance::Injected(Some(Scheme::Light))) => {
                "跟随系统（注入浅色样例）"
            }
            #[cfg(test)]
            (ThemeMode::System, SystemAppearance::Injected(Some(Scheme::Dark))) => {
                "跟随系统（注入深色样例）"
            }
            (ThemeMode::System, SystemAppearance::Window(Scheme::Light)) => "跟随系统（窗口浅色）",
            (ThemeMode::System, SystemAppearance::Window(Scheme::Dark)) => "跟随系统（窗口深色）",
            (mode_value, _) => mode_label(mode_value),
        };
        let contrast_fallback = frame.notices.contains(&Notice::LowContrast);
        let current_accent = match (saved.white, contrast_fallback) {
            (true, true) => "主题默认强调色（白色回退）",
            (true, false) => "样例白色强调色",
            (false, _) => "主题默认强调色",
        };
        let draft = if self.draft == saved {
            "没有待应用更改".to_owned()
        } else {
            format!(
                "未应用草稿：{} · {} · {}",
                mode_label(self.draft.mode),
                chord(self.draft),
                if self.draft.white {
                    "样例白色强调色"
                } else {
                    "主题默认强调色"
                }
            )
        };
        Presentation {
            saved: format!(
                "预览已用：{current_mode} · {} · {current_accent} · 版本 {}",
                chord(saved),
                frame.revision
            ),
            draft,
            // This text feeds the Settings status element. A still-pending
            // conflict must not swallow the most recent switch action.
            notice: match (draft_has_conflict(self.draft.shortcut), self.notice) {
                (true, REJECT_SIMULATION_ON) => DRAFT_CONFLICT_REJECT_ON,
                (true, REJECT_SIMULATION_OFF) => DRAFT_CONFLICT_REJECT_OFF,
                (true, notice) if notice != BLOCKED_CONFLICT => DRAFT_CONFLICT,
                (_, notice) => notice,
            },
            contrast_fallback,
        }
    }

    pub fn edit(&mut self, edit: Edit) {
        match edit {
            Edit::Mode(value) => self.draft.mode = value,
            Edit::Alternate(value) => self.draft.shortcut = ShortcutChoice::from_alternate(value),
            Edit::ConflictSample => self.draft.shortcut = ShortcutChoice::ConflictSample,
            Edit::White(value) => self.draft.white = value,
            Edit::RejectNext => {
                self.reject = !self.reject;
                self.notice = if self.reject {
                    REJECT_SIMULATION_ON
                } else {
                    REJECT_SIMULATION_OFF
                };
                return;
            }
            Edit::Apply => {
                self.apply();
                return;
            }
            Edit::Cancel => {
                self.draft = self.saved();
                self.reject = false;
                self.notice = "草稿已取消；预览保持不变。";
                return;
            }
        }
        self.notice = "草稿未应用。";
    }

    fn apply(&mut self) {
        if self.draft == self.saved() {
            self.notice = "没有更改；预览保持不变。";
            return;
        }
        if let Err(notice) = self.apply_synthetic() {
            self.notice = notice;
        }
    }

    fn apply_synthetic(&mut self) -> Result<(), &'static str> {
        let mut pending = self.adapter.begin_edit().map_err(|_| APPLY_UNCONFIRMED)?;
        let mut appearance = self.adapter.frame().saved_appearance;
        appearance.mode = Some(self.draft.mode);
        appearance.accent = self
            .draft
            .white
            .then(|| Rgb::new(0xffffff).expect("opaque white"));
        pending
            .stage_appearance(appearance)
            .map_err(|_| APPLY_UNCONFIRMED)?;
        pending
            .stage_shortcut(DEMO, chord(self.draft))
            .map_err(|_| APPLY_UNCONFIRMED)?;
        let revision = self.adapter.frame().revision;
        self.adapter
            .submit_edit(pending, revision)
            .map_err(apply_error_notice)?;
        let mut rejected = false;
        for _ in 0..APPLY_BUDGET {
            let forward = self.adapter.frame().state == State::Hotkeys(Progress::Forward);
            match self
                .adapter
                .next_request(revision)
                .map_err(|_| APPLY_UNCONFIRMED)?
            {
                Some(UiRequest::ShortcutModel(command)) => {
                    let result =
                        if self.reject && forward && command.effect().kind == Kind::Register {
                            rejected = true;
                            self.reject = false;
                            InjectedOutcome::RejectedWithoutMutation
                        } else {
                            InjectedOutcome::ConfirmedApplied
                        };
                    self.adapter
                        .observe_shortcut(&command, result)
                        .map_err(|_| APPLY_UNCONFIRMED)?;
                }
                Some(UiRequest::PersistModel(intent)) => {
                    self.adapter
                        .observe_persist(&intent, InjectedPersistOutcome::AcceptedAt(revision))
                        .map_err(|_| APPLY_UNCONFIRMED)?;
                }
                None => {
                    self.notice = match self.adapter.frame().completion {
                        Some(Completion::AppliedFixture { .. }) => {
                            "已应用到本次预览；没有写入设置或注册系统快捷键。"
                        }
                        Some(Completion::Unchanged { .. }) => "没有更改；预览保持不变。",
                        Some(Completion::RevertedFixture { .. }) if rejected => {
                            "模拟登记被拒绝；已恢复预览，草稿可修改。"
                        }
                        _ => return Err(APPLY_UNCONFIRMED),
                    };
                    return Ok(());
                }
            }
        }
        Err(APPLY_UNCONFIRMED)
    }
}

pub(crate) const fn mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Light => "浅色",
        ThemeMode::Dark => "深色",
        ThemeMode::Purple => "深紫",
        ThemeMode::System => "跟随系统",
    }
}

fn fixture_shortcuts(chord: &str) -> [DraftBinding<'_>; 2] {
    [
        DraftBinding {
            action: DEMO,
            chord,
        },
        DraftBinding {
            action: OCCUPIED_DEMO,
            chord: OCCUPIED_CHORD,
        },
    ]
}

fn draft_has_conflict(shortcut: ShortcutChoice) -> bool {
    let target = platform_label();
    preview_assignments(target, &fixture_shortcuts(shortcut.chord(target))).is_err_and(|issues| {
        issues.iter().any(|issue| {
            issue.reason == Issue::Conflict && issue.row == Some(1) && issue.prior_row == Some(0)
        })
    })
}

fn apply_error_notice(error: FacadeError) -> &'static str {
    // The real transaction compares the entire synthetic table before
    // creating an effect intent. Only this known pair receives the specific copy.
    if let FacadeError::Settings(TransactionError::InvalidShortcuts(problems)) = error {
        if problems.iter().any(|problem| {
            problem.issue == Issue::Conflict
                && matches!(
                    (problem.action, problem.prior_action),
                    (Some(OCCUPIED_DEMO), Some(DEMO)) | (Some(DEMO), Some(OCCUPIED_DEMO))
                )
        }) {
            return BLOCKED_CONFLICT;
        }
    }
    APPLY_UNCONFIRMED
}

fn chord(choices: Choices) -> &'static str {
    choices.shortcut.chord(platform_label())
}

fn platform_label() -> Target {
    if cfg!(target_os = "macos") {
        Target::MacOs
    } else if cfg!(target_os = "windows") {
        Target::Windows
    } else {
        Target::Linux
    }
}
