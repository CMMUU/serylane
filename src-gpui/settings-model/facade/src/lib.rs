// SPDX-License-Identifier: GPL-3.0-only
//! Synthetic settings-to-registration handoff. No external persistence or OS adapter.
#![forbid(unsafe_code)]

use serylane_appearance_projection::PaintReceipt;
use serylane_hotkey_apply_fixture::{
    Command, Completion as HotkeyCompletion, Direction, Error as HotkeyError, HotkeyModel,
    InjectedOutcome, Progress, RollbackReason,
};
use serylane_hotkey_data_preview::{Action, PortableChord};
use serylane_settings_transaction_fixture::{
    AppearanceChoice, Draft as SettingsDraft, MemoryStore, Settings, StageError, TransactionError,
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Settings(TransactionError),
    Hotkeys(HotkeyError),
    Busy,
    NoAttempt,
    NotReady,
    AwaitingPersistOutcome,
    WrongIntent,
    StaleCas { expected: u64, observed: u64 },
    InconsistentCasObservation,
    NeedsIndependentReadback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readback {
    Hotkey(Direction),
    Persistence,
    SyntheticHandoff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    Unchanged {
        revision: u64,
    },
    AppliedFixture {
        revision: u64,
        hotkey_generation: u64,
        cancellation_too_late: bool,
    },
    RevertedFixture {
        reason: RollbackReason,
    },
    NeedsIndependentReadback(Readback),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Hotkeys(Progress),
    AwaitingPersistOutcome,
    NeedsIndependentReadback(Readback),
}

pub struct Draft {
    proposed: SettingsDraft,
    expected_revision: u64,
    appearance: AppearanceChoice,
}

impl Draft {
    pub fn stage_appearance(&mut self, choice: AppearanceChoice) -> Result<(), StageError> {
        self.proposed.stage_appearance(choice)?;
        self.appearance = choice;
        Ok(())
    }

    pub fn stage_shortcut(&mut self, action: Action, label: &str) -> Result<(), StageError> {
        self.proposed.stage_shortcut(action, label)
    }

    pub fn discard_shortcut_edit(&mut self, action: Action) -> Result<(), StageError> {
        self.proposed.discard_shortcut_edit(action)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortableBinding {
    pub action: Action,
    pub chord: PortableChord,
}

/// The intended preference, not the appearance painted on a particular synthetic system sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesiredSettings {
    pub compare_revision: u64,
    pub appearance: AppearanceChoice,
    pub shortcuts: Vec<PortableBinding>,
}

/// Opaque correlation with one synthetic compare-and-swap. It is not permission for real I/O.
#[must_use]
pub struct PersistIntent {
    identity: Arc<()>,
    desired: DesiredSettings,
}

impl PersistIntent {
    pub fn desired(&self) -> &DesiredSettings {
        &self.desired
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InjectedPersistOutcome {
    AcceptedAt(u64),
    RejectedStale(u64),
    Unknown,
}

struct Attempt {
    draft: Draft,
    pending: Option<Arc<()>>,
    cancellation_requested: bool,
}

pub struct SettingsFacade {
    settings: MemoryStore,
    hotkeys: HotkeyModel,
    attempt: Option<Attempt>,
    last: Option<Completion>,
}

impl SettingsFacade {
    /// Owns the predecessor's private synthetic store. There is deliberately no mutable accessor.
    pub fn from_fixture(settings: MemoryStore) -> Result<Self, Error> {
        let baseline = settings
            .preview(&settings.begin())
            .map_err(Error::Settings)?;
        Ok(Self {
            settings,
            hotkeys: HotkeyModel::from_fixture(&baseline.shortcuts),
            attempt: None,
            last: None,
        })
    }

    pub const fn revision(&self) -> u64 {
        self.settings.revision()
    }

    pub const fn saved_fixture(&self) -> &Settings {
        self.settings.settings()
    }

    pub fn current_appearance(&self) -> PaintReceipt {
        self.settings.current_appearance()
    }

    /// A caller-supplied window scheme only changes the paint input, never the
    /// saved choice, settings revision, hotkey generation, or pending attempt.
    pub fn observe_window_scheme(&mut self, scheme: serylane_appearance_projection::Scheme) {
        self.settings.sample_system(Some(scheme));
    }

    pub const fn hotkey_generation(&self) -> u64 {
        self.hotkeys.generation()
    }

    pub fn state(&self) -> State {
        match (self.last, self.attempt.as_ref()) {
            (Some(Completion::NeedsIndependentReadback(side)), _) => {
                State::NeedsIndependentReadback(side)
            }
            (_, Some(attempt)) if attempt.pending.is_some() => State::AwaitingPersistOutcome,
            (_, Some(_)) => State::Hotkeys(self.hotkeys.progress()),
            (_, None) => State::Idle,
        }
    }

    pub const fn completion(&self) -> Option<Completion> {
        self.last
    }

    pub fn begin(&self) -> Result<Draft, Error> {
        self.ensure_open()?;
        Ok(Draft {
            proposed: self.settings.begin(),
            expected_revision: self.settings.revision(),
            appearance: self.settings.settings().appearance(),
        })
    }

    pub fn start(&mut self, draft: Draft, observed_revision: u64) -> Result<(), Error> {
        self.ensure_open()?;
        if self.attempt.is_some() {
            return Err(Error::Busy);
        }
        let preview = self
            .settings
            .preview(&draft.proposed)
            .map_err(Error::Settings)?;
        if draft.expected_revision != observed_revision {
            return Err(Error::StaleCas {
                expected: draft.expected_revision,
                observed: observed_revision,
            });
        }
        let hotkey_draft = self
            .hotkeys
            .draft(&preview.shortcuts, draft.expected_revision)
            .map_err(Error::Hotkeys)?;
        self.hotkeys
            .start(hotkey_draft, observed_revision)
            .map_err(Error::Hotkeys)?;
        self.last = None;
        self.attempt = Some(Attempt {
            draft,
            pending: None,
            cancellation_requested: false,
        });
        Ok(())
    }

    pub fn issue(&mut self) -> Option<Command> {
        if matches!(self.state(), State::Hotkeys(_)) {
            self.hotkeys.issue()
        } else {
            None
        }
    }

    pub fn acknowledge_effect(
        &mut self,
        command: &Command,
        outcome: InjectedOutcome,
    ) -> Result<(), Error> {
        self.ensure_open()?;
        if matches!(self.state(), State::AwaitingPersistOutcome) {
            return Err(Error::AwaitingPersistOutcome);
        }
        self.hotkeys
            .acknowledge(command, outcome)
            .map_err(Error::Hotkeys)?;
        self.observe_hotkey_terminal()?;
        Ok(())
    }

    /// Emit one bounded, revision-scoped intent only after both models verify.
    /// No settings (including the private model store) change when an intent is emitted.
    pub fn request_persist(
        &mut self,
        observed_revision: u64,
    ) -> Result<Option<PersistIntent>, Error> {
        self.ensure_open()?;
        let attempt = self.attempt.as_ref().ok_or(Error::NoAttempt)?;
        if attempt.pending.is_some() {
            return Err(Error::AwaitingPersistOutcome);
        }
        if self.hotkeys.progress() != Progress::AwaitingPublish {
            return Err(Error::NotReady);
        }
        let expected = attempt.draft.expected_revision;
        if observed_revision != expected {
            return Err(self.reject_stale(observed_revision));
        }

        let preview = match self.settings.preview(&attempt.draft.proposed) {
            Ok(candidate) => candidate,
            Err(error) => {
                self.hotkeys.cancel().map_err(Error::Hotkeys)?;
                self.observe_hotkey_terminal()?;
                return Err(Error::Settings(error));
            }
        };
        let shortcuts: Vec<_> = preview
            .shortcuts
            .bindings()
            .iter()
            .map(|binding| PortableBinding {
                action: binding.action(),
                chord: binding.portable(),
            })
            .collect();
        let appearance = attempt.draft.appearance;
        let old = self.settings.settings();
        let shortcut_changed = Action::ALL.into_iter().any(|action| {
            old.shortcut(action)
                != shortcuts
                    .iter()
                    .find(|row| row.action == action)
                    .map(|row| row.chord)
        });
        if old.appearance() == appearance && !shortcut_changed {
            let finalized = self.hotkeys.publish(expected).map_err(Error::Hotkeys)?;
            if !matches!(
                finalized,
                HotkeyCompletion::PublishedFixture { changed: false, .. }
            ) {
                self.halt(Readback::SyntheticHandoff);
                return Err(Error::NeedsIndependentReadback);
            }
            self.discard_attempt()?;
            self.last = Some(Completion::Unchanged { revision: expected });
            return Ok(None);
        }

        let identity = Arc::new(());
        self.attempt.as_mut().expect("verified attempt").pending = Some(Arc::clone(&identity));
        Ok(Some(PersistIntent {
            identity,
            desired: DesiredSettings {
                compare_revision: expected,
                appearance,
                shortcuts,
            },
        }))
    }

    /// Inject an observed compare-and-swap outcome. There is no durable store in this fixture.
    pub fn acknowledge_persist(
        &mut self,
        intent: &PersistIntent,
        outcome: InjectedPersistOutcome,
    ) -> Result<(), Error> {
        self.ensure_open()?;
        let pending = self
            .attempt
            .as_ref()
            .and_then(|a| a.pending.as_ref())
            .ok_or(Error::WrongIntent)?;
        if !Arc::ptr_eq(pending, &intent.identity) {
            return Err(Error::WrongIntent);
        }
        let expected = intent.desired.compare_revision;
        match outcome {
            InjectedPersistOutcome::Unknown => {
                self.halt(Readback::Persistence);
                Ok(())
            }
            InjectedPersistOutcome::RejectedStale(observed) if observed != expected => {
                self.attempt.as_mut().expect("matching intent").pending = None;
                Err(self.reject_stale(observed))
            }
            InjectedPersistOutcome::AcceptedAt(observed) if observed == expected => {
                self.publish_fixture(expected)
            }
            _ => {
                self.halt(Readback::Persistence);
                Err(Error::InconsistentCasObservation)
            }
        }
    }

    pub fn cancel(&mut self) -> Result<(), Error> {
        self.ensure_open()?;
        let attempt = self.attempt.as_mut().ok_or(Error::NoAttempt)?;
        if attempt.pending.is_some() {
            // The intent may already have reached its fixture sink. Await a known answer.
            attempt.cancellation_requested = true;
            return Ok(());
        }
        self.hotkeys.cancel().map_err(Error::Hotkeys)?;
        self.observe_hotkey_terminal()
    }

    fn reject_stale(&mut self, observed: u64) -> Error {
        match self.hotkeys.publish(observed) {
            Err(HotkeyError::StaleSettings { expected, observed }) => {
                if let Err(error) = self.observe_hotkey_terminal() {
                    return error;
                }
                Error::StaleCas { expected, observed }
            }
            _ => {
                self.halt(Readback::SyntheticHandoff);
                Error::NeedsIndependentReadback
            }
        }
    }

    fn publish_fixture(&mut self, expected: u64) -> Result<(), Error> {
        // The facade owns these two fixtures and fences publication with exclusive borrowing.
        // If a predecessor invariant unexpectedly fails after an Accepted outcome, do not claim recovery.
        if self.settings.revision() != expected
            || self.hotkeys.progress() != Progress::AwaitingPublish
        {
            self.halt(Readback::SyntheticHandoff);
            return Err(Error::NeedsIndependentReadback);
        }
        let mut attempt = self.attempt.take().expect("matching intent");
        let applied = match self.settings.apply(&mut attempt.draft.proposed) {
            Ok(applied) => applied,
            Err(error) => {
                self.halt(Readback::SyntheticHandoff);
                return Err(Error::Settings(error));
            }
        };
        if !applied.changed {
            self.halt(Readback::SyntheticHandoff);
            return Err(Error::NeedsIndependentReadback);
        }
        let finalized = self.hotkeys.publish(expected);
        if !matches!(finalized, Ok(HotkeyCompletion::PublishedFixture { .. })) {
            self.halt(Readback::SyntheticHandoff);
            return Err(Error::NeedsIndependentReadback);
        }
        self.last = Some(Completion::AppliedFixture {
            revision: applied.revision,
            hotkey_generation: self.hotkeys.generation(),
            cancellation_too_late: attempt.cancellation_requested,
        });
        Ok(())
    }

    fn observe_hotkey_terminal(&mut self) -> Result<(), Error> {
        match self.hotkeys.completion() {
            Some(HotkeyCompletion::RevertedFixture { reason }) => {
                self.discard_attempt()?;
                self.last = Some(Completion::RevertedFixture { reason });
            }
            Some(HotkeyCompletion::NeedsIndependentReadback { direction, .. }) => {
                self.halt(Readback::Hotkey(direction));
            }
            _ => (),
        }
        Ok(())
    }

    fn discard_attempt(&mut self) -> Result<(), Error> {
        if let Some(mut attempt) = self.attempt.take() {
            if let Err(error) = self.settings.cancel(&mut attempt.draft.proposed) {
                self.halt(Readback::SyntheticHandoff);
                return Err(Error::Settings(error));
            }
        }
        Ok(())
    }

    fn halt(&mut self, side: Readback) {
        self.attempt = None;
        self.last = Some(Completion::NeedsIndependentReadback(side));
    }

    fn ensure_open(&self) -> Result<(), Error> {
        if matches!(self.last, Some(Completion::NeedsIndependentReadback(_))) {
            Err(Error::NeedsIndependentReadback)
        } else {
            Ok(())
        }
    }
}
