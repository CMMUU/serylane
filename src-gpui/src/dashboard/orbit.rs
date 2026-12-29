//! The independent entry manages subscriptions, not system proxy state. Its
//! controls are limited to operations the entry can actually carry out.
use super::{
    workspace::{Btn, Layout},
    *,
};

impl Dashboard {
    pub(super) fn orbit_hero(
        &self,
        l: Layout,
        p: Ink,
        moving: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let active = current(&self.frame.state);
        let empty = self.frame.state.rows.is_empty();
        let isolated = self.local.is_some();
        let pad = (l.width * 0.034).clamp(20., 40.);
        let height = l.hero();
        let art_height = height.min(l.width * 0.418);
        let center = l.width * if l.narrow { 0.75 } else { 0.724 };
        let name = active.map(|r| r.name.clone()).unwrap_or_else(|| {
            if empty {
                "从订阅开始".into()
            } else {
                "选择一条订阅".into()
            }
        });
        let title_size = (l.width * 0.045).clamp(25., 54.);
        let long = name.chars().count() > 10;
        let label = if active.is_some() {
            "当前订阅"
        } else if empty {
            "欢迎使用 Serylane"
        } else {
            "尚未选用"
        };
        let channel = if isolated {
            "独立预览库"
        } else {
            "主程序订阅"
        };
        let status = if long { title_size * 0.83 } else { title_size };
        let mut actions = row().gap(px(12.)).mt(px(if l.short { 16. } else { 30. }));
        if empty && isolated {
            actions = actions.child(
                self.button(
                    "first-import",
                    Btn::new("导入订阅").icon(Glyph::Plus).accent(),
                    Intent::Show(Sheet::Import),
                    p,
                    cx,
                )
                .h(px(40.))
                .px_5(),
            );
        } else if empty {
            actions = actions.child(
                self.button(
                    "first-manage",
                    Btn::new("前往完整管理").icon(Glyph::Arrow).accent(),
                    Intent::Manage,
                    p,
                    cx,
                )
                .h(px(40.))
                .px_5(),
            );
        } else {
            actions = actions.child(
                self.button(
                    "change-subscription",
                    Btn::new(if active.is_some() {
                        "切换订阅"
                    } else {
                        "选择订阅"
                    })
                    .icon(Glyph::Swap)
                    .accent(),
                    Intent::Go(Page::Library),
                    p,
                    cx,
                )
                .h(px(40.))
                .px(px(if l.narrow { 10. } else { 20. })),
            );
            if let Some(r) = active {
                actions = actions.child(
                    self.button(
                        "refresh-current",
                        Btn::new("更新订阅").icon(Glyph::Refresh),
                        Intent::Run(Action::Refresh(r.id)),
                        p,
                        cx,
                    )
                    .h(px(40.))
                    .px(px(if l.narrow { 10. } else { 16. })),
                );
            }
        }
        let mut detail = row().w_full().gap_2();
        if let Some(r) = active {
            detail = detail
                .child(bold(
                    r.nodes
                        .map(|n| format!("{n} 节点"))
                        .unwrap_or_else(|| "节点未知".into()),
                    14.,
                    p.blue,
                ))
                .child(
                    text(format!("·  更新于 {}", updated(r)), 13., p.quiet)
                        .flex_1()
                        .truncate(),
                );
        } else {
            let hint = if !empty {
                "选中后查看节点数量和流量用量"
            } else if isolated {
                "仅在确认后读取剪贴板中的订阅链接"
            } else {
                "添加订阅后，可在这里快速切换"
            };
            detail = detail.child(text(hint, 13., p.quiet).truncate().flex_1());
        }
        let bg = if p.dark {
            (0x1b182a, 0x292040)
        } else {
            (0xf6f5ff, 0xe8e3fc)
        };
        group(p)
            .relative()
            .w_full()
            .h(px(height))
            .rounded(px(16.))
            .bg(linear_gradient(
                125.,
                linear_color_stop(rgb(bg.0), 0.),
                linear_color_stop(rgb(bg.1), 1.),
            ))
            .child(
                div()
                    .absolute()
                    .top(px((height - art_height) / 2. - 1.))
                    .left(px(center - art_height * (368. / 464.)))
                    .child(atlas::orbit(art_height, moving, p.dark)),
            )
            .child(
                col()
                    .relative()
                    .h_full()
                    .justify_center()
                    .pl(px(pad))
                    .w(px((l.width * 0.545).max(262.)))
                    .flex_shrink_0()
                    .child(
                        row()
                            .gap_2()
                            .mb(px(if l.short { 9. } else { 17. }))
                            .child(dot(if active.is_some() { p.positive } else { p.blue }))
                            .child(bold(
                                label,
                                13.,
                                if active.is_some() { p.positive } else { p.blue },
                            ))
                            .child(text("/", 13., p.quiet).mx_1())
                            .child(icon(
                                if isolated { Glyph::Lock } else { Glyph::Shield },
                                14.,
                                p.quiet,
                            ))
                            .child(text(channel, 12., p.quiet)),
                    )
                    .child(
                        bold(name, status, p.strong)
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .w_full(),
                    )
                    .child(detail.mt(px(5.)))
                    .child(actions),
            )
    }

