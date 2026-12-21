use super::{Preview, navigation, theme::Palette};
use gpui::{
    Context, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, Window, div,
    prelude::*, px, rgb,
};
use std::time::Duration;

#[cfg(not(feature = "subscription-owned-readback"))]
pub type Key = serylane_profile_order::Uuid;
#[cfg(feature = "subscription-owned-readback")]
pub type Key = &'static str;

pub struct Drag {
    key: Key,
    name: String,
    snapshot: Vec<Key>,
    position: Point<Pixels>,
    slot: Option<usize>,
}

impl Drag {
    pub fn ghost(&self, p: &Palette) -> gpui::Div {
        div()
            .absolute()
            .left(self.position.x + px(18.))
            .top(self.position.y - px(17.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.accent))
            .px_3()
            .py_1()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .text_sm()
            .child(self.name.clone())
    }
}

fn slot(scroll: &ScrollHandle, position: Point<Pixels>, count: usize) -> Option<usize> {
    if !scroll.bounds().contains(&position) {
        return None;
    }
    let y = position.y - scroll.offset().y;
    for index in 0..count {
        let row = scroll.bounds_for_item(index)?;
        if y < row.center().y {
            return Some(index);
        }
    }
    Some(count)
}

fn destination(source: usize, slot: usize, len: usize) -> Option<(usize, bool)> {
    if source >= len || slot > len || slot == source || slot == source + 1 {
        None
    } else if slot == len {
        Some((len - 1, false))
    } else {
        Some((slot, true))
    }
}

impl Preview {
    fn keys(&self) -> Vec<Key> {
        #[cfg(not(feature = "subscription-owned-readback"))]
        return self
            .order
            .ids()
            .iter()
            .copied()
            .filter(|id| *id != super::profile_order::FIXTURE_LOCAL)
            .collect();
        #[cfg(feature = "subscription-owned-readback")]
        (0..2)
            .filter_map(|i| self.owned_readback.browse_target(i).map(|t| t.widget_key()))
            .collect()
    }
    fn rows(&self) -> ScrollHandle {
        #[cfg(not(feature = "subscription-owned-readback"))]
        return self.order.rows_scroll().clone();
        #[cfg(feature = "subscription-owned-readback")]
        self.owned_scroll.clone()
    }
    pub fn drag_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_none() {
            return;
        }
        let scroll = self.rows();
        if e.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
        } else if let Some(d) = &mut self.drag {
            d.position = e.position;
            d.slot = slot(&scroll, e.position, d.snapshot.len());
        }
        cx.notify();
    }
    pub fn drag_end(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.drag.take() else { return };
        cx.notify();
        if self.selected != navigation::SUBSCRIPTIONS
            || !w.is_window_active()
            || d.snapshot != self.keys()
        {
            return;
        }
        let Some(index) = d.snapshot.iter().position(|k| *k == d.key) else {
            return;
        };
        let Some(target) = slot(&self.rows(), e.position, d.snapshot.len()) else {
            return;
        };
        let Some((_anchor, _before)) = destination(index, target, d.snapshot.len()) else {
            return;
        };
        #[cfg(not(feature = "subscription-owned-readback"))]
        self.order.drop_row(d.key, d.snapshot[_anchor], _before);
        #[cfg(feature = "subscription-owned-readback")]
        self.owned_readback.swap_rows();
    }
    fn scroll_drag(&mut self, window: &Window, cx: &mut Context<Self>) {
        let scroll = self.rows();
        let Some(d) = &mut self.drag else { return };
        let b = scroll.bounds();
        if b.contains(&d.position) {
            let mut offset = scroll.offset();
            let dy = if d.position.y < b.top() + px(24.) {
                8.
            } else if d.position.y > b.bottom() - px(24.) {
                -8.
            } else {
                0.
            };
            offset.y = (offset.y + px(dy)).clamp(-scroll.max_offset().y, px(0.));
            if scroll.offset() != offset {
                scroll.set_offset(offset);
                d.slot = slot(&scroll, d.position, d.snapshot.len());
                cx.notify();
            }
        }
        if self.edge_pending {
            return;
        }
        self.edge_pending = true;
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(32))
                .await;
            let _ = cx.update(|w, cx| {
                let _ = view.update(cx, |v, cx| {
                    v.edge_pending = false;
                    if w.is_window_active() && w.is_visible() {
                        v.scroll_drag(w, cx)
                    } else {
                        v.drag = None;
                    }
                });
            });
        })
        .detach();
    }
}

pub fn wrap(
    name: String,
    row: gpui::Stateful<gpui::Div>,
    key: Option<Key>,
    index: usize,
    selected: bool,
    p: &Palette,
    drag: Option<&Drag>,
    cx: &mut Context<Preview>,
) -> gpui::Div {
    let moving = drag.is_some_and(|d| Some(d.key) == key);
    let mark = drag.and_then(|d| d.slot.map(|s| (s, d.snapshot.len())));
    let top = mark.is_some_and(|(s, len)| s == index && index < len);
    let bottom = mark.is_some_and(|(s, len)| s == len && index + 1 == len);
    let accent = p.accent;
    div()
        .relative()
        .flex()
        .flex_shrink_0()
        .items_center()
        .border_t_1()
        .border_color(rgb(p.line))
        .when(moving || selected, |el| el.bg(rgb(p.soft)))
        .child(
            div()
                .w(px(34.))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .text_color(rgb(if selected { accent } else { p.muted }))
                .when_some(key, |el, key| {
                    el.child(
                        div()
                            .id(("move", index))
                            .cursor_grab()
                            .py_3()
                            .px_2()
                            .child("⠿")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |view, e: &gpui::MouseDownEvent, w, cx| {
                                    if view.selected != navigation::SUBSCRIPTIONS {
                                        return;
                                    }
                                    let snapshot = view.keys();
                                    if snapshot.get(index) != Some(&key) {
                                        return;
                                    }
                                    view.order_focus.focus(w, cx);
                                    view.drag = Some(Drag {
                                        name: name.clone(),
                                        key,
                                        snapshot,
                                        position: e.position,
                                        slot: None,
                                    });
                                    view.scroll_drag(w, cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    )
                }),
        )
        .child(row.flex_1().min_w_0())
        .when(top || bottom, |el| {
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(3.))
                    .bg(rgb(accent))
                    .when(top, |line| line.top_0())
                    .when(bottom, |line| line.bottom_0()),
            )
        })
}

#[test]
fn first_last_cancel_and_noop() {
    assert_eq!(destination(0, 4, 4), Some((3, false)));
    assert_eq!(destination(3, 0, 4), Some((0, true)));
    for s in [1, 2, 5] {
        assert_eq!(destination(1, s, 4), None);
    }
    assert_eq!(
        slot(&ScrollHandle::new(), gpui::point(px(-1.), px(8.)), 3),
        None
    );
}
