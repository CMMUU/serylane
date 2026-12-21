use gpui::{Role, div, prelude::*, px, rgb};

use serylane_profile_order::Uuid;

#[cfg(not(feature = "subscription-owned-readback"))]
use super::profile_order::ORDER_PAGE_STEP;
use super::profile_order::{FIXTURE_A, FIXTURE_B, FIXTURE_LOCAL, FixtureOrder, OrderAction};
use super::theme::Palette;

#[cfg(feature = "subscription-owned-readback")]
#[path = "subscription_refresh_interaction.rs"]
pub(super) mod refresh_interaction;
#[path = "subscription_status.rs"]
mod status;
#[cfg(feature = "subscription-owned-readback")]
#[path = "subscription_readback.rs"]
mod subscription_readback;
#[cfg(feature = "subscription-status-fixture")]
use status::FixtureCard;
#[cfg(all(
    feature = "subscription-status-fixture",
    any(test, not(feature = "subscription-owned-readback"))
))]
use status::Notes;

pub struct Sample {
    pub id: Uuid,
    pub name: &'static str,
    pub used: &'static str,
    pub expiry: &'static str,
    pub nodes: &'static str,
    pub origin: &'static str,
    pub active: bool,
    #[cfg(feature = "subscription-status-fixture")]
    status_card: FixtureCard,
}

#[cfg_attr(feature = "subscription-owned-readback", allow(dead_code))]
impl Sample {
    pub fn remaining(&self) -> Option<(u32, u32)> {
        let (used, total) = self.used.split_once(" GB / ")?;
        let total = total.strip_suffix(" GB")?.parse::<u32>().ok()?;
        if total == 0 {
            return None;
        }
        Some((total.checked_sub(used.parse().ok()?)?, total))
    }
}
pub const FIXTURES: [Sample; 3] = [
    Sample {
        id: FIXTURE_A,
        name: "演示订阅 A",
        used: "12 GB / 100 GB",
        expiry: "2030-01-31",
        nodes: "16",
        origin: "订阅",
        active: true,
        #[cfg(feature = "subscription-status-fixture")]
        status_card: FixtureCard::A,
    },
    Sample {
        id: FIXTURE_B,
        name: "演示订阅 B",
        used: "0 GB / 80 GB",
        expiry: "未提供",
        nodes: "8",
        origin: "订阅",
        active: false,
        #[cfg(feature = "subscription-status-fixture")]
        status_card: FixtureCard::B,
    },
    Sample {
        id: FIXTURE_LOCAL,
        name: "离线样例",
        used: "未提供",
        expiry: "—",
        nodes: "4",
        origin: "本地 YAML",
        active: false,
        #[cfg(feature = "subscription-status-fixture")]
        status_card: FixtureCard::Local,
    },
];

pub fn fixture_name(id: Uuid) -> &'static str {
    FIXTURES
        .iter()
        .find(|row| row.id == id)
        .map_or("未选中", |row| row.name)
}

// The parent gates every list key here on the existing subscription route,
// dedicated order focus, modifiers and key-repeat policy.
pub(super) fn order_arrow_action(key: &str, shift: bool) -> Option<OrderAction> {
    Some(match (key, shift) {
        ("up", false) => OrderAction::Select(-1),
        ("down", false) => OrderAction::Select(1),
        ("up", true) => OrderAction::Move(-1),
        ("down", true) => OrderAction::Move(1),
        ("pageup", false) => OrderAction::PageUp,
        ("pagedown", false) => OrderAction::PageDown,
        ("home", false) => OrderAction::First,
        ("end", false) => OrderAction::Last,
        _ => return None,
    })
}

struct OrderRow<'a> {
    sample: &'a Sample,
    order_selected: bool,
}

impl OrderRow<'_> {
    fn name_text(&self) -> std::borrow::Cow<'static, str> {
        if self.order_selected {
            format!("{} · 排序选中", self.sample.name).into()
        } else {
            self.sample.name.into()
        }
    }

    fn status(&self) -> &'static str {
        if self.sample.active {
            "已选用"
        } else {
            "未选用"
        }
    }

    fn accessible_name(&self) -> String {
        format!("{} · {}", self.name_text(), self.status())
    }
}

// Both layouts consume the same ordered rows and the same selection snapshot.
// The active badge stays distinct from the temporarily selected sort target.
fn order_rows<'a>(
    order: &'a FixtureOrder,
    samples: &'a [Sample],
) -> impl Iterator<Item = OrderRow<'a>> {
    let selected = order.selected();
    status::in_display_order(order.ids(), samples, |row| row.id).map(move |sample| OrderRow {
        sample,
        order_selected: sample.id == selected,
    })
}

