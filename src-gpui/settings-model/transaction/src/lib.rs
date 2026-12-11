// SPDX-License-Identifier: GPL-3.0-only
//! In-memory settings transaction fixture: no UI, saved files, or native registration.
#![forbid(unsafe_code)]

use serylane_appearance_projection::{
    NativeDefaults, NavigationIcons, PaintReceipt, Preference, Rgb, Scheme, ThemeMode,
};
use serylane_hotkey_data_preview::{
    parse_chord, preview_assignments, Action, ChordError, Diagnostic, DraftBinding, Issue,
    PortableChord, StaticPreview, Target,
};
use std::sync::Arc;

const COUNT: usize = Action::ALL.len();

fn position(action: Action) -> usize {
    Action::ALL
        .iter()
        .position(|candidate| *candidate == action)
        .expect("pinned finite hotkey action set")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppearanceChoice {
    pub mode: Option<ThemeMode>,
    pub accent: Option<Rgb>,
    pub navigation_icons: Option<NavigationIcons>,
}

impl AppearanceChoice {
    fn preference(self) -> Preference {
        Preference::from_native_choice(self.mode, self.accent, self.navigation_icons)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    appearance: AppearanceChoice,
    shortcuts: [Option<PortableChord>; COUNT],
}

impl Settings {
    pub const fn appearance(&self) -> AppearanceChoice {
        self.appearance
    }

    pub fn shortcut(&self, action: Action) -> Option<PortableChord> {
        self.shortcuts[position(action)]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShortcutEdit {
    Keep,
    Set(PortableChord),
    Invalid(ChordError),
}

/// An open editor owned by one store/revision. Failed Apply leaves it open to edit.
pub struct Draft {
    owner: Arc<()>,
    base_revision: u64,
    open: bool,
    appearance: Option<AppearanceChoice>,
    shortcuts: [ShortcutEdit; COUNT],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    Closed,
    InvalidChord(ChordError),
}

impl Draft {
    pub fn stage_appearance(&mut self, choice: AppearanceChoice) -> Result<(), StageError> {
        if !self.open {
            return Err(StageError::Closed);
        }
        self.appearance = Some(choice);
        Ok(())
    }

    /// Retain the issue, not the raw input, so an invalid chord blocks a combined Apply.
    pub fn stage_shortcut(&mut self, action: Action, input: &str) -> Result<(), StageError> {
        if !self.open {
            return Err(StageError::Closed);
        }
        let slot = &mut self.shortcuts[position(action)];
        match parse_chord(input) {
            Ok(chord) => {
                *slot = ShortcutEdit::Set(chord);
                Ok(())
            }
            Err(error) => {
                *slot = ShortcutEdit::Invalid(error);
                Err(StageError::InvalidChord(error))
            }
        }
    }

    /// Undo this draft's edit only. This is not a request to unregister a saved shortcut.
    pub fn discard_shortcut_edit(&mut self, action: Action) -> Result<(), StageError> {
        if !self.open {
            return Err(StageError::Closed);
        }
        self.shortcuts[position(action)] = ShortcutEdit::Keep;
        Ok(())
    }

    fn close(&mut self) {
        self.open = false;
        self.appearance = None;
        self.shortcuts.fill(ShortcutEdit::Keep);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutProblem {
    pub action: Option<Action>,
    pub prior_action: Option<Action>,
    pub issue: Issue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransactionError {
    ForeignDraft,
    ClosedDraft,
    StaleRevision { based_on: u64, current: u64 },
    InvalidShortcuts(Vec<ShortcutProblem>),
    RevisionExhausted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub appearance: PaintReceipt,
    pub shortcuts: StaticPreview,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub changed: bool,
    pub revision: u64,
    pub view: Preview,
}

struct Plan {
    settings: Settings,
    view: Preview,
}

pub struct MemoryStore {
    owner: Arc<()>,
    revision: u64,
    settings: Settings,
    defaults: NativeDefaults,
    target: Target,
    bootstrap_hint: Option<ThemeMode>,
    last_sample: Option<Scheme>,
    effective: Scheme,
}

impl MemoryStore {
    pub fn new(
        defaults: NativeDefaults,
        target: Target,
        initial_appearance: AppearanceChoice,
        initial_shortcuts: &[DraftBinding<'_>],
        system: Option<Scheme>,
        bootstrap_hint: Option<ThemeMode>,
    ) -> Result<Self, TransactionError> {
        let initial = check_hotkeys(target, initial_shortcuts)?;
        let mut shortcuts = [None; COUNT];
        for binding in initial.bindings().iter().copied() {
            shortcuts[position(binding.action())] = Some(binding.portable());
        }
        Ok(Self {
            owner: Arc::new(()),
            revision: 0,
            settings: Settings {
                appearance: initial_appearance,
                shortcuts,
            },
            defaults,
            target,
            bootstrap_hint,
            last_sample: system,
            effective: initial_appearance
                .preference()
                .startup_scheme(system, bootstrap_hint),
        })
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn current_appearance(&self) -> PaintReceipt {
        self.settings
            .appearance
            .preference()
            .paint(self.effective, &self.defaults)
    }

    /// A synthetic appearance observation is not a saved-settings transaction.
    pub fn sample_system(&mut self, sample: Option<Scheme>) {
        if sample.is_some() {
            self.last_sample = sample;
        }
        self.effective = self
            .settings
            .appearance
            .preference()
            .system_sample(self.effective, sample);
    }

    pub fn begin(&self) -> Draft {
        Draft {
            owner: Arc::clone(&self.owner),
            base_revision: self.revision,
            open: true,
            appearance: None,
            shortcuts: [ShortcutEdit::Keep; COUNT],
        }
    }

    pub fn preview(&self, draft: &Draft) -> Result<Preview, TransactionError> {
        Ok(self.plan(draft)?.view)
    }

    pub fn apply(&mut self, draft: &mut Draft) -> Result<Applied, TransactionError> {
        // Never reuse a previous Preview: a revision or a system sample may have changed.
        let Plan { settings, view } = self.plan(draft)?;
        let changed = self.settings != settings;
        let next = if changed {
            self.revision
                .checked_add(1)
                .ok_or(TransactionError::RevisionExhausted)?
        } else {
            self.revision
        };

        // No fallible work after this point. Only this in-memory store is affected.
        self.settings = settings;
        self.effective = view.appearance.effective_scheme;
        self.revision = next;
        draft.close();
        Ok(Applied {
            changed,
            revision: next,
            view,
        })
    }

    pub fn cancel(&self, draft: &mut Draft) -> Result<(), TransactionError> {
        // Even a stale edit may be abandoned without touching the currently saved state.
        self.check_identity(draft)?;
        draft.close();
        Ok(())
    }

    fn check_identity(&self, draft: &Draft) -> Result<(), TransactionError> {
        if !Arc::ptr_eq(&self.owner, &draft.owner) {
            return Err(TransactionError::ForeignDraft);
        }
        if !draft.open {
            return Err(TransactionError::ClosedDraft);
        }
        Ok(())
    }

    fn plan(&self, draft: &Draft) -> Result<Plan, TransactionError> {
        self.check_identity(draft)?;
        if draft.base_revision != self.revision {
            return Err(TransactionError::StaleRevision {
                based_on: draft.base_revision,
                current: self.revision,
            });
        }
        let mut settings = self.settings.clone();
        let mut issues = Vec::new();
        for (index, action) in Action::ALL.into_iter().enumerate() {
            match draft.shortcuts[index] {
                ShortcutEdit::Keep => (),
                ShortcutEdit::Set(chord) => settings.shortcuts[index] = Some(chord),
                ShortcutEdit::Invalid(error) => issues.push(ShortcutProblem {
                    action: Some(action),
                    prior_action: None,
                    issue: Issue::InvalidChord(error),
                }),
            }
        }
        if !issues.is_empty() {
            return Err(TransactionError::InvalidShortcuts(issues));
        }
        // Re-run the hotkey crate against the whole merged table (not just edited rows).
        let canonical = Action::ALL
            .into_iter()
            .zip(settings.shortcuts)
            .filter_map(|(action, chord)| chord.map(|chord| (action, chord.canonical())))
            .collect::<Vec<_>>();
        let rows = canonical
            .iter()
            .map(|(action, chord)| DraftBinding {
                action: *action,
                chord,
            })
            .collect::<Vec<_>>();
        let shortcuts = check_hotkeys(self.target, &rows)?;
        settings.appearance = draft.appearance.unwrap_or(settings.appearance);
        let preference = settings.appearance.preference();
        let effective = if self.settings.appearance.mode == settings.appearance.mode {
            self.effective
        } else {
            preference.startup_scheme(self.last_sample, self.bootstrap_hint)
        };
        let appearance = preference.paint(effective, &self.defaults);
        Ok(Plan {
            settings,
            view: Preview {
                appearance,
                shortcuts,
            },
        })
    }
}

fn check_hotkeys(
    target: Target,
    rows: &[DraftBinding<'_>],
) -> Result<StaticPreview, TransactionError> {
    let action_at = |index: Option<usize>| index.and_then(|i| rows.get(i)).map(|row| row.action);
    preview_assignments(target, rows).map_err(|diagnostics| {
        TransactionError::InvalidShortcuts(
            diagnostics
                .into_iter()
                .map(
                    |Diagnostic {
                         row,
                         prior_row,
                         reason,
                     }| ShortcutProblem {
                        action: action_at(row),
                        prior_action: action_at(prior_row),
                        issue: reason,
                    },
                )
                .collect(),
        )
    })
}
