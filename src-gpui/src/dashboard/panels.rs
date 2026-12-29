use super::workspace::{Btn, CMD, Layout};
use super::*;

fn badge(g: Glyph, p: Ink) -> Div {
    row()
        .justify_center()
        .size(px(34.))
        .flex_shrink_0()
        .bg(rgb(p.tint))
        .rounded(px(10.))
        .child(icon(g, 18., p.blue))
}
fn explanation(
    g: Glyph,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    p: Ink,
) -> Div {
    row().gap_3().flex_1().child(badge(g, p)).child(
        col()
            .flex_1()
            .gap_1()
            .child(bold(title, 14., p.strong).truncate())
            .child(text(detail, 12.5, p.quiet)),
    )
}
fn pair(k: &str, v: impl Into<SharedString>, p: Ink) -> Div {
    row()
        .py_2()
        .justify_between()
        .gap_4()
        .child(text(k.to_owned(), 13., p.quiet))
        .child(bold(v, 13.5, p.strong).truncate())
}
fn eyebrow(label: &'static str, p: Ink) -> Div {
    bold(label, 14., p.strong).mt_1()
}

impl Dashboard {
    pub(super) fn getting_started(&self, _l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let isolated = self.local.is_some();
        let instructions = if isolated {
            [
                (
                    Glyph::Paste,
                    "复制订阅链接",
                    "从服务商处复制一条 HTTPS 订阅链接。",
                ),
                (
                    Glyph::Lock,
                    "导入到独立库",
                    "确认后才会读取剪贴板并直连下载，不显示链接内容。",
                ),
                (
                    Glyph::Layers,
                    "选用订阅",
                    "这里的操作不会启动系统代理，也不会改动正式版配置。",
                ),
            ]
        } else {
            [
                (
                    Glyph::Arrow,
                    "打开完整管理",
                    "在主程序中添加订阅，保存后即可在这里查看。",
                ),
                (
                    Glyph::Layers,
                    "选用订阅",
                    "查看剩余流量和节点数量，按需要调整订阅顺序。",
                ),
                (
                    Glyph::Pulse,
                    "检查连接",
                    "选用可用的订阅后，即可测速或进行 AI 健康检查。",
                ),
            ]
        };
        col()
            .gap_3()
            .child(eyebrow("开始使用", p))
            .child(
                group(p)
                    .px_5()
                    .children(instructions.into_iter().enumerate().map(|(i, (g, t, s))| {
                        row()
                            .py_4()
                            .when(i > 0, |r| r.border_t_1().border_color(rgb(p.line)))
                            .child(explanation(g, t, s, p))
                    })),
            )
            .child(row().child(self.button(
                "empty-reload",
                Btn::new("重新读取订阅库").icon(Glyph::Refresh).link(),
                Intent::Run(Action::Read),
                p,
                cx,
            )))
    }
    pub(super) fn nodes_page(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let s = &self.frame.state;
        let isolated = self.local.is_some();
        if s.rows.is_empty() {
            return self.getting_started(l, p, cx);
        }
        let active = current(s);
        let hint = if isolated {
            "独立预览库只读取配置中的节点数，不会连接节点或启动代理。"
        } else if self.frame.testing {
            "正在读取最新检测进度，可以切换到其他页面。"
        } else if active.is_none() {
            "请先选用有可用配置的订阅，再运行检测。"
        } else {
            match s.test_target {
                TestTarget::Ai => "启动核心后可检查当前 AI 策略。常规测速请切换至自选节点模式。",
                TestTarget::Manual => {
                    "启动核心后可对当前订阅测速。AI 健康检查仅适用于 AI 代理模式。"
                }
                TestTarget::Direct => "直连模式不使用代理节点。请在完整管理切换为规则或全局模式。",
                TestTarget::Setup => "请在完整管理的 AI 代理页生成策略，再进行健康检查。",
                TestTarget::Unavailable => "请在完整管理核对选用的订阅及代理模式。",
            }
        };
        let summary = group(p).px_5().py_4().gap_4().child(
            row()
                .gap_3()
                .child(explanation(
                    Glyph::Route,
                    active
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| "尚未选用订阅".into()),
                    hint,
                    p,
                ))
                .child(self.button(
                    "select-profile",
                    Btn::new("切换订阅").small(),
                    Intent::Go(Page::Library),
                    p,
                    cx,
                )),
        );
        let mut view = col().gap_4().child(summary);
        if !isolated {
            view = view.child(self.tools(l, p, cx))
        }
        let n = s.rows.len();
        let maximum = self
            .catalog
            .by_nodes
            .first()
            .and_then(|i| s.rows[*i].nodes)
            .unwrap_or_default()
            .max(1);
        let height = (l.height - if isolated { 298. } else { 382. })
            .max(145.)
            .min(n as f32 * 58.);
        let bars = group(p).px_5().py_1().child(
            uniform_list(
                "node-summary",
                n,
                cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let index = *view.catalog.by_nodes.get(i)?;
                            let r = view.frame.state.rows.get(index)?;
                            let active = view.frame.state.active == Some(r.id);
                            let name = r.name.clone();
                            let id = r.id;
                            let share = r.nodes.map(|n| n as f32 / maximum as f32);
                            Some(
                                row()
                                    .w_full()
                                    .gap_4()
                                    .h(px(58.))
                                    .when(i != 0, |el| el.border_t_1().border_color(rgb(p.line)))
                                    .child(
                                        col()
                                            .w(px(if l.narrow { 124. } else { 190. }))
                                            .child(
                                                bold(
                                                    name.clone(),
                                                    13.,
                                                    if active { p.blue } else { p.body },
                                                )
                                                .truncate(),
                                            )
                                            .when(active, |c| {
                                                c.child(text("当前订阅", 11., p.positive))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .h(px(7.))
                                            .flex_1()
                                            .bg(rgb(p.hover))
                                            .rounded_full()
                                            .overflow_hidden()
                                            .when_some(share, |el, v| {
                                                el.child(
                                                    div()
                                                        .h_full()
                                                        .rounded_full()
                                                        .bg(rgb(if active {
                                                            p.fill
                                                        } else if p.dark {
                                                            0x54698c
                                                        } else {
                                                            0xabbfdf
                                                        }))
                                                        .w(relative(v)),
                                                )
                                            }),
                                    )
                                    .child(
                                        text(nodes(r), 13., p.body)
                                            .w(px(65.))
                                            .text_right()
                                            .truncate(),
                                    )
                                    .child(
                                        view.button(
                                            ("nodes-row", i),
                                            Btn::glyph("详情", Glyph::Right)
                                                .help(format!("查看 {name}"))
                                                .small(),
                                            Intent::Show(Sheet::Detail(id)),
                                            p,
                                            cx,
                                        ),
                                    ),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .w_full()
            .h(px(height))
            .track_scroll(&self.nodes_scroll),
        );
        view.child(
            row()
                .justify_between()
                .child(eyebrow("节点分布", p))
                .child(text("按节点数排列", 12., p.quiet)),
        )
        .child(bars)
        .child(text(
            "各订阅分别统计，未去重。节点数量不代表可用性。",
            12.,
            p.quiet,
        ))
    }

    pub(super) fn activity(&self, _l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let view = col().gap_4().child(
            row()
                .gap_3()
                .child(explanation(
                    Glyph::Clock,
                    "本次会话",
                    "仅保留最近 50 条操作，退出后清空。",
                    p,
                ))
                .child(
                    self.button(
                        "clear",
                        Btn::new("清空")
                            .icon(Glyph::Clear)
                            .small()
                            .disabled(self.entries.is_empty()),
                        Intent::Clear,
                        p,
                        cx,
                    ),
                ),
        );
        if self.entries.is_empty() {
            return view.child(
                group(p)
                    .items_center()
                    .py(px(56.))
                    .gap_2()
                    .child(icon(Glyph::Clock, 30., p.quiet))
                    .child(bold("暂无操作记录", 16., p.strong))
                    .child(text(
                        "导入、刷新或选用订阅后，结果会显示在这里。",
                        13.,
                        p.quiet,
                    ))
                    .child(self.button(
                        "activity-library",
                        Btn::new("查看订阅库").link(),
                        Intent::Go(Page::Library),
                        p,
                        cx,
                    )),
            );
        }
        let mut history = group(p).px_5();
        for (i, e) in self.entries.iter().enumerate() {
            let (g, c, bg) = if e.error {
                (Glyph::Warning, p.danger, p.warning_bg)
            } else {
                (Glyph::Tick, p.positive, p.success_bg)
            };
            let age = e.when.elapsed().as_secs();
            let elapsed = if age < 60 {
                "刚刚".into()
            } else if age < 3600 {
                format!("{} 分钟前", age / 60)
            } else {
                format!("{} 小时前", age / 3600)
            };
            history = history.child(
                row()
                    .gap_3()
                    .py_4()
                    .when(i != 0, |r| r.border_t_1().border_color(rgb(p.line)))
                    .child(
                        row()
                            .size(px(28.))
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(bg))
                            .child(icon(g, 15., c)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap_1()
                            .child(bold(e.title.clone(), 13.5, p.strong).truncate())
                            .child(text(
                                e.message.clone(),
                                12.5,
                                if e.error { p.danger } else { p.quiet },
                            )),
                    )
                    .child(text(elapsed, 12., p.quiet)),
            );
        }
        view.child(history)
    }

    pub(super) fn preferences(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let mut themes = row()
            .gap(px(if l.narrow { 6. } else { 12. }))
            .flex_shrink_0();
        for (i, mode) in Appearance::ALL.into_iter().enumerate() {
            let selected = self.theme == mode;
            let symbol = match mode {
                Appearance::System => Glyph::Screen,
                Appearance::Day => Glyph::Sun,
                Appearance::Dusk => Glyph::Moon,
                Appearance::Iris => Glyph::Palette,
            };
            let q = if mode == Appearance::System {
                p
            } else {
                mode.resolve(WindowAppearance::Light)
            };
            let preview = row()
                .overflow_hidden()
                .h(px(74.))
                .w_full()
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(q.line))
                .bg(rgb(q.canvas))
                .child(
                    col()
                        .h_full()
                        .w(relative(0.25))
                        .bg(rgb(q.rail))
                        .p(px(5.))
                        .gap_1()
                        .child(div().size(px(9.)).rounded(px(3.)).bg(rgb(q.fill)))
                        .child(div().h(px(6.)).bg(rgb(q.tint)).rounded(px(2.))),
                )
                .child(
                    col()
                        .p(px(6.))
                        .gap_1()
                        .flex_1()
                        .child(
                            div()
                                .h(px(4.))
                                .w(relative(0.36))
                                .bg(rgb(q.body))
                                .rounded(px(2.)),
                        )
                        .child(
                            div()
                                .h(px(31.))
                                .w_full()
                                .relative()
                                .rounded(px(3.))
                                .overflow_hidden()
                                .bg(rgb(q.soft))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(atlas::orbit(31., false, q.dark)),
                        )
                        .child(div().h(px(5.)).w_full().bg(rgb(q.tint)).rounded(px(2.))),
                );
            themes = themes.child(
                col()
                    .id(("skin", i))
                    .role(Role::Button)
                    .aria_label(mode.label())
                    .aria_selected(selected)
                    .tab_index(0)
                    .tab_stop(self.sheet.is_none())
                    .gap_2()
                    .p(px(7.))
                    .flex_1()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if selected { p.blue } else { p.line }))
                    .rounded(px(11.))
                    .bg(rgb(if selected { p.tint } else { p.card }))
                    .hover(move |s| s.border_color(rgb(p.blue)))
                    .focus_visible(move |s| s.border_color(rgb(p.strong)))
                    .child(preview)
                    .child(
                        row()
                            .gap_1()
                            .justify_center()
                            .when(!l.narrow, |r| {
                                r.child(icon(symbol, 14., if selected { p.blue } else { p.quiet }))
                            })
                            .child(bold(
                                mode.label(),
                                12.,
                                if selected { p.blue } else { p.body },
                            ))
                            .when(selected, |r| r.child(icon(Glyph::Tick, 13., p.blue))),
                    )
                    .on_click(cx.listener(move |v, _, w, cx| v.act(Intent::Theme(mode), w, cx))),
            );
        }
        let mut prefs = group(p).px(px(if l.narrow { 12. } else { 18. }));
        for (i, (g, label, detail, a, b, val)) in [
            (
                Glyph::List,
                "列表密度",
                "调整订阅行高。",
                "舒适",
                "紧凑",
                self.dense,
            ),
            (
                Glyph::Palette,
                "动态效果",
                "尊重系统的减少动态效果设置。",
                "跟随系统",
                "减少",
                self.still,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let op = |x| {
                if i == 0 {
                    Intent::Density(x)
                } else {
                    Intent::Motion(x)
                }
            };
            prefs = prefs.child(
                row()
                    .gap_2()
                    .py_4()
                    .when(i != 0, |r| r.border_t_1().border_color(rgb(p.line)))
                    .child(explanation(g, label, detail, p))
                    .child(self.button(
                        ("normal", i),
                        Btn::new(a).small().selected(!val),
                        op(false),
                        p,
                        cx,
                    ))
                    .child(self.button(
                        ("reduced", i),
                        Btn::new(b).small().selected(val),
                        op(true),
                        p,
                        cx,
                    )),
            );
        }
        let mut shortcuts = group(p)
            .px_5()
            .py_2()
            .child(pair("快速查找", format!("{CMD}K"), p))
            .child(pair("切换页面", format!("{CMD}1 – 5"), p))
            .child(pair("重新读取订阅库", format!("{CMD}R"), p))
            .child(pair("切换外观", "T", p));
        if self.local.is_some() {
            shortcuts = shortcuts.child(pair("导入订阅", format!("{CMD}I"), p));
        }
        col()
            .gap_4()
            .child(
                row()
                    .justify_between()
                    .child(eyebrow("外观", p))
                    .child(text("仅对本次会话生效", 12., p.quiet)),
            )
            .child(themes)
            .child(prefs)
            .child(eyebrow("快捷键", p))
            .child(shortcuts)
            .child(row().gap_2().child(atlas::logo(26.)).child(text(
                format!(
                    "{}  ·  Preview {}",
                    atlas::PRODUCT,
                    env!("CARGO_PKG_VERSION")
                ),
                12.,
                p.quiet,
            )))
    }

    pub(super) fn overlay(
        &self,
        sheet: Sheet,
        l: Layout,
        p: Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let quick = sheet == Sheet::Quick;
        let title = match sheet {
            Sheet::Import => "导入订阅",
            Sheet::Quick => "快速查找",
            Sheet::Detail(_) => "订阅详情",
            Sheet::Order => "显示顺序",
        };
        let mut content = col()
            .id("sheet-card")
            .role(Role::Dialog)
            .aria_label(title)
            .occlude()
            .bg(rgb(p.card))
            .p(px(22.))
            .gap_4()
            .w(px(if quick { 510. } else { 454. }))
            .max_w(relative(0.94))
            .max_h(relative(0.92))
            .rounded(px(18.))
            .border_1()
            .border_color(rgb(p.line))
            .shadow_xl()
            .on_mouse_down_out(cx.listener(|v, _, w, cx| v.close(w, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(!quick, |el| {
                el.child(
                    row()
                        .justify_between()
                        .flex_shrink_0()
                        .child(bold(title, 18., p.strong))
                        .child(self.button(
                            "close",
                            Btn::glyph("关闭", Glyph::Close).dialog(),
                            Intent::Close,
                            p,
                            cx,
                        )),
                )
            });
        let body = match sheet {
            Sheet::Quick => self.quick_panel(l, p, cx),
            Sheet::Detail(id) => self.detail(id, p, cx),
            Sheet::Import => col()
                .gap_4()
                .child(explanation(
                    Glyph::Paste,
                    "从剪贴板导入",
                    "先复制服务商提供的 HTTPS 订阅链接，确认后读取剪贴板并直连下载。",
                    p,
                ))
                .child(
                    text(
                        "仅保存在独立预览库。重复导入同一地址会更新原订阅。",
                        13.,
                        p.body,
                    )
                    .p_3()
                    .rounded(px(10.))
                    .bg(rgb(p.soft)),
                )
                .when_some(
                    self.banner
                        .as_ref()
                        .filter(|e| e.error && e.title == "导入订阅"),
                    |el, e| el.child(text(e.message.clone(), 13., p.danger)),
                )
                .child(
                    row()
                        .gap_2()
                        .justify_end()
                        .child(self.button(
                            "cancel",
                            Btn::new("取消").dialog(),
                            Intent::Close,
                            p,
                            cx,
                        ))
                        .child(self.button(
                            "paste",
                            Btn::new("读取并导入").accent().dialog(),
                            Intent::Paste,
                            p,
                            cx,
                        )),
                ),
            Sheet::Order => col()
                .gap_2()
                .children(Order::ALL.into_iter().enumerate().map(|(i, o)| {
                    self.button(
                        ("sort", i),
                        Btn::new(o.label()).selected(o == self.order).dialog(),
                        Intent::Sort(o),
                        p,
                        cx,
                    )
                    .justify_start()
                }))
                .child(text(
                    "仅影响当前列表显示，不会重写订阅的顺序。",
                    12.,
                    p.quiet,
                )),
        };
        content = content.child(
            col()
                .id("sheet-content")
                .min_h_0()
                .overflow_y_scroll()
                .child(body.flex_shrink_0()),
        );
        row()
            .id("scrim")
            .absolute()
            .inset_0()
            .size_full()
            .justify_center()
            .occlude()
            .bg(rgba(if p.dark { 0x0307119a } else { 0x10264a50 }))
            .child(content)
    }

    fn detail(&self, id: Uuid, p: Ink, cx: &mut Context<Self>) -> Div {
        let Some(r) = find(&self.frame.state, id) else {
            return col().child(text("订阅已移除", 14., p.quiet));
        };
        let active = self.frame.state.active == Some(id);
        let mut metrics = col()
            .rounded(px(12.))
            .bg(rgb(p.soft))
            .p_3()
            .child(pair("节点", nodes(r), p))
            .child(pair("剩余流量", amount(r.remaining), p))
            .child(pair("最近更新", updated(r), p));
        if self.local.is_none() {
            metrics = metrics.child(pair(
                "AI 代理策略",
                if r.ai { "已启用" } else { "未启用" },
                p,
            ));
        }
        let ops = row()
            .gap_2()
            .justify_end()
            .child(self.button(
                "refresh-one",
                Btn::new("刷新").icon(Glyph::Refresh).dialog(),
                Intent::Run(Action::Refresh(id)),
                p,
                cx,
            ))
            .child(
                self.button(
                    "use-one",
                    Btn::new(if active { "已选用" } else { "选用订阅" })
                        .disabled(active || r.revision.is_none())
                        .accent()
                        .dialog(),
                    Intent::Run(Action::Activate(id)),
                    p,
                    cx,
                ),
            );
        col()
            .gap_3()
            .child(
                row()
                    .gap_2()
                    .child(badge(Glyph::Layers, p))
                    .child(bold(r.name.clone(), 16., p.strong).flex_1())
                    .when_some(issue(r), |el, msg| el.child(text(msg, 12., p.danger))),
            )
            .child(metrics)
            .child(
                row()
                    .gap_2()
                    .child(text("调整原始顺序", 13., p.body).flex_1())
                    .child(self.button(
                        "earlier",
                        Btn::new("上移").small().icon(Glyph::Up).dialog(),
                        Intent::Shift(id, -1),
                        p,
                        cx,
                    ))
                    .child(self.button(
                        "later",
                        Btn::new("下移").small().icon(Glyph::Down).dialog(),
                        Intent::Shift(id, 1),
                        p,
                        cx,
                    )),
            )
            .when_some(self.feedback(p, cx), |el, bar| el.child(bar))
            .child(ops)
    }
}
