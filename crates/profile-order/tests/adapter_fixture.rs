//! Synthetic integration proof only. This is not a GPUI or Tauri adapter.
//!
//! It exercises the port's shared-store boundary: callers hold the membership
//! lock through catalog load + reorder, and reconcile a missing reply by read,
//! never by automatically replaying a potentially committed write.

use serde::{Deserialize, Serialize};
use serylane_profile_order::{
    CatalogRow, Group, MoveRequest, OrderError, Placement, ProfileOrderStore, Receipt, Uuid,
    ORDER_FILE,
};
use std::cell::Cell;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const CATALOG: &str = "synthetic-catalog.json";

type Result<T> = std::result::Result<T, OrderError>;

#[derive(Serialize, Deserialize)]
struct WireRow {
    id: Uuid,
    group: Group,
    created: (i64, u32),
}

struct SyntheticAdapter {
    root: PathBuf,
    order: ProfileOrderStore,
    submitted_moves: Cell<usize>,
}

struct MoveIntent {
    request: MoveRequest,
    desired_visible: Vec<Uuid>,
}

#[derive(Debug, Eq, PartialEq)]
enum ObservedOrder {
    VerifiedDesiredOrder,
    NeedsReview(Vec<Uuid>),
}

impl SyntheticAdapter {
    fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            root: root.to_owned(),
            order: ProfileOrderStore::open(root)?,
            submitted_moves: Cell::new(0),
        })
    }

    fn read_catalog(&self) -> Result<Vec<CatalogRow>> {
        let bytes = fs::read(self.root.join(CATALOG))?;
        let rows: Vec<WireRow> = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        Ok(rows
            .into_iter()
            .map(|wire| CatalogRow { id: wire.id, group: wire.group, created: wire.created })
            .collect())
    }

    fn replace_catalog(&self, fixture: &[WireRow]) -> Result<()> {
        let _guard = self.order.try_lock()?;
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(&mut file, fixture).map_err(io::Error::other)?;
        file.flush()?;
        file.persist(self.root.join(CATALOG)).map_err(|error| error.error)?;
        Ok(())
    }

    fn project(&self, group: Group) -> Result<Vec<Uuid>> {
        let rows = self.read_catalog()?;
        let ordered = self.order.snapshot(&rows)?.ordered_ids;
        Ok(ordered.into_iter().filter(|id| {
            rows.iter().any(|row| row.id == *id && row.group == group)
        }).collect())
    }

    fn plan(
        &self,
        group: Group,
        move_id: Uuid,
        anchor_id: Uuid,
        placement: Placement,
    ) -> Result<MoveIntent> {
        let expected_visible_ids = self.project(group)?;
        let mut desired_visible = expected_visible_ids.clone();
        let source = desired_visible.iter().position(|id| *id == move_id)
            .ok_or(OrderError::InvalidRequest)?;
        if !desired_visible.contains(&anchor_id) {
            return Err(OrderError::InvalidRequest);
        }
        if move_id != anchor_id {
            desired_visible.remove(source);
            let anchor = desired_visible.iter().position(|id| *id == anchor_id)
                .ok_or(OrderError::InvalidRequest)?;
            desired_visible.insert(anchor + (placement == Placement::After) as usize, move_id);
        }
        let request = MoveRequest { move_id, anchor_id, placement, group, expected_visible_ids };
        Ok(MoveIntent { request, desired_visible })
    }

    fn submit(&self, intent: &MoveIntent) -> Result<Receipt> {
        self.submitted_moves.set(self.submitted_moves.get() + 1);
        let mut guard = self.order.try_lock()?;
        let latest = self.read_catalog()?;
        guard.reorder(&latest, &intent.request)
    }

    fn reconcile(&self, intent: &MoveIntent) -> Result<ObservedOrder> {
        let now = self.project(intent.request.group)?;
        if now == intent.desired_visible {
            // Proves the desired order is visible, not which process wrote it.
            Ok(ObservedOrder::VerifiedDesiredOrder)
        } else {
            // Show the actual current order and require a new explicit action.
            Ok(ObservedOrder::NeedsReview(now))
        }
    }
}

fn id(n: u128) -> Uuid { Uuid::from_u128(n) }

fn row(n: u128, group: Group) -> WireRow {
    WireRow { id: id(n), group, created: (n as i64, 0) }
}

