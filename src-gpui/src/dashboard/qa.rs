//! Explicit, offline-only headless design review. No access to clipboard, profiles or host IPC.
use super::*;
fn sample() -> Frame {
    let rows = [
        ("日常主线", 36, Some(127_023_657_779), "12-29 17:36"),
        ("西岸工作室", 24, Some(65_020_110_233), "12-29 16:20"),
        ("远行备用", 18, Some(22_710_993_024), "12-28 23:12"),
        ("家庭共享", 42, None, "12-27 08:35"),
        ("轻量测试", 6, Some(909_485_121), "12-20 11:24"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, n, r, f))| live_protocol::Row {
        id: Uuid::from_u128(i as u128 + 1),
        name: name.into(),
        revision: Some(Uuid::from_u128(i as u128 + 10)),
        updated: 1000 - i as i64,
        nodes: Some(n),
        remaining: r,
        total: r.map(|_| 200 * 1024 * 1024 * 1024),
        fetched: Some(f.into()),
        ai: i == 0,
    })
    .collect();
    Frame {
        state: live_protocol::State {
            rows,
            active: Some(Uuid::from_u128(1)),
            revision: Some(Uuid::from_u128(10)),
            mode: Uuid::nil(),
            test_target: TestTarget::Ai,
        },
        test: None,
        testing: false,
        notice: String::new(),
    }
}

