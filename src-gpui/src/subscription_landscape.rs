use super::{Preview, theme::Palette};
use gpui::{
    Context, FontWeight, PathBuilder, Window, canvas, div, point, prelude::*, px, rgb, rgba,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Motion {
    last: Option<Instant>,
    phase: f32,
    pending: bool,
    pub stopped: bool,
    painted: std::rc::Rc<std::cell::Cell<bool>>,
}

impl Motion {
    pub fn pause(&mut self) {
        self.last = None;
    }

    fn tick(&mut self, window: &Window, cx: &mut Context<Preview>) -> f32 {
        if self.stopped || cx.reduce_motion() || !window.is_visible() || !window.is_window_active()
        {
            self.pause();
        } else if !self.pending {
            let now = Instant::now();
            if let Some(last) = self.last.replace(now) {
                self.phase += now.duration_since(last).as_secs_f32().min(0.15);
            }
            self.pending = true;
            cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(66))
                    .await;
                let _ = cx.update(|window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.motion.pending = false;
                        if view.motion.painted.get()
                            && !view.motion.stopped
                            && view.selected == crate::navigation::SUBSCRIPTIONS
                            && window.is_visible()
                            && window.is_window_active()
                            && !cx.reduce_motion()
                        {
                            cx.notify();
                        } else {
                            view.motion.pause();
                        }
                    });
                });
            })
            .detach();
        }
        self.phase
    }
}

// Sample one sheet per depth. Both wire directions share the same vertices.
fn ridge(layer: usize, x: f32, z: f32, t: f32) -> f32 {
    let u = x + 0.08 * z;
    let swell = |center: f32, width: f32| (-((u - center) / width).powi(2)).exp();
    let wave = (u * 15. + t * 0.55 + z * 2.).sin();
    let height = match layer {
        0 => 0.29 * swell(0.49 + 0.04 * (t * 0.38).sin(), 0.135) + 0.31 * swell(0.94, 0.21),
        1 => {
            0.51 * swell(0.73 + 0.045 * (t * 0.49).cos(), 0.091)
                + 0.17 * swell(0.54, 0.09)
                + 0.14 * swell(0.89, 0.16)
        }
        _ => 0.14 * swell(0.27, 0.14) + 0.16 * swell(0.85 + 0.055 * (t * 0.48).sin(), 0.2),
    };
    let base = [0.57, 0.71, 0.79][layer];
    base + 0.16 * z - height * (1. - 0.65 * z)
        + 0.046 * wave
        + 0.025 * (t * 0.73 + u * 25. + layer as f32).cos()
}

pub(super) fn mountains(
    t: f32,
    dark: bool,
    painted: std::rc::Rc<std::cell::Cell<bool>>,
    compact: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            if !b.intersects(&window.content_mask().bounds) {
                return;
            }
            painted.set(true);
            const N: usize = 96;
            const D: usize = 18;
            for (layer, color) in [0x588bffu32, 0x8955ff, 0x616aff].into_iter().enumerate() {
                let mut mesh = [[b.origin; N + 1]; D + 1];
                for (j, row) in mesh.iter_mut().enumerate() {
                    for (i, p) in row.iter_mut().enumerate() {
                        let x = i as f32 / N as f32;
                        let z = j as f32 / D as f32;
                        // Project each receding strip diagonally so the wires follow the slope.
                        let screen_x = x + 0.088 * z * (1. - x);
                        *p = b.origin
                            + point(
                                b.size.width * screen_x,
                                b.size.height * ridge(layer, screen_x, z, t),
                            );
                    }
                }
                for band in 0..12 {
                    let start = band * 8;
                    let end = start + 8;
                    let fade = ((band as f32 + 0.2) / 5.0).min(1.);
                    for (first, last, alpha, width) in
                        [(0, 0, 188., 1.15), (1, 5, 110., 0.75), (6, D, 62., 0.6)]
                    {
                        let mut path = PathBuilder::stroke(px(width));
                        for row in &mesh[first..=last] {
                            path.move_to(row[start]);
                            for &p in &row[start + 1..=end] {
                                path.line_to(p);
                            }
                        }
                        if first == 6 {
                            for i in start..end {
                                path.move_to(mesh[0][i]);
                                for row in &mesh[1..] {
                                    path.line_to(row[i]);
                                }
                            }
                        }
                        if let Ok(path) = path.build() {
                            let opacity = alpha
                                * fade
                                * [0.76, 1., 0.88][layer]
                                * if dark { 0.94 } else { 0.92 };
                            let tone = if dark {
                                [0x9caaff, 0xb093ff, 0x918eff][layer]
                            } else {
                                color
                            };
                            window.paint_path(path, rgba((tone << 8) | opacity as u32));
                        }
                    }
                }
            }
        },
    )
    .absolute()
    .right_0()
    .top_0()
    .w(gpui::relative(if compact { 0.57 } else { 0.73 }))
    .h(px(171.))
}

