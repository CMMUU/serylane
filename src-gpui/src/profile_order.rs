//! GPUI's current catalog is deliberately synthetic. This adapter cannot
//! discover a Tauri app-data folder or read actual profile records.
use serylane_profile_order::{
    CatalogRow, Durability, Group, MoveRequest, OrderError, Placement, ProfileOrderStore, Uuid,
};
use std::cell::Cell;
use std::fs::{File, OpenOptions, symlink_metadata};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub const FIXTURE_A: Uuid = Uuid::from_u128(1);
pub const FIXTURE_B: Uuid = Uuid::from_u128(2);
pub const FIXTURE_LOCAL: Uuid = Uuid::from_u128(3);

const CATALOG: [CatalogRow; 3] = [
    CatalogRow { id: FIXTURE_A, group: Group::Remote, created: (1, 0) },
    CatalogRow { id: FIXTURE_B, group: Group::Remote, created: (2, 0) },
    CatalogRow { id: FIXTURE_LOCAL, group: Group::Local, created: (3, 0) },
];
const MARKER: &[u8] = b"serylane-gpui-synthetic-order-v1\n";
const ORDER_SAVED: &str = "示例排序已保存。";
const ORDER_SYNC_UNCONFIRMED: &str = "示例顺序已写入，目录同步未确认。";
const ORDER_BOUNDARY: &str = "已到列表边界，本次未更改示例顺序。";
const ORDER_BOUNDARY_SYNC_UNCONFIRMED: &str = "已到列表边界，本次未更改；上次写入的目录同步仍未确认。";

pub(super) const ORDER_PAGE_STEP: usize = 5;

#[derive(Clone, Copy)]
pub enum OrderAction {
    Select(isize),
    Move(isize),
    PageUp,
    PageDown,
    First,
    Last,
}

pub struct FixtureOrder {
    store: Option<ProfileOrderStore>,
    // Drop temporary sessions with the preview. An explicit named synthetic
    // session can be reopened without reading any normal settings directory.
    _temp: Option<tempfile::TempDir>,
    catalog: Vec<CatalogRow>,
    ids: Vec<Uuid>,
    selected: Uuid,
    rows_scroll: gpui::ScrollHandle,
    pending_reveal: Cell<Option<Uuid>>,
    notice: &'static str,
}

impl FixtureOrder {
    fn fallback(catalog: &[CatalogRow]) -> Self {
        Self {
            store: None,
            _temp: None,
            catalog: catalog.to_vec(),
            ids: catalog.iter().map(|row| row.id).collect(),
            selected: FIXTURE_A,
            rows_scroll: gpui::ScrollHandle::new(),
            pending_reveal: Cell::new(Some(FIXTURE_A)),
            notice: "示例排序存储不可用，未更改任何记录。",
        }
    }

    fn from_root(root: &Path, temp: Option<tempfile::TempDir>) -> Self {
        Self::from_catalog(root, temp, &CATALOG)
    }

    fn from_catalog(
        root: &Path,
        temp: Option<tempfile::TempDir>,
        catalog: &[CatalogRow],
    ) -> Self {
        let Ok(store) = ProfileOrderStore::open(root) else {
            return Self::fallback(catalog);
        };
        let mut order = Self {
            store: Some(store),
            _temp: temp,
            notice: "",
            ..Self::fallback(catalog)
        };
        order.refresh();
        order
    }

    #[cfg(test)]
    pub(super) fn from_owned_test_catalog(
        temp: &tempfile::TempDir,
        catalog: &[CatalogRow],
    ) -> Self {
        Self::from_catalog(temp.path(), None, catalog)
    }