#[cfg(feature = "subscription-status-fixture")]
fn status_lines(notes: (String, String), palette: &Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .text_sm()
        .text_color(rgb(palette.muted))
        .child(notes.0)
        .child(notes.1)
}

struct DisplayCells {
    key: String,
    name: String,
    used: String,
    expiry: &'static str,
    nodes: &'static str,
    origin: &'static str,
    active: bool,
    accessible_name: String,
    #[cfg(feature = "subscription-status-fixture")]
    notes: (String, String),
}

fn list_shell(palette: &Palette, compact: bool) -> gpui::Div {
    let labels = ["名称", "剩余流量", "节点", "到期日", "状态"];
    let mut list = div().flex().flex_col().flex_shrink_0();
    if !compact {
        list = list.child(
            div()
                .flex()
                .pl(px(34.))
                .text_sm()
                .py_2()
                .text_color(rgb(palette.muted))
                .children(labels.into_iter().map(|label| div().flex_1().child(label))),
        );
    }
    list
}

fn render_row(
    palette: &Palette,
    compact: bool,
    sample: DisplayCells,
    role: Role,
) -> gpui::Stateful<gpui::Div> {
    let state = if sample.active {
        "已选用"
    } else {
        "未选用"
    };
    let row = div()
        .id(gpui::SharedString::from(sample.key))
        .role(role)
        .aria_label(sample.accessible_name)
        .flex()
        .text_sm()
        .py_3();
    if compact {
        let nodes = if sample.nodes == "—" {
            "节点未展示".into()
        } else {
            format!("{} 个节点", sample.nodes)
        };
        let row = row
            .flex_col()
            .gap_1()
            .child(div().text_color(rgb(palette.accent)).child(sample.name))
            .child(format!("剩余 {} · {nodes} · {state}", sample.used))
            .child(
                div()
                    .text_color(rgb(palette.muted))
                    .child(format!("{} · 到期 {}", sample.origin, sample.expiry)),
            );
        #[cfg(feature = "subscription-status-fixture")]
        let row = row.child(status_lines(sample.notes, palette));
        row
    } else {
        let state_cell = div()
            .flex_1()
            .text_color(rgb(if sample.active {
                palette.success
            } else {
                palette.muted
            }))
            .child(state);
        let columns = div()
            .flex()
            .child(
                div()
                    .flex_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(sample.name),
            )
            .child(div().flex_1().child(sample.used))
            .child(div().flex_1().child(sample.nodes))
            .child(div().flex_1().child(sample.expiry))
            .child(state_cell);
        let row = row.flex_col().child(columns);
        #[cfg(feature = "subscription-status-fixture")]
        let row = row.child(status_lines(sample.notes, palette));
        row
    }
}

#[cfg(any(test, not(feature = "subscription-owned-readback")))]
fn render_order_row(
    palette: &Palette,
    compact: bool,
    model: OrderRow<'_>,
) -> gpui::Stateful<gpui::Div> {
    let sample = model.sample;
    #[cfg(feature = "subscription-status-fixture")]
    let Notes { headline, detail } = sample.status_card.notes(sample.active);
    render_row(
        palette,
        compact,
        DisplayCells {
            key: format!("fixture-order-{}", sample.id),
            name: sample.name.into(),
            used: sample
                .remaining()
                .map_or("未提供".into(), |(r, _)| format!("{r} GB")),
            expiry: sample.expiry,
            nodes: sample.nodes,
            origin: sample.origin,
            active: sample.active,
            accessible_name: model.accessible_name(),
            #[cfg(feature = "subscription-status-fixture")]
            notes: (headline.into(), detail),
        },
        Role::Group,
    )
    .flex_shrink_0()
}

#[cfg(any(test, not(feature = "subscription-owned-readback")))]
fn take_visible_reveal(order: &FixtureOrder, rows: &[OrderRow<'_>]) -> Option<usize> {
    let target = order.take_pending_reveal()?;
    rows.iter().position(|row| row.sample.id == target)
}

#[cfg(not(feature = "subscription-owned-readback"))]
pub fn page(
    palette: &Palette,
    compact: bool,
    view: &super::Preview,
    cx: &mut gpui::Context<super::Preview>,
) -> impl IntoElement {
    let order = &view.order;
    let samples = &FIXTURES;
    let rows = order_rows(order, samples).collect::<Vec<_>>();
    let scroll = order.rows_scroll();
    if let Some(index) = take_visible_reveal(order, &rows) {
        scroll.scroll_to_item(index);
    }
    // A wide column header stays outside the scroller. Only rows are direct
    // scroll children so the same index works in both layouts.
    let viewport = div()
        .id("fixture-subscription-row-viewport")
        .flex()
        .flex_col()
        .min_h(px(0.))
        .max_h(px(if compact { 150. } else { 300. }))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            let key = (row.sample.id != FIXTURE_LOCAL).then_some(row.sample.id);
            let selected = row.order_selected;
            let name = row.sample.name.to_owned();
            let element = render_order_row(palette, compact, row);
            super::subscription_drag::wrap(
                name,
                element,
                key,
                index,
                selected,
                palette,
                view.drag.as_ref(),
                cx,
            )
        }));
    list_shell(palette,compact)
        .id("fixture-profile-order").role(Role::Group).track_focus(&view.order_focus)
        .aria_label("合成订阅展示排序").aria_keyshortcuts("ArrowUp ArrowDown Shift+ArrowUp Shift+ArrowDown")
        .focus_visible(|s|s.border_1().border_color(rgb(palette.accent)))
        .child(viewport)
        .child(div().pt_2().text_sm().text_color(rgb(palette.muted)).child(format!(
            "排序选中  {}    ·    拖动手柄排序，Esc 取消    ·    ↑ ↓ 选择，Shift + ↑ ↓ 移动    ·    每页 {ORDER_PAGE_STEP} 项",fixture_name(order.selected()))))
        .when(!order.notice().is_empty(),|el|el.child(order.notice()))
}

