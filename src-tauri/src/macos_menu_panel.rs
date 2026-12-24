//! AppKit owns the status menu, its appearance, tracking and dismissal.
//! The same Rust controller owns every operation and verified status.

use crate::i18n;
use block2::RcBlock;
use core_foundation::{
    base::TCFType,
    date::CFAbsoluteTimeGetCurrent,
    runloop::{
        kCFRunLoopCommonModes, CFRunLoop, CFRunLoopTimer, CFRunLoopTimerInvalidate,
        CFRunLoopTimerRef,
    },
};
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
    sel, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAccessibility, NSControlStateValueOff, NSControlStateValueOn, NSEventMask, NSImage, NSMenu,
    NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem, NSTextField,
    NSUserInterfaceLayoutDirection, NSVariableStatusItemLength,
};
use objc2_foundation::{NSOperationQueue, NSRect, NSString};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

static MENU_VISIBLE: AtomicBool = AtomicBool::new(false);

pub(super) use process::{is_worker, run_worker, MenuProcess};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Traffic {
    pub enabled: bool,
    pub upload: u64,
    pub download: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct MenuCommand {
    pub action: Action,
    pub action_serial: u64,
    pub id: Uuid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Event {
    Ready,
    Visible(bool),
    Command(MenuCommand),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RouteToken {
    pub enabled: bool,
    pub revision: u64,
    pub profile: Option<Uuid>,
    pub profile_revision: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct RouteRow {
    pub token: RouteToken,
    pub label: String,
    pub message: String,
    pub can_toggle: bool,
    pub active: bool,
    pub domains: usize,
    pub target: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Controls {
    pub serial: u64,
    pub action_serial: u64,
    pub busy: Option<String>,
    pub status: String,
    pub can_switch: bool,
    pub can_start: bool,
    pub can_stop: bool,
    pub system_proxy: bool,
    pub tun: bool,
    pub tun_supported: bool,
    pub tun_hint: String,
    pub route: Option<RouteRow>,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Quick {
    pub token: Uuid,
    pub node: String,
    pub latency: String,
    pub ai: String,
    pub can_test: bool,
    pub can_scan: bool,
    pub can_check: bool,
    pub can_disable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Operation {
    Test,
    Scan,
    Check,
    Disable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Action {
    Quick(Operation, Uuid),
    OpenAi(bool),
    SystemProxy(bool),
    Tun(bool),
    Route(RouteToken),
    Refresh,
    Start,
    Stop,
    OpenWindow,
    OpenRoute,
    Quit,
}

pub(super) const NODE: isize = 15;
pub(super) const LATENCY: isize = 16;
pub(super) const AI: isize = 17;
pub(super) const AI_ALT: isize = 18;
const AI_INFO: isize = 19;
pub(super) const AI_SCAN: isize = 20;
pub(super) const AI_CHECK: isize = 21;
pub(super) const AI_DETAILS: isize = 22;
const AI_OPEN: isize = 23;
pub(super) const AI_DISABLE: isize = 24;
pub(super) const STATUS_ROW: isize = 1;
pub(super) const TRAFFIC: isize = 2;
pub(super) const SYSTEM: isize = 3;
pub(super) const TUN: isize = 4;
pub(super) const ROUTE: isize = 5;
pub(super) const REFRESH: isize = 6;
pub(super) const START: isize = 7;
pub(super) const STOP: isize = 8;
pub(super) const DETAIL: isize = 9;
pub(super) const OPEN: isize = 10;
pub(super) const QUIT: isize = 11;
pub(super) const ROUTE_INFO: isize = 12;
pub(super) const ROUTE_CONFIRM: isize = 13;
pub(super) const ROUTE_SETTINGS: isize = 14;

#[derive(Clone, Copy, Default)]
struct Presented {
    system_proxy: bool,
    tun: bool,
    route: Option<RouteToken>,
}

struct MenuState {
    menu: Retained<NSMenu>,
    quick: RefCell<Quick>,
    ai_menu: Retained<NSMenu>,
    route_menu: Retained<NSMenu>,
    traffic: Retained<NSTextField>,
    controls: RefCell<Controls>,
    presented: Cell<Presented>,
    queued: Cell<Option<Uuid>>,
    on_event: Arc<dyn Fn(Event) + Send + Sync>,
    alive: Arc<AtomicBool>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[name = "SerylaneNativeStatusMenu"]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuState]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuDelegate for Target {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            if std::ptr::eq(menu, &*self.ivars().menu) {
                render(self, !is_visible());
            }
        }

        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _: &NSMenu) {
            if !MENU_VISIBLE.swap(true, Ordering::AcqRel) {
                (self.ivars().on_event)(Event::Visible(true));
            }
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _: &NSMenu) {
            if MENU_VISIBLE.swap(false, Ordering::AcqRel) {
                (self.ivars().on_event)(Event::Visible(false));
            }
        }
    }

    impl Target {
        #[unsafe(method(serylaneMenuAction:))]
        fn select_action(&self, sender: &NSMenuItem) {
            let state = self.ivars();
            if !sender.isEnabled() || !state.alive.load(Ordering::Acquire) {
                return;
            }
            let view = state.controls.borrow();
            let shown = state.presented.get();
            let action = match sender.tag() {
                AI_OPEN => Action::OpenAi(false),
                AI_DETAILS => Action::OpenAi(true),
                OPEN => Action::OpenWindow,
                QUIT => Action::Quit,
                ROUTE_SETTINGS => Action::OpenRoute,
                _ if state.queued.get().is_some() || view.busy.is_some() => return,
                LATENCY | AI_SCAN | AI_ALT | AI_CHECK | AI_DISABLE => {
                    let q = state.quick.borrow();
                    let op = match sender.tag() {
                        LATENCY if q.can_test => Operation::Test,
                        AI_SCAN | AI_ALT if q.can_scan => Operation::Scan,
                        AI_CHECK if q.can_check => Operation::Check,
                        AI_DISABLE if q.can_disable => Operation::Disable,
                        _ => return,
                    };
                    Action::Quick(op, q.token)
                }
                SYSTEM if view.can_switch && shown.system_proxy == view.system_proxy =>
                    Action::SystemProxy(!shown.system_proxy),
                TUN if view.can_switch && view.tun_supported && shown.tun == view.tun =>
                    Action::Tun(!shown.tun),
                ROUTE_CONFIRM => {
                    let Some(route) = view.route.as_ref().filter(|route|
                        route.can_toggle && Some(route.token) == shown.route
                    ) else { return };
                    Action::Route(route.token)
                }
                REFRESH => Action::Refresh,
                START if view.can_start => Action::Start,
                STOP if view.can_stop => Action::Stop,
                _ => return,
            };
            let command = MenuCommand {
                action,
                action_serial: view.action_serial,
                id: Uuid::new_v4(),
            };
            drop(view);
            if !matches!(action, Action::Quick(..) | Action::OpenAi(_) | Action::OpenWindow | Action::OpenRoute | Action::Quit) {
                state.queued.set(Some(command.id));
                render(self, false);
            }
            let handler = Arc::clone(&state.on_event);
            let alive = Arc::clone(&state.alive);
            let block = RcBlock::new(move || {
                if alive.load(Ordering::Acquire) {
                    handler(Event::Command(command));
                }
            });
            // SAFETY: all captures are Send + Sync. Defer selection until the
            // native tracking callback returns (especially Show and Quit).
            unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
        }
    }
);

fn add_row(target: &Target, menu: &NSMenu, tag: isize, title: &str, action: bool) {
    // SAFETY: the allocated item belongs to the main thread and has no
    // untyped selector until its explicitly retained target is installed.
    let row = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(target.mtm()),
            &NSString::from_str(title),
            None,
            &NSString::from_str(""),
        )
    };
    row.setTag(tag);
    if action {
        // SAFETY: NativeStatus owns the target until the menu is detached.
        unsafe {
            row.setTarget(Some(target));
            row.setAction(Some(sel!(serylaneMenuAction:)));
        }
    }
    row.setEnabled(action);
    menu.addItem(&row);
}

fn populate(target: &Target) {
    let state = target.ivars();
    let menu = &state.menu;
    let submenu = &state.route_menu;
    menu.setAutoenablesItems(false);
    submenu.setAutoenablesItems(false);
    add_row(target, menu, STATUS_ROW, "", false);
    add_row(target, menu, TRAFFIC, "", false);
    add_row(target, menu, NODE, "", false);
    add_row(target, menu, LATENCY, "", true);
    menu.addItem(&NSMenuItem::separatorItem(target.mtm()));
    add_row(target, menu, SYSTEM, "系统代理", true);
    add_row(target, menu, TUN, "TUN 模式", true);
    add_row(target, menu, ROUTE, "路由", false);
    add_row(target, submenu, ROUTE_INFO, "", false);
    add_row(target, submenu, ROUTE_CONFIRM, "确认开启路由", true);
    submenu.addItem(&NSMenuItem::separatorItem(target.mtm()));
    add_row(target, submenu, ROUTE_SETTINGS, "打开路由设置…", true);
    row(menu, ROUTE).setSubmenu(Some(submenu));
    let ai = &state.ai_menu;
    ai.setAutoenablesItems(false);
    add_row(target, menu, AI, "AI 代理", false);
    row(menu, AI).setSubmenu(Some(ai));
    add_row(target, menu, AI_ALT, "重新筛选节点", true);
    let alternate = row(menu, AI_ALT);
    alternate.setKeyEquivalentModifierMask(objc2_app_kit::NSEventModifierFlags::Option);
    alternate.setAlternate(true);
    add_row(target, ai, AI_INFO, "", false);
    add_row(target, ai, AI_SCAN, "重新筛选节点", true);
    add_row(target, ai, AI_CHECK, "立即健康检查", true);
    add_row(target, ai, AI_DETAILS, "节点详情", true);
    add_row(target, ai, AI_OPEN, "打开 AI 代理…", true);
    ai.addItem(&NSMenuItem::separatorItem(target.mtm()));
    add_row(target, ai, AI_DISABLE, "停用 OpenAI 自动灾备", true);
    menu.addItem(&NSMenuItem::separatorItem(target.mtm()));
    add_row(target, menu, REFRESH, "刷新状态", true);
    add_row(target, menu, START, "启动代理", true);
    add_row(target, menu, STOP, "停止代理", true);
    add_row(target, menu, DETAIL, "", false);
    menu.addItem(&NSMenuItem::separatorItem(target.mtm()));
    add_row(target, menu, OPEN, "打开主窗口", true);
    add_row(target, menu, QUIT, "退出 Serylane", true);
    render(target, true);
}

fn row(menu: &NSMenu, tag: isize) -> Retained<NSMenuItem> {
    menu.itemWithTag(tag).expect("native menu row")
}

fn title(row: &NSMenuItem, text: &str) {
    let text = NSString::from_str(&i18n::text(text));
    if *row.title() != *text {
        row.setTitle(&text);
    }
}

fn checked(row: &NSMenuItem, yes: bool) {
    row.setState(if yes {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
}

fn render(target: &Target, update_presented: bool) {
    let state = target.ivars();
    // No borrow across the native setters, which can dispatch AppKit callbacks.
    let view = state.controls.borrow().clone();
    let route = view.route.as_ref();
    if update_presented {
        state.presented.set(Presented {
            system_proxy: view.system_proxy,
            tun: view.tun,
            route: route.filter(|r| r.can_toggle).map(|r| r.token),
        });
    }
    let shown = state.presented.get();
    let busy = view.busy.is_some() || state.queued.get().is_some();
    let status = match view.busy.as_deref() {
        Some("starting") => "正在开启代理…",
        Some("switching") => "正在切换网络…",
        Some("stopping") => "正在关闭代理…",
        Some("routing") => "正在应用路由…",
        Some("refreshing") => "正在刷新状态…",
        Some(_) => "正在处理…",
        None if state.queued.get().is_some() => "正在提交…",
        None if view.status.is_empty() => "正在读取代理状态…",
        None => view.status.as_str(),
    };
    let menu = &state.menu;
    let direction = if i18n::right_to_left() {
        NSUserInterfaceLayoutDirection::RightToLeft
    } else {
        NSUserInterfaceLayoutDirection::LeftToRight
    };
    menu.setUserInterfaceLayoutDirection(direction);
    state.route_menu.setUserInterfaceLayoutDirection(direction);
    title(
        &row(menu, STATUS_ROW),
        &format!("Serylane · {}", i18n::text(status)),
    );
    for (owner, tag, label) in [
        (menu, SYSTEM, "系统代理"),
        (menu, TUN, "TUN 模式"),
        (&state.route_menu, ROUTE_SETTINGS, "打开路由设置…"),
        (menu, REFRESH, "刷新状态"),
        (menu, START, "启动代理"),
        (menu, STOP, "停止代理"),
        (menu, OPEN, "打开主窗口"),
        (menu, QUIT, "退出 Serylane"),
    ] {
        title(&row(owner, tag), label);
    }
    refresh_traffic(target);

    let q = state.quick.borrow().clone();
    let ai = &state.ai_menu;
    ai.setUserInterfaceLayoutDirection(direction);
    row(menu, AI).setEnabled(true);
    title(
        &row(menu, NODE),
        if q.node.is_empty() {
            "当前节点 · —"
        } else {
            &q.node
        },
    );
    title(
        &row(menu, LATENCY),
        if q.latency.is_empty() {
            "延迟 · —"
        } else {
            &q.latency
        },
    );
    title(
        &row(ai, AI_INFO),
        if q.ai.is_empty() {
            "正在读取…"
        } else {
            &q.ai
        },
    );
    for (owner, tag, label) in [
        (menu, AI, "AI 代理"),
        (menu, AI_ALT, "重新筛选节点"),
        (ai, AI_SCAN, "重新筛选节点"),
        (ai, AI_CHECK, "立即健康检查"),
        (ai, AI_DETAILS, "节点详情"),
        (ai, AI_OPEN, "打开 AI 代理…"),
        (ai, AI_DISABLE, "停用 OpenAI 自动灾备"),
    ] {
        title(&row(owner, tag), label);
    }
    row(menu, LATENCY).setEnabled(!busy && q.can_test);
    row(menu, AI_ALT).setEnabled(!busy && q.can_scan);
    row(ai, AI_SCAN).setEnabled(!busy && q.can_scan);
    row(ai, AI_CHECK).setEnabled(!busy && q.can_check);
    row(ai, AI_DISABLE).setEnabled(!busy && q.can_disable);
    row(ai, AI_DETAILS).setEnabled(q.can_disable || q.can_check);
    let system = row(menu, SYSTEM);
    checked(&system, view.system_proxy);
    system.setEnabled(!busy && view.can_switch && shown.system_proxy == view.system_proxy);

    let tun = row(menu, TUN);
    checked(&tun, view.tun);
    tun.setEnabled(!busy && view.can_switch && view.tun_supported && shown.tun == view.tun);
    tun.setToolTip(
        (!view.tun_hint.is_empty())
            .then(|| NSString::from_str(&i18n::text(&view.tun_hint)))
            .as_deref(),
    );

    let route_item = row(menu, ROUTE);
    title(
        &route_item,
        route.map_or("路由 · 待核对", |r| {
            if r.can_toggle {
                r.label.as_str()
            } else {
                "路由 · 待配置"
            }
        }),
    );
    checked(&route_item, route.is_some_and(|r| r.active));
    route_item.setEnabled(true);
    let confirm = row(&state.route_menu, ROUTE_CONFIRM);
    let matching = route.filter(|r| r.can_toggle && Some(r.token) == shown.route);
    let info = match (route, matching) {
        (Some(r), Some(_)) if r.token.enabled => {
            let mut args = fluent_bundle::FluentArgs::new();
            args.set("count", r.domains);
            args.set("target", r.target.as_str());
            i18n::message("native-apply-routes", Some(&args)).unwrap_or_else(|| {
                format!(
                    "将应用已保存的 {} 条域名 → {}，仅影响新连接。",
                    r.domains, r.target
                )
            })
        }
        (Some(_), Some(_)) => "将移除域名覆盖，其他规则保持不变。".into(),
        (Some(r), None) if r.can_toggle => "配置有变化，请重新打开菜单确认。".into(),
        (Some(r), None) => r.message.clone(),
        (None, _) => "正在核对路由状态…".into(),
    };
    title(&row(&state.route_menu, ROUTE_INFO), &info);
    title(
        &confirm,
        if shown.route.is_some_and(|r| !r.enabled) {
            "确认关闭路由"
        } else {
            "确认开启路由"
        },
    );
    confirm.setEnabled(!busy && matching.is_some());
    row(menu, REFRESH).setEnabled(!busy);
    row(menu, START).setEnabled(!busy && view.can_start);
    row(menu, STOP).setEnabled(!busy && view.can_stop);
    let detail = row(menu, DETAIL);
    let localized = i18n::text(&view.detail);
    let message = localized.trim();
    // Preserve status/error details without opening the main window or making
    // a single long error force an excessively wide system menu.
    let mut shortened = message
        .chars()
        .take(45)
        .collect::<String>()
        .replace('\n', " ");
    if message.chars().nth(45).is_some() {
        shortened.push('…');
    }
    title(&detail, &shortened);
    detail.setHidden(message.is_empty());
    detail.setToolTip(
        (!message.is_empty())
            .then(|| NSString::from_str(message))
            .as_deref(),
    );
}

fn refresh_traffic(target: &Target) {
    let state = target.ivars();
    let current = state.traffic.stringValue();
    let item = row(&state.menu, TRAFFIC);
    if *item.title() != *current {
        title(&item, &current.to_string());
    }
}

const POSITION_STABLE_FOR: Duration = Duration::from_millis(50);
const FIRST_APPEARANCE_BUDGET: Duration = Duration::from_millis(300);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FirstAppearance {
    Positioned,
    TimedOut,
}

pub(super) struct StartupPosition {
    started: Instant,
    position: Option<(NSRect, Instant)>,
}

impl StartupPosition {
    pub(super) fn new(started: Instant) -> Self {
        Self {
            started,
            position: None,
        }
    }

    pub(super) fn observe(
        &mut self,
        frame: Option<NSRect>,
        now: Instant,
    ) -> Option<FirstAppearance> {
        // A new status button already has local bounds while its hosted window
        // can still have zero height. Only measure the hosted window's frame.
        if let Some(frame) = frame.filter(|frame| frame.size.width > 0.0 && frame.size.height > 0.0)
        {
            match self.position {
                Some((previous, since)) if previous == frame => {
                    if now.duration_since(since) >= POSITION_STABLE_FOR {
                        return Some(FirstAppearance::Positioned);
                    }
                }
                _ => self.position = Some((frame, now)),
            }
        } else {
            self.position = None;
        }
        (now.duration_since(self.started) >= FIRST_APPEARANCE_BUDGET)
            .then_some(FirstAppearance::TimedOut)
    }
}

struct PendingAppearance {
    position: StartupPosition,
    timer: CFRunLoopTimer,
    traffic: Arc<Mutex<Option<Traffic>>>,
    paint_traffic: fn(MainThreadMarker, Traffic),
}

impl Drop for PendingAppearance {
    fn drop(&mut self) {
        // SAFETY: the retained timer belongs to this main-thread status item.
        unsafe { CFRunLoopTimerInvalidate(self.timer.as_concrete_TypeRef()) };
    }
}

struct NativeStatus {
    bar: Retained<NSStatusBar>,
    item: Retained<NSStatusItem>,
    brand: Retained<NSImage>,
    target: Retained<Target>,
    pending_appearance: Option<PendingAppearance>,
}

thread_local! {
    static STATUS: RefCell<Option<NativeStatus>> = const { RefCell::new(None) };
}

pub(super) fn install(
    mtm: MainThreadMarker,
    brand: Retained<NSImage>,
    traffic_enabled: bool,
    initial_opacity: f64,
    on_event: impl Fn(Event) + Send + Sync + 'static,
) -> Result<(), &'static str> {
    if STATUS.with_borrow(Option::is_some) {
        return Err("已登记状态项");
    }
    let bar = NSStatusBar::systemStatusBar();
    let item = bar.statusItemWithLength(NSVariableStatusItemLength);
    let Some(button) = item.button(mtm) else {
        bar.removeStatusItem(&item);
        return Err("菜单栏按钮不可用");
    };
    button.setAlphaValue(initial_opacity);
    let state = MenuState {
        menu: NSMenu::new(mtm),
        quick: RefCell::default(),
        ai_menu: NSMenu::new(mtm),
        route_menu: NSMenu::new(mtm),
        traffic: NSTextField::labelWithString(
            &NSString::from_str(if traffic_enabled {
                "正在采集流量…"
            } else {
                "流量显示已关闭"
            }),
            mtm,
        ),
        controls: RefCell::new(Controls::default()),
        presented: Cell::new(Presented::default()),
        queued: Cell::new(None),
        on_event: Arc::new(on_event),
        alive: Arc::new(AtomicBool::new(true)),
    };
    let target: Retained<Target> =
        unsafe { msg_send![super(Target::alloc(mtm).set_ivars(state)), init] };
    populate(&target);
    let menu = &target.ivars().menu;
    menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    button.setImage(Some(&brand));
    button.setToolTip(Some(&NSString::from_str("Serylane")));
    button.setAccessibilityLabel(Some(&NSString::from_str(&i18n::text("Serylane 快捷菜单"))));
    item.setMenu(Some(menu));
    button.sendActionOn(NSEventMask::LeftMouseDown.union(NSEventMask::RightMouseDown));
    STATUS.with_borrow_mut(|status| {
        *status = Some(NativeStatus {
            bar,
            item,
            brand,
            target,
            pending_appearance: None,
        })
    });
    Ok(())
}

fn wait_for_initial_position(
    _: MainThreadMarker,
    traffic: Arc<Mutex<Option<Traffic>>>,
    paint_traffic: fn(MainThreadMarker, Traffic),
) {
    STATUS.with_borrow_mut(|owned| {
        let Some(status) = owned.as_mut() else {
            return;
        };
        // SAFETY: reading the clock and the main run-loop mode is thread-safe.
        let timer = CFRunLoopTimer::new(
            unsafe { CFAbsoluteTimeGetCurrent() },
            1.0 / 120.0,
            0,
            0,
            check_initial_position,
            std::ptr::null_mut(),
        );
        CFRunLoop::get_main().add_timer(&timer, unsafe { kCFRunLoopCommonModes });
        status.pending_appearance = Some(PendingAppearance {
            position: StartupPosition::new(Instant::now()),
            timer,
            traffic,
            paint_traffic,
        });
    });
}

extern "C" fn check_initial_position(_: CFRunLoopTimerRef, _: *mut c_void) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let reveal = STATUS.with_borrow_mut(|owned| {
        let status = owned.as_mut()?;
        let button = status.item.button(mtm)?;
        let pending = status.pending_appearance.as_mut()?;
        let frame = button.window().map(|window| window.frame());
        let appearance = pending.position.observe(frame, Instant::now())?;
        Some((button, appearance, status.pending_appearance.take()?))
    });
    if let Some((button, appearance, pending)) = reveal {
        let traffic = *pending.traffic.lock().expect("status menu traffic");
        let paint_traffic = pending.paint_traffic;
        drop(pending);
        // The hosted button now has its final geometry. Recompute the two-line
        // baseline before revealing, even if the traffic rates haven't changed.
        if let Some(traffic) = traffic {
            paint_traffic(mtm, traffic);
        }
        button.setAlphaValue(1.0);
        if appearance == FirstAppearance::TimedOut {
            eprintln!("macOS status item shown after the startup positioning deadline");
        }
    }
}

pub(super) fn refresh_locale(marker: MainThreadMarker) {
    let entry = STATUS.with_borrow(|owned| {
        owned
            .as_ref()
            .map(|status| (status.item.clone(), status.target.clone()))
    });
    if let Some((item, target)) = entry {
        if let Some(button) = item.button(marker) {
            button
                .setAccessibilityLabel(Some(&NSString::from_str(&i18n::text("Serylane 快捷菜单"))));
        }
        render(&target, !is_visible());
    }
}

pub(super) fn is_visible() -> bool {
    MENU_VISIBLE.load(Ordering::Acquire)
}

pub(super) fn update_quick(_: MainThreadMarker, quick: Quick) {
    let target = STATUS.with_borrow(|owned| owned.as_ref().map(|s| s.target.clone()));
    if let Some(target) = target {
        if *target.ivars().quick.borrow() != quick {
            target.ivars().quick.replace(quick);
            render(&target, false);
        }
    }
}

pub(super) fn update_controls(_: MainThreadMarker, view: Controls) {
    let target = STATUS.with_borrow(|owned| owned.as_ref().map(|s| s.target.clone()));
    if let Some(target) = target {
        let state = target.ivars();
        {
            let mut current = state.controls.borrow_mut();
            if view.serial <= current.serial {
                return;
            }
            // Quiet reads must not unlock an action queued on the main run loop.
            if view.action_serial > current.action_serial {
                state.queued.set(None);
            }
            *current = view;
        }
        render(&target, !is_visible());
    }
}

pub(super) fn reject_queued(_: MainThreadMarker, command: Uuid, detail: String) {
    let target = STATUS.with_borrow(|owned| owned.as_ref().map(|s| s.target.clone()));
    if let Some(target) = target {
        let state = target.ivars();
        let mut view = state.controls.borrow_mut();
        if state.queued.get() != Some(command) {
            return;
        }
        state.queued.set(None);
        if view.detail.is_empty() && view.busy.is_none() {
            view.detail = detail;
        }
        drop(view);
        render(&target, !is_visible());
    }
}

pub(super) fn with_item<R>(
    _: MainThreadMarker,
    f: impl FnOnce(&NSStatusItem, &NSImage, &NSTextField) -> R,
) -> Option<R> {
    let (item, brand, target) = STATUS.with_borrow(|owned| {
        owned
            .as_ref()
            .map(|s| (s.item.clone(), s.brand.clone(), s.target.clone()))
    })?;
    let result = f(&item, &brand, &target.ivars().traffic);
    refresh_traffic(&target);
    Some(result)
}

pub(super) fn uninstall(_: MainThreadMarker) {
    if let Some(owned) = STATUS.with_borrow_mut(Option::take) {
        let state = owned.target.ivars();
        state.alive.store(false, Ordering::Release);
        state.menu.cancelTracking();
        state.menu.setDelegate(None);
        owned.item.setMenu(None);
        owned.bar.removeStatusItem(&owned.item);
    }
    MENU_VISIBLE.store(false, Ordering::Release);
}

// This process owns presentation only. The parent keeps the controller and
// Dock identity, and transfers verified state over the child's private pipes.
mod process {
    use super::{
        i18n, install, reject_queued, update_controls, wait_for_initial_position, Controls, Event,
        MainThreadMarker, NSOperationQueue, RcBlock, Traffic, Uuid,
    };
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSImage};
    use serde::{de::DeserializeOwned, Deserialize, Serialize};
    use std::{
        io::{self, BufRead, BufReader, Write},
        path::Path,
        process::{Child, Command, Stdio},
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::{self, SyncSender},
            Arc, Mutex,
        },
        thread,
        time::{Duration, Instant},
    };

    const WORKER_ARG: &str = "--serylane-status-menu-worker";
    const MAX_RESTARTS: u32 = 2;

    #[derive(Clone, Serialize, Deserialize)]
    struct Rejection {
        command: Uuid,
        detail: String,
    }

    #[derive(Clone, Default, Serialize, Deserialize)]
    struct Snapshot {
        locale: String,
        quick: super::Quick,
        controls: Controls,
        traffic: Traffic,
        rejection: Option<Rejection>,
    }

    #[derive(Default)]
    struct State {
        snapshot: Snapshot,
        wake: Option<SyncSender<()>>,
        child: Option<Child>,
        started: bool,
        stopping: bool,
    }

    impl State {
        fn notify(&self) {
            if let Some(wake) = &self.wake {
                let _ = wake.try_send(());
            }
        }
    }

    #[derive(Default)]
    struct Shared {
        state: Mutex<State>,
        visible: AtomicBool,
    }

    #[derive(Default)]
    pub(crate) struct MenuProcess {
        shared: Arc<Shared>,
    }

    impl MenuProcess {
        pub(crate) fn start(
            &self,
            traffic_enabled: bool,
            on_event: impl Fn(Event) + Send + 'static,
        ) -> io::Result<()> {
            let mut state = self.shared.state.lock().expect("status menu relay");
            if state.started || state.stopping {
                return Err(io::Error::other(
                    "status menu relay already started or stopped",
                ));
            }
            let executable = std::env::current_exe()?;
            let child = spawn(&executable)?;
            state.snapshot.locale = i18n::active().language.to_owned();
            state.snapshot.traffic.enabled = traffic_enabled;
            state.started = true;
            let shared = Arc::clone(&self.shared);
            thread::spawn(move || supervise(&executable, child, &shared, on_event));
            Ok(())
        }

        pub(crate) fn update_controls(&self, controls: Controls) {
            let mut state = self.shared.state.lock().expect("status menu relay");
            if controls.serial > state.snapshot.controls.serial {
                state.snapshot.controls = controls;
                state.notify();
            }
        }

        pub(crate) fn set_quick(&self, quick: super::Quick) {
            let mut state = self.shared.state.lock().expect("status menu relay");
            if state.snapshot.quick != quick {
                state.snapshot.quick = quick;
                state.notify();
            }
        }

        pub(crate) fn set_traffic(&self, traffic: Traffic) -> bool {
            let mut state = self.shared.state.lock().expect("status menu relay");
            if state.snapshot.traffic != traffic {
                state.snapshot.traffic = traffic;
                state.notify();
            }
            state.started
        }

        pub(crate) fn refresh_locale(&self) {
            let mut state = self.shared.state.lock().expect("status menu relay");
            state.snapshot.locale = i18n::active().language.to_owned();
            state.notify();
        }

        pub(crate) fn reject(&self, command: Uuid, detail: String) {
            let mut state = self.shared.state.lock().expect("status menu relay");
            state.snapshot.rejection = Some(Rejection { command, detail });
            state.notify();
        }

        pub(crate) fn is_visible(&self) -> bool {
            self.shared.visible.load(Ordering::Acquire)
        }

        pub(crate) fn stop(&self) {
            let mut state = self.shared.state.lock().expect("status menu relay");
            state.stopping = true;
            self.shared.visible.store(false, Ordering::Release);
            state.wake = None;
            if let Some(child) = state.child.as_mut() {
                // The supervisor reaps it. Close even if AppKit is tracking
                // a menu or the child is unresponsive.
                let _ = child.kill();
            }
        }

        #[cfg(test)]
        #[allow(dead_code, reason = "used by the standalone AppKit test executable")]
        pub(crate) fn worker_id(&self) -> Option<u32> {
            self.shared
                .state
                .lock()
                .unwrap()
                .child
                .as_ref()
                .map(Child::id)
        }
    }

    fn spawn(executable: &Path) -> io::Result<Child> {
        Command::new(executable)
            .arg(WORKER_ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
    }

    fn send(output: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
        serde_json::to_writer(&mut *output, message)?;
        output.write_all(b"\n")?;
        output.flush()
    }

    fn receive<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        Ok(Some(serde_json::from_str(&line)?))
    }

    fn supervise(
        executable: &Path,
        mut child: Child,
        shared: &Arc<Shared>,
        on_event: impl Fn(Event),
    ) {
        let mut restarts = 0;
        loop {
            let started = Instant::now();
            serve_connection(child, shared, &on_event);
            // One broken connection cannot create a tight restart loop. A
            // healthy session restores the recovery budget for a later crash.
            if started.elapsed() >= Duration::from_secs(30) {
                restarts = 0;
            }
            let state = shared.state.lock().expect("status menu relay");
            if state.stopping {
                return;
            }
            if restarts == MAX_RESTARTS {
                eprintln!("macOS status menu stopped after repeated worker exits");
                return;
            }
            drop(state);
            restarts += 1;
            thread::sleep(Duration::from_millis(250 * u64::from(restarts)));
            if shared.state.lock().expect("status menu relay").stopping {
                return;
            }
            match spawn(executable) {
                Ok(restarted) => child = restarted,
                Err(error) => {
                    eprintln!("macOS status menu restart failed: {error}");
                    return;
                }
            }
        }
    }

    fn serve_connection(mut child: Child, shared: &Arc<Shared>, on_event: &impl Fn(Event)) {
        let mut output = child.stdin.take().expect("status menu stdin");
        let mut input = BufReader::new(child.stdout.take().expect("status menu stdout"));
        let (wake, updates) = mpsc::sync_channel(1);
        {
            let mut state = shared.state.lock().expect("status menu relay");
            if state.stopping {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            state.child = Some(child);
            state.wake = Some(wake);
        }
        let writer_state = Arc::clone(shared);
        let writer = thread::spawn(move || loop {
            let next = {
                let mut state = writer_state.state.lock().expect("status menu relay");
                let mut snapshot = state.snapshot.clone();
                snapshot.rejection = state.snapshot.rejection.take();
                snapshot
            };
            if send(&mut output, &next).is_err() || updates.recv().is_err() {
                break;
            }
        });
        while let Ok(Some(event)) = receive::<Event>(&mut input) {
            let state = shared.state.lock().expect("status menu relay");
            if state.stopping {
                break;
            }
            if let Event::Visible(visible) = event {
                shared.visible.store(visible, Ordering::Release);
            }
            drop(state);
            on_event(event);
        }
        let child = {
            let mut state = shared.state.lock().expect("status menu relay");
            shared.visible.store(false, Ordering::Release);
            state.wake = None;
            state.child.take()
        };
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = writer.join();
    }

    pub(crate) fn is_worker() -> bool {
        std::env::args_os()
            .nth(1)
            .is_some_and(|arg| arg == WORKER_ARG)
    }

    pub(crate) fn run_worker(
        brand: impl FnOnce() -> Result<objc2::rc::Retained<NSImage>, &'static str>,
        paint_traffic: fn(MainThreadMarker, Traffic),
    ) -> io::Result<()> {
        let Some(initial) = receive::<Snapshot>(&mut io::stdin().lock())? else {
            return Ok(());
        };
        let mtm =
            MainThreadMarker::new().ok_or_else(|| io::Error::other("status menu main thread"))?;
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.finishLaunching();
        if app.activationPolicy() != NSApplicationActivationPolicy::Accessory {
            return Err(io::Error::other("status menu accessory activation policy"));
        }
        i18n::activate(i18n::resolve_preference(&initial.locale));
        install(
            mtm,
            brand().map_err(io::Error::other)?,
            initial.traffic.enabled,
            0.0,
            |event| {
                if send(&mut io::stdout().lock(), &event).is_err() {
                    std::process::exit(0);
                }
            },
        )
        .map_err(io::Error::other)?;
        let mut traffic = None;
        apply_snapshot(mtm, initial, &mut traffic, paint_traffic);
        let traffic = Arc::new(Mutex::new(traffic));
        wait_for_initial_position(mtm, Arc::clone(&traffic), paint_traffic);
        send(&mut io::stdout().lock(), &Event::Ready)?;

        // Keep only the latest frame while AppKit is in menu tracking. A
        // disconnected parent must dismiss the UI even in a nested run loop.
        let pending = Arc::new(Mutex::new(None::<Snapshot>));
        thread::spawn(move || {
            let mut input = io::stdin().lock();
            while let Ok(Some(mut next)) = receive::<Snapshot>(&mut input) {
                let mut frame = pending.lock().expect("status menu frame");
                let schedule = frame.is_none();
                if next.rejection.is_none() {
                    next.rejection = frame.as_mut().and_then(|old| old.rejection.take());
                }
                *frame = Some(next);
                drop(frame);
                if schedule {
                    let frame = Arc::clone(&pending);
                    let traffic = Arc::clone(&traffic);
                    let block = RcBlock::new(move || {
                        let next = frame.lock().expect("status menu frame").take();
                        if let (Some(mtm), Some(next)) = (MainThreadMarker::new(), next) {
                            let mut traffic = traffic.lock().expect("status menu traffic");
                            apply_snapshot(mtm, next, &mut traffic, paint_traffic);
                        }
                    });
                    // SAFETY: the block only shares Send + Sync data and
                    // touches AppKit on the application main thread.
                    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
                }
            }
            std::process::exit(0);
        });
        app.run();
        super::uninstall(mtm);
        Ok(())
    }

    fn apply_snapshot(
        mtm: MainThreadMarker,
        frame: Snapshot,
        traffic: &mut Option<Traffic>,
        paint_traffic: fn(MainThreadMarker, Traffic),
    ) {
        if i18n::active().language != frame.locale {
            i18n::activate(i18n::resolve_preference(&frame.locale));
            super::refresh_locale(mtm);
        }
        update_controls(mtm, frame.controls);
        super::update_quick(mtm, frame.quick);
        if *traffic != Some(frame.traffic) {
            *traffic = Some(frame.traffic);
            paint_traffic(mtm, frame.traffic);
        }
        if let Some(rejection) = frame.rejection {
            reject_queued(mtm, rejection.command, rejection.detail);
        }
    }
}
