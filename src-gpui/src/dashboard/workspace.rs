use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub narrow: bool,
    pub short: bool,
    pub gutter: f32,
    pub width: f32,
    pub height: f32,
}
impl Layout {
    pub(super) fn bar(self) -> f32 {
        if self.short { 54. } else { 68. }
    }

    pub(super) fn hero(self) -> f32 {
        (self.height * 0.437)
            .min(self.width * 0.34)
            .clamp(234., 400.)
    }

    pub fn at(view: Size<Pixels>) -> Self {
        let width = f32::from(view.width);
        let gutter = if width < 760. {
            16.
        } else if width < 1050. {
            24.
        } else {
            34.
        };
        let body = width - 76. - gutter * 2.;
        Self {
            narrow: body < 680.,
            short: f32::from(view.height) < 630.,
            gutter,
            width: body.min(1312. - gutter * 2.),
            height: f32::from(view.height),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Plain,
    Ghost,
    Accent,
    Link,
}
pub(super) struct Btn {
    label: SharedString,
    glyph: Option<Glyph>,
    tone: Tone,
    hidden: bool,
    small: bool,
    disabled: bool,
    overlay: bool,
    selected: Option<bool>,
    help: Option<String>,
}
impl Btn {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            glyph: None,
            tone: Tone::Plain,
            hidden: false,
            small: false,
            disabled: false,
            overlay: false,
            selected: None,
            help: None,
        }
    }
    pub fn icon(mut self, glyph: Glyph) -> Self {
        self.glyph = Some(glyph);
        self
    }
    pub fn glyph(label: impl Into<SharedString>, glyph: Glyph) -> Self {
        Self::new(label).icon(glyph).hide(true).ghost()
    }
    pub fn hide(mut self, yes: bool) -> Self {
        self.hidden = yes;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn disabled(mut self, yes: bool) -> Self {
        self.disabled = yes;
        self
    }
    pub fn accent(mut self) -> Self {
        self.tone = Tone::Accent;
        self
    }
    pub fn ghost(mut self) -> Self {
        self.tone = Tone::Ghost;
        self
    }
    pub fn link(mut self) -> Self {
        self.tone = Tone::Link;
        self
    }
    pub fn dialog(mut self) -> Self {
        self.overlay = true;
        self
    }
    pub fn selected(mut self, yes: bool) -> Self {
        self.selected = Some(yes);
        self
    }
    pub fn help(mut self, info: String) -> Self {
        self.help = Some(info);
        self
    }
}
pub(super) const CMD: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl+"
};

#[derive(Clone)]
struct Drag(Uuid, String, usize);

struct Help(SharedString, Ink);
impl Render for Help {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(self.0.clone(), 12.5, self.1.strong)
            .max_w(px(298.))
            .rounded(px(7.))
            .shadow_md()
            .border_1()
            .border_color(rgb(self.1.line))
            .px_3()
            .py_1()
            .bg(rgb(self.1.card))
    }
}
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .rounded(px(9.))
            .bg(rgb(0x2357d8))
            .shadow_lg()
            .px_3()
            .py_2()
            .gap_2()
            .max_w(px(260.))
            .child(icon(Glyph::Grip, 16., 0xffffff))
            .child(bold(self.1.clone(), 13., 0xffffff).truncate())
    }
}

