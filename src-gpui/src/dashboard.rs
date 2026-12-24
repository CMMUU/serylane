// The verified host owns profile storage, network access and lifecycle checks.
#[cfg(feature = "live-preview")]
use serylane_lib::isolated_preview as live_protocol;
#[cfg(not(feature = "live-preview"))]
#[path = "live_protocol.rs"]
mod live_protocol;
use gpui::{prelude::*, *};
use live_protocol::{Action, Frame, LIMIT};
use serylane_profile_order::Uuid;
use std::io::{BufRead, Read, Write};
use std::time::{Duration, Instant};

#[derive(Clone)]
struct Drag(Uuid, String);
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .bg(rgb(0x2057d5))
            .text_color(rgb(0xffffff))
            .px_3()
            .py_2()
            .child(self.1.clone())
    }
}

type Local = std::sync::mpsc::SyncSender<(Action, Option<String>)>;
struct Dashboard {
    local: Option<Local>,
    frame: Frame,
    busy: bool,
    start: Instant,
    last: Instant,
    inbox: std::sync::mpsc::Receiver<Frame>,
}
impl Dashboard {
    fn send(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.last = Instant::now();
        if let Some(local) = &self.local {
            if local.try_send((action, None)).is_err() {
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
        cx.notify();
    }
    fn button(
        &self,
        id: &'static str,
        index: usize,
        label: &'static str,
        action: Action,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id((id, index))
            .rounded_md()
            .px_3()
            .py_2()
            .text_sm()
            .bg(rgb(0xe8edfa))
            .text_color(rgb(0x2057d5))
            .child(label)
            .when(!self.busy, |el| {
                el.cursor_pointer()
                    .hover(|s| s.bg(rgb(0xd8e3ff)))
                    .on_click(cx.listener(move |this, _, _, cx| this.send(action, cx)))
            })
    }
}
impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = crate::theme::Theme::Light.colors();
        let state = &self.frame.state;
        let isolated = self.local.is_some();
        let active = state.rows.iter().find(|r| Some(r.id) == state.active);
        let name = active
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "未选用远程订阅".into());
        let remaining = active
            .and_then(|r| r.remaining)
            .map(|v| format!("{:.2} GiB", v as f64 / 1073741824.))
            .unwrap_or_else(|| "未提供".into());
        let ai = active
            .map(|r| if r.ai { "已启用" } else { "未启用" })
            .unwrap_or("请查看完整管理");
        let animated = !cx.reduce_motion() && window.is_visible() && window.is_window_active();
        let phase = if animated {
            self.start.elapsed().as_secs_f32()
        } else {
            0.
        };
        let hero = div()
            .h(px(171.))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .rounded_xl()
            .bg(rgb(0xf8f7ff))
            .p_5()
            .flex()
            .flex_col()
            .gap_2()
            .child(crate::subscription_landscape::mountains(
                phase,
                false,
                Default::default(),
                true,
            ))
            .child(div().text_sm().text_color(rgb(p.success)).child("当前使用"))
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .truncate()
                    .child(name),
            )
            .child(div().text_sm().text_color(rgb(p.muted)).child("剩余流量"))
            .child(div().text_xl().child(remaining));
        let mut list = div().id("live-rows").flex_1().min_h_0().overflow_y_scroll();
        for (index, row) in state.rows.iter().enumerate() {
            let id = row.id;
            let nodes = row
                .nodes
                .map(|v| format!("{v} 个节点"))
                .unwrap_or_else(|| "节点数未知".into());
            let fetched = row.fetched.as_deref().unwrap_or("尚未获取");
            let mut item = div()
                .id(("row", index))
                .flex()
                .items_center()
                .gap_3()
                .mb_2()
                .p_3()
                .rounded_lg()
                .bg(rgb(p.soft))
                .child(
                    div()
                        .id(("handle", index))
                        .px_2()
                        .py_3()
                        .text_color(rgb(p.muted))
                        .child("⠿")
                        .when(!self.busy, |el| {
                            el.cursor_pointer()
                                .on_drag(Drag(id, row.name.clone()), |drag, _, _, cx| {
                                    cx.new(|_| drag.clone())
                                })
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().truncate().child(row.name.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.muted))
                                .child(format!("{nodes}   ·   更新 {fetched}")),
                        ),
                )
                .on_drop(cx.listener(move |this, drag: &Drag, _, cx| {
                    if drag.0 != id {
                        this.send(
                            Action::Move {
                                id: drag.0,
                                anchor: id,
                            },
                            cx,
                        )
                    }
                }));
            if state.active == Some(id) {
                item = item.child(div().text_sm().text_color(rgb(p.success)).child("使用中"));
            } else if row.revision.is_some() {
                item = item.child(self.button("activate", index, "选用", Action::Activate(id), cx));
            }
            list = list.child(item.child(self.button(
                "refresh",
                index,
                "刷新",
                Action::Refresh(id),
                cx,
            )));
        }
        if state.rows.is_empty() {
            list = list.child(div().p_4().child(if isolated {
                "请复制 HTTPS 订阅地址，再点击右上角导入。只保存在独立预览库。"
            } else {
                "暂无远程订阅，请在完整管理中添加。"
            }));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_5()
            .gap_3()
            .bg(rgb(p.bg))
            .text_color(rgb(p.text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child(if isolated {
                                "Serylane   /   独立订阅库"
                            } else {
                                "Serylane   /   订阅"
                            }),
                    )
                    .when(isolated, |el| {
                        el.child(
                            div()
                                .id("paste")
                                .cursor_pointer()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(rgb(p.accent))
                                .text_color(rgb(0xffffff))
                                .child("从剪贴板导入 HTTPS 订阅")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.busy {
                                        return;
                                    }
                                    if let Some(text) =
                                        cx.read_from_clipboard().and_then(|item| item.text())
                                    {
                                        if let Some(local) = &this.local {
                                            this.busy =
                                                local.try_send((Action::Read, Some(text))).is_ok();
                                        }
                                    } else {
                                        this.frame.notice = "剪贴板没有文本".into()
                                    }
                                    cx.notify()
                                })),
                        )
                    })
                    .when(!isolated, |el| {
                        el.child(
                            div()
                                .id("manage")
                                .cursor_pointer()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(rgb(p.accent))
                                .text_color(rgb(0xffffff))
                                .child("完整管理 · 节点、AI 代理与设置  →")
                                .on_click(|_, _, cx| cx.quit()),
                        )
                    }),
            )
            .child(hero)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .bg(rgb(p.panel))
                    .rounded_lg()
                    .p_2()
                    .child(div().flex_1().text_sm().child(if isolated {
                        "仅管理独立订阅 · 节点测速与 AI 代理请在正式宿主中使用".into()
                    } else {
                        format!("AI 代理策略 · {ai}")
                    }))
                    .when(
                        !isolated && state.revision.is_some() && !self.frame.testing,
                        |el| {
                            el.child(self.button(
                                "delay",
                                0,
                                "节点测速",
                                Action::Test { ai: false },
                                cx,
                            ))
                            .child(self.button(
                                "health",
                                0,
                                "AI 健康检查",
                                Action::Test { ai: true },
                                cx,
                            ))
                        },
                    )
                    .child(self.button("read", 0, "重新读取", Action::Read, cx)),
            )
            .children(
                self.frame
                    .test
                    .clone()
                    .map(|text| div().text_sm().child(text)),
            )
            .child(div().text_sm().text_color(rgb(p.muted)).child(format!(
                "{} 个订阅 · 拖动左侧手柄排序    {}",
                state.rows.len(),
                if self.busy {
                    "处理中…"
                } else {
                    &self.frame.notice
                }
            )))
            .child(list)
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
    let mode = std::env::args_os().nth(1);
    if mode.as_deref() == Some("--serylane-update-probe".as_ref()) {
        println!(
            "gpui-0.1.3 {} {}",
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
            let Some(frame) = library.read() else {
                std::process::exit(1)
            };
            let (tx, inbox) = std::sync::mpsc::sync_channel(1);
            let (sender, commands) = std::sync::mpsc::sync_channel(1);
            let mut state = frame.state.clone();
            std::thread::spawn(move || {
                while let Ok((op, import)) = commands.recv() {
                    let Some(next) = library.apply(&state, op, import) else {
                        std::process::exit(1)
                    };
                    state = next.state.clone();
                    if tx.send(next).is_err() {
                        break;
                    }
                }
            });
            launch(frame, inbox, Some(sender))
        }
        return;
    }
    let Some(frame) = read_frame() else {
        std::process::exit(2)
    };
    let (tx, inbox) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        while let Some(frame) = read_frame() {
            if tx.send(frame).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    launch(frame, inbox, None)
}
fn launch(frame: Frame, inbox: std::sync::mpsc::Receiver<Frame>, local: Option<Local>) -> ! {
    gpui_platform::application().run(move |cx| {
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        let bounds = Bounds::centered(None, size(px(820.), px(690.)), cx);
        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    cx.spawn_in(window, async move |view, cx| {
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(80))
                                .await;
                            if cx
                                .update(|window, cx| {
                                    view.update(cx, |this: &mut Dashboard, cx| {
                                        if let Ok(frame) = this.inbox.try_recv() {
                                            this.frame = frame;
                                            this.busy = false;
                                            cx.notify();
                                        }
                                        if window.is_visible() && window.is_window_active() {
                                            if this.frame.testing
                                                && this.last.elapsed() > Duration::from_secs(1)
                                            {
                                                this.send(Action::Read, cx);
                                            }
                                            if !cx.reduce_motion() {
                                                cx.notify();
                                            }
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
                    Dashboard {
                        local,
                        frame,
                        inbox,
                        busy: false,
                        start: Instant::now(),
                        last: Instant::now(),
                    }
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
