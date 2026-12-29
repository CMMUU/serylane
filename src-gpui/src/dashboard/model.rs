//! Display projections only. All writes still go through the checked host / isolated library.
use super::{
    Action, Frame, TestTarget, Uuid,
    live_protocol::{Row, State},
};
use crate::atlas::{Appearance, Glyph};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Page {
    #[default]
    Home,
    Library,
    Nodes,
    Activity,
    Settings,
}
impl Page {
    pub const ALL: [Page; 5] = [
        Self::Home,
        Self::Library,
        Self::Nodes,
        Self::Activity,
        Self::Settings,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "概览",
            Self::Library => "订阅库",
            Self::Nodes => "节点与检测",
            Self::Activity => "活动记录",
            Self::Settings => "偏好设置",
        }
    }
    pub fn icon(self) -> Glyph {
        match self {
            Self::Home => Glyph::Grid,
            Self::Library => Glyph::Layers,
            Self::Nodes => Glyph::Pulse,
            Self::Activity => Glyph::Clock,
            Self::Settings => Glyph::Settings,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Order {
    #[default]
    Manual,
    Recent,
    Remaining,
    Nodes,
}
impl Order {
    pub const ALL: [Self; 4] = [Self::Manual, Self::Recent, Self::Remaining, Self::Nodes];
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "自定义",
            Self::Recent => "最近更新",
            Self::Remaining => "剩余最多",
            Self::Nodes => "节点最多",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Filter {
    #[default]
    All,
    Ready,
    Attention,
}
impl Filter {
    pub const ALL: [Self; 3] = [Self::All, Self::Ready, Self::Attention];
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Ready => "可选用",
            Self::Attention => "需关注",
        }
    }
    pub fn matches(self, r: &Row) -> bool {
        match self {
            Self::All => true,
            Self::Ready => r.revision.is_some(),
            Self::Attention => r.revision.is_none() || r.remaining == Some(0) || r.nodes == Some(0),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Sheet {
    Import,
    Detail(Uuid),
    Quick,
    Order,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Intent {
    Go(Page),
    Show(Sheet),
    Close,
    Paste,
    Manage,
    Run(Action),
    Shift(Uuid, isize),
    Theme(Appearance),
    Density(bool),
    Motion(bool),
    Sampling(bool),
    Clear,
    Dismiss,
    Filter(Filter),
    Sort(Order),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Work {
    Read,
    Paste,
    Activate(Uuid),
    Refresh(Uuid),
    Move(Uuid),
    Test(bool),
    Poll,
}
impl From<Action> for Work {
    fn from(a: Action) -> Self {
        match a {
            Action::Read => Self::Read,
            Action::Activate(id) => Self::Activate(id),
            Action::Refresh(id) => Self::Refresh(id),
            Action::Move { id, .. } => Self::Move(id),
            Action::Test { ai } => Self::Test(ai),
        }
    }
}
impl Work {
    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "读取订阅库",
            Self::Paste => "导入订阅",
            Self::Activate(_) => "选用订阅",
            Self::Refresh(_) => "刷新订阅",
            Self::Move(_) => "调整顺序",
            Self::Test(false) => "节点测速",
            Self::Test(true) => "AI 健康检查",
            Self::Poll => "检测进度",
        }
    }
    pub fn pending(self) -> &'static str {
        match self {
            Self::Read => "读取中",
            Self::Paste => "导入中",
            Self::Activate(_) => "选用中",
            Self::Refresh(_) => "刷新中",
            Self::Move(_) => "排序中",
            Self::Test(_) => "提交中",
            Self::Poll => "检测中",
        }
    }
    pub fn target(self) -> Option<Uuid> {
        match self {
            Self::Activate(id) | Self::Refresh(id) | Self::Move(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub when: Instant,
    pub title: String,
    pub message: String,
    pub error: bool,
}

pub(super) fn find(state: &State, id: Uuid) -> Option<&Row> {
    state.rows.iter().find(|r| r.id == id)
}
pub(super) fn current(state: &State) -> Option<&Row> {
    state.active.and_then(|id| find(state, id))
}
pub(super) fn can_test(frame: &Frame, independent: bool) -> bool {
    !independent
        && !frame.testing
        && frame.state.revision.is_some()
        && matches!(frame.state.test_target, TestTarget::Manual | TestTarget::Ai)
        && current(&frame.state).is_some_and(|r| r.revision == frame.state.revision)
}
pub(super) fn can_send(frame: &Frame, independent: bool, action: Action) -> bool {
    let s = &frame.state;
    match action {
        Action::Read => true,
        Action::Activate(id) => {
            s.active != Some(id) && find(s, id).is_some_and(|r| r.revision.is_some())
        }
        Action::Refresh(id) => find(s, id).is_some(),
        Action::Move { id, anchor } => {
            id != anchor && find(s, id).is_some() && find(s, anchor).is_some()
        }
        Action::Test { ai } => {
            can_test(frame, independent) && ai == (s.test_target == TestTarget::Ai)
        }
    }
}
pub(super) fn neighbor(state: &State, id: Uuid, delta: isize) -> Option<Action> {
    let pos = state.rows.iter().position(|r| r.id == id)?;
    let next = pos.checked_add_signed(delta)?;
    let anchor = state.rows.get(next)?.id;
    (id != anchor).then_some(Action::Move { id, anchor })
}
/// Indices belong to exactly one ordered row snapshot. They are never sent
/// to the host. A test-progress frame can reuse this index without re-sorting.
pub(super) struct Catalog {
    pub visible: Vec<usize>,
    pub by_nodes: Vec<usize>,
    pub attention: usize,
    pub total: u128,
    pub known: usize,
    pub names: Vec<String>,
}
impl Catalog {
    pub fn from_rows(rows: &[Row], filter: Filter, order: Order) -> Self {
        let mut result = Self {
            visible: Vec::new(),
            by_nodes: (0..rows.len()).collect(),
            attention: 0,
            total: 0,
            known: 0,
            names: Vec::with_capacity(rows.len()),
        };
        result
            .by_nodes
            .sort_by_key(|&i| std::cmp::Reverse(rows[i].nodes));
        for r in rows {
            if Filter::Attention.matches(r) {
                result.attention += 1
            }
            if let Some(n) = r.nodes {
                result.total += n as u128;
                result.known += 1;
            }
            result.names.push(r.name.to_lowercase());
        }
        result.project(rows, filter, order);
        result
    }
    pub fn project(&mut self, rows: &[Row], filter: Filter, order: Order) {
        use std::cmp::Reverse;
        self.visible.clear();
        // Keep saved display order as the tiebreaker; unrevealed fields sort last.
        if order == Order::Nodes {
            self.visible.extend(
                self.by_nodes
                    .iter()
                    .copied()
                    .filter(|&i| filter.matches(&rows[i])),
            );
            return;
        }
        self.visible
            .extend((0..rows.len()).filter(|&i| filter.matches(&rows[i])));
        match order {
            Order::Recent => self.visible.sort_by_key(|&i| Reverse(rows[i].updated)),
            Order::Remaining => self.visible.sort_by_key(|&i| Reverse(rows[i].remaining)),
            _ => {}
        }
    }
}
#[cfg(test)]
fn order_rows(s: &State, filter: Filter, order: Order) -> Vec<&Row> {
    Catalog::from_rows(&s.rows, filter, order)
        .visible
        .into_iter()
        .map(|i| &s.rows[i])
        .collect()
}
pub(super) fn amount(value: Option<u64>) -> String {
    let Some(value) = value else {
        return "未提供".into();
    };
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let mut n = value as f64;
    let mut i = 0;
    while n >= 1024. && i < UNITS.len() - 1 {
        i += 1;
        n /= 1024.;
    }
    let places = if i == 0 || n.fract() == 0. {
        0
    } else if n >= 10. {
        1
    } else {
        2
    };
    format!("{n:.places$} {}", UNITS[i])
}
pub(super) fn nodes(r: &Row) -> String {
    r.nodes
        .map(|n| format!("{n} 个"))
        .unwrap_or_else(|| "未提供".into())
}
pub(super) fn updated(r: &Row) -> String {
    r.fetched
        .as_deref()
        .map(|t| t.replace('-', "/"))
        .unwrap_or_else(|| "尚未获取".into())
}
pub(super) fn issue(r: &Row) -> Option<&'static str> {
    if r.revision.is_none() {
        Some("需刷新")
    } else if r.remaining == Some(0) {
        Some("流量用尽")
    } else if r.nodes == Some(0) {
        Some("无节点")
    } else {
        None
    }
}
pub(super) fn is_error(message: &str) -> bool {
    message.contains("未完成") || message.contains("重试") || message.contains("失败")
}
pub(super) fn clean_clipboard(value: &str) -> Option<&str> {
    let value = value.trim();
    (value.starts_with("https://")
        && value.len() > 8
        && value.len() <= 8192
        && !value.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: u128) -> Row {
        Row {
            id: Uuid::from_u128(id),
            name: "同名".into(),
            revision: Some(Uuid::from_u128(id + 50)),
            updated: 10,
            nodes: Some(id as usize),
            remaining: Some(1024),
            total: Some(2048),
            fetched: None,
            ai: false,
        }
    }
    fn fixture() -> Frame {
        Frame {
            state: State {
                rows: vec![row(2), row(1), row(3)],
                active: Some(row(1).id),
                revision: row(1).revision,
                mode: Uuid::nil(),
                test_target: TestTarget::Manual,
            },
            test: None,
            testing: false,
            notice: String::new(),
        }
    }
    #[test]
    fn does_not_guess_the_active_profile_or_reenable_its_button() {
        let mut f = fixture();
        assert_eq!(current(&f.state).unwrap().nodes, Some(1));
        assert!(!can_send(&f, false, Action::Activate(row(1).id)));
        assert!(can_send(&f, false, Action::Activate(row(2).id)));
        f.state.rows[0].revision = None;
        assert!(!can_send(&f, false, Action::Activate(row(2).id)));
        f.state.rows.remove(1);
        assert!(current(&f.state).is_none());
        assert!(!can_send(&f, false, Action::Refresh(row(1).id)));
    }
    #[test]
    fn health_requires_active_revision_host_and_no_running_request() {
        let mut f = fixture();
        for target in [
            TestTarget::Setup,
            TestTarget::Direct,
            TestTarget::Unavailable,
        ] {
            f.state.test_target = target;
            assert!(!can_test(&f, false));
        }
        for ai in [true, false] {
            f.state.test_target = if ai {
                TestTarget::Ai
            } else {
                TestTarget::Manual
            };
            assert!(can_send(&f, false, Action::Test { ai }));
            assert!(!can_send(&f, false, Action::Test { ai: !ai }));
            assert!(!can_send(&f, true, Action::Test { ai }));
        }
        f.testing = true;
        assert!(!can_test(&f, false));
        f.testing = false;
        f.state.revision = row(2).revision;
        assert!(!can_test(&f, false));
    }
    #[test]
    fn arrows_use_display_order_and_never_wrap() {
        let f = fixture();
        let s = &f.state;
        assert!(neighbor(s, row(2).id, -1).is_none());
        assert!(neighbor(s, row(3).id, 1).is_none());
        assert!(
            matches!(neighbor(s,row(1).id,1),Some(Action::Move{anchor,..}) if anchor==row(3).id)
        );
        assert!(!can_send(
            &f,
            false,
            Action::Move {
                id: row(1).id,
                anchor: row(1).id
            }
        ));
    }
    #[test]
    fn filters_and_sorts_never_change_order_or_invent_quota() {
        let mut f = fixture();
        let s = &mut f.state;
        s.rows[0].remaining = None;
        s.rows[1].remaining = Some(0);
        s.rows[2].updated = 50;
        assert_eq!(order_rows(s, Filter::Attention, Order::Manual).len(), 1);
        assert_eq!(order_rows(s, Filter::Ready, Order::Manual).len(), 3);
        assert_eq!(
            order_rows(s, Filter::All, Order::Remaining)
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            [row(3).id, row(1).id, row(2).id]
        );
        assert_eq!(order_rows(s, Filter::All, Order::Recent)[1].id, row(2).id);
        assert_eq!(s.rows[0].id, row(2).id);
        assert_eq!(amount(None), "未提供");
        assert_eq!(amount(Some(0)), "0 B");
        assert_eq!(amount(Some(524288)), "512 KiB");
        assert_eq!(amount(Some(1073741824)), "1 GiB");
        assert_eq!(amount(Some(u64::MAX)), "16 EiB");
    }
    #[test]
    fn projection_does_not_confuse_filtered_positions_with_saved_indices() {
        let mut f = fixture();
        f.state.rows[1].revision = None;
        f.state.rows[2].nodes = Some(0);
        let mut index = Catalog::from_rows(&f.state.rows, Filter::Attention, Order::Nodes);
        assert_eq!(index.visible, [1, 2]);
        assert_eq!(index.attention, 2);
        index.project(&f.state.rows, Filter::Ready, Order::Manual);
        assert_eq!(index.visible, [0, 2]);
        assert_eq!(index.by_nodes, [0, 1, 2]);
        assert_eq!(index.total, 3);
        assert_eq!(index.known, 3);
    }
    #[test]
    fn clipboard_requires_a_single_bounded_https_address() {
        assert_eq!(
            clean_clipboard(" https://example.invalid/a\n"),
            Some("https://example.invalid/a")
        );
        for bad in [
            "",
            "https://",
            "http://example.invalid",
            "https://a\nhttps://b",
            "https://a b",
        ] {
            assert!(clean_clipboard(bad).is_none())
        }
        assert!(clean_clipboard(&format!("https://{}", "x".repeat(8192))).is_none());
    }
}