    pub fn preview_session() -> Self {
        match std::env::var("SERYLANE_GPUI_FIXTURE_ORDER_SESSION") {
            Ok(session) => match marked_session_root(&std::env::temp_dir(), &session) {
                Ok(root) => Self::from_root(&root, None),
                Err(_) => Self::fallback(&CATALOG),
            },
            Err(std::env::VarError::NotPresent) => {
                let mut builder = tempfile::Builder::new();
                builder.prefix("serylane-gpui-order-");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    builder.permissions(std::fs::Permissions::from_mode(0o700));
                }
                let Ok(temp) = builder.tempdir() else { return Self::fallback(&CATALOG) };
                let root = temp.path().to_path_buf();
                Self::from_root(&root, Some(temp))
            }
            Err(_) => Self::fallback(&CATALOG),
        }
    }

    pub fn ids(&self) -> &[Uuid] { &self.ids }
    pub fn selected(&self) -> Uuid { self.selected }
    pub fn notice(&self) -> &'static str { self.notice }

    pub(super) fn rows_scroll(&self) -> &gpui::ScrollHandle {
        &self.rows_scroll
    }

    pub(super) fn take_pending_reveal(&self) -> Option<Uuid> {
        self.pending_reveal.take()
    }

    fn selected_location(&self) -> (Uuid, Option<usize>) {
        (self.selected, self.ids.iter().position(|id| *id == self.selected))
    }

    fn visible(&self) -> Vec<Uuid> {
        self.ids.iter().copied().filter(|id| *id != FIXTURE_LOCAL).collect()
    }

    fn adjacent(&self, delta: isize) -> Option<(Vec<Uuid>, Uuid)> {
        if delta != 1 && delta != -1 {
            return None;
        }
        let visible = self.visible();
        let index = visible.iter().position(|id| *id == self.selected)?.checked_add_signed(delta)?;
        let anchor = *visible.get(index)?;
        Some((visible, anchor))
    }

    fn refresh(&mut self) {
        if let Some(store) = &self.store {
            match store.snapshot(&self.catalog) {
                Ok(snapshot) => self.ids = snapshot.ordered_ids,
                Err(_) => self.notice = "示例排序记录无法读取，未覆盖原记录。",
            }
        }
    }

    pub fn apply(&mut self, action: OrderAction) {
        let before = self.selected_location();
        match action {
            OrderAction::Select(delta) => {
                if let Some((_, id)) = self.adjacent(delta) {
                    self.selected = id;
                }
            }
            OrderAction::Move(delta) => self.move_selected(delta),
            OrderAction::PageUp | OrderAction::PageDown | OrderAction::First | OrderAction::Last => {
                self.jump_selection(action);
            }
        }
        let after = self.selected_location();
        if after != before && after.1.is_some() {
            // Carry identity, not a row number from the previous layout.
            // Repaints and boundary no-ops must not reset manual scrolling.
            self.pending_reveal.set(Some(after.0));
        }
    }

    fn jump_selection(&mut self, action: OrderAction) {
        let eligible = self.visible();
        let Some(current) = eligible.iter().position(|id| *id == self.selected) else {
            return;
        };
        let last = eligible.len() - 1; // A current eligible row is known to exist.
        let target = match action {
            OrderAction::PageUp => current.saturating_sub(ORDER_PAGE_STEP),
            OrderAction::PageDown => current.saturating_add(ORDER_PAGE_STEP).min(last),
            OrderAction::First => 0,
            OrderAction::Last => last,
            _ => return,
        };
        self.selected = eligible[target];
    }

    fn move_selected(&mut self, delta: isize) {
        if self.store.is_none() {
            return;
        }
        let Some((expected_visible_ids, anchor_id)) = self.adjacent(delta) else {
            if matches!(delta, -1 | 1) {
                // Supersede an earlier successful write, but do not hide an
                // unresolved read, write, busy or durability warning.
                self.notice = match self.notice {
                    "" | ORDER_SAVED => ORDER_BOUNDARY,
                    ORDER_SYNC_UNCONFIRMED => ORDER_BOUNDARY_SYNC_UNCONFIRMED,
                    other => other,
                };
            }
            return;
        };
        self.commit_move(self.selected, anchor_id, delta < 0, expected_visible_ids);
    }

    #[cfg(not(feature = "subscription-owned-readback"))]
    pub fn drop_row(&mut self, id: Uuid, anchor: Uuid, before: bool) {
        let visible = self.visible();
        let Some(a) = visible.iter().position(|x| *x == id) else {
            return;
        };
        let Some(b) = visible.iter().position(|x| *x == anchor) else {
            return;
        };
        let slot = b + usize::from(!before);
        if slot == a || slot == a + 1 {
            return;
        }
        self.commit_move(id, anchor, before, visible);
        self.pending_reveal.set(Some(id));
    }

    fn commit_move(
        &mut self,
        id: Uuid,
        anchor_id: Uuid,
        before: bool,
        expected_visible_ids: Vec<Uuid>,
    ) {
        let Some(store) = &self.store else { return };
        let request = MoveRequest {
            move_id: id,
            anchor_id,
            placement: if before {
                Placement::Before
            } else {
                Placement::After
            },
            group: Group::Remote,
            expected_visible_ids,
        };
        let result = store.try_lock().and_then(|mut locked| locked.reorder(&self.catalog, &request));
        match result {
            Ok(receipt) => {
                self.ids = receipt.ordered_ids;
                self.notice = match receipt.durability {
                    Some(Durability::DirectorySynced) => ORDER_SAVED,
                    Some(Durability::DirectorySyncUnconfirmed) => ORDER_SYNC_UNCONFIRMED,
                    None => "",
                };
            }
            Err(OrderError::Stale) => {
                self.notice = "示例顺序已变化，已重新读取；没有重试旧操作。";
                self.refresh();
            }
            Err(OrderError::Busy) => self.notice = "示例排序正在保存，请稍后重新操作。",
            Err(_) => self.notice = "无法保存示例排序，未覆盖原记录。",
        }
    }
}

