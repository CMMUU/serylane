// The verified host owns profile storage, network access and lifecycle checks.
#[cfg(feature = "live-preview")]
use serylane_lib::isolated_preview as live_protocol;
#[cfg(not(feature = "live-preview"))]
#[path = "live_protocol.rs"]
mod live_protocol;
mod meter;
mod model;
mod orbit;
mod panels;
#[cfg(all(feature = "qa-atlas", target_os = "macos"))]
mod qa;
mod quick;
mod workspace;

use crate::atlas::{self, Appearance, Glyph, Ink, bold, col, dot, group, icon, row, text};
use gpui::{prelude::*, *};
use live_protocol::{Action, Frame, LIMIT, Row, TestTarget};
use model::*;
use serylane_profile_order::Uuid;
use std::collections::VecDeque;
use std::io::{BufRead, Read, Write};
use std::time::{Duration, Instant};

type Local = std::sync::mpsc::SyncSender<(Action, Option<String>)>;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum LibraryPhase {
    Opening,
    Ready,
    Unavailable,
}

struct Dashboard {
    phase: LibraryPhase,
    local: Option<Local>,
    frame: Frame,
    busy: bool,
    pending: Option<Work>,
    poll: Option<Task<()>>,
    after_poll: Option<Action>,
    dismiss: Option<Task<()>>,
    catalog: Catalog,
    library_scroll: UniformListScrollHandle,
    nodes_scroll: UniformListScrollHandle,
    page: Page,
    sheet: Option<Sheet>,
    theme: Appearance,
    dense: bool,
    still: bool,
    sampling: bool,
    meter: Entity<meter::Scope>,
    #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
    sample_fixture: bool,
    order: Order,
    filter: Filter,
    // Focus and view state are deliberately separate from the selected profile.
    focus: FocusHandle,
    restore: Option<FocusHandle>,
    body_scroll: ScrollHandle,
    search: quick::Query,
    entries: VecDeque<Entry>,
    banner: Option<Entry>,
    _appearance: Subscription,
    _activation: Subscription,
    _visibility: Subscription,
}

impl Dashboard {
    fn new(
        frame: Frame,
        local: Option<Local>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut view = Self {
            phase: LibraryPhase::Ready,
            catalog: Catalog::from_rows(&frame.state.rows, Filter::All, Order::Manual),
            library_scroll: UniformListScrollHandle::new(),
            nodes_scroll: UniformListScrollHandle::new(),
            local,
            frame,
            busy: false,
            pending: None,
            poll: None,
            after_poll: None,
            dismiss: None,
            page: Page::Home,
            sheet: None,
            theme: Appearance::Dusk,
            dense: false,
            still: false,
            sampling: false,
            meter: cx.new(|_| meter::Scope::new()),
            #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
            sample_fixture: false,
            _activation: cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            _visibility: cx.observe_window_visibility(window, |_, _, _, cx| cx.notify()),
            order: Order::Manual,
            filter: Filter::All,
            focus,
            restore: None,
            body_scroll: ScrollHandle::new(),
            search: Default::default(),
            entries: VecDeque::new(),
            banner: None,
            _appearance: cx.observe_window_appearance(window, |view, _, cx| {
                if view.theme == Appearance::System {
                    cx.notify()
                }
            }),
        };
        if !view.frame.notice.is_empty() {
            view.notify(
                "读取订阅库".into(),
                view.frame.notice.clone(),
                is_error(&view.frame.notice),
            );
        }
        view.expire_success(cx);
        view.schedule_test_read(cx);
        view
    }

    fn opening(local: Option<Local>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let blank = Frame {
            state: live_protocol::State {
                rows: Vec::new(),
                active: None,
                revision: None,
                mode: Uuid::nil(),
                test_target: TestTarget::Unavailable,
            },
            test: None,
            testing: false,
            notice: String::new(),
        };
        let mut view = Self::new(blank, local, window, cx);
        view.phase = LibraryPhase::Opening;
        view
    }

