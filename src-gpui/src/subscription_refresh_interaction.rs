// SPDX-License-Identifier: GPL-3.0-only
//! Actual refresh-control state for the owned preview. The installed control
//! never invokes a process, connection, settings path, or profile reader.
use super::subscription_readback::{
    Readback,
    state::{Outcome, Owner, PageModel, ReadFailed, ReadbackSession, Rejected, Ticket},
};

// The seed came from the previous production AppStorage synthetic fixture.
// NEXT is the closed replay encoding of the second, already validated fixture
// in OWNED-REFRESH-PROOF: same fixed rows/reordered, quota failed on row 2.
// These bytes contain no storage identifiers, clocks, input strings, or URLs.
const SEED: &str = include_str!("owned_subscription_readback.hex");
const NEXT: &str = "53524231000201010101000000020002020100000001";

// These two source rows are witnessed by the existing isolated AppStorage
// replay, not inferred from a label, flag, position, or mutable status.
// The pairing lives only beside these exact embedded bytes; SRB1 still
// has no identity fields and an unwitnessed readback cannot use these slots.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FixtureRow {
    FirstSeed,
    SecondSeed,
}

impl FixtureRow {
    fn display_alias(self) -> &'static str {
        match self {
            Self::FirstSeed => "隔离订阅 1",
            Self::SecondSeed => "隔离订阅 2",
        }
    }
}

/// Opaque in-window browse target for these two witnessed fixtures only.
#[derive(Clone, Copy)]
pub(crate) struct BrowseTarget(FixtureRow);

impl BrowseTarget {
    pub(crate) fn widget_key(self) -> &'static str {
        match self.0 {
            FixtureRow::FirstSeed => "owned-subscription-row-first",
            FixtureRow::SecondSeed => "owned-subscription-row-second",
        }
    }
}

#[derive(Clone, Copy)]
enum ReplaySnapshot {
    Seed,
    Reordered,
}

impl ReplaySnapshot {
    fn encoded(self) -> &'static str {
        match self {
            Self::Seed => SEED,
            Self::Reordered => NEXT,
        }
    }

    fn row_lineage(self, page: &PageModel) -> Option<[FixtureRow; 2]> {
        use FixtureRow::{FirstSeed, SecondSeed};
        let rows = match self {
            Self::Seed => [FirstSeed, SecondSeed],
            Self::Reordered => [SecondSeed, FirstSeed],
        };
        (page.rows.len() == rows.len()).then_some(rows)
    }
}

#[derive(Clone, Copy)]
enum Planned {
    Snapshot(ReplaySnapshot),
    Unavailable,
}

const CYCLE: [Planned; 3] = [
    Planned::Snapshot(ReplaySnapshot::Reordered),
    Planned::Unavailable,
    Planned::Snapshot(ReplaySnapshot::Seed),
];

pub(crate) struct Pending {
    owner: Owner,
    ticket: Ticket,
    payload: Planned,
}

pub(crate) struct Interaction {
    owner: Owner,
    session: ReadbackSession,
    next: usize,
    selected: Option<usize>,
    fixture_rows: Option<[FixtureRow; 2]>,
    reversed: bool,
}

pub(super) struct Display {
    pub(super) page: PageModel,
    pub(super) selected: Option<usize>,
}

impl Interaction {
    pub(crate) fn new() -> Self {
        let owner = Owner::new();
        let seed = ReplaySnapshot::Seed;
        let session = ReadbackSession::seeded(owner.clone(), Readback::decode(seed.encoded()));
        let page = session.page_model();
        Self {
            owner,
            session,
            next: 0,
            selected: Self::initial_selection(&page),
            reversed: false,
            fixture_rows: seed.row_lineage(&page),
        }
    }

    fn initial_selection(page: &PageModel) -> Option<usize> {
        page.rows
            .iter()
            .position(|row| row.active)
            .or_else(|| (!page.rows.is_empty()).then_some(0))
    }