pub fn card(
    view: &mut Preview,
    p: &Palette,
    compact: bool,
    window: &Window,
    cx: &mut Context<Preview>,
) -> gpui::Div {
    let summary = view.subscription_workbench();
    let known = summary.active.is_some();
    #[cfg(not(feature = "subscription-owned-readback"))]
    let sample = crate::subscriptions::FIXTURES
        .iter()
        .find(|s| known && s.active);
    #[cfg(feature = "subscription-owned-readback")]
    let sample: Option<&crate::subscriptions::Sample> = None;
    let quota = sample.and_then(|s| s.remaining());
    let name = summary.active.unwrap_or_else(|| "未确认".into());
    let dark = p.text > 0x808080;
    view.motion.painted.set(false);
    let t = view.motion.tick(window, cx);
    let detail = sample.map_or("节点、到期日与更新时间未提供".into(), |s| {
        format!(
            "{} 个节点       |       {} 到期       |       更新时间未提供",
            s.nodes, s.expiry
        )
    });
    div()
        .relative()
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(px(13.))
        .border_1()
        .border_color(rgb(p.line))
        .bg(rgb(if dark { 0x191923 } else { 0xf8f7ff }))
        .px_5()
        .pt_3()
        .pb_2()
        .child(mountains(t, dark, view.motion.painted.clone(), compact))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(if known { p.success } else { p.muted }))
                        .child(if known {
                            "●  当前使用"
                        } else {
                            "当前使用"
                        }),
                )
                .child(div().text_2xl().font_weight(FontWeight::BOLD).child(name))
                .child(div().text_sm().text_color(rgb(p.muted)).child("剩余流量"))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap_2()
                        .child(
                            div()
                                .text_2xl()
                                .font_weight(FontWeight::BOLD)
                                .child(quota.map_or("未提供".into(), |(r, _)| format!("{r} GB"))),
                        )
                        .when_some(quota, |el, (_, total)| {
                            el.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(p.muted))
                                    .child(format!("/ {total} GB")),
                            )
                        }),
                )
                .when(quota.is_none(), |el| el.child(div().h(px(22.))))
                .when_some(quota, |el, (r, total)| {
                    let f = r as f32 / total as f32;
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .child(
                                div()
                                    .w(px(if compact { 110. } else { 216. }))
                                    .h(px(7.))
                                    .rounded_full()
                                    .bg(rgb(p.line))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(f))
                                            .rounded_full()
                                            .bg(rgb(0x675df6)),
                                    ),
                            )
                            .child(format!("{:.0}%", 100. * f)),
                    )
                })
                .child(
                    div()
                        .mt_2()
                        .border_t_1()
                        .border_color(rgb(p.line))
                        .pt_2()
                        .text_sm()
                        .text_color(rgb(p.muted))
                        .child(detail),
                ),
        )
}