#[cfg(feature = "subscription-owned-readback")]
pub(super) fn owned_page(
    palette: &Palette,
    compact: bool,
    view: &super::Preview,
    cx: &mut gpui::Context<super::Preview>,
) -> impl IntoElement {
    let source = &view.owned_readback;
    let focus = &view.order_focus;
    let display = source.view();
    let current = display
        .selected
        .and_then(|position| display.page.rows.get(position));
    let label = current.map_or_else(
        || String::from("隔离订阅列表，未选中查看行"),
        |row| format!("隔离订阅列表，查看选中：{}", row.name),
    );
    let list = list_shell(palette, compact)
        .id("owned-subscription-rows")
        .role(Role::Group)
        .aria_label(label.clone())
        .aria_keyshortcuts("ArrowUp ArrowDown Shift+ArrowUp Shift+ArrowDown")
        .track_focus(focus)
        .focus_visible(|style| style.border_color(rgb(palette.accent)));
    let mut viewport = div()
        .id("owned-row-scroll")
        .flex()
        .flex_col()
        .max_h(px(if compact { 196. } else { 280. }))
        .overflow_y_scroll()
        .track_scroll(&view.owned_scroll);
    for (index, row) in display.page.rows.into_iter().enumerate() {
        let target = source.browse_target(index);
        let name = row.name.clone();
        let element = render_owned_row(
            palette,
            compact,
            row,
            display.selected == Some(index),
            target,
        )
        .when_some(target, |element, target| {
            element.on_click(cx.listener(move |view, _, window, cx| {
                // A handler painted before a refresh only addresses its same
                // witnessed fixture, not whatever now occupies its ordinal.
                if let Some(current) = view.owned_readback.browse_index(target) {
                    view.select_owned_subscription(current, window, cx);
                }
            }))
        });
        viewport = viewport.child(super::subscription_drag::wrap(
            name,
            element,
            target.map(|t| t.widget_key()),
            index,
            display.selected == Some(index),
            palette,
            view.drag.as_ref(),
            cx,
        ));
    }
    list.child(viewport)
        .child(div().text_sm().text_color(rgb(palette.muted)).child(label))
        .child(
            div().text_sm().text_color(rgb(palette.muted)).child(
                "点击查看 · 拖动手柄排序，Esc 取消 · Shift + ↑ ↓ 移动 · 刷新成功后恢复读回顺序",
            ),
        )
}

#[cfg(feature = "subscription-owned-readback")]
fn render_owned_row(
    palette: &Palette,
    compact: bool,
    row: subscription_readback::state::PageRow,
    selected: bool,
    target: Option<refresh_interaction::BrowseTarget>,
) -> gpui::Stateful<gpui::Div> {
    // GPUI retains mouse/keyboard press state by element key across paints.
    // Never let a different fixture inherit that state at the old position.
    let key = target.map_or_else(|| row.name.clone(), |item| item.widget_key().to_owned());
    let name = if selected {
        format!("{} · 查看选中", row.name)
    } else {
        row.name.clone()
    };
    let state = if row.active { "已选用" } else { "未选用" };
    let accessible_name = format!("{name} · {state} · {} · {}", row.headline, row.detail);
    render_row(
        palette,
        compact,
        DisplayCells {
            key,
            name: row.name,
            used: "未展示".into(),
            expiry: "未展示",
            nodes: "—",
            origin: "隔离读回",
            active: row.active,
            accessible_name,
            notes: (row.headline, row.detail),
        },
        if target.is_some() {
            Role::Button
        } else {
            Role::Group
        },
    )
}

#[cfg(all(test, feature = "subscription-owned-readback"))]
mod owned_widget_tests {
    use super::*;
    use gpui::Element;

