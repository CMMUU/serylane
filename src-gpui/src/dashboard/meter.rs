//! In-memory, opt-in measurement. The sampling task belongs to the graph, never
//! to the profile worker. No timer to poll the host or repaint an idle dashboard.
use super::*;

const SPAN: Duration = Duration::from_secs(60);
const BREAK: Duration = Duration::from_millis(2100);
const MAX: usize = 121;

#[derive(Clone, Copy)]
struct Rate {
    at: Instant,
    down: u64,
    up: u64,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    Paused,
    Live,
}

pub(super) struct Scope {
    p: Ink,
    mode: Mode,
    task: Option<Task<()>>,
    history: VecDeque<Rate>,
}

impl Scope {
    pub(super) fn new() -> Self {
        Self {
            p: atlas::NIGHT,
            mode: Mode::Off,
            task: None,
            history: VecDeque::new(),
        }
    }

    pub(super) fn configure(
        &mut self,
        p: Ink,
        enabled: bool,
        foreground: bool,
        cx: &mut Context<Self>,
    ) {
        let next = if !enabled {
            Mode::Off
        } else if foreground {
            Mode::Live
        } else {
            Mode::Paused
        };
        if self.mode == next && self.p == p {
            return;
        }
        self.p = p;
        if self.mode != next {
            self.mode = next;
            // Drop cancels any in-flight consumer. Re-entering gets a fresh
            // baseline instead of treating time in the background as traffic.
            self.task = None;
            self.history.clear();
            #[cfg(feature = "live-preview")]
            if next == Mode::Live {
                self.task = Some(cx.spawn(async move |scope, cx| {
                    let mut sampler = cx
                        .background_executor()
                        .spawn(async { live_protocol::TrafficSampler::begin() })
                        .await;
                    loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        let (worker, reading) = cx
                            .background_executor()
                            .spawn(async move {
                                let sample = sampler.measure();
                                (sampler, sample)
                            })
                            .await;
                        sampler = worker;
                        if scope
                            .update(cx, |v, cx| {
                                v.observe(Instant::now(), reading);
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }));
            }
        }
        cx.notify();
    }

    #[cfg(any(
        feature = "live-preview",
        test,
        all(feature = "qa-atlas", target_os = "macos")
    ))]
    fn observe(&mut self, at: Instant, reading: Option<(u64, u64)>) {
        let Some((down, up)) = reading else {
            self.history.clear();
            return;
        };
        if let Some(last) = self.history.back() {
            if at <= last.at {
                return;
            }
            if at.duration_since(last.at) > BREAK {
                self.history.clear();
            }
        }
        self.history.push_back(Rate { at, down, up });
        while self.history.len() > MAX
            || self
                .history
                .front()
                .is_some_and(|s| at.duration_since(s.at) > SPAN)
        {
            self.history.pop_front();
        }
    }

    #[cfg(all(feature = "qa-atlas", target_os = "macos"))]
    pub(super) fn fixture(&mut self, p: Ink) {
        self.p = p;
        self.mode = Mode::Live;
        let begin = Instant::now() - SPAN;
        for i in 0..=120 {
            let t = i as f64 / 2.;
            let bump = |x: f64, w: f64| (-((t - x) / w).powi(2)).exp();
            let d = 6.
                + 3. * (0.53 * t).sin()
                + (8.4 * t).sin()
                + 14. * bump(8., 1.9)
                + 16. * bump(24., 2.)
                + 10. * bump(29., 2.)
                + 8. * bump(39., 1.9)
                + 29. * bump(48., 2.65)
                + 9. * bump(58., 4.);
            let u = 2.
                + (0.49 * t).cos()
                + 0.5 * (7.6 * t).sin()
                + 4. * bump(10., 1.9)
                + 9. * bump(28., 3.)
                + 9. * bump(49., 2.7)
                + 5. * bump(58., 3.);
            let bytes = |x: f64| (x * 1048576.) as u64;
            let rate = if i == 120 { (18.42, 1.26) } else { (d, u) };
            self.observe(
                begin + Duration::from_millis(i * 500),
                Some((bytes(rate.0), bytes(rate.1))),
            );
        }
    }
}

fn display(value: Option<u64>) -> (String, &'static str) {
    let Some(value) = value else {
        return ("—".to_string(), "");
    };
    const UNITS: [&str; 7] = ["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s", "PiB/s", "EiB/s"];
    let mut n = value as f64;
    let mut i = 0;
    while n >= 1024. && i < UNITS.len() - 1 {
        i += 1;
        n /= 1024.;
    }
    let digits = if i == 0 || n >= 100. { 0 } else { 2 };
    (format!("{n:.digits$}"), UNITS[i])
}
fn meter(rate: Option<u64>, label: &str, ink: u32, p: Ink) -> Div {
    let (main, unit) = display(rate);
    col()
        .min_w_0()
        .flex_1()
        .child(bold(label.to_owned(), 12., ink))
        .child(
            row()
                .gap_1()
                .items_baseline()
                .child(bold(main, 25., p.strong).font_weight(FontWeight::BOLD))
                .child(text(unit, 11., p.quiet)),
        )
}

