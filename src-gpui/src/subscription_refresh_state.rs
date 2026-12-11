// SPDX-License-Identifier: GPL-3.0-only
//! Pure view state. This module does not know about files, AppStorage, IPC,
//! windows, traffic, clocks, or any production data source.
#![forbid(unsafe_code)]

use super::{BadReadback, Readback};
use std::sync::Arc;

/// In-process scope identity; not visible in, or recoverable from, the DTO.
#[derive(Clone)]
pub(crate) struct Owner(Arc<()>);

impl Owner {
    pub(crate) fn new() -> Self {
        Self(Arc::new(()))
    }

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The owned test reader must check its authority before its closure runs.
    /// Only that separate test reader can call the actual storage reader.
    pub(crate) fn capture(
        &self,
        ticket: &Ticket,
        read: impl FnOnce() -> Result<Readback, ReadFailed>,
    ) -> Result<Completion, Rejected> {
        if !self.same(&ticket.owner) {
            return Err(Rejected::WrongOwner);
        }
        Ok(Completion {
            owner: self.clone(),
            generation: ticket.generation,
            result: read(),
        })
    }
}

pub(crate) struct Ticket {
    owner: Owner,
    generation: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ReadFailed {
    Unavailable,
}

pub(crate) struct Completion {
    owner: Owner,
    generation: u64,
    result: Result<Readback, ReadFailed>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Rejected {
    WrongOwner,
    StaleOrAlreadyApplied,
    GenerationExhausted,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Outcome {
    Refreshed,
    FailedPreviousRetained,
    FailedNoSnapshot,
}

#[derive(Clone, Copy)]
enum Phase {
    NotLoaded,
    Refreshing,
    Ready,
    Failed,
}

pub(crate) struct ReadbackSession {
    owner: Owner,
    generation: u64,
    pending: Option<u64>,
    snapshot: Option<Readback>,
    phase: Phase,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct PageRow {
    pub(crate) name: String,
    pub(crate) active: bool,
    pub(crate) headline: String,
    pub(crate) detail: String,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct PageModel {
    pub(crate) rows: Vec<PageRow>,
    pub(crate) message: &'static str,
}

impl ReadbackSession {
    pub(crate) fn new(owner: Owner) -> Self {
        Self {
            owner,
            generation: 0,
            pending: None,
            snapshot: None,
            phase: Phase::NotLoaded,
        }
    }

    // Give the embedded synthetic source and the visible state the same
    // non-serializable owner for the lifetime of this preview.
    pub(crate) fn seeded(owner: Owner, value: Result<Readback, BadReadback>) -> Self {
        let mut result = Self::new(owner);
        match value {
            Ok(snapshot) => {
                result.snapshot = Some(snapshot);
                result.phase = Phase::Ready;
            }
            Err(_) => result.phase = Phase::Failed,
        }
        result
    }

    pub(crate) fn begin(&mut self) -> Result<Ticket, Rejected> {
        let next = self
            .generation
            .checked_add(1)
            .ok_or(Rejected::GenerationExhausted)?;
        self.generation = next;
        self.pending = Some(next);
        self.phase = Phase::Refreshing;
        Ok(Ticket {
            owner: self.owner.clone(),
            generation: next,
        })
    }

    pub(crate) fn ensure_pending(&self, ticket: &Ticket) -> Result<(), Rejected> {
        if !self.owner.same(&ticket.owner) {
            return Err(Rejected::WrongOwner);
        }
        if self.pending != Some(ticket.generation) {
            return Err(Rejected::StaleOrAlreadyApplied);
        }
        Ok(())
    }

    pub(crate) fn accept(&mut self, completion: Completion) -> Result<Outcome, Rejected> {
        if !self.owner.same(&completion.owner) {
            return Err(Rejected::WrongOwner);
        }
        if self.pending != Some(completion.generation) {
            return Err(Rejected::StaleOrAlreadyApplied);
        }
        self.pending = None;
        Ok(match completion.result {
            Ok(snapshot) => {
                self.snapshot = Some(snapshot);
                self.phase = Phase::Ready;
                Outcome::Refreshed
            }
            Err(_) => {
                self.phase = Phase::Failed;
                if self.snapshot.is_some() {
                    Outcome::FailedPreviousRetained
                } else {
                    Outcome::FailedNoSnapshot
                }
            }
        })
    }

    /// Both compact and wide renderers use this exact same data. A retained
    /// list after failure is deliberately not marked as a fresh result.
    pub(crate) fn page_model(&self) -> PageModel {
        let rows: Vec<_> = self
            .snapshot
            .iter()
            .flat_map(Readback::rows)
            .map(|(name, row)| PageRow {
                name,
                active: row.active(),
                headline: row.title("隔离读回"),
                detail: row.detail(),
            })
            .collect();
        let message = match (self.phase, self.snapshot.is_some(), rows.is_empty()) {
            (Phase::NotLoaded, _, _) => "隔离读回 · 尚未读取",
            (Phase::Refreshing, true, _) => "正在隔离读回 · 保留上次列表",
            (Phase::Refreshing, false, _) => "正在隔离读回",
            (Phase::Ready, _, true) => "隔离读回 · 暂无订阅",
            (Phase::Ready, _, false) => "隔离读回 · 只读合成订阅",
            (Phase::Failed, true, _) => "隔离读回失败 · 保留上次已确认列表",
            (Phase::Failed, false, _) => "隔离读回不可用；未显示备用样例",
        };
        PageModel { rows, message }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_generation_cannot_wrap_into_an_old_ticket() {
        let owner = Owner::new();
        let mut session = ReadbackSession::new(owner);
        session.generation = u64::MAX;
        let before = session.page_model();
        assert!(matches!(
            session.begin(),
            Err(Rejected::GenerationExhausted)
        ));
        assert_eq!(session.page_model(), before);
    }
}