    fn row_presentation(
        source: &refresh_interaction::Interaction,
        index: usize,
        compact: bool,
    ) -> (gpui::ElementId, String) {
        let display = source.view();
        let row = display.page.rows.into_iter().nth(index).unwrap();
        let element = render_owned_row(
            &crate::theme::Theme::Light.colors(),
            compact,
            row,
            display.selected == Some(index),
            source.browse_target(index),
        );
        let mut node = Default::default();
        element.write_a11y_info(&mut node);
        (
            Element::id(&element).unwrap(),
            node.label().unwrap().to_owned(),
        )
    }

    #[test]
    fn witnessed_selection_and_native_name_stay_the_same_after_reorder_and_failed_readback() {
        use subscription_readback::state::Outcome;

        for compact in [false, true] {
            let mut source = refresh_interaction::Interaction::new();
            let original = source.view();
            let index = original
                .selected
                .expect("the witnessed active sample starts browsed");
            let initial_names: Vec<_> = original
                .page
                .rows
                .iter()
                .map(|row| row.name.clone())
                .collect();
            let selected_name = initial_names[index].clone();
            let selected_target = source.browse_target(index).unwrap();
            let (widget_id, accessible) = row_presentation(&source, index, compact);
            assert!(accessible.starts_with(&format!("{selected_name} · 查看选中 · 已选用")));

            let pending = source.request().unwrap();
            assert_eq!(source.finish(pending), Ok(Outcome::Refreshed));
            let reordered = source.view();
            let new_index = reordered.selected.unwrap();
            assert_ne!(new_index, index);
            assert_eq!(source.browse_index(selected_target), Some(new_index));
            assert!(reordered.page.rows[new_index].active);
            assert_eq!(
                reordered.page.rows[new_index].name, selected_name,
                "the selected display name must follow witnessed identity, not the new ordinal"
            );
            let expected_names: Vec<_> = initial_names.iter().rev().cloned().collect();
            assert_eq!(
                reordered
                    .page
                    .rows
                    .iter()
                    .map(|row| row.name.clone())
                    .collect::<Vec<_>>(),
                expected_names
            );
            let (new_id, renamed) = row_presentation(&source, new_index, compact);
            assert_eq!(widget_id, new_id);
            assert!(renamed.starts_with(&format!("{selected_name} · 查看选中 · 已选用")));
            assert!(!renamed.contains("owned-subscription-row-"));

            let failure = source.request().unwrap();
            assert_eq!(source.finish(failure), Ok(Outcome::FailedPreviousRetained));
            assert_eq!(source.view().selected, Some(new_index));
            assert_eq!(source.view().page.rows[new_index].name, selected_name);
            assert_eq!(
                row_presentation(&source, new_index, compact),
                (new_id, renamed)
            );

            let retry = source.request().unwrap();
            assert_eq!(source.finish(retry), Ok(Outcome::Refreshed));
            assert_eq!(source.view().selected, Some(index));
            assert_eq!(source.view().page.rows[index].name, selected_name);
        }
    }

    #[test]
    fn moved_sample_keeps_the_actual_rendered_element_id_not_its_old_ordinal() {
        use subscription_readback::state::Outcome;
        for compact in [false, true] {
            let mut view = refresh_interaction::Interaction::new();
            let (before_a, old_label) = row_presentation(&view, 0, compact);
            let (before_b, _) = row_presentation(&view, 1, compact);
            assert!(old_label.starts_with("隔离订阅 1 · 未选用"));
            let pending = view.request().unwrap();
            assert_eq!(view.finish(pending), Ok(Outcome::Refreshed));
            let (after_a, label_a) = row_presentation(&view, 1, compact);
            let (after_b, label_b) = row_presentation(&view, 0, compact);
            assert!(label_a.starts_with("隔离订阅 1 · 未选用"));
            assert!(label_b.starts_with("隔离订阅 2 · 查看选中 · 已选用"));
            assert_eq!(
                before_a, after_a,
                "mouse state must stay with the same sample"
            );
            assert_eq!(before_b, after_b);
            assert_ne!(
                before_a, after_b,
                "moving a row must not reuse its old widget identity"
            );
            for visible in [old_label, label_a, label_b] {
                assert!(!visible.contains("owned-subscription-row-"));
            }
        }
    }

