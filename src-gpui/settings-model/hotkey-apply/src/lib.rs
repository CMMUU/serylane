// SPDX-License-Identifier: GPL-3.0-only
//! Test-only hotkey effect sequencing. No global-shortcut adapter or OS operations.
#![forbid(unsafe_code)]

use serylane_hotkey_data_preview::{Action, Binding, ResolvedChord, StaticPreview, Target};
use std::collections::VecDeque;
use std::sync::Arc;

const COUNT: usize = Action::ALL.len();

fn position(action: Action) -> usize {
    Action::ALL
        .iter()
        .position(|candidate| *candidate == action)
        .expect("pinned finite hotkey action set")
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Table([Option<Binding>; COUNT]);

impl Table {
    fn from_preview(preview: &StaticPreview) -> Self {
        let mut slots = [None; COUNT];
        for binding in preview.bindings().iter().copied() {
            slots[position(binding.action())] = Some(binding);
        }
        Self(slots)
    }

    fn effects(self, proposed: Self) -> VecDeque<Effect> {
        let mut remove = VecDeque::new();
        let mut add = Vec::new();
        for (old, next) in self.0.into_iter().zip(proposed.0) {
            if old.map(Binding::resolved) == next.map(Binding::resolved) {
                continue;
            }
            if let Some(binding) = old {
                remove.push_back(Effect::new(Kind::Unregister, binding));
            }
            if let Some(binding) = next {
                add.push(Effect::new(Kind::Register, binding));
            }
        }
        // Release all changed ownership before allocating any of the new ownership.
        remove.extend(add);
        remove
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Unregister,
    Register,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    pub kind: Kind,
    pub action: Action,
    pub chord: ResolvedChord,
}

impl Effect {
    fn new(kind: Kind, binding: Binding) -> Self {
        Self {
            kind,
            action: binding.action(),
            chord: binding.resolved(),
        }
    }

    fn inverse(self) -> Self {
        let kind = match self.kind {
            Kind::Unregister => Kind::Register,
            Kind::Register => Kind::Unregister,
        };
        Self { kind, ..self }
    }
}

/// Opaque one-operation identity. Replayed or unrelated acknowledgments cannot advance a model.
pub struct Command {
    id: Arc<()>,
    effect: Effect,
}

impl Command {
    pub const fn effect(&self) -> Effect {
        self.effect
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InjectedOutcome {
    ConfirmedApplied,
    RejectedWithoutMutation,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Rollback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Idle,
    Forward,
    RollingBack,
    AwaitingOutcome(Direction),
    AwaitingPublish,
    NeedsIndependentReadback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RollbackReason {
    Cancelled,
    Rejected(Effect),
    StaleSettings { expected: u64, observed: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    PublishedFixture {
        generation: u64,
        changed: bool,
    },
    RevertedFixture {
        reason: RollbackReason,
    },
    NeedsIndependentReadback {
        direction: Direction,
        effect: Effect,
        outcome: InjectedOutcome,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    WrongTarget,
    MissingExistingBinding(Action),
    ForeignDraft,
    Busy,
    StaleGeneration { expected: u64, observed: u64 },
    StaleSettings { expected: u64, observed: u64 },
    Exhausted,
    NeedsIndependentReadback,
    NoAttempt,
    UnexpectedAcknowledgment,
    NotReadyToPublish,
}

pub struct Draft {
    owner: Arc<()>,
    generation: u64,
    settings_revision: u64,
    proposed: Table,
}

#[derive(Clone, Copy)]
enum Mode {
    Forward,
    Undo(RollbackReason),
}

impl Mode {
    const fn direction(self) -> Direction {
        match self {
            Self::Forward => Direction::Forward,
            Self::Undo(_) => Direction::Rollback,
        }
    }
}

struct Pending {
    id: Arc<()>,
    effect: Effect,
}

struct Attempt {
    proposed: Table,
    next_generation: u64,
    settings_revision: u64,
    forward: VecDeque<Effect>,
    inverses: Vec<Effect>,
    pending: Option<Pending>,
    mode: Mode,
    cancelled: bool,
}

pub struct HotkeyModel {
    owner: Arc<()>,
    target: Target,
    committed: Table,
    generation: u64,
    running: Option<Attempt>,
    last: Option<Completion>,
}

impl HotkeyModel {
    /// Baseline is a caller-provided fixture assumption, not OS registration or readback.
    pub fn from_fixture(baseline: &StaticPreview) -> Self {
        Self {
            owner: Arc::new(()),
            target: baseline.target(),
            committed: Table::from_preview(baseline),
            generation: 0,
            running: None,
            last: None,
        }
    }

    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns only previously published fixture data, not a claim about live registrations.
    pub fn committed_binding(&self, action: Action) -> Option<Binding> {
        self.committed.0[position(action)]
    }

    pub const fn completion(&self) -> Option<Completion> {
        self.last
    }

    pub fn progress(&self) -> Progress {
        if self.needs_readback() {
            return Progress::NeedsIndependentReadback;
        }
        let Some(attempt) = &self.running else {
            return Progress::Idle;
        };
        if attempt.pending.is_some() {
            return Progress::AwaitingOutcome(attempt.mode.direction());
        }
        match attempt.mode {
            Mode::Forward if attempt.forward.is_empty() => Progress::AwaitingPublish,
            Mode::Forward => Progress::Forward,
            Mode::Undo(_) => Progress::RollingBack,
        }
    }

    pub fn draft(&self, candidate: &StaticPreview, settings_revision: u64) -> Result<Draft, Error> {
        self.ensure_available()?;
        if candidate.target() != self.target {
            return Err(Error::WrongTarget);
        }
        let proposed = Table::from_preview(candidate);
        for (index, action) in Action::ALL.into_iter().enumerate() {
            if self.committed.0[index].is_some() && proposed.0[index].is_none() {
                return Err(Error::MissingExistingBinding(action));
            }
        }
        Ok(Draft {
            owner: Arc::clone(&self.owner),
            generation: self.generation,
            settings_revision,
            proposed,
        })
    }

    pub fn start(&mut self, draft: Draft, live_settings_revision: u64) -> Result<(), Error> {
        self.ensure_available()?;
        if self.running.is_some() {
            return Err(Error::Busy);
        }
        if !Arc::ptr_eq(&draft.owner, &self.owner) {
            return Err(Error::ForeignDraft);
        }
        if self.generation != draft.generation {
            return Err(Error::StaleGeneration {
                expected: draft.generation,
                observed: self.generation,
            });
        }
        if live_settings_revision != draft.settings_revision {
            return Err(Error::StaleSettings {
                expected: draft.settings_revision,
                observed: live_settings_revision,
            });
        }
        let next_generation = if self.committed == draft.proposed {
            self.generation
        } else {
            self.generation.checked_add(1).ok_or(Error::Exhausted)?
        };
        self.last = None;
        self.running = Some(Attempt {
            proposed: draft.proposed,
            next_generation,
            settings_revision: draft.settings_revision,
            forward: self.committed.effects(draft.proposed),
            inverses: Vec::new(),
            pending: None,
            mode: Mode::Forward,
            cancelled: false,
        });
        Ok(())
    }

    /// Emit one inert command. Until it has a matching acknowledgment no other command exists.
    pub fn issue(&mut self) -> Option<Command> {
        let running = self.running.as_mut()?;
        if running.pending.is_some() {
            return None;
        }
        let effect = match running.mode {
            Mode::Forward => running.forward.pop_front()?,
            Mode::Undo(_) => running.inverses.pop()?,
        };
        let id = Arc::new(());
        running.pending = Some(Pending {
            id: Arc::clone(&id),
            effect,
        });
        Some(Command { id, effect })
    }

    pub fn acknowledge(
        &mut self,
        command: &Command,
        outcome: InjectedOutcome,
    ) -> Result<(), Error> {
        self.ensure_available()?;
        let expected = self
            .running
            .as_ref()
            .and_then(|run| run.pending.as_ref())
            .ok_or(Error::UnexpectedAcknowledgment)?;
        if !Arc::ptr_eq(&expected.id, &command.id) {
            return Err(Error::UnexpectedAcknowledgment);
        }
        let mut attempt = self.running.take().expect("pending attempt");
        let effect = attempt.pending.take().expect("pending effect").effect;
        match (attempt.mode, outcome) {
            (_, InjectedOutcome::Unknown)
            | (Mode::Undo(_), InjectedOutcome::RejectedWithoutMutation) => {
                self.last = Some(Completion::NeedsIndependentReadback {
                    direction: attempt.mode.direction(),
                    effect,
                    outcome,
                });
                return Ok(());
            }
            (Mode::Forward, InjectedOutcome::ConfirmedApplied) => {
                attempt.inverses.push(effect.inverse());
            }
            (Mode::Forward, InjectedOutcome::RejectedWithoutMutation) => {
                attempt.mode = Mode::Undo(if attempt.cancelled {
                    RollbackReason::Cancelled
                } else {
                    RollbackReason::Rejected(effect)
                });
            }
            (Mode::Undo(_), InjectedOutcome::ConfirmedApplied) => (),
        }
        self.settle(attempt);
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), Error> {
        self.ensure_available()?;
        let mut attempt = self.running.take().ok_or(Error::NoAttempt)?;
        attempt.cancelled = true;
        self.settle(attempt);
        Ok(())
    }

    /// A final fixture-only generation check. No real settings are written.
    pub fn publish(&mut self, live_settings_revision: u64) -> Result<Completion, Error> {
        self.ensure_available()?;
        if self.progress() != Progress::AwaitingPublish {
            return Err(Error::NotReadyToPublish);
        }
        let mut attempt = self.running.take().expect("awaiting publish");
        if live_settings_revision != attempt.settings_revision {
            let expected = attempt.settings_revision;
            attempt.mode = Mode::Undo(RollbackReason::StaleSettings {
                expected,
                observed: live_settings_revision,
            });
            self.settle(attempt);
            return Err(Error::StaleSettings {
                expected,
                observed: live_settings_revision,
            });
        }
        let changed = self.committed != attempt.proposed;
        self.committed = attempt.proposed;
        self.generation = attempt.next_generation;
        let completion = Completion::PublishedFixture {
            generation: self.generation,
            changed,
        };
        self.last = Some(completion);
        Ok(completion)
    }

    fn settle(&mut self, mut attempt: Attempt) {
        if attempt.pending.is_none() {
            if attempt.cancelled && matches!(attempt.mode, Mode::Forward) {
                attempt.mode = Mode::Undo(RollbackReason::Cancelled);
            }
            if let Mode::Undo(reason) = attempt.mode {
                if attempt.inverses.is_empty() {
                    self.last = Some(Completion::RevertedFixture { reason });
                    return;
                }
            }
        }
        self.running = Some(attempt);
    }

    fn needs_readback(&self) -> bool {
        matches!(self.last, Some(Completion::NeedsIndependentReadback { .. }))
    }

    fn ensure_available(&self) -> Result<(), Error> {
        if self.needs_readback() {
            Err(Error::NeedsIndependentReadback)
        } else {
            Ok(())
        }
    }
}