pub(super) fn run() {
    let out = std::path::PathBuf::from(std::env::args_os().nth(2).expect("output directory"));
    std::fs::create_dir(&out).expect("use a new, empty directory");
    for (name, page, theme, w, h, isolated, sheet) in [
        (
            "orbit",
            Page::Home,
            Appearance::Dusk,
            1096.,
            706.,
            true,
            None,
        ),
        (
            "orbit-2x",
            Page::Home,
            Appearance::Dusk,
            1096.,
            706.,
            true,
            None,
        ),
        (
            "qa-win",
            Page::Home,
            Appearance::Day,
            1120.,
            754.,
            false,
            None,
        ),
        (
            "qa-win-dark",
            Page::Home,
            Appearance::Dusk,
            1120.,
            754.,
            false,
            None,
        ),
        (
            "qa-win-1024",
            Page::Home,
            Appearance::Day,
            988.,
            656.,
            false,
            None,
        ),
        (
            "qa-win-900",
            Page::Home,
            Appearance::Dusk,
            900.,
            650.,
            false,
            None,
        ),
        (
            "qa-win-800",
            Page::Home,
            Appearance::Day,
            800.,
            600.,
            false,
            None,
        ),
        (
            "home",
            Page::Home,
            Appearance::Day,
            1120.,
            754.,
            false,
            None,
        ),
        (
            "night",
            Page::Home,
            Appearance::Dusk,
            1120.,
            754.,
            true,
            None,
        ),
        (
            "library",
            Page::Library,
            Appearance::Day,
            1120.,
            754.,
            true,
            None,
        ),
        (
            "detail",
            Page::Library,
            Appearance::Day,
            1120.,
            754.,
            true,
            Some(Sheet::Detail(Uuid::from_u128(2))),
        ),
        (
            "quick",
            Page::Home,
            Appearance::Dusk,
            1040.,
            740.,
            false,
            Some(Sheet::Quick),
        ),
        (
            "nodes",
            Page::Nodes,
            Appearance::Day,
            1040.,
            740.,
            false,
            None,
        ),
        (
            "settings",
            Page::Settings,
            Appearance::Day,
            1120.,
            820.,
            true,
            None,
        ),
        (
            "activity",
            Page::Activity,
            Appearance::Dusk,
            930.,
            660.,
            false,
            None,
        ),
        (
            "empty",
            Page::Home,
            Appearance::Day,
            1040.,
            740.,
            true,
            None,
        ),
        (
            "import",
            Page::Library,
            Appearance::Day,
            1040.,
            740.,
            true,
            Some(Sheet::Import),
        ),
        (
            "compact",
            Page::Home,
            Appearance::Day,
            620.,
            450.,
            false,
            None,
        ),
        (
            "long",
            Page::Library,
            Appearance::Day,
            1152.,
            748.,
            true,
            None,
        ),
        (
            "order",
            Page::Library,
            Appearance::Iris,
            820.,
            690.,
            true,
            Some(Sheet::Order),
        ),
    ] {
        let mut cx = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            std::sync::Arc::new(atlas::AtlasAssets),
            gpui_platform::current_headless_renderer,
        );
        let mut frame = if name == "long" { many(1000) } else { sample() };
        if name.starts_with("qa-win") {
            frame.state.rows.truncate(2);
            frame.state.test_target = TestTarget::Manual;
        }
        if name == "empty" {
            frame.state.rows.clear();
            frame.state.active = None;
            frame.state.revision = None;
        }
        let (sender, _commands) = std::sync::mpsc::sync_channel(1);
        let handle = cx
            .open_window(size(px(w), px(h)), |window, cx| {
                cx.new(|cx| {
                    let mut view = Dashboard::new(frame, isolated.then_some(sender), window, cx);
                    view.page = page;
                    view.theme = theme;
                    view.sheet = sheet;
                    view.still = true;
                    if name == "orbit" || name == "orbit-2x" {
                        view.sample_fixture = true;
                        view.still = false;
                        view.sampling = true;
                        view.meter
                            .update(cx, |graph, _| graph.fixture(atlas::NIGHT));
                    }
                    if name == "activity" {
                        view.notify("读取订阅库".into(), "已读取最新状态".into(), false);
                        view.notify(
                            "刷新订阅 · 远行备用".into(),
                            "操作未完成，请检查订阅地址、网络与文件权限".into(),
                            true,
                        );
                        view.notify("选用订阅 · 日常主线".into(), "已选用订阅".into(), false);
                        view.banner = None;
                    }
                    view
                })
            })
            .unwrap();
        let scale = if name == "orbit-2x" { 2.0 } else { 1.0 };
        cx.simulate_window_scale_factor_change(handle.into(), scale);
        cx.run_until_parked();
        for _ in 0..3 {
            cx.update_window(handle.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
        let pixels = cx.capture_screenshot(handle.into()).unwrap();
        pixels.save(out.join(format!("{name}.png"))).unwrap();
        println!("rendered {name}: {}x{}", pixels.width(), pixels.height());
    }
}
fn many(n: usize) -> Frame {
    let mut f = sample();
    f.state.rows = (0..n)
        .map(|i| {
            let mut r = f.state.rows[i % 5].clone();
            r.id = Uuid::from_u128(1 + i as u128);
            r.name = format!("{} · {:04}", r.name, i + 1);
            r
        })
        .collect();
    f
}
fn stats(label: &str, n: usize, mut t: Vec<f64>) {
    t.sort_by(f64::total_cmp);
    let at = |q: usize| t[(t.len() * q).div_ceil(100).saturating_sub(1)];
    println!(
        "{label},{n},{},{:.3},{:.3},{:.3}",
        t.len(),
        at(50),
        at(95),
        at(100)
    );
}

/// Measure this view's first layout, independent of installer or import I/O.
/// Test windows never start the real sampler. Verify the starting transform via
/// Metal readback, not a second hand-drawn mock or a manual host switch.
pub(super) fn motion() {
    let then = Instant::now();
    let mut r = Harness::new(sample());
    println!(
        "headless_window_and_first_draw_ms={:.3}",
        then.elapsed().as_secs_f64() * 1000.
    );
    r.edit(|view, w, cx| {
        w.activate_window();
        view.theme = Appearance::Dusk;
        view.still = true;
        cx.notify();
    });
    r.draw();
    let before = r.cx.capture_screenshot(r.window.into()).unwrap();
    let foreground = r.edit(|view, w, cx| {
        view.still = false;
        cx.notify();
        (w.is_visible(), w.is_window_active(), cx.reduce_motion())
    });
    r.draw();
    let after = r.cx.capture_screenshot(r.window.into()).unwrap();
    let mut changed = 0;
    for y in 90..390 {
        for x in 660..997 {
            if before
                .get_pixel(x, y)
                .0
                .iter()
                .zip(after.get_pixel(x, y).0)
                .any(|(a, b)| a.abs_diff(b) > 10)
            {
                changed += 1;
            }
        }
    }
    println!("presentation={foreground:?} orbit_changed_pixels={changed}");
    assert!(
        foreground.0 && foreground.1,
        "motion must be tested in a foreground window"
    );
    if foreground.2 {
        assert_eq!(
            changed, 0,
            "system reduced motion must override the local toggle"
        );
    } else {
        assert!(changed > 1400);
    }
    r.observe_idle();
    // Changing the size of the artwork must not re-rasterize hundreds of
    // curves. Sweep a succession of distinct client bounds, not a hot size.
    let mut resize = Vec::new();
    for i in 0..15 {
        let then = Instant::now();
        let wanted = size(px(1060. + i as f32 * 8.), px(670. + i as f32 * 7.));
        r.edit(|_, w, _| w.resize(wanted));
        // A test window needs the platform resize notification as well.
        r.cx.simulate_window_scale_factor_change(r.window.into(), 1.);
        r.draw();
        assert_eq!(r.edit(|_, w, _| w.viewport_size()), wanted);
        resize.push(then.elapsed().as_secs_f64() * 1000.);
    }
    stats("home-resize", 5, resize);
    r.no_requests();
}

pub(super) fn bench() {
    let selected = std::env::args().nth(2);
    let scenes = ["home", "library", "nodes", "navigate", "quick"];
    assert!(
        selected
            .as_deref()
            .is_none_or(|scene| scenes.contains(&scene)),
        "unknown benchmark scene"
    );
    println!("scene,rows,frames,p50_ms,p95_ms,max_ms");
    for n in [5, 100, 1000] {
        let mut cx = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            std::sync::Arc::new(atlas::AtlasAssets),
            gpui_platform::current_headless_renderer,
        );
        let frame = many(n);
        let handle = cx
            .open_window(size(px(1120.), px(754.)), |window, cx| {
                cx.new(|cx| Dashboard::new(frame, None, window, cx))
            })
            .unwrap();
        cx.run_until_parked();
        for scene in scenes {
            if selected.as_ref().is_some_and(|s| s != scene) {
                continue;
            }
            let mut timings = Vec::new();
            for i in 0..55 {
                let started = Instant::now();
                cx.update_window(handle.into(), |root, w, cx| {
                    root.downcast::<Dashboard>().unwrap().update(cx, |v, cx| {
                        let page = match scene {
                            "home" => Page::Home,
                            "library" => Page::Library,
                            "nodes" => Page::Nodes,
                            _ => Page::ALL[i % Page::ALL.len()],
                        };
                        if scene == "quick" {
                            if v.sheet != Some(Sheet::Quick) {
                                v.show(Sheet::Quick, w, cx)
                            }
                        } else if v.page != page {
                            v.go(page, w, cx)
                        }
                    });
                    w.refresh();
                    w.draw(cx).clear(cx);
                })
                .unwrap();
                let elapsed = started.elapsed();
                if i >= 5 {
                    timings.push(elapsed.as_secs_f64() * 1000.);
                }
                cx.run_until_parked();
            }
            stats(scene, n, timings);
        }
    }
}
struct Harness {
    cx: HeadlessAppContext,
    window: WindowHandle<Dashboard>,
    tx: async_channel::Sender<Option<Frame>>,
    requests: std::sync::mpsc::Receiver<(Action, Option<String>)>,
}
impl Harness {
    fn new(frame: Frame) -> Self {
        let mut cx = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            std::sync::Arc::new(atlas::AtlasAssets),
            gpui_platform::current_headless_renderer,
        );
        let (sender, requests) = std::sync::mpsc::sync_channel(1);
        let (tx, inbox) = async_channel::bounded(1);
        let handle = cx
            .open_window(size(px(1120.), px(754.)), |w, cx| {
                cx.new(|cx| {
                    let mut view = Dashboard::new(frame, Some(sender), w, cx);
                    view.listen(w, inbox, cx);
                    view.theme = Appearance::Day;
                    view.still = true;
                    view
                })
            })
            .unwrap();
        cx.simulate_window_scale_factor_change(handle.into(), 1.0);
        let mut rig = Self {
            cx,
            window: handle,
            tx,
            requests,
        };
        rig.draw();
        rig.draw();
        rig
    }
    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
        self.cx.run_until_parked();
    }
    fn edit<R>(
        &mut self,
        f: impl FnOnce(&mut Dashboard, &mut Window, &mut Context<Dashboard>) -> R,
    ) -> R {
        self.cx
            .update_window(self.window.into(), |root, w, cx| {
                root.downcast::<Dashboard>()
                    .unwrap()
                    .update(cx, |v, cx| f(v, w, cx))
            })
            .unwrap()
    }
    fn event<E: InputEvent>(&mut self, event: E) {
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.dispatch_event(event.to_platform_input(), cx)
            })
            .unwrap();
        self.draw();
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        let modifiers = Modifiers::default();
        let button = MouseButton::Left;
        let origin = point(px(from.0), px(from.1));
        self.event(MouseMoveEvent {
            position: origin,
            modifiers,
            pressed_button: None,
        });
        self.event(MouseDownEvent {
            position: origin,
            modifiers,
            button,
            click_count: 1,
            first_mouse: false,
        });
        for i in 1..=4 {
            let frac = i as f32 / 4.;
            let position = point(
                px(from.0 + (to.0 - from.0) * frac),
                px(from.1 + (to.1 - from.1) * frac),
            );
            self.event(MouseMoveEvent {
                position,
                modifiers,
                pressed_button: Some(button),
            });
        }
        self.event(MouseUpEvent {
            position: point(px(to.0), px(to.1)),
            modifiers,
            button,
            click_count: 1,
        });
    }
    fn click(&mut self, x: f32, y: f32) {
        let position = point(px(x), px(y));
        let modifiers = Modifiers::default();
        let button = MouseButton::Left;
        self.event(MouseMoveEvent {
            position,
            modifiers,
            pressed_button: None,
        });
        self.event(MouseDownEvent {
            position,
            modifiers,
            button,
            click_count: 1,
            first_mouse: false,
        });
        self.event(MouseUpEvent {
            position,
            modifiers,
            button,
            click_count: 1,
        });
    }
    fn key(&mut self, key: &'static str) {
        let stroke = Keystroke::parse(key).unwrap();
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.dispatch_keystroke(stroke.clone(), cx)
            })
            .unwrap();
        self.event(KeyUpEvent { keystroke: stroke });
    }
    fn tick(&mut self, duration: Duration) {
        self.cx.advance_clock(duration);
        self.cx.run_until_parked();
    }
    fn reply(&mut self, frame: Frame) {
        self.tx.try_send(Some(frame)).unwrap();
        self.draw();
    }
    fn no_requests(&self) {
        assert!(matches!(
            self.requests.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ))
    }
    fn request(&self) -> Action {
        let (request, import) = self.requests.try_recv().expect("expected one request");
        assert!(import.is_none());
        self.no_requests();
        request
    }
    fn observe_idle(&mut self) {
        let invalidations = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = invalidations.clone();
        let _observer = self
            .cx
            .update_window(self.window.into(), |root, _, cx| {
                cx.observe(&root.downcast::<Dashboard>().unwrap(), move |_, _| {
                    counter.set(counter.get() + 1)
                })
            })
            .unwrap();
        for _ in 0..125 {
            self.tick(Duration::from_millis(80))
        }
        assert_eq!(
            invalidations.get(),
            0,
            "unexpected idle dashboard invalidation"
        );
        self.no_requests();
        // Positive control verifies this observation really detects a repaint request.
        self.edit(|_, _, cx| cx.notify());
        self.cx.run_until_parked();
        assert_eq!(invalidations.get(), 1);
    }
}
pub(super) fn interactions() {
    let mut r = Harness::new(sample());
    r.edit(|v, _, _| v.phase = LibraryPhase::Opening);
    r.draw();
    r.key("cmd-i");
    r.key("cmd-r");
    r.key("cmd-2");
    r.no_requests();
    assert_eq!(r.edit(|v, _, _| (v.page, v.sheet)), (Page::Home, None));
    r.tx.try_send(None).unwrap();
    r.draw();
    assert_eq!(r.edit(|v, _, _| v.phase), LibraryPhase::Unavailable);
    r.key("cmd-r");
    r.key("cmd-r");
    assert!(matches!(r.request(), Action::Read));
    r.reply(sample());
    assert_eq!(r.edit(|v, _, _| v.phase), LibraryPhase::Ready);
    println!("PASS startup lockout, unreadable store, single retry without replaying any write");
    if !r.edit(|_, _, cx| cx.reduce_motion()) {
        r.click(1041., 580.);
        assert!(!r.edit(|view, _, _| view.still));
        r.click(1041., 580.);
        assert!(r.edit(|view, _, _| view.still));
        r.no_requests();
        println!("PASS local orbit animation toggles, no subscription or proxy commands");
    }
    r.observe_idle();
    println!("PASS 10 s simulated idle: 0 view notifications, 0 host reads, positive control 1");
    // Rendered at 1120 x 754: centered 44px rail targets, 56px table rows.
    r.click(37., 172.);
    assert_eq!(r.edit(|v, _, _| v.page), Page::Library);
    r.click(357., 245.);
    let id = Uuid::from_u128(2);
    assert_eq!(r.edit(|v, _, _| v.sheet), Some(Sheet::Detail(id)));
    r.click(75., 139.);
    assert_eq!(r.edit(|v, _, _| (v.page, v.sheet)), (Page::Library, None));
    r.no_requests();
    r.key("cmd-k");
    assert_eq!(r.edit(|v, _, _| v.sheet), Some(Sheet::Quick));
    r.edit(|v, w, cx| {
        v.replace_and_mark_text_in_range(None, "xi", Some(2..2), w, cx);
        v.replace_text_in_range(None, "西岸", w, cx);
        assert_eq!(v.selected_text_range(false, w, cx).unwrap().range, 2..2);
    });
    r.draw();
    r.key("enter");
    assert_eq!(r.edit(|v, _, _| v.sheet), Some(Sheet::Detail(id)));
    r.key("escape");
    assert_eq!(r.edit(|v, _, _| v.sheet), None);
    // Drop the second row on the first. Only the authenticated host receipt
    // can change the order, never the transient pointer cue.
    r.drag((135., 237.), (304., 181.));
    assert!(
        matches!(r.request(),Action::Move{id:move_id,anchor} if move_id==id && anchor==Uuid::from_u128(1))
    );
    assert_eq!(r.edit(|v, _, _| v.frame.state.rows[1].id), id);
    let mut moved = sample();
    moved.state.rows.swap(0, 1);
    moved.notice = "顺序已保存".into();
    r.reply(moved);
    assert_eq!(r.edit(|v, _, _| v.frame.state.rows[0].id), id);
    r.click(357., 186.);
    r.key("shift-down");
    assert!(
        matches!(r.request(),Action::Move{id:move_id,anchor} if move_id==id && anchor==Uuid::from_u128(1))
    );
    r.reply(sample());
    r.key("escape");
    r.no_requests();
    assert_eq!(
        r.edit(|v, _, _| v.frame.state.active),
        Some(Uuid::from_u128(1))
    );
    r.click(280., 89.);
    assert_eq!(r.edit(|v, _, _| v.filter), Filter::Attention);
    r.click(140., 89.);
    assert_eq!(r.edit(|v, _, _| v.filter), Filter::All);
    r.no_requests();
    println!(
        "PASS pointer reorder, keyboard reorder, committed order, active identity and read-only filters"
    );
    r.click(975., 189.);
    r.no_requests();
    r.click(968., 245.);
    assert!(matches!(r.request(),Action::Activate(target) if target==id));
    r.click(968., 245.);
    r.no_requests();
    assert_eq!(
        r.edit(|v, _, _| v.frame.state.active),
        Some(Uuid::from_u128(1))
    );
    let mut reply = sample();
    reply.state.active = Some(id);
    reply.state.revision = Some(Uuid::from_u128(11));
    reply.notice = "已选用订阅".into();
    r.reply(reply.clone());
    r.edit(|v, _, _| {
        assert_eq!(v.frame.state.active, Some(id));
        assert!(!v.busy);
        assert!(!v.banner.as_ref().unwrap().error)
    });
    r.click(969., 245.);
    r.no_requests();
    r.tick(Duration::from_secs(5));
    assert!(r.edit(|v, _, _| v.banner.is_none()));
    println!(
        "PASS real pointer dispatch, modal dismissal without click-through, IME search, no optimistic or double activation, receipt and timed feedback"
    );
    for i in 0..35 {
        r.key(["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5"][i % 5]);
        assert_eq!(r.edit(|v, _, _| v.page), Page::ALL[i % 5]);
    }
    r.key("cmd-2");
    r.key("cmd-i");
    r.key("escape");
    r.no_requests();
    r.key("cmd-r");
    assert!(matches!(r.request(), Action::Read));
    reply.testing = true;
    reply.test = Some("节点测速 · 进行中".into());
    r.reply(reply.clone());
    r.tick(Duration::from_millis(999));
    r.no_requests();
    r.tick(Duration::from_millis(1));
    assert!(matches!(r.request(), Action::Read));
    r.click(1020., 245.);
    r.click(1020., 245.);
    r.no_requests();
    r.reply(reply.clone());
    assert!(matches!(r.request(),Action::Refresh(target) if target==id));
    r.reply(reply.clone());
    r.tick(Duration::from_secs(1));
    assert!(matches!(r.request(), Action::Read));
    r.click(1020., 245.);
    reply.state.rows[1].revision = Some(Uuid::from_u128(77));
    reply.state.revision = reply.state.rows[1].revision;
    reply.testing = false;
    r.reply(reply);
    r.no_requests();
    r.tick(Duration::from_secs(8));
    r.no_requests();
    assert!(r.edit(|v, _, _| v.banner.as_ref().is_some_and(|b| b.error)));
    println!(
        "PASS 35 shortcuts, read backpressure, one deferred user request, no replay across changed revision, error retained"
    );
    r.key("cmd-r");
    assert!(matches!(r.request(), Action::Read));
    r.reply(many(1000));
    r.key("end");
    r.draw();
    assert!(r.edit(|v, _, _| v.library_scroll.0.borrow().base_handle.offset().y < px(-40000.)));
    assert!(
        r.edit(|v, w, _| v.focus.is_focused(w)),
        "viewport lost global key handling"
    );
    r.key("home");
    r.draw();
    assert_eq!(
        r.edit(|v, _, _| v.library_scroll.0.borrow().base_handle.offset().y),
        px(0.)
    );
    r.no_requests();
    println!("PASS 1,000-row virtual table reaches both ends without writes");
    r.key("cmd-k");
    r.draw();
    r.event(ScrollEvent {
        position: point(px(463.), px(373.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-125.))),
        ..Default::default()
    });
    r.draw();
    assert!(r.edit(|v, _, _| v.search.results.0.borrow().base_handle.offset().y < px(0.)));
    r.key("up");
    r.draw();
    assert_eq!(r.edit(|v, _, _| v.search.selected), 1004);
    assert!(r.edit(|v, _, _| v.search.results.0.borrow().base_handle.offset().y < px(-40000.)));
    r.key("pageup");
    r.draw();
    assert_eq!(r.edit(|v, _, _| v.search.selected), 996);
    r.key("pagedown");
    r.key("enter");
    assert_eq!(
        r.edit(|v, _, _| v.sheet),
        Some(Sheet::Detail(Uuid::from_u128(1000)))
    );
    r.key("escape");
    r.no_requests();
    println!(
        "PASS virtual palette: wheel, keyboard wrap, page up/down and last ID among 1,005 matches"
    );
}