    #[test]
    fn click_binding_follows_its_fixture_through_reorder_and_retained_failure() {
        use subscription_readback::state::Outcome;
        let mut view = refresh_interaction::Interaction::new();
        let from_older_render = view.browse_target(0).unwrap();
        assert!(view.browse_target(2).is_none());
        let reorder = view.request().unwrap();
        assert_eq!(view.finish(reorder), Ok(Outcome::Refreshed));

        let index = view.browse_index(from_older_render).unwrap();
        assert_eq!(index, 1);
        assert!(view.select(index));
        assert!(view.view().page.rows[0].active);
        assert!(!view.view().page.rows[index].active);

        let failure = view.request().unwrap();
        assert_eq!(view.finish(failure), Ok(Outcome::FailedPreviousRetained));
        assert_eq!(view.browse_index(from_older_render), Some(index));
        assert_eq!(view.view().selected, Some(index));

        let reverse_order = view.request().unwrap();
        assert_eq!(view.finish(reverse_order), Ok(Outcome::Refreshed));
        assert_eq!(view.browse_index(from_older_render), Some(0));
        assert_eq!(view.view().selected, Some(0));
        assert!(view.view().page.rows[1].active);
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    fn records(order: &FixtureOrder) -> Vec<(Uuid, String, String)> {
        order_rows(order, &FIXTURES)
            .map(|row| {
                (
                    row.sample.id,
                    row.name_text().into_owned(),
                    row.accessible_name(),
                )
            })
            .collect()
    }

    #[test]
    fn moving_a_nonactive_sort_target_preserves_its_cue_and_existing_active_badge() {
        // This is the actual GPUI order adapter. The test runner uses a
        // private TMPDIR without a named session; no real records are used.
        assert!(std::env::var_os("SERYLANE_GPUI_FIXTURE_ORDER_SESSION").is_none());
        let mut order = FixtureOrder::preview_session();
        assert_eq!(order.notice(), "");
        order.apply(order_arrow_action("down", false).unwrap());
        assert_eq!(
            records(&order),
            [
                (FIXTURE_A, "演示订阅 A".into(), "演示订阅 A · 已选用".into()),
                (
                    FIXTURE_B,
                    "演示订阅 B · 排序选中".into(),
                    "演示订阅 B · 排序选中 · 未选用".into()
                ),
                (FIXTURE_LOCAL, "离线样例".into(), "离线样例 · 未选用".into()),
            ],
        );
        order.apply(order_arrow_action("up", true).unwrap());
        assert_eq!(order.selected(), FIXTURE_B);
        let rendered = records(&order);
        assert_eq!(
            rendered.iter().map(|(id, _, _)| *id).collect::<Vec<_>>(),
            [FIXTURE_B, FIXTURE_A, FIXTURE_LOCAL]
        );
        assert_eq!(rendered[0].2, "演示订阅 B · 排序选中 · 未选用");
        assert_eq!(rendered[1].2, "演示订阅 A · 已选用");
    }

    #[test]
    fn large_order_keyboard_follows_selected_uuid_without_relabeling_or_activating() {
        use gpui::Element;
        use serylane_profile_order::{CatalogRow, Group, ORDER_FILE};

        let temp = tempfile::tempdir().unwrap();
        let mut fixtures = Vec::from(FIXTURES);
        let local = fixtures.pop().unwrap();
        for id in 4..=200 {
            fixtures.push(Sample {
                id: Uuid::from_u128(id),
                name: "相同合成标签",
                used: "0 GB",
                expiry: "—",
                nodes: "—",
                origin: "订阅",
                active: false,
                #[cfg(feature = "subscription-status-fixture")]
                status_card: FixtureCard::B,
            });
        }
        fixtures.push(local);
        let catalog = fixtures
            .iter()
            .map(|sample| CatalogRow {
                id: sample.id,
                group: if sample.id == FIXTURE_LOCAL {
                    Group::Local
                } else {
                    Group::Remote
                },
                created: (sample.id.as_u128() as i64, 0),
            })
            .collect::<Vec<_>>();
        let mut order = FixtureOrder::from_owned_test_catalog(&temp, &catalog);
        let reveal = |state: &FixtureOrder| {
            let rows = order_rows(state, &fixtures).collect::<Vec<_>>();
            assert_eq!(rows.len(), 200);
            take_visible_reveal(state, &rows)
        };
        let widget = |state: &FixtureOrder, index, compact| {
            let row = order_rows(state, &fixtures).nth(index).unwrap();
            let palette = crate::theme::Theme::Light.colors();
            let element = render_order_row(&palette, compact, row);
            let mut node = Default::default();
            element.write_a11y_info(&mut node);
            (
                Element::id(&element).unwrap(),
                node.label().unwrap().to_owned(),
            )
        };
        let path = temp.path().join(ORDER_FILE);
        assert_eq!(reveal(&order), Some(0));
        assert_eq!(
            reveal(&order),
            None,
            "no forced jump during a normal repaint"
        );
        let select = order_arrow_action("down", false).unwrap();
        for index in 1..=198 {
            order.apply(select);
            assert_eq!(
                reveal(&order),
                Some(index),
                "arrow must reveal its rendered row"
            );
        }
        let selected = Uuid::from_u128(200);
        assert_eq!(order.selected(), selected);
        assert!(!path.exists(), "selection cannot write any saved order");
        assert_ne!(
            widget(&order, 197, false).0,
            widget(&order, 198, false).0,
            "equal visible labels must not alias GPUI element identity"
        );
        let expected = [widget(&order, 198, false), widget(&order, 198, true)];
        for (_, a11y) in &expected {
            assert_eq!(a11y, "相同合成标签 · 排序选中 · 未选用");
        }

        // Move at the bottom of the remote group; the local row is excluded.
        order.apply(order_arrow_action("up", true).unwrap());
        assert_eq!(order.selected(), selected);
        assert_eq!(reveal(&order), Some(197));
        assert_eq!(reveal(&order), None, "reveal requests are one-shot");
        assert_eq!(widget(&order, 197, false), expected[0]);
        assert_eq!(widget(&order, 197, true), expected[1]);
        assert_eq!(order.ids()[199], FIXTURE_LOCAL);
        let active = order_rows(&order, &fixtures)
            .filter(|row| row.sample.active)
            .map(|row| row.sample.id)
            .collect::<Vec<_>>();
        assert_eq!(active, [FIXTURE_A]);
        assert!(
            path.exists(),
            "only the existing reorder writes the owned sidecar"
        );

        // Two key presses before layout reveal the latest witnessed UUID,
        // never the stale ordinal of the previous foreground row.
        order.apply(order_arrow_action("down", true).unwrap());
        order.apply(order_arrow_action("up", true).unwrap());
        assert_eq!(reveal(&order), Some(197));
        order.apply(order_arrow_action("down", true).unwrap());
        assert_eq!(reveal(&order), Some(198));
        let committed = std::fs::read(&path).unwrap();
        order.apply(order_arrow_action("down", true).unwrap());
        assert_eq!(reveal(&order), None, "boundary no-op keeps wheel position");
        assert_eq!(std::fs::read(path).unwrap(), committed);

        #[cfg(not(feature = "subscription-owned-readback"))]
        for _compact in [false, true] {
            order.apply(order_arrow_action("up", false).unwrap());
            let rows = order_rows(&order, &fixtures).collect::<Vec<_>>();
            let _ = take_visible_reveal(&order, &rows);
            assert_eq!(
                reveal(&order),
                None,
                "the native row viewport consumed the reveal request"
            );
        }
    }

    #[test]
    fn page_keys_follow_eligible_rows_at_scale_without_orders_or_boundary_scroll_writes() {
        use serylane_profile_order::{CatalogRow, Group, ORDER_FILE};

        let temp = tempfile::tempdir().unwrap();
        let mut fixtures = Vec::from(FIXTURES);
        let local = fixtures.pop().unwrap();
        for id in 4..=200 {
            fixtures.push(Sample {
                id: Uuid::from_u128(id),
                name: "分页合成样例",
                used: "0 GB",
                expiry: "—",
                nodes: "—",
                origin: "订阅",
                active: false,
                #[cfg(feature = "subscription-status-fixture")]
                status_card: FixtureCard::B,
            });
        }
        // A local, non-orderable row sits inside the first page. Paging must
        // count eligible remotes, but its reveal uses the actual row position.
        fixtures.insert(4, local);
        let catalog = fixtures
            .iter()
            .map(|sample| CatalogRow {
                id: sample.id,
                group: if sample.id == FIXTURE_LOCAL {
                    Group::Local
                } else {
                    Group::Remote
                },
                created: (sample.id.as_u128() as i64, 0),
            })
            .collect::<Vec<_>>();
        let mut order = FixtureOrder::from_owned_test_catalog(&temp, &catalog);
        let original_order = order.ids().to_vec();
        let reveal = |state: &FixtureOrder| {
            let rows = order_rows(state, &fixtures).collect::<Vec<_>>();
            assert_eq!(rows.len(), 200);
            take_visible_reveal(state, &rows)
        };
        let step = |model: &mut FixtureOrder, key, expected, index| {
            let action = order_arrow_action(key, false)
                .expect("focused subscription page key should be bound");
            model.apply(action);
            assert_eq!(model.selected(), Uuid::from_u128(expected));
            assert_eq!(reveal(model), index);
            assert_eq!(reveal(model), None);
        };
        assert_eq!(reveal(&order), Some(0));
        step(&mut order, "pagedown", 7, Some(6));
        step(&mut order, "pagedown", 12, Some(11));
        step(&mut order, "pageup", 7, Some(6));
        step(&mut order, "end", 200, Some(199));
        step(&mut order, "pageup", 195, Some(194));
        step(&mut order, "down", 196, Some(195));
        step(&mut order, "pagedown", 200, Some(199));
        let hand_scrolled = gpui::point(px(0.), px(-53.));
        order.rows_scroll().set_offset(hand_scrolled);
        step(&mut order, "end", 200, None);
        step(&mut order, "pagedown", 200, None);
        assert_eq!(order.rows_scroll().offset(), hand_scrolled);
        step(&mut order, "home", 1, Some(0));
        step(&mut order, "pageup", 1, None);
        step(&mut order, "home", 1, None);

        assert_eq!(order.ids(), original_order);
        assert_eq!(order.ids()[4], FIXTURE_LOCAL);
        let active = order_rows(&order, &fixtures)
            .filter(|row| row.sample.active)
            .map(|row| row.sample.id)
            .collect::<Vec<_>>();
        assert_eq!(active, [FIXTURE_A]);
        assert!(
            !temp.path().join(ORDER_FILE).exists(),
            "paging only selects, it never saves order"
        );
        for key in ["pageup", "pagedown", "home", "end"] {
            assert!(order_arrow_action(key, true).is_none());
        }

        let empty = tempfile::tempdir().unwrap();
        let mut model = FixtureOrder::from_owned_test_catalog(&empty, &[]);
        for key in ["pageup", "pagedown", "home", "end"] {
            model.apply(order_arrow_action(key, false).unwrap());
        }
        assert!(model.ids().is_empty());
        assert_eq!(take_visible_reveal(&model, &[]), None);
        assert!(!empty.path().join(ORDER_FILE).exists());
    }

    #[test]
    fn tab_and_other_navigation_keys_are_not_consumed_by_subscription_sorting() {
        for key in ["tab", "left", "right", "enter", "space", "t"] {
            assert!(order_arrow_action(key, false).is_none());
            assert!(order_arrow_action(key, true).is_none());
        }
    }
}

/// A closed read model shared by Overview and Subscriptions. All text here
/// describes the existing fixture source, never an actual connection.
pub(super) struct WorkbenchSummary {
    source: &'static str,
    pub(super) active: Option<String>,
    selection_label: &'static str,
    selected: Option<String>,
}

fn unique_witnessed_active<'a>(
    rows: impl IntoIterator<Item = (bool, Option<&'a str>)>,
) -> Option<String> {
    let mut active = rows.into_iter().filter(|(marked, _)| *marked);
    let (_, witness) = active.next()?;
    if active.next().is_some() {
        return None;
    }
    witness.map(str::to_owned)
}

#[cfg(not(feature = "subscription-owned-readback"))]
pub(super) fn order_workbench_summary(order: &FixtureOrder) -> WorkbenchSummary {
    let rows = order_rows(order, &FIXTURES).collect::<Vec<_>>();
    let active = unique_witnessed_active(
        rows.iter().map(|row| (row.sample.active, Some(row.sample.name))),
    );
    let selected = rows.iter().find(|row| row.order_selected)
        .map(|row| row.sample.name.to_owned());
    WorkbenchSummary {
        source: "内置排序样例",
        active,
        selection_label: "排序选中",
        selected,
    }
}

#[cfg(feature = "subscription-owned-readback")]
pub(super) fn owned_workbench_summary(source: &refresh_interaction::Interaction) -> WorkbenchSummary {
    let display = source.view();
    let witnessed_name = |index| {
        source.browse_target(index)?;
        display.page.rows.get(index).map(|row| row.name.as_str())
    };
    WorkbenchSummary {
        source: display.page.message,
        active: unique_witnessed_active(
            display.page.rows.iter().enumerate().map(|(index, row)| (row.active, witnessed_name(index))),
        ),
        selection_label: "查看选中",
        selected: display.selected.and_then(witnessed_name).map(str::to_owned),
    }
}

fn workbench_field(
    palette: &Palette,
    id: &'static str,
    label: &'static str,
    value: Option<&str>,
    unknown: &'static str,
    tone: u32,
) -> gpui::Stateful<gpui::Div> {
    let text = value.unwrap_or(unknown);
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(format!("{label}：{text}"))
        .flex()
        .flex_col()
        .min_w(px(0.))
        .flex_1()
        .gap_1()
        .rounded(px(9.))
        .bg(rgb(palette.soft))
        .p_2()
        .child(div().text_sm().text_color(rgb(palette.muted)).child(label))
        .child(div().text_color(rgb(if value.is_some() { tone } else { palette.muted })).child(text.to_owned()))
}

pub(super) fn workbench_card(palette: &Palette, compact: bool, summary: &WorkbenchSummary) -> gpui::Stateful<gpui::Div> {
    let compare = div()
        .flex()
        .gap_2()
        .when(compact, |row| row.flex_col())
        .child(workbench_field(palette, "workspace-active-sample", "示例已选用", summary.active.as_deref(), "未确认选用项", palette.success))
        .child(workbench_field(palette, "workspace-selected-sample", summary.selection_label, summary.selected.as_deref(), "未确认选中项", palette.accent));
    div()
        .id("subscription-workbench-summary")
        .role(Role::Group)
        .aria_label("订阅工作区，合成数据")
        .flex()
        .flex_col()
        .gap_2()
        .rounded(px(14.))
        .border_1()
        .border_color(rgb(palette.line))
        .bg(rgb(palette.panel))
        .p_3()
        .child(div().text_lg().child("订阅工作区"))
        .child(div().text_sm().text_color(rgb(palette.muted)).child(summary.source))
        .child(compare)
        .child(div().text_sm().text_color(rgb(palette.muted)).child("仅显示合成样例，不代表当前连接。选择样例不会切换配置。"))
}

#[cfg(test)]
mod workbench_summary_tests {
    use super::*;
    use gpui::Element;