    fn listen(
        &self,
        window: &mut Window,
        inbox: async_channel::Receiver<Option<Frame>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(frame) = inbox.recv().await {
                if cx
                    .update(|window, cx| {
                        view.update(cx, |v, cx| {
                            if let Some(frame) = frame {
                                v.phase = LibraryPhase::Ready;
                                v.receive(frame, window, cx)
                            } else {
                                // A failed readback is not an empty library or a successful write.
                                // Hide stale controls and never replay the previous user command.
                                v.phase = LibraryPhase::Unavailable;
                                v.pending = None;
                                v.busy = false;
                                v.after_poll = None;
                                v.banner = None;
                                v.dismiss = None;
                                v.poll = None;
                                v.sheet = None;
                                v.restore = None;
                                v.search = Default::default();
                                v.focus.focus(window, cx);
                                cx.notify();
                            }
                        })
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    // One read at a time, and only while a real test is running. No idle redraw timer.
    fn schedule_test_read(&mut self, cx: &mut Context<Self>) {
        self.poll = None;
        if !self.frame.testing {
            return;
        }
        self.poll = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = view.update(cx, |this, cx| {
                if !this.busy && this.frame.testing {
                    this.start(Action::Read, Work::Poll, None, cx)
                }
            });
        }));
    }

    fn notify(&mut self, title: String, message: String, error: bool) {
        let item = Entry {
            when: Instant::now(),
            title,
            message,
            error,
        };
        self.entries.push_front(item.clone());
        self.entries.truncate(50);
        self.banner = Some(item);
    }

    // Never dismiss errors or a later notification on an earlier timer. No recurring ticker.
    fn expire_success(&mut self, cx: &mut Context<Self>) {
        self.dismiss = None;
        let Some(entry) = self.banner.as_ref().filter(|e| !e.error) else {
            return;
        };
        let stamp = entry.when;
        self.dismiss = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = view.update(cx, |v, cx| {
                if v.banner
                    .as_ref()
                    .is_some_and(|b| !b.error && b.when == stamp)
                {
                    v.banner = None;
                    cx.notify()
                }
            });
        }));
    }

    fn presented_work(&self) -> Option<Work> {
        self.after_poll
            .map(Work::from)
            .or_else(|| self.pending.filter(|w| *w != Work::Poll))
    }

    fn receive(&mut self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) {
        let work = self.pending.take();
        self.busy = false;
        let done = self.frame.testing && !frame.testing;
        let prior = (
            self.frame.state.active,
            self.frame.state.revision,
            self.frame.state.mode,
        );
        let queued = self.after_poll.take();
        let same_state = self.frame.state == frame.state;
        let only_poll = work == Some(Work::Poll)
            && same_state
            && self.frame.test == frame.test
            && self.frame.testing == frame.testing;
        if only_poll && queued.is_none() {
            self.schedule_test_read(cx);
            return;
        }
        let target = work
            .and_then(Work::target)
            .and_then(|id| find(&self.frame.state, id))
            .map(|r| r.name.clone());
        if !same_state && frame.state.rows != self.frame.state.rows {
            self.catalog = Catalog::from_rows(&frame.state.rows, self.filter, self.order);
        }
        self.frame = frame;
        if let Some(work) = work.filter(|w| *w != Work::Poll) {
            let label = work.label();
            let title = target
                .map(|t| format!("{label} · {t}"))
                .unwrap_or_else(|| label.to_owned());
            let notice = self.frame.notice.clone();
            let mismatch = matches!(work,Work::Activate(id) if self.frame.state.active!=Some(id));
            if mismatch && !is_error(&notice) {
                self.notify(title, "当前订阅未改变，请重新读取后再试".into(), true);
            } else if !notice.is_empty() {
                let error = is_error(&notice);
                self.notify(title, notice, error);
            }
        }
        if done
            && prior
                == (
                    self.frame.state.active,
                    self.frame.state.revision,
                    self.frame.state.mode,
                )
        {
            if let Some(status) = self.frame.test.clone() {
                let error = is_error(&status);
                self.notify("检测结果".into(), status, error);
            }
        }
        if let Some(Sheet::Detail(id)) = self.sheet
            && find(&self.frame.state, id).is_none()
        {
            self.close(window, cx)
        }
        if let Some(action) = queued {
            // A poll is read-only. Revalidate the exact state the user acted on, never
            // replay an old write against a replacement profile or revision.
            if (same_state || matches!(action, Action::Read))
                && can_send(&self.frame, self.local.is_some(), action)
            {
                self.send(action, cx);
                return;
            }
            self.notify(
                Work::from(action).label().into(),
                "订阅已变化，未执行刚才的操作。请核对后重试。".into(),
                true,
            );
        }
        if work != Some(Work::Poll) || done || queued.is_some() {
            self.expire_success(cx)
        }
        self.schedule_test_read(cx);
        cx.notify();
    }

    fn start(
        &mut self,
        action: Action,
        work: Work,
        import: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.phase != LibraryPhase::Ready {
            if self.phase != LibraryPhase::Unavailable || work != Work::Read || self.local.is_none()
            {
                return;
            }
            self.phase = LibraryPhase::Opening;
        }
        if !can_send(&self.frame, self.local.is_some(), action) {
            return;
        }
        if self.busy {
            // Allow one click during a background read, but never enqueue credentials or
            // repeat a write. Duplicate gestures while a user request runs are ignored.
            if self.pending == Some(Work::Poll)
                && work != Work::Poll
                && work != Work::Paste
                && self.after_poll.is_none()
            {
                self.after_poll = Some(action);
                self.banner = None;
                cx.notify()
            }
            return;
        }
        self.busy = true;
        self.pending = Some(work);
        if work != Work::Poll {
            self.banner = None;
            self.dismiss = None;
        }
        if let Some(local) = &self.local {
            if local.try_send((action, import)).is_err() {
                cx.quit()
            }
        } else if writeln!(
            std::io::stdout().lock(),
            "{}",
            serde_json::to_string(&action).unwrap()
        )
        .is_err()
        {
            cx.quit()
        }
        if work != Work::Poll {
            cx.notify()
        }
    }

    fn send(&mut self, action: Action, cx: &mut Context<Self>) {
        self.start(action, action.into(), None, cx)
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet = None;
        self.search = Default::default();
        self.restore
            .take()
            .unwrap_or_else(|| self.focus.clone())
            .focus(window, cx);
        cx.notify()
    }
    fn show(&mut self, sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_none() {
            self.restore = window.focused(cx);
        }
        if let Sheet::Detail(id) = sheet
            && find(&self.frame.state, id).is_none()
        {
            return;
        }
        self.sheet = Some(sheet);
        self.search = Default::default();
        self.focus.focus(window, cx);
        cx.notify()
    }
    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet = None;
        self.restore = None;
        self.search = Default::default();
        self.body_scroll.set_offset(Default::default());
        self.page = page;
        self.focus.focus(window, cx);
        cx.notify()
    }
    fn act(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            Intent::Go(p) => self.go(p, window, cx),
            Intent::Show(s) => self.show(s, window, cx),
            Intent::Close => self.close(window, cx),
            Intent::Run(op) => self.send(op, cx),
            Intent::Shift(id, delta) => {
                if let Some(action) = neighbor(&self.frame.state, id, delta) {
                    self.send(action, cx)
                }
            }
            Intent::Paste
                if self.local.is_some() && self.sheet == Some(Sheet::Import) && !self.busy =>
            {
                // Only this explicit confirmation may read the clipboard. Never echo the URI.
                let value = cx.read_from_clipboard().and_then(|item| item.text());
                if let Some(url) = value.as_deref().and_then(clean_clipboard) {
                    self.close(window, cx);
                    self.start(Action::Read, Work::Paste, Some(url.to_owned()), cx)
                } else {
                    self.notify(
                        "导入订阅".into(),
                        "请先复制一条完整的 HTTPS 订阅链接。".into(),
                        true,
                    );
                }
            }
            Intent::Manage if self.local.is_none() && self.presented_work().is_none() => cx.quit(),
            Intent::Paste | Intent::Manage => return,
            Intent::Theme(theme) => self.theme = theme,
            Intent::Density(dense) => self.dense = dense,
            Intent::Motion(still) => self.still = still,
            Intent::Sampling(enabled) => self.sampling = enabled && cfg!(feature = "live-preview"),
            Intent::Clear => {
                self.entries.clear();
                self.banner = None;
            }
            Intent::Dismiss => self.banner = None,
            Intent::Filter(filter) => {
                self.filter = filter;
                self.refilter()
            }
            Intent::Sort(order) => {
                self.order = order;
                self.refilter();
                self.close(window, cx);
            }
        }
        cx.notify()
    }

    fn refilter(&mut self) {
        self.body_scroll.set_offset(Default::default());
        self.library_scroll
            .scroll_to_item_strict(0, ScrollStrategy::Top);
        self.catalog
            .project(&self.frame.state.rows, self.filter, self.order)
    }
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let cmd = m.platform || m.control;
        if self.phase != LibraryPhase::Ready {
            if cmd && k == "r" {
                self.send(Action::Read, cx);
            } else if k == "tab" {
                window.focus_next(cx)
            }
            return;
        }
        if self.sheet == Some(Sheet::Quick) && self.search.marked.is_some() {
            return;
        }
        if k == "escape" {
            if self.sheet.is_some() {
                self.close(window, cx)
            } else {
                self.banner = None;
                cx.notify()
            }
        } else if self.sheet == Some(Sheet::Quick) {
            if !self.quick_key(event, window, cx) {
                return;
            }
        } else if k == "tab" && !cmd && !m.alt {
            if m.shift {
                window.focus_prev(cx)
            } else {
                window.focus_next(cx)
            }
        } else if let Some(Sheet::Detail(id)) = self.sheet {
            if m.shift && !cmd && !m.alt && matches!(k, "up" | "down") {
                self.act(
                    Intent::Shift(id, if k == "up" { -1 } else { 1 }),
                    window,
                    cx,
                )
            } else {
                return;
            }
        } else if self.sheet.is_some() || m.alt || m.shift || event.is_held {
            return;
        } else if !cmd
            && matches!(k, "home" | "end")
            && matches!(self.page, Page::Library | Page::Nodes)
        {
            // The currently focused cell can disappear when the virtual range changes.
            self.focus.focus(window, cx);
            let scroll = if self.page == Page::Library {
                &self.library_scroll
            } else {
                &self.nodes_scroll
            };
            if k == "home" {
                scroll.scroll_to_item_strict(0, ScrollStrategy::Top)
            } else {
                scroll.scroll_to_bottom()
            }
            cx.notify()
        } else if cmd && matches!(k, "k" | "f") {
            self.show(Sheet::Quick, window, cx)
        } else if cmd && k == "r" {
            self.send(Action::Read, cx)
        } else if cmd && k == "," {
            self.go(Page::Settings, window, cx)
        } else if cmd && k == "i" && self.local.is_some() {
            self.show(Sheet::Import, window, cx)
        } else if cmd
            && let Ok(i) = k.parse::<usize>()
            && (1..=5).contains(&i)
        {
            self.go(Page::ALL[i - 1], window, cx)
        } else if !cmd && k == "t" {
            self.act(Intent::Theme(self.theme.next()), window, cx)
        } else {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.resolve(window.appearance());
        let present = self.phase == LibraryPhase::Ready
            && self.page == Page::Home
            && self.sheet.is_none()
            && window.is_visible()
            && window.is_window_active();
        let layout = workspace::Layout::at(window.viewport_size());
        let visible_hero = f32::from(self.body_scroll.offset().y) + layout.hero() + 6. > 0.;
        let moving = present && visible_hero && !self.still && !cx.reduce_motion();
        #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
        let mock = self.sample_fixture;
        #[cfg(not(all(feature = "qa-atlas", target_os = "macos")))]
        let mock = false;
        if !mock {
            self.meter.update(cx, |meter, cx| {
                meter.configure(p, self.sampling, present, cx)
            });
        }
        if self.phase != LibraryPhase::Ready {
            let waiting = self.phase == LibraryPhase::Opening;
            return col()
                .id("loading")
                .size_full()
                .justify_center()
                .items_center()
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::on_key))
                .bg(rgb(p.canvas))
                .gap_3()
                .child(atlas::logo(56.))
                .child(bold(atlas::PRODUCT, 22., p.strong))
                .child(
                    row()
                        .id("load-status")
                        .role(Role::Status)
                        .gap_2()
                        .when(waiting, |el| el.child(self.spinner(p.blue, 16., cx)))
                        .child(text(
                            if waiting {
                                "正在读取独立预览库…"
                            } else {
                                "预览库读取失败。请重新读取，核对上次操作的结果。"
                            },
                            14.,
                            if waiting { p.quiet } else { p.danger },
                        )),
                )
                .when(!waiting, |el| {
                    el.child(
                        self.button(
                            "retry",
                            workspace::Btn::new("重新读取")
                                .accent()
                                .icon(Glyph::Refresh),
                            Intent::Run(Action::Read),
                            p,
                            cx,
                        ),
                    )
                });
        }
        let mut body = col()
            .flex_1()
            .min_h_0()
            .size_full()
            .child(self.topbar(layout, p, cx))
            .child(
                col()
                    .id("atlas-body")
                    .flex_1()
                    .min_h_0()
                    .track_scroll(&self.body_scroll)
                    .overflow_y_scroll()
                    .child(
                        col()
                            .w_full()
                            .max_w(px(1312.))
                            .mx_auto()
                            .flex_shrink_0()
                            .px(px(layout.gutter))
                            .pt(px(6.))
                            .pb(px(28.))
                            .gap(px(18.))
                            .child(match self.page {
                                Page::Home => self.home(layout, p, moving, cx),
                                Page::Library => self.library(layout, p, cx),
                                Page::Nodes => self.nodes_page(layout, p, cx),
                                Page::Activity => self.activity(layout, p, cx),
                                Page::Settings => self.preferences(layout, p, cx),
                            }),
                    ),
            );
        if self.sheet.is_none() {
            if let Some(status) = self.feedback(p, cx) {
                body = body.child(status);
            }
        }
        div()
            .id("atlas-shell")
            .size_full()
            .relative()
            .flex()
            .overflow_hidden()
            .bg(rgb(p.canvas))
            .text_color(rgb(p.strong))
            .text_size(px(14.))
            .track_focus(&self.focus)
            .tab_group()
            .on_key_down(cx.listener(Self::on_key))
            .child(self.sidebar(layout, p, cx))
            .child(body)
            .when_some(self.sheet, |el, sheet| {
                el.child(self.overlay(sheet, layout, p, cx))
            })
    }
}
fn read_frame() -> Option<Frame> {
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .take(LIMIT)
        .read_line(&mut line)
        .ok()?;
    if !line.ends_with('\n') {
        return None;
    }
    serde_json::from_str(&line).ok()
}