    /// The actual GPUI click issues a ticket and hands this one closed payload
    /// to its frame callback; there is no filesystem or executor to start.
    pub(crate) fn request(&mut self) -> Result<Pending, Rejected> {
        let ticket = self.session.begin()?;
        let payload = CYCLE[self.next];
        self.next = (self.next + 1) % CYCLE.len();
        Ok(Pending {
            owner: self.owner.clone(),
            ticket,
            payload,
        })
    }

    pub(crate) fn finish(&mut self, pending: Pending) -> Result<Outcome, Rejected> {
        let Pending {
            owner,
            ticket,
            payload,
        } = pending;
        // Reject alien/stale requests before even decoding closed data. Accept
        // still checks its own owner/generation in case of other call sites.
        self.session.ensure_pending(&ticket)?;
        let previous_selection = self
            .fixture_rows
            .zip(self.selected)
            .and_then(|(rows, index)| rows.get(index).copied());
        let result = owner.capture(&ticket, || match payload {
            Planned::Snapshot(snapshot) => {
                Readback::decode(snapshot.encoded()).map_err(|_| ReadFailed::Unavailable)
            }
            Planned::Unavailable => Err(ReadFailed::Unavailable),
        })?;
        let outcome = self.session.accept(result)?;
        if outcome == Outcome::Refreshed {
            let page = self.session.page_model();
            self.reversed = false;
            self.fixture_rows = match payload {
                Planned::Snapshot(snapshot) => snapshot.row_lineage(&page),
                Planned::Unavailable => None,
            };
            self.selected = self
                .fixture_rows
                .zip(previous_selection)
                .and_then(|(rows, selected)| rows.iter().position(|row| *row == selected))
                .or_else(|| Self::initial_selection(&page));
        }
        Ok(outcome)
    }

    pub(crate) fn browse_target(&self, index: usize) -> Option<BrowseTarget> {
        Some(BrowseTarget(*self.fixture_rows.as_ref()?.get(index)?))
    }

    pub(super) fn browse_index(&self, target: BrowseTarget) -> Option<usize> {
        self.fixture_rows
            .as_ref()?
            .iter()
            .position(|row| *row == target.0)
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        if self.selected == Some(index) || index >= self.session.page_model().rows.len() {
            return false;
        }
        self.selected = Some(index);
        true
    }

