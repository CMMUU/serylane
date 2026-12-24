// The production host sends only counts via a private pipe. Never initialize Preview.
use gpui::{prelude::*, *};
use std::io::{BufRead, Read};

struct Dashboard([usize; 6]);

impl Render for Dashboard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let labels = [
            "配置",
            "远程订阅",
            "当前选用",
            "手动节点记录",
            "用户规则",
            "历史版本",
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_8()
            .gap_3()
            .bg(rgb(0x102433))
            .text_color(rgb(0xf3faf9))
            .child(div().text_2xl().child("Serylane"))
            .child(
                div()
                    .text_color(rgb(0x8edecd))
                    .child("启动时的本地配置概览"),
            )
            .children(labels.into_iter().zip(self.0).map(|(name, count)| {
                div()
                    .flex()
                    .justify_between()
                    .child(name)
                    .child(count.to_string())
            }))
            .child(
                div()
                    .id("manage")
                    .cursor_pointer()
                    .rounded_lg()
                    .p_3()
                    .bg(rgb(0x176c63))
                    .child("打开完整管理界面  →")
                    .on_click(|_, _, cx| cx.quit()),
            )
    }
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
        return;
    }
    let mut input = String::new();
    let parsed = std::io::stdin()
        .lock()
        .take(256)
        .read_line(&mut input)
        .ok()
        .and_then(|_| {
            input
                .split_whitespace()
                .map(str::parse::<usize>)
                .collect::<Result<Vec<_>, _>>()
                .ok()
        })
        .and_then(|v| <[usize; 6]>::try_from(v).ok());
    let Some(values) = parsed else {
        std::process::exit(2)
    };
    // Parent owns the write end until this dashboard closes. Exit on host death.
    std::thread::spawn(|| {
        let _ = std::io::stdin().read(&mut [0u8]);
        std::process::exit(0);
    });
    gpui_platform::application().run(move |cx| {
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        let bounds = Bounds::centered(None, size(px(440.), px(450.)), cx);
        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| Dashboard(values)),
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