pub fn dispatch() {
    #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
    if std::env::args_os().nth(1).as_deref() == Some("--atlas-snapshots".as_ref()) {
        qa::run();
        std::process::exit(0)
    }
    #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
    if std::env::args_os().nth(1).as_deref() == Some("--atlas-motion".as_ref()) {
        qa::motion();
        std::process::exit(0)
    }
    #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
    if std::env::args_os().nth(1).as_deref() == Some("--atlas-bench".as_ref()) {
        qa::bench();
        std::process::exit(0)
    }
    #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
    if std::env::args_os().nth(1).as_deref() == Some("--atlas-interactions".as_ref()) {
        qa::interactions();
        std::process::exit(0)
    }
    let mode = std::env::args_os().nth(1);
    if mode.as_deref() == Some("--serylane-update-probe".as_ref()) {
        println!(
            concat!("gpui-", env!("CARGO_PKG_VERSION"), " {} {}"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        std::process::exit(0);
    }
    if mode.as_deref() != Some("--serylane-dashboard".as_ref()) {
        #[cfg(feature = "live-preview")]
        if mode.is_none() || !cfg!(feature = "qa-smoke") {
            let Some(library) =
                dirs::data_dir().and_then(|base| live_protocol::Library::open(&base))
            else {
                std::process::exit(1)
            };
            let (tx, inbox) = async_channel::bounded(1);
            let (sender, commands) = std::sync::mpsc::sync_channel(1);
            // The instance lock is acquired first; overlap initial disk/YAML reads
            // with native window creation. No interaction is accepted before a snapshot.
            std::thread::spawn(move || {
                let mut next = library.read();
                loop {
                    let state = next.as_ref().map(|frame| frame.state.clone());
                    if tx.send_blocking(next).is_err() {
                        break;
                    }
                    let Ok((op, import)) = commands.recv() else {
                        break;
                    };
                    next = match state {
                        Some(previous) => library.apply(&previous, op, import),
                        None if matches!(op, Action::Read) && import.is_none() => library.read(),
                        None => None,
                    }
                }
            });
            launch(None, inbox, Some(sender))
        }
        return;
    }
    let Some(frame) = read_frame() else {
        std::process::exit(2)
    };
    let (tx, inbox) = async_channel::bounded(1);
    std::thread::spawn(move || {
        while let Some(frame) = read_frame() {
            if tx.send_blocking(Some(frame)).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    launch(Some(frame), inbox, None)
}
fn launch(
    initial: Option<Frame>,
    inbox: async_channel::Receiver<Option<Frame>>,
    local: Option<Local>,
) -> ! {
    let application = gpui_platform::application().with_assets(atlas::AtlasAssets);
    application.run(move |cx| {
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        // Leave room for platform decorations and the taskbar on smaller displays.
        let mut opening = size(px(1120.), px(754.));
        if let Some(display) = cx.primary_display() {
            let area = display.visible_bounds().size;
            opening.width = opening.width.min((area.width - px(36.)).max(px(620.)));
            opening.height = opening.height.min((area.height - px(72.)).max(px(450.)));
        }
        let bounds = Bounds::centered(None, opening, cx);
        let task = cx.open_window(
            WindowOptions {
                app_id: Some("com.cmmuu.serylane.gpui.preview".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some(atlas::WINDOW_TITLE.into()),
                    ..Default::default()
                }),
                icon: atlas::window_icon(),
                window_min_size: Some(size(px(620.), px(450.))),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let view = match initial {
                        Some(frame) => Dashboard::new(frame, local, window, cx),
                        None => Dashboard::opening(local, window, cx),
                    };
                    view.listen(window, inbox, cx);
                    view
                })
            },
        );
        cx.spawn(async move |cx| {
            if task.await.is_err() {
                std::process::exit(1);
            }
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
    std::process::exit(0)
}