fn initial_catalog() -> Vec<WireRow> {
    vec![row(1, Group::Remote), row(2, Group::Local), row(3, Group::Remote), row(4, Group::Remote)]
}

#[test]
fn lost_committed_reply_is_verified_by_reopen_without_another_write() {
    let dir = tempfile::tempdir().unwrap();
    let web_like = SyntheticAdapter::open(dir.path()).unwrap();
    let native_like = SyntheticAdapter::open(dir.path()).unwrap();
    web_like.replace_catalog(&initial_catalog()).unwrap();
    let protected = [
        ("state.json", b"active-profile=3".as_slice()),
        ("openai-selection.json", b"pinned=synthetic-node".as_slice()),
        ("active.yaml", b"synthetic config".as_slice()),
    ];
    for (name, bytes) in protected {
        fs::write(dir.path().join(name), bytes).unwrap();
    }

    let intent = native_like.plan(Group::Remote, id(4), id(1), Placement::Before).unwrap();
    // Simulate transport loss only. Do not retry the actual mutation.
    assert!(native_like.submit(&intent).unwrap().changed);
    let bytes_after_commit = fs::read(dir.path().join(ORDER_FILE)).unwrap();
    drop(native_like);
    let reopened = SyntheticAdapter::open(dir.path()).unwrap();
    assert_eq!(reopened.reconcile(&intent).unwrap(), ObservedOrder::VerifiedDesiredOrder);
    assert_eq!(reopened.submitted_moves.get(), 0);
    assert_eq!(web_like.project(Group::Remote).unwrap(), [4, 1, 3].map(id));
    assert_eq!(web_like.project(Group::Local).unwrap(), [2].map(id));
    assert_eq!(fs::read(dir.path().join(ORDER_FILE)).unwrap(), bytes_after_commit);
    for (name, expected) in protected {
        assert_eq!(fs::read(dir.path().join(name)).unwrap(), expected);
    }
}

#[test]
fn catalog_change_after_planning_rejects_stale_move_and_cannot_recreate_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let web_like = SyntheticAdapter::open(dir.path()).unwrap();
    let native_like = SyntheticAdapter::open(dir.path()).unwrap();
    web_like.replace_catalog(&initial_catalog()).unwrap();
    let intent = native_like.plan(Group::Remote, id(4), id(1), Placement::Before).unwrap();
    // Holding the backend lock makes an adapter mutation reject rather than
    // publishing a membership change in the middle of ordering.
    let guard = native_like.order.try_lock().unwrap();
    assert!(matches!(web_like.replace_catalog(&[]), Err(OrderError::Busy)));
    drop(guard);
    web_like.replace_catalog(&[row(2, Group::Local), row(3, Group::Remote), row(4, Group::Remote)]).unwrap();
    assert!(matches!(native_like.submit(&intent), Err(OrderError::Stale)));
    assert_eq!(native_like.reconcile(&intent).unwrap(), ObservedOrder::NeedsReview(vec![id(3), id(4)]));
    assert_eq!(native_like.submitted_moves.get(), 1);
    assert!(!dir.path().join(ORDER_FILE).exists());
}

#[test]
fn a_newer_order_after_lost_reply_is_not_overwritten_or_claimed_as_success() {
    let dir = tempfile::tempdir().unwrap();
    let web_like = SyntheticAdapter::open(dir.path()).unwrap();
    let native_like = SyntheticAdapter::open(dir.path()).unwrap();
    web_like.replace_catalog(&initial_catalog()).unwrap();
    let pending = native_like.plan(Group::Remote, id(4), id(1), Placement::Before).unwrap();
    let _lost_reply = native_like.submit(&pending).unwrap();
    let competing = web_like.plan(Group::Remote, id(3), id(4), Placement::Before).unwrap();
    assert!(web_like.submit(&competing).unwrap().changed);

    let latest_bytes = fs::read(dir.path().join(ORDER_FILE)).unwrap();
    assert_eq!(native_like.reconcile(&pending).unwrap(), ObservedOrder::NeedsReview(vec![id(3), id(4), id(1)]));
    assert_eq!(native_like.submitted_moves.get(), 1);
    assert_eq!(latest_bytes, fs::read(dir.path().join(ORDER_FILE)).unwrap());
}