    fn toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        enabled: bool,
        action: Intent,
        p: Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let track = if on {
            p.fill
        } else if p.dark {
            0x666278
        } else {
            0xaba7c3
        };
        let knob = if on { p.on_fill } else { 0xffffff };
        let description = if on { "已开启" } else { "已关闭" };
        row()
            .id(id)
            .role(Role::Button)
            .aria_label(format!("{label}，{description}"))
            .aria_selected(on)
            .h(px(48.))
            .w_full()
            .rounded(px(6.))
            .justify_between()
            .border_1()
            .border_color(transparent_black())
            .when(enabled, |el| {
                el.cursor_pointer()
                    .tab_index(0)
                    .tab_stop(self.sheet.is_none())
                    .focus_visible(move |s| s.border_color(rgb(p.blue)))
                    .hover(move |s| s.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |v, _, w, cx| v.act(action, w, cx)))
            })
            .child(bold(label, 13.5, if enabled { p.strong } else { p.quiet }))
            .child(
                row()
                    .w(px(36.))
                    .h(px(21.))
                    .rounded_full()
                    .px(px(3.))
                    .when(on, |el| el.justify_end())
                    .bg(rgb(track))
                    .child(dot(knob).size(px(15.))),
            )
    }

    pub(super) fn telemetry(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        // Match the overview fold, including the 6 px inset, 18 px gutter and
        // 30 px bottom margin. Short windows still get a readable, scrollable card.
        let height = (l.height - l.bar() - 6. - l.hero() - 18. - 30.).clamp(244., 360.);
        let pad = (l.width * 0.026).clamp(15., 26.);
        let current = current(&self.frame.state);
        let total = current.and_then(|r| r.total).filter(|n| *n > 0);
        let left = current.and_then(|r| r.remaining);
        let used = total.zip(left).map(|(all, rest)| all.saturating_sub(rest));
        let level = used.zip(total).map(|(used, all)| used as f32 / all as f32);
        let line = div().w_full().h(px(1.)).bg(rgb(p.line)).flex_shrink_0();
        let reduce = cx.reduce_motion();
        let controls = group(p)
            .h(px(height))
            .p(px(pad))
            .rounded(px(16.))
            .justify_between()
            .child(bold("预览控制", 15., p.strong))
            .child(self.toggle(
                "sample",
                if cfg!(feature = "live-preview") || self.sampling {
                    "本机流量采样"
                } else {
                    "仅实装版可采样"
                },
                self.sampling,
                cfg!(feature = "live-preview") || self.sampling,
                Intent::Sampling(!self.sampling),
                p,
                cx,
            ))
            .child(line)
            .child(self.toggle(
                "motion",
                if reduce {
                    "系统已减少动效"
                } else {
                    "轨道动效"
                },
                !self.still && !reduce,
                !reduce,
                Intent::Motion(!self.still),
                p,
                cx,
            ))
            .child(div().w_full().h(px(1.)).bg(rgb(p.line)).flex_shrink_0())
            .child(
                col()
                    .gap_2()
                    .pt(px(9.))
                    .child(
                        row()
                            .gap_2()
                            .justify_between()
                            .child(
                                bold(
                                    current
                                        .map(|r| r.name.as_str())
                                        .unwrap_or("订阅流量")
                                        .to_owned(),
                                    13.5,
                                    p.strong,
                                )
                                .truncate()
                                .flex_1(),
                            )
                            .child(text(amount(total), 13., p.quiet)),
                    )
                    .child(
                        row()
                            .w_full()
                            .rounded_full()
                            .h(px(5.))
                            .bg(rgb(p.line))
                            .overflow_hidden()
                            .when_some(level, |bar, k| {
                                bar.child(div().h_full().w(relative(k)).bg(rgb(p.blue)))
                            }),
                    )
                    .child(
                        text(
                            if let Some(used) = used {
                                format!("已用 {}    /    剩余 {}", amount(Some(used)), amount(left))
                            } else if let Some(rest) = left {
                                format!("剩余 {}", amount(Some(rest)))
                            } else if current.is_some() {
                                "订阅未提供完整用量".into()
                            } else {
                                "选用订阅后查看用量".into()
                            },
                            12.,
                            p.quiet,
                        )
                        .truncate(),
                    ),
            )
            .when(l.narrow, |el| el.w_full())
            .when(!l.narrow, |el| el.w(px((l.width * 0.389).max(274.))));
        let meter = group(p)
            .p(px(pad))
            .rounded(px(16.))
            .h(px(height))
            .when(!l.narrow, |el| el.flex_1())
            .when(l.narrow, |el| el.w_full())
            .child(self.meter.clone());
        div()
            .flex()
            .gap(px(18.))
            .w_full()
            .flex_shrink_0()
            .when(l.narrow, |el| el.flex_col())
            .child(meter)
            .child(controls)
    }
}