impl Dashboard {
    pub(super) fn spinner(&self, pigment: u32, n: f32, cx: &App) -> Svg {
        let glyph = icon(Glyph::Spinner, n, pigment);
        if self.still || cx.reduce_motion() {
            glyph
        } else {
            glyph.with_timed_transformation(
                TimedTransformation::rotation(
                    Duration::from_millis(880),
                    Transformation::default(),
                )
                .with_max_fps(24.),
            )
        }
    }

    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        spec: Btn,
        intent: Intent,
        p: Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let isolated = self.local.is_some();
        let work = match intent {
            Intent::Run(op) => Some(Work::from(op)),
            Intent::Paste => Some(Work::Paste),
            Intent::Shift(id, _) => Some(Work::Move(id)),
            _ => None,
        };
        let loading =
            work.is_some() && self.presented_work() == work && !matches!(intent, Intent::Shift(..));
        let disabled = spec.disabled
            || (work.is_some() && self.presented_work().is_some())
            || match intent {
                Intent::Run(op @ Action::Test { .. }) => !can_send(&self.frame, isolated, op),
                Intent::Manage => isolated || self.presented_work().is_some(),
                Intent::Paste | Intent::Show(Sheet::Import) => !isolated || self.busy,
                Intent::Shift(id, delta) => neighbor(&self.frame.state, id, delta).is_none(),
                _ => false,
            };
        let selected = spec.selected == Some(true);
        let solid = spec.tone == Tone::Accent;
        let quiet = matches!(spec.tone, Tone::Ghost | Tone::Link);
        let height = if spec.small { 30. } else { 35. };
        let dim = disabled && !loading;
        let fg = if dim {
            p.quiet
        } else if solid {
            p.on_fill
        } else if selected || spec.tone == Tone::Link {
            p.blue
        } else {
            p.body
        };
        let border = if !quiet && !solid && !selected {
            rgb(p.line).into()
        } else {
            transparent_black()
        };
        let base = if selected {
            rgb(p.tint).into()
        } else if solid && !dim {
            rgb(p.fill).into()
        } else if quiet {
            transparent_black()
        } else if dim {
            rgb(p.soft).into()
        } else {
            rgb(p.card).into()
        };
        let description = SharedString::from(spec.help.unwrap_or_else(|| spec.label.to_string()));
        let mut btn = row()
            .id(id)
            .role(Role::Button)
            .aria_label(description.clone())
            .when(spec.hidden, |b| {
                b.tooltip(move |_, cx| cx.new(|_| Help(description.clone(), p)).into())
            })
            .h(px(height))
            .gap(px(6.))
            .flex_shrink_0()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(base)
            .when(spec.hidden, |el| el.w(px(height)))
            .when(!spec.hidden, |el| {
                el.px(px(if spec.small { 9. } else { 12. }))
            })
            .when_some(spec.selected, |el, selected| el.aria_selected(selected))
            .when(!disabled, |el| {
                el.tab_index(0)
                    .tab_stop(self.sheet.is_some() == spec.overlay)
                    .cursor_pointer()
                    .focus_visible(move |s| {
                        s.border_color(rgb(if solid { p.strong } else { p.blue }))
                    })
                    .hover(move |s| {
                        s.bg(rgb(if solid {
                            p.pressed
                        } else if selected {
                            p.tint
                        } else {
                            p.hover
                        }))
                    })
                    .active(move |s| s.bg(rgb(if solid { p.pressed } else { p.tint })))
                    .on_click(cx.listener(move |v, _, window, cx| v.act(intent, window, cx)))
            });
        let after = matches!(spec.glyph, Some(Glyph::Right | Glyph::Arrow)) && !spec.hidden;
        if loading {
            btn = btn.child(self.spinner(fg, 15., cx));
        } else if !after && let Some(g) = spec.glyph {
            btn = btn.child(icon(g, if spec.small { 15. } else { 17. }, fg));
        }
        if !spec.hidden {
            let label = if let Some(current) = work.filter(|_| loading) {
                current.pending().into()
            } else {
                spec.label
            };
            btn =
                btn.child(bold(label, if spec.small { 12.5 } else { 13. }, fg).whitespace_nowrap());
        }
        if after
            && !loading
            && let Some(g) = spec.glyph
        {
            btn = btn.child(icon(g, 15., fg));
        }
        btn
    }

    pub(super) fn sidebar(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Stateful<Div> {
        let isolated = self.local.is_some();
        let mut nav = col()
            .id("atlas-nav")
            .role(Role::Navigation)
            .aria_label("工作区")
            .h_full()
            .items_center()
            .flex_shrink_0()
            .bg(rgb(p.rail))
            .border_r_1()
            .border_color(rgb(p.line))
            .w(px(76.))
            .py(px(if l.short { 16. } else { 30. }))
            .child(atlas::logo(36.))
            .child(div().h(px(if l.short { 21. } else { 34. })).flex_shrink_0());
        for (i, page) in Page::ALL.into_iter().enumerate() {
            let here = self.page == page;
            let color = if here { p.blue } else { p.quiet };
            let label = if page == Page::Nodes && isolated {
                "节点概览"
            } else {
                page.label()
            };
            if page == Page::Settings {
                nav = nav.child(div().flex_1().min_h(px(6.)));
            }
            nav = nav.child(
                row()
                    .id(("section", i))
                    .role(Role::Button)
                    .aria_label(label)
                    .aria_selected(here)
                    .aria_keyshortcuts(format!("{}{}", CMD, i + 1))
                    .tab_index(0)
                    .tab_stop(self.sheet.is_none())
                    .size(px(44.))
                    .rounded(px(11.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(transparent_black())
                    .mb(px(6.))
                    .cursor_pointer()
                    .focus_visible(move |s| s.border_color(rgb(p.blue)))
                    .when(here, |r| r.bg(rgb(p.tint)))
                    .when(!here, |r| r.hover(move |s| s.bg(rgb(p.hover))))
                    .active(move |s| s.bg(rgb(p.tint)))
                    .on_click(cx.listener(move |v, _, w, cx| v.go(page, w, cx)))
                    .tooltip(move |_, cx| {
                        cx.new(|_| Help(format!("{label}  {CMD}{}", i + 1).into(), p))
                            .into()
                    })
                    .child(if page == Page::Nodes && self.frame.testing {
                        self.spinner(color, 19., cx)
                    } else {
                        icon(page.icon(), 19., color)
                    }),
            );
        }
        nav
    }

    pub(super) fn topbar(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let isolated = self.local.is_some();
        let label = match self.page {
            Page::Home => "订阅概览",
            Page::Nodes if isolated => "节点概览",
            _ => self.page.label(),
        };
        row().flex_shrink_0().h(px(l.bar())).px(px(l.gutter)).child(
            row()
                .w_full()
                .max_w(px(1312. - l.gutter * 2.))
                .mx_auto()
                .gap_2()
                .child(
                    bold("Serylane", if l.narrow { 18. } else { 21. }, p.strong)
                        .font_weight(FontWeight::BOLD),
                )
                .child(text("/", 15., p.quiet).mx(px(if l.narrow { 1. } else { 8. })))
                .child(bold(label, 14., p.strong))
                .child(div().flex_1())
                .when(!l.narrow, |r| {
                    r.child(
                        row()
                            .gap(px(7.))
                            .mr_3()
                            .child(dot(if isolated { p.blue } else { p.positive }))
                            .child(bold(
                                if isolated {
                                    "独立预览库"
                                } else {
                                    "已连接主程序"
                                },
                                12.5,
                                if isolated { p.blue } else { p.positive },
                            )),
                    )
                })
                .child(
                    self.button(
                        "find",
                        Btn::new(format!("{CMD} K")).small().help("快速查找".into()),
                        Intent::Show(Sheet::Quick),
                        p,
                        cx,
                    )
                    .aria_keyshortcuts(format!("{CMD}K")),
                )
                .child(
                    self.button(
                        "reload",
                        Btn::glyph("重新读取订阅库", Glyph::Refresh).small(),
                        Intent::Run(Action::Read),
                        p,
                        cx,
                    )
                    .aria_keyshortcuts(format!("{CMD}R")),
                )
                .child(if isolated {
                    self.button(
                        "import",
                        Btn::new("导入订阅").icon(Glyph::Plus).small().accent(),
                        Intent::Show(Sheet::Import),
                        p,
                        cx,
                    )
                } else {
                    self.button(
                        "manage",
                        Btn::new("完整管理").icon(Glyph::Arrow).small().accent(),
                        Intent::Manage,
                        p,
                        cx,
                    )
                }),
        )
    }

    pub(super) fn feedback(&self, p: Ink, cx: &mut Context<Self>) -> Option<Div> {
        let pending = self.presented_work();
        let mut bar = row()
            .px_4()
            .gap_2()
            .min_h(px(42.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(p.line));
        if let Some(work) = pending {
            bar = bar
                .bg(rgb(p.tint))
                .child(self.spinner(p.blue, 15., cx))
                .child(
                    bold(format!("正在{}…", work.label()), 13., p.blue)
                        .id("busy")
                        .role(Role::Status),
                )
        } else if let Some(entry) = &self.banner {
            let c = if entry.error { p.danger } else { p.positive };
            bar = bar
                .bg(rgb(if entry.error {
                    p.warning_bg
                } else {
                    p.success_bg
                }))
                .child(icon(
                    if entry.error {
                        Glyph::Warning
                    } else {
                        Glyph::Tick
                    },
                    16.,
                    c,
                ))
                .child(
                    text(entry.message.clone(), 13., c)
                        .flex_1()
                        .py_1()
                        .id("status")
                        .role(Role::Status)
                        .aria_label(entry.message.clone()),
                )
                .child(self.button(
                    "dismiss",
                    Btn::glyph("收起提示", Glyph::Close).small(),
                    Intent::Dismiss,
                    p,
                    cx,
                ))
        } else {
            return None;
        }
        Some(bar)
    }

    pub(super) fn tools(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let active = current(&self.frame.state);
        let isolated = self.local.is_some();
        let mut tools = row()
            .flex_shrink_0()
            .gap_2()
            .px(px(if l.narrow { 12. } else { 16. }))
            .py_3()
            .border_1()
            .border_color(rgb(p.line))
            .rounded(px(12.))
            .bg(rgb(p.card));
        if isolated {
            let count = self.catalog.known;
            let total = self.catalog.total;
            let title = if count == 0 {
                "尚无节点数据".into()
            } else {
                format!("{count} 个订阅 · 共 {total} 个已知节点")
            };
            tools = tools
                .child(icon(Glyph::Server, 18., p.blue))
                .child(bold(title, 13., p.body).flex_1().truncate())
                .child(self.button(
                    "nodes-view",
                    Btn::new("节点概览").icon(Glyph::Right).link().small(),
                    Intent::Go(Page::Nodes),
                    p,
                    cx,
                ));
        } else {
            let (label, color) = if self.frame.testing {
                ("正在检测", p.blue)
            } else if active.is_none() {
                ("请先选用订阅", p.quiet)
            } else {
                match self.frame.state.test_target {
                    TestTarget::Ai => ("AI 代理 · 已配置策略", p.positive),
                    TestTarget::Manual => ("自选节点模式", p.blue),
                    TestTarget::Direct => ("直连模式不检测节点", p.quiet),
                    TestTarget::Setup => ("请先在完整管理生成 AI 策略", p.quiet),
                    TestTarget::Unavailable => ("请在完整管理核对配置", p.quiet),
                }
            };
            tools = tools
                .child(if self.frame.testing {
                    self.spinner(p.blue, 17., cx)
                } else {
                    icon(Glyph::Spark, 18., color)
                })
                .child(bold(label, 13., color).flex_1().truncate())
                .child(self.button(
                    "test",
                    Btn::new("节点测速").icon(Glyph::Bolt).small(),
                    Intent::Run(Action::Test { ai: false }),
                    p,
                    cx,
                ))
                .child(self.button(
                    "health",
                    Btn::new("AI 健康检查").icon(Glyph::Pulse).small(),
                    Intent::Run(Action::Test { ai: true }),
                    p,
                    cx,
                ));
        }
        col()
            .gap_2()
            .child(tools)
            .when_some(self.frame.test.clone(), |el, report| {
                el.child(
                    text(
                        report.clone(),
                        13.,
                        if is_error(&report) { p.danger } else { p.body },
                    )
                    .px_2()
                    .id("test-result")
                    .role(Role::Status)
                    .aria_label(report),
                )
            })
    }

    pub(super) fn home(&self, l: Layout, p: Ink, moving: bool, cx: &mut Context<Self>) -> Div {
        let empty = self.frame.state.rows.is_empty();
        let mut view = col()
            .gap(px(18.))
            .child(self.orbit_hero(l, p, moving, cx))
            .child(self.telemetry(l, p, cx).mb(px(16.)));
        if empty {
            return view.child(self.getting_started(l, p, cx));
        }
        view = view.child(self.tools(l, p, cx));
        let list = self.frame.state.rows.len().min(5);
        view.child(
            row()
                .justify_between()
                .mt(px(3.))
                .child(bold("快速切换", 16., p.strong))
                .child(
                    self.button(
                        "all",
                        Btn::new(format!("全部订阅  {}", self.frame.state.rows.len()))
                            .icon(Glyph::Right)
                            .link()
                            .small(),
                        Intent::Go(Page::Library),
                        p,
                        cx,
                    ),
                ),
        )
        .child(self.table(list, false, l, p, cx))
    }

    pub(super) fn library(&self, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let total = self.frame.state.rows.len();
        if total == 0 {
            return col()
                .gap_4()
                .child(self.orbit_hero(l, p, false, cx))
                .child(self.getting_started(l, p, cx));
        }
        let count = self.catalog.attention;
        let list = self.catalog.visible.len();
        let sortable = self.order == Order::Manual && self.filter == Filter::All;
        let mut header = row().gap_2().flex_shrink_0();
        for (i, f) in Filter::ALL.into_iter().enumerate() {
            let label = match f {
                Filter::All => format!("全部  {total}"),
                Filter::Attention => format!("需关注  {count}"),
                _ => f.label().to_string(),
            };
            header = header.child(self.button(
                ("filter", i),
                Btn::new(label).small().ghost().selected(self.filter == f),
                Intent::Filter(f),
                p,
                cx,
            ));
        }
        header = header.child(div().flex_1()).child(self.button(
            "order",
            Btn::new(self.order.label()).icon(Glyph::Swap).small(),
            Intent::Show(Sheet::Order),
            p,
            cx,
        ));
        let mut view = col().gap_3().child(header);
        if list == 0 {
            view = view.child(
                group(p)
                    .items_center()
                    .py_8()
                    .gap_2()
                    .child(icon(Glyph::Tick, 24., p.positive))
                    .child(bold(
                        if self.filter == Filter::Attention {
                            "没有需关注的订阅"
                        } else {
                            "暂无可选用的订阅"
                        },
                        15.,
                        p.strong,
                    ))
                    .child(self.button(
                        "reset",
                        Btn::new("查看全部").link(),
                        Intent::Filter(Filter::All),
                        p,
                        cx,
                    )),
            );
        } else {
            view = view.child(self.table(list, sortable, l, p, cx));
        }
        view.child(text(
            if sortable {
                "拖动手柄调整顺序，或打开订阅详情使用 Shift + ↑ / ↓。"
            } else {
                "筛选和排序只改变当前视图。切回「全部 · 自定义」可拖动排序。"
            },
            12.,
            p.quiet,
        ))
    }

    fn table(&self, len: usize, sortable: bool, l: Layout, p: Ink, cx: &mut Context<Self>) -> Div {
        let full = l.width >= 724.;
        let show_nodes = l.width >= 592.;
        let amt = if full {
            134.
        } else if show_nodes {
            115.
        } else {
            94.
        };
        let row_height = if self.dense {
            45.
        } else if full {
            56.
        } else {
            60.
        };
        let ops = if full { 132. } else { 111. };
        let lead = if sortable { 24. } else { 0. };
        let pad = if full { 16. } else { 9. };
        let table = group(p).child(
            row()
                .h(px(36.))
                .px(px(pad))
                .bg(rgb(p.soft))
                .rounded_t(px(13.))
                .child(text("订阅名称", 12., p.quiet).flex_1().pl(px(lead)))
                .when(show_nodes, |r| {
                    r.child(text("节点", 12., p.quiet).w(px(node_width(l.width))))
                })
                .child(text("剩余流量", 12., p.quiet).w(px(amt)))
                .when(full, |r| {
                    r.child(text("最近更新", 12., p.quiet).w(px(126.)))
                })
                .child(text("操作", 12., p.quiet).w(px(ops)).pl(px(13.))),
        );
        if self.page == Page::Library {
            let height = (l.height - 231.).max(142.).min(row_height * len as f32);
            return table.child(
                uniform_list(
                    "subscriptions",
                    len,
                    cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter_map(|pos| {
                                let index = *view.catalog.visible.get(pos)?;
                                let r = view.frame.state.rows.get(index)?;
                                Some(view.table_row(index, r, sortable, l, p, cx))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .w_full()
                .h(px(height))
                .track_scroll(&self.library_scroll),
            );
        }
        table.children(
            self.frame
                .state
                .rows
                .iter()
                .take(len)
                .enumerate()
                .map(|(i, r)| self.table_row(i, r, false, l, p, cx)),
        )
    }
    fn table_row(
        &self,
        order: usize,
        r: &Row,
        sortable: bool,
        l: Layout,
        p: Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let full = l.width >= 724.;
        let show_nodes = l.width >= 592.;
        let amt = if full {
            134.
        } else if show_nodes {
            115.
        } else {
            94.
        };
        let row_height = if self.dense {
            45.
        } else if full {
            56.
        } else {
            60.
        };
        let ops = if full { 132. } else { 111. };
        let pad = if full { 16. } else { 9. };
        let id = r.id;
        let name = r.name.clone();
        let active = self.frame.state.active == Some(id);
        let loading = self.presented_work() == Some(Work::Refresh(id));
        let fg = if active { p.blue } else { p.strong };
        let glyph = if active { Glyph::Route } else { Glyph::Globe };
        let stripe = if active { p.blue } else { p.quiet };
        let mut item = row()
            .w_full()
            .id(SharedString::from(format!("row-{id}")))
            .flex_shrink_0()
            .h(px(row_height))
            .border_t_1()
            .border_color(rgb(p.line))
            .px(px(pad))
            .when(active, |r| {
                r.bg(rgba(if p.dark { 0x608eff17 } else { 0x3679ff0e }))
            })
            .hover(move |s| s.bg(rgb(p.hover)));
        if sortable {
            item = item.child(
                row()
                    .id(SharedString::from(format!("drag-{id}")))
                    .w(px(24.))
                    .h_full()
                    .flex_shrink_0()
                    .child(icon(Glyph::Grip, 16., p.quiet))
                    .when(self.presented_work().is_none(), |el| {
                        el.cursor_grab()
                            .on_drag(Drag(id, name.clone(), order), |drag, _, _, cx| {
                                cx.new(|_| drag.clone())
                            })
                    }),
            );
            item = item.when(self.presented_work().is_none(), |el| {
                el.drag_over::<Drag>(move |style, drag, _, _| {
                    if drag.0 == id {
                        return style;
                    }
                    let from = drag.2;
                    if from < order {
                        style.border_b_2()
                    } else {
                        style.border_t_2()
                    }
                    .border_color(rgb(p.blue))
                    .bg(rgb(p.tint))
                })
                .on_drop(cx.listener(move |v, drag: &Drag, _, cx| {
                    if v.order == Order::Manual
                        && v.filter == Filter::All
                        && v.frame
                            .state
                            .rows
                            .get(drag.2)
                            .is_some_and(|r| r.id == drag.0)
                    {
                        v.send(
                            Action::Move {
                                id: drag.0,
                                anchor: id,
                            },
                            cx,
                        )
                    }
                }))
            });
        }
        let mut title = col()
            .flex_1()
            .gap(px(1.))
            .overflow_hidden()
            .child(bold(name.clone(), 13.5, fg).truncate().w_full());
        let note = if let Some(msg) = issue(r) {
            Some(Cow::Borrowed(msg))
        } else if !full && !self.dense {
            Some(Cow::Owned(if show_nodes {
                updated(r)
            } else {
                format!("{}节点 · {}", nodes(r), updated(r))
            }))
        } else {
            None
        };
        if let Some(note) = note {
            title = title.child(
                text(
                    note.into_owned(),
                    11.,
                    if issue(r).is_some() {
                        p.danger
                    } else {
                        p.quiet
                    },
                )
                .truncate(),
            );
        }
        let details = row()
            .id(SharedString::from(format!("details-{id}")))
            .role(Role::Button)
            .aria_label(format!("查看 {name} 的订阅详情"))
            .aria_selected(active)
            .tab_index(0)
            .tab_stop(self.sheet.is_none())
            .flex_1()
            .mr_2()
            .h_full()
            .gap(px(10.))
            .cursor_pointer()
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |s| s.border_color(rgb(p.blue)))
            .rounded(px(6.))
            .when(!l.narrow, |r| {
                r.child(
                    row()
                        .size(px(if self.dense { 26. } else { 32. }))
                        .justify_center()
                        .rounded(px(9.))
                        .bg(rgb(if active { p.tint } else { p.soft }))
                        .child(icon(glyph, 17., stripe)),
                )
            })
            .child(title)
            .on_click(cx.listener(move |view, _, w, cx| view.show(Sheet::Detail(id), w, cx)));
        item = item
            .child(details)
            .when(show_nodes, |r0| {
                r0.child(
                    text(
                        r.nodes.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                        13.,
                        p.body,
                    )
                    .w(px(node_width(l.width)))
                    .truncate(),
                )
            })
            .child(
                text(
                    amount(r.remaining),
                    if full { 13.5 } else { 12.5 },
                    if r.remaining == Some(0) {
                        p.danger
                    } else {
                        p.body
                    },
                )
                .w(px(amt))
                .truncate(),
            )
            .when(full, |el| {
                el.child(text(updated(r), 12.5, p.quiet).w(px(126.)).truncate())
            });
        let activate = if active {
            row()
                .gap_1()
                .justify_center()
                .w(px(if full { 64. } else { 55. }))
                .child(icon(Glyph::Tick, 14., p.positive))
                .child(bold("当前", 12., p.positive))
        } else {
            row()
                .w(px(if full { 64. } else { 55. }))
                .justify_center()
                .child(
                    self.button(
                        SharedString::from(format!("use-{id}")),
                        Btn::new("选用")
                            .small()
                            .disabled(r.revision.is_none())
                            .help(format!("选用 {name}")),
                        Intent::Run(Action::Activate(id)),
                        p,
                        cx,
                    ),
                )
        };
        item.child(
            row()
                .w(px(ops))
                .justify_between()
                .child(activate)
                .child(
                    self.button(
                        SharedString::from(format!("refresh-{id}")),
                        Btn::glyph(if loading { "刷新中" } else { "刷新" }, Glyph::Refresh)
                            .small()
                            .help(format!("刷新 {name}")),
                        Intent::Run(Action::Refresh(id)),
                        p,
                        cx,
                    ),
                )
                .child(
                    self.button(
                        SharedString::from(format!("more-{id}")),
                        Btn::glyph("详情", Glyph::Right)
                            .small()
                            .help(format!("{name} 的更多操作")),
                        Intent::Show(Sheet::Detail(id)),
                        p,
                        cx,
                    ),
                ),
        )
    }
}
fn node_width(width: f32) -> f32 {
    if width >= 724. { 76. } else { 64. }
}