fn marked_session_root(parent: &Path, session: &str) -> io::Result<PathBuf> {
    if session.is_empty() || session.len() > 40 ||
        !session.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(io::Error::other("invalid synthetic session name"));
    }
    let root = parent.canonicalize()?.join(format!("serylane-gpui-sort-session-{session}"));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    let created = match builder.create(&root) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
        Err(error) => return Err(error),
    };
    let metadata = symlink_metadata(&root)?;
    if !metadata.is_dir() {
        return Err(io::Error::other("not an isolated fixture directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other("fixture directory is not private"));
        }
    }
    let marker = root.join(".serylane-fixtures-v1");
    if created {
        let mut file = OpenOptions::new().create_new(true).write(true).open(&marker)?;
        file.write_all(MARKER)?;
        file.sync_all()?;
    }
    if !symlink_metadata(&marker)?.is_file() {
        return Err(io::Error::other("fixture marker is not a regular file"));
    }
    let mut bytes = vec![];
    File::open(marker)?.take(MARKER.len() as u64 + 1).read_to_end(&mut bytes)?;
    if bytes != MARKER {
        return Err(io::Error::other("not a synthetic preview store"));
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serylane_profile_order::ORDER_FILE;

    #[cfg(not(feature = "subscription-owned-readback"))]
    #[test]
    fn repeated_drops_keep_sort_target_active_and_local_identity() {
        let root = tempfile::tempdir().unwrap();
        let mut order = FixtureOrder::from_root(root.path(), None);
        order.apply(OrderAction::Select(1));
        for _ in 0..3 {
            order.drop_row(FIXTURE_A, FIXTURE_B, false);
            assert_eq!(order.ids(), &[FIXTURE_B, FIXTURE_A, FIXTURE_LOCAL]);
            order.drop_row(FIXTURE_LOCAL, FIXTURE_B, true);
            order.drop_row(FIXTURE_A, FIXTURE_B, false);
            assert_eq!(order.ids(), &[FIXTURE_B, FIXTURE_A, FIXTURE_LOCAL]);
            assert_eq!(order.selected(), FIXTURE_B);
            order.drop_row(FIXTURE_A, FIXTURE_B, true);
            assert_eq!(order.ids(), &[FIXTURE_A, FIXTURE_B, FIXTURE_LOCAL]);
            assert_eq!(order.selected(), FIXTURE_B);
            assert!(super::super::subscriptions::FIXTURES[0].active);
        }
    }

    #[test]
    fn named_fixture_session_reopens_order_without_changing_active_fixture_identity() {
        let parent = tempfile::tempdir().unwrap();
        let root = marked_session_root(parent.path(), "sample").unwrap();
        let mut view = FixtureOrder::from_root(&root, None);
        view.apply(OrderAction::Select(1));
        assert_eq!(view.selected(), FIXTURE_B);
        view.apply(OrderAction::Move(-1));
        assert_eq!(view.ids(), &[FIXTURE_B, FIXTURE_A, FIXTURE_LOCAL]);
        assert_eq!(view.selected(), FIXTURE_B);
        drop(view);
        let reopened_root = marked_session_root(parent.path(), "sample").unwrap();
        let reopened = FixtureOrder::from_root(&reopened_root, None);
        assert_eq!(reopened.ids(), &[FIXTURE_B, FIXTURE_A, FIXTURE_LOCAL]);
        assert!(super::super::subscriptions::FIXTURES.iter().any(|fixture| fixture.id == FIXTURE_A && fixture.active));
        assert!(root.join(ORDER_FILE).is_file());
    }


    fn assert_boundary_move_feedback(key: &str, select_second: bool, moved: [Uuid; 3]) {
        use super::super::subscriptions::{FIXTURES, order_arrow_action};
        let parent = tempfile::tempdir().unwrap();
        let root = marked_session_root(parent.path(), "sample").unwrap();
        let path = root.join(ORDER_FILE);
        let mut view = FixtureOrder::from_root(&root, None);
        if select_second {
            view.apply(order_arrow_action("down", false).unwrap());
        }
        let selected = if select_second { FIXTURE_B } else { FIXTURE_A };
        let active_ids = || FIXTURES.iter().filter(|row| row.active).map(|row| row.id).collect::<Vec<_>>();
        let before_active = active_ids();
        assert_eq!(before_active, [FIXTURE_A]);

        let action = order_arrow_action(key, true).unwrap();
        view.apply(action);
        assert_eq!(view.ids(), &moved);
        assert_eq!(view.selected(), selected);
        assert_eq!(active_ids(), before_active);
        let committed = std::fs::read(&path).unwrap();
        let original_inode = std::fs::metadata(&path).unwrap();
        let expected_notice = match view.notice() {
            "示例排序已保存。" => "已到列表边界，本次未更改示例顺序。",
            "示例顺序已写入，目录同步未确认。" => "已到列表边界，本次未更改；上次写入的目录同步仍未确认。",
            other => panic!("the preceding real move must report a write, got {other}"),
        };

        // This is the same command object used by both the GPUI buttons and key handler.
        view.apply(action);
        assert_eq!(view.ids(), &moved);
        assert_eq!(view.selected(), selected);
        assert_eq!(active_ids(), before_active);
        assert_eq!(std::fs::read(&path).unwrap(), committed);
        let after_inode = std::fs::metadata(&path).unwrap();
        assert_eq!(after_inode.modified().unwrap(), original_inode.modified().unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(after_inode.ino(), original_inode.ino());
        }
        assert_eq!(view.notice(), expected_notice, "previous successful write must not be reported for a no-op");
    }

    #[test]
    fn boundary_move_feedback_at_first_row_does_not_repeat_success() {
        assert_boundary_move_feedback("up", true, [FIXTURE_B, FIXTURE_A, FIXTURE_LOCAL]);
    }

    #[test]
    fn boundary_move_feedback_at_last_row_does_not_repeat_success() {
        assert_boundary_move_feedback("down", false, [FIXTURE_B, FIXTURE_A, FIXTURE_LOCAL]);
    }

    #[test]
    fn stale_preview_refreshes_without_replaying() {
        let parent = tempfile::tempdir().unwrap();
        let root = marked_session_root(parent.path(), "sample").unwrap();
        let mut first = FixtureOrder::from_root(&root, None);
        let mut second = FixtureOrder::from_root(&root, None);
        first.apply(OrderAction::Select(1));
        first.apply(OrderAction::Move(-1));
        let path = root.join(ORDER_FILE);
        let committed = std::fs::read(&path).unwrap();
        second.apply(OrderAction::Move(1));
        assert_eq!(second.ids(), first.ids());
        assert!(second.notice().contains("没有重试"));
        assert_eq!(std::fs::read(path).unwrap(), committed);
    }

    #[test]
    fn out_of_range_or_unmarked_session_cannot_write() {
        let parent = tempfile::tempdir().unwrap();
        let root = marked_session_root(parent.path(), "sample").unwrap();
        let mut view = FixtureOrder::from_root(&root, None);
        view.apply(OrderAction::Move(-1));
        assert!(!root.join(ORDER_FILE).exists());
        assert!(marked_session_root(parent.path(), "another/session").is_err());

        let unmarked = parent.path().join("serylane-gpui-sort-session-unmarked");
        std::fs::create_dir(&unmarked).unwrap();
        assert!(marked_session_root(parent.path(), "unmarked").is_err());
        assert!(!unmarked.join(ORDER_FILE).exists());
    }
}