impl Render for Scope {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let last = self.history.back().copied();
        let recording = self.history.len() > 1 && self.mode == Mode::Live;
        let data = self.history.clone();
        let down = if p.dark { 0xb59bff } else { 0x754ad0 };
        let up = if p.dark { 0x51ddcc } else { 0x098575 };
        let plot = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if !bounds.intersects(&window.content_mask().bounds) {
                    return;
                }
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                if w <= 2. || h <= 2. {
                    return;
                }
                let anchor = |x, y| bounds.origin + point(px(x), px(y));
                let mut grid = PathBuilder::stroke(px(0.8));
                for i in 0..=3 {
                    let y = 1. + (h - 2.) * (i as f32 / 3.);
                    let mut x = 0.;
                    while x < w {
                        grid.move_to(anchor(x, y));
                        grid.line_to(anchor((x + 3.).min(w), y));
                        x += 8.;
                    }
                }
                if let Ok(path) = grid.build() {
                    window.paint_path(path, rgb(p.line));
                }
                let Some(latest) = last.filter(|_| recording) else {
                    return;
                };
                let peak = data
                    .iter()
                    .map(|r| r.down.max(r.up))
                    .max()
                    .unwrap_or(1)
                    .max(1) as f32;
                for (download, color) in [(true, down), (false, up)] {
                    let mut trace = PathBuilder::stroke(px(1.7));
                    let mut fill = PathBuilder::fill();
                    for (i, r) in data.iter().enumerate() {
                        let dt = latest.at.duration_since(r.at).as_secs_f32();
                        let value = if download { r.down } else { r.up };
                        let x = w * (1. - dt / SPAN.as_secs_f32());
                        let y = (h - 2.) * (1. - 0.91 * value as f32 / peak);
                        let pos = anchor(x, y);
                        if i == 0 {
                            trace.move_to(pos);
                            fill.move_to(anchor(x, h));
                        } else {
                            trace.line_to(pos);
                        }
                        fill.line_to(pos);
                    }
                    fill.line_to(anchor(w, h));
                    fill.close();
                    if let Ok(path) = fill.build() {
                        window.paint_path(
                            path,
                            linear_gradient(
                                180.,
                                linear_color_stop(rgba((color << 8) | 62), 0.),
                                linear_color_stop(rgba(color << 8), 1.),
                            ),
                        );
                    }
                    if let Ok(path) = trace.build() {
                        window.paint_path(path, rgb(color));
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        let hint = match self.mode {
            Mode::Off => "开启流量采样，查看本机收发速率",
            Mode::Paused => "窗口回到前台后继续采样",
            Mode::Live => "正在等待有效采样",
        };
        col()
            .size_full()
            .gap(px(9.))
            .child(
                row()
                    .justify_between()
                    .child(bold("实时流量", 15., p.strong))
                    .child(text(
                        if recording {
                            "LIVE  /  60 SEC"
                        } else {
                            "60 SEC"
                        },
                        11.,
                        p.quiet,
                    )),
            )
            .child(
                row()
                    .max_w(px(298.))
                    .w_full()
                    .gap_3()
                    .child(meter(last.map(|s| s.down), "↓ 下载", down, p))
                    .child(meter(last.map(|s| s.up), "↑ 上传", up, p)),
            )
            .child(
                row()
                    .relative()
                    .flex_1()
                    .min_h(px(48.))
                    .justify_center()
                    .child(plot)
                    .when(!recording, |el| {
                        el.child(text(hint, 12., p.quiet).bg(rgb(p.card)).px_2())
                    }),
            )
            .child(
                row()
                    .justify_between()
                    .children(["60 秒前", "30 秒前", "现在"].map(|s| text(s, 11.5, p.quiet))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, MAX, Scope, display};
    #[test]
    fn trace_is_bounded_deduplicated_and_never_bridges_an_interruption() {
        let mut s = Scope::new();
        let start = Instant::now();
        for i in 0..=130 {
            s.observe(start + Duration::from_millis(500 * i), Some((i, 1)));
        }
        assert_eq!(s.history.len(), MAX);
        assert_eq!(s.history.front().unwrap().down, 10);
        s.observe(start, Some((1, 1)));
        assert_eq!(s.history.back().unwrap().down, 130);
        s.observe(start + Duration::from_secs(70), Some((1, 1)));
        assert_eq!(s.history.len(), 1);
        s.observe(start + Duration::from_secs(71), None);
        assert!(s.history.is_empty());
    }
    #[test]
    fn unknown_and_silent_are_distinct() {
        assert_eq!(display(None), ("—".into(), ""));
        assert_eq!(display(Some(0)), ("0".into(), "B/s"));
        assert_eq!(display(Some(1536)), ("1.50".into(), "KiB/s"));
    }
}