    pub(crate) fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    pub(crate) fn message(&self) -> &'static str {
        self.session.page_model().message
    }

    pub(crate) fn row_count(&self) -> usize {
        self.session.page_model().rows.len()
    }

    pub(crate) fn step(&mut self, delta: isize) -> bool {
        self.selected
            .and_then(|index| index.checked_add_signed(delta))
            .is_some_and(|next| self.select(next))
    }

    // Only the two closed replay witnesses may exchange display positions.
    // A successful new snapshot replaces this temporary projection.
    pub(crate) fn swap_rows(&mut self) -> bool {
        let Some(rows) = &mut self.fixture_rows else {
            return false;
        };
        rows.swap(0, 1);
        self.reversed = !self.reversed;
        self.selected = self.selected.map(|i| 1 - i);
        true
    }

    pub(crate) fn move_selected(&mut self, delta: isize) -> bool {
        matches!((self.selected, delta), (Some(0), 1) | (Some(1), -1)) && self.swap_rows()
    }

    pub(super) fn view(&self) -> Display {
        let mut page = self.session.page_model();
        if self.reversed {
            page.rows.reverse();
        }
        // Only the separately witnessed, exact fixture pairing confers a
        // stable display alias. Anonymous SRB1 rows keep positional labels.
        if let Some(witnesses) = &self.fixture_rows
            && witnesses.len() == page.rows.len()
        {
            for (row, witness) in page.rows.iter_mut().zip(witnesses) {
                row.name = witness.display_alias().to_owned();
            }
        }
        Display {
            page,
            selected: self.selected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Element;
    #[test]
    fn temporary_sort_preserves_browse_and_active_witness_across_refresh() {
        let mut view = Interaction::new();
        view.select(0);
        let target = view.browse_target(0).unwrap();
        for _ in 0..3 {
            assert!(view.swap_rows());
            assert_eq!(view.browse_index(target), Some(1));
            assert_eq!(view.view().selected, Some(1));
            assert!(view.view().page.rows[0].active);
            assert!(view.move_selected(-1));
            assert_eq!(view.view().selected, Some(0));
            assert!(!view.view().page.rows[0].active);
        }
        view.swap_rows();
        let ticket = view.request().unwrap();
        view.finish(ticket).unwrap();
        assert_eq!(view.view().selected, view.browse_index(target));
        assert_eq!(view.view().page.rows[0].name, "隔离订阅 2");
        assert!(view.view().page.rows[0].active);
    }

    #[test]
    fn anonymous_srb1_rows_remain_positional_without_an_externally_witnessed_identity() {
        // Even identical bytes carry only display status, not a witness.
        // A replay's separately checked lineage is not serialized into SRB1.
        let known = Interaction::new();
        let old_target = known.browse_target(0).unwrap();
        let bytes = ReplaySnapshot::Reordered.encoded();
        let plain = Readback::decode(bytes).unwrap();
        assert_eq!(plain.encode(), bytes);
        let owner = Owner::new();
        let session = ReadbackSession::seeded(owner.clone(), Ok(plain));
        let mut anonymous = Interaction {
            owner,
            session,
            next: 0,
            selected: None,
            reversed: false,
            fixture_rows: None,
        };
        assert!(!anonymous.swap_rows());
        assert!(anonymous.browse_target(0).is_none());
        assert!(anonymous.browse_index(old_target).is_none());
        let shown = anonymous.view();
        assert_eq!(shown.page.rows.len(), 2);
        assert_eq!(shown.page.rows[0].name, "隔离订阅 1");
        assert_eq!(shown.page.rows[1].name, "隔离订阅 2");
        assert!(shown.page.rows[0].active);
        for compact in [false, true] {
            let row = anonymous.view().page.rows.remove(0);
            let element = super::super::render_owned_row(
                &crate::theme::Theme::Light.colors(),
                compact,
                row,
                false,
                anonymous.browse_target(0),
            );
            let mut node = Default::default();
            assert_eq!(element.a11y_role(), Some(gpui::Role::Group));
            element.write_a11y_info(&mut node);
            assert!(node.label().unwrap().starts_with("隔离订阅 1 · 已选用"));
            assert!(!node.supports_action(gpui::AccessibleAction::Click));
        }
    }

    #[test]
    fn actual_control_commands_refresh_and_keep_selected_and_last_good_on_failure() {
        let mut view = Interaction::new();
        let seed = view.view();
        assert_eq!(seed.selected, Some(1));
        assert!(seed.page.rows[1].active);
        // Same click/keyboard-select model that the existing GPUI list calls.
        let first = view.request().unwrap();
        assert_eq!(view.view().page.rows, seed.page.rows);
        assert!(view.view().page.message.contains("正在隔离读回"));
        assert_eq!(view.finish(first), Ok(Outcome::Refreshed));
        let updated = view.view();
        assert_eq!(updated.selected, Some(0));
        assert!(updated.page.rows[0].active);
        assert_eq!(updated.page.rows[0].detail, "2 个版本 · 用量已确认");
        assert_eq!(updated.page.rows[1].detail, "1 个版本 · 用量检查失败");
        assert!(view.step(1));
        assert!(!view.select(3));
        assert!(!view.step(1));
        let failure = view.request().unwrap();
        assert_eq!(view.finish(failure), Ok(Outcome::FailedPreviousRetained));
        let after = view.view();
        assert_eq!(after.selected, Some(1));
        assert!(after.page.rows[0].active); // not the browsing selection
        assert_eq!(after.page.rows, updated.page.rows);
        assert_eq!(after.page.message, "隔离读回失败 · 保留上次已确认列表");
        let retry = view.request().unwrap();
        assert_eq!(view.finish(retry), Ok(Outcome::Refreshed));
        assert_eq!(view.view().page.rows, seed.page.rows);
    }

    #[test]
    fn readback_reorder_keeps_the_browsed_inactive_fixture_not_the_active_position() {
        let mut view = Interaction::new();
        assert_eq!(view.view().selected, Some(1));
        assert!(view.view().page.rows[1].active);

        let pending = view.request().unwrap();
        // User navigates after issuing the frame request, before its receipt.
        assert!(view.step(-1));
        assert_eq!(view.view().selected, Some(0));
        assert!(!view.view().page.rows[0].active);
        assert_eq!(view.finish(pending), Ok(Outcome::Refreshed));
        let reordered = view.view();
        assert_eq!(
            reordered.selected,
            Some(1),
            "inactive fixture moved to index 1"
        );
        assert!(reordered.page.rows[0].active);
        assert!(!reordered.page.rows[1].active);
        assert_eq!(reordered.page.rows[1].detail, "1 个版本 · 用量检查失败");

        let failure = view.request().unwrap();
        assert_eq!(view.finish(failure), Ok(Outcome::FailedPreviousRetained));
        assert_eq!(view.view().selected, Some(1));
        let restore_order = view.request().unwrap();
        assert_eq!(view.finish(restore_order), Ok(Outcome::Refreshed));
        let returned = view.view();
        assert_eq!(returned.selected, Some(0));
        assert!(returned.page.rows[1].active);
        assert!(!returned.page.rows[0].active);
        assert_eq!(returned.page.rows[0].detail, "1 个版本 · 用量已确认");
    }

    #[test]
    fn late_success_cannot_replace_the_latest_rows_or_the_next_selection_mapping() {
        let mut view = Interaction::new();
        let stale_reorder = view.request().unwrap();
        let stale_failure = view.request().unwrap();
        let latest_seed = view.request().unwrap();
        assert!(view.select(0));
        assert_eq!(view.finish(latest_seed), Ok(Outcome::Refreshed));
        let latest = view.view();
        assert_eq!(latest.selected, Some(0));
        assert!(latest.page.rows[1].active);

        for stale in [stale_reorder, stale_failure] {
            assert_eq!(view.finish(stale), Err(Rejected::StaleOrAlreadyApplied));
            assert_eq!(view.view().page, latest.page);
            assert_eq!(view.view().selected, latest.selected);
        }

        let fresh_reorder = view.request().unwrap();
        assert_eq!(view.finish(fresh_reorder), Ok(Outcome::Refreshed));
        let reordered = view.view();
        assert_eq!(reordered.selected, Some(1));
        assert!(reordered.page.rows[0].active);
        assert!(!reordered.page.rows[1].active);
    }

    #[test]
    fn out_of_order_or_alien_frame_cannot_relabel_rows_or_selection() {
        let mut view = Interaction::new();
        assert!(view.select(0));
        let initial = view.view();
        let aged = view.request().unwrap();
        let newest = view.request().unwrap();
        let mut visitor = Interaction::new();
        let _ = visitor.request().unwrap();
        let foreign_same_generation = visitor.request().unwrap();
        assert_eq!(
            view.finish(foreign_same_generation),
            Err(Rejected::WrongOwner)
        );
        assert_eq!(view.finish(aged), Err(Rejected::StaleOrAlreadyApplied));
        let pending = view.view();
        assert_eq!(pending.selected, initial.selected);
        assert_eq!(pending.page.rows, initial.page.rows);
        assert!(pending.page.message.starts_with("正在隔离读回"));
        assert_eq!(view.finish(newest), Ok(Outcome::FailedPreviousRetained));
        assert_eq!(view.view().page.rows, initial.page.rows);
        assert_eq!(view.view().selected, initial.selected);
    }
}