    #[test]
    fn ambiguous_missing_or_anonymous_active_marks_have_no_witnessed_name() {
        assert_eq!(unique_witnessed_active([]), None);
        assert_eq!(unique_witnessed_active([(false, Some("A"))]), None);
        assert_eq!(unique_witnessed_active([(true, None)]), None);
        assert_eq!(unique_witnessed_active([(true, Some("A")), (true, None)]), None);
        assert_eq!(unique_witnessed_active([(true, Some("A")), (false, Some("B"))]).as_deref(), Some("A"));
    }

    #[test]
    fn actual_card_reuses_roles_and_explicit_unknown_labels_across_layouts() {
        let p = crate::theme::Theme::Purple.colors();
        let summary = WorkbenchSummary { source: "内置排序样例", active: None, selection_label: "排序选中", selected: None };
        for compact in [false, true] {
            let card = workbench_card(&p, compact, &summary);
            assert_eq!(card.a11y_role(), Some(Role::Group));
            let mut info = Default::default();
            card.write_a11y_info(&mut info);
            assert_eq!(info.label(), Some("订阅工作区，合成数据"));
            assert!(!info.supports_action(gpui::AccessibleAction::Click));
        }
        let active = workbench_field(&p, "workspace-active-sample", "示例已选用", None, "未确认选用项", p.success);
        let selected = workbench_field(&p, "workspace-selected-sample", "排序选中", Some("B"), "未确认选中项", p.accent);
        let mut a = Default::default();
        let mut b = Default::default();
        active.write_a11y_info(&mut a);
        selected.write_a11y_info(&mut b);
        assert_eq!(a.label(), Some("示例已选用：未确认选用项"));
        assert_eq!(b.label(), Some("排序选中：B"));
        assert_ne!(Element::id(&active), Element::id(&selected));
    }

    #[cfg(not(feature = "subscription-owned-readback"))]
    #[test]
    fn default_summary_reads_the_existing_sort_controller_without_activating() {
        let mut order = FixtureOrder::preview_session();
        let before = order_workbench_summary(&order);
        assert_eq!(before.active.as_deref(), Some("演示订阅 A"));
        assert_eq!(before.selected.as_deref(), Some("演示订阅 A"));
        order.apply(order_arrow_action("end", false).unwrap());
        let next = order_workbench_summary(&order);
        assert_eq!(next.source, "内置排序样例");
        assert_eq!(next.active.as_deref(), Some("演示订阅 A"));
        assert_eq!(next.selection_label, "排序选中");
        assert_eq!(next.selected.as_deref(), Some("演示订阅 B"));
    }

    #[cfg(feature = "subscription-owned-readback")]
    #[test]
    fn owned_summary_preserves_witnesses_but_marks_refresh_failure_as_retained() {
        let mut session = refresh_interaction::Interaction::new();
        let before = owned_workbench_summary(&session);
        // The sealed initial frame witnesses its active sample at slot 2.
        assert_eq!(before.active.as_deref(), Some("隔离订阅 2"));
        assert_eq!(before.selected, before.active);
        assert!(session.step(-1));
        let advanced = owned_workbench_summary(&session);
        assert_eq!(advanced.active, before.active);
        assert_eq!(advanced.selection_label, "查看选中");
        assert_eq!(advanced.selected.as_deref(), Some("隔离订阅 1"));
        let next = session.request().unwrap();
        let pending = owned_workbench_summary(&session);
        assert!(pending.source.contains("正在隔离读回"));
        assert_eq!(pending.active, advanced.active);
        assert_eq!(pending.selected, advanced.selected);
        session.finish(next).unwrap();
        let failed = session.request().unwrap();
        session.finish(failed).unwrap();
        let retained = owned_workbench_summary(&session);
        assert_eq!(retained.active, advanced.active);
        assert_eq!(retained.selected, advanced.selected);
        assert!(retained.source.contains("保留上次已确认列表"));
    }
}
