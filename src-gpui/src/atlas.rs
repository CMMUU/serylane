//! Atlas visual language. Everything is embedded; no remote fonts, icons, or images.
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};

pub const PRODUCT: &str = "Serylane Atlas";
pub const WINDOW_TITLE: &str = "Serylane Atlas · Preview";
const LOGO: &[u8] = include_bytes!("../assets/atlas/atlas.png");

pub fn window_icon() -> Option<Arc<image::RgbaImage>> {
    image::load_from_memory_with_format(LOGO, image::ImageFormat::Png)
        .ok()
        .map(|pixels| Arc::new(pixels.to_rgba8()))
}

pub fn logo(width: f32) -> impl IntoElement {
    static MARK: OnceLock<Arc<Image>> = OnceLock::new();
    img(MARK
        .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, LOGO.to_vec())))
        .clone())
    .size(px(width))
    .flex_shrink_0()
}

/// Only a single embedded illustration is shipped. Recolour the exact source
/// inks once per appearance, never on a frame tick or on subscription changes.
fn alpine_pass(dark: bool) -> Arc<Image> {
    static DAY: OnceLock<Arc<Image>> = OnceLock::new();
    static DUSK: OnceLock<Arc<Image>> = OnceLock::new();
    (if dark { &DUSK } else { &DAY })
        .get_or_init(|| {
            let mut svg = include_str!("../assets/atlas/pass.svg").to_string();
            if dark {
                for pair in include_str!("../assets/atlas/dusk.txt").lines() {
                    if let Some((from, to)) = pair.split_once(' ') {
                        svg = svg.replace(from, to);
                    }
                }
            }
            Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
        })
        .clone()
}

pub fn landscape(dark: bool, radius: f32) -> impl IntoElement {
    img(alpine_pass(dark))
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(radius))
        .object_fit(ObjectFit::Fill)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Appearance {
    #[default]
    System,
    Day,
    Dusk,
    Iris,
}

impl Appearance {
    pub const ALL: [Self; 4] = [Self::System, Self::Day, Self::Dusk, Self::Iris];
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "跟随系统",
            Self::Day => "晨光",
            Self::Dusk => "夜航",
            Self::Iris => "暮紫",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Day,
            Self::Day => Self::Dusk,
            Self::Dusk => Self::Iris,
            Self::Iris => Self::System,
        }
    }
    pub fn resolve(self, window: WindowAppearance) -> Ink {
        match self {
            Self::System
                if matches!(
                    window,
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                ) =>
            {
                NIGHT
            }
            Self::System | Self::Day => DAY,
            Self::Dusk => NIGHT,
            Self::Iris => IRIS,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Ink {
    pub dark: bool,
    pub canvas: u32,
    pub rail: u32,
    pub card: u32,
    pub soft: u32,
    pub hover: u32,
    pub line: u32,
    pub strong: u32,
    pub body: u32,
    pub quiet: u32,
    pub blue: u32,
    pub tint: u32,
    pub fill: u32,
    pub pressed: u32,
    pub positive: u32,
    pub success_bg: u32,
    pub danger: u32,
    pub warning_bg: u32,
}

pub const DAY: Ink = Ink {
    dark: false,
    canvas: 0xffffff,
    rail: 0xf6f8fc,
    card: 0xffffff,
    soft: 0xf5f7fb,
    hover: 0xeef2f9,
    line: 0xe4e9f1,
    strong: 0x121e35,
    body: 0x3e4d66,
    quiet: 0x62718a,
    blue: 0x245bd6,
    tint: 0xe5eeff,
    fill: 0x225ce4,
    pressed: 0x1944b7,
    positive: 0x087761,
    success_bg: 0xe1f6ef,
    danger: 0xb34227,
    warning_bg: 0xffede5,
};
pub const NIGHT: Ink = Ink {
    dark: true,
    canvas: 0x101521,
    rail: 0x141b29,
    card: 0x171f2f,
    soft: 0x1e283b,
    hover: 0x273148,
    line: 0x2a364c,
    strong: 0xf2f6ff,
    body: 0xc3cfe4,
    quiet: 0x9badcb,
    blue: 0x93baff,
    tint: 0x213859,
    fill: 0x2862d8,
    pressed: 0x2353ad,
    positive: 0x70e2c6,
    success_bg: 0x153834,
    danger: 0xffad8b,
    warning_bg: 0x44291f,
};
pub const IRIS: Ink = Ink {
    canvas: 0x181624,
    rail: 0x201c30,
    card: 0x241f35,
    soft: 0x2e2842,
    hover: 0x39314f,
    line: 0x3d3553,
    strong: 0xf7f3ff,
    body: 0xd7d0ea,
    quiet: 0xb8aeca,
    blue: 0xc6abff,
    tint: 0x40335f,
    fill: 0x7051d4,
    pressed: 0x553ba7,
    ..NIGHT
};

pub fn text(label: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.48).ceil()))
        .text_color(rgb(color))
        .child(label.into())
}
pub fn bold(label: impl Into<SharedString>, size: f32, color: u32) -> Div {
    text(label, size, color).font_weight(FontWeight::SEMIBOLD)
}
pub fn row() -> Div {
    div().flex().items_center().min_w_0()
}
pub fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
pub fn group(p: Ink) -> Div {
    col()
        .bg(rgb(p.card))
        .border_1()
        .border_color(rgb(p.line))
        .rounded(px(14.))
        .overflow_hidden()
        .flex_shrink_0()
}
pub fn dot(color: u32) -> Div {
    div()
        .size(px(7.))
        .flex_shrink_0()
        .bg(rgb(color))
        .rounded_full()
}

/// Original 24-unit stroke set, keeping the same stroke weight on all three platforms.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Grid,
    Layers,
    Pulse,
    Clock,
    Settings,
    Find,
    Plus,
    Down,
    Right,
    Tick,
    Close,
    Refresh,
    Server,
    Route,
    Globe,
    Arrow,
    Lock,
    Spark,
    Moon,
    Sun,
    Screen,
    Palette,
    Spinner,
    Up,
    Swap,
    Grip,
    Warning,
    List,
    Clear,
    Folder,
    Paste,
    Bolt,
    Shield,
    Home,
    Rules,
    Cable,
    Log,
}
impl Glyph {
    pub fn for_page(n: usize) -> Self {
        use Glyph::*;
        [
            Home, Folder, Layers, Spark, Server, Route, Rules, Cable, Log, Pulse, Settings,
        ]
        .get(n)
        .copied()
        .unwrap_or(Grid)
    }
    fn strokes(self) -> &'static str {
        use Glyph::*;
        match self {
            Grid => {
                "M4 3h5a1 1 0 0 1 1 1v6H3V4a1 1 0 0 1 1-1ZM14 3h6a1 1 0 0 1 1 1v6h-7ZM3 14h7v7H4a1 1 0 0 1-1-1ZM14 14h7v6a1 1 0 0 1-1 1h-6Z"
            }
            Layers => "M12 3 2 8l10 5 10-5ZM2 12.5l10 5 10-5M2 17l10 5 10-5",
            Pulse => "M2 12h5l3-9 4.5 18 2.5-9h5",
            Clock => "M21.5 12a9.5 9.5 0 1 1-19 0 9.5 9.5 0 1 1 19 0ZM12 6.5V12l4 2.5",
            Settings => {
                "M3 6h6m4 0h8M3 12h12m4 0h2M3 18h3m4 0h11M13 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0Zm6 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0Zm-9 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0Z"
            }
            Find => "M17.5 10.5a7 7 0 1 1-14 0 7 7 0 1 1 14 0ZM16 16l5 5",
            Plus => "M4 12h16M12 4v16",
            Down => "M6 9l6 6 6-6",
            Right => "M9 5l7 7-7 7",
            Up => "M6 15l6-6 6 6",
            Tick => "M4 12l5 5L20 6",
            Close => "M5 5l14 14M19 5 5 19",
            Refresh => "M20 5v5h-5M4 19v-5h5M3 10a9 9 0 0 1 16-3l1 3M21 14a9 9 0 0 1-16 3l-1-3",
            Server => {
                "M5 3h14q2 0 2 2v3q0 2-2 2H5q-2 0-2-2V5q0-2 2-2Zm0 11h14q2 0 2 2v3q0 2-2 2H5q-2 0-2-2v-3q0-2 2-2ZM7 6.5h1M7 17.5h1"
            }
            Route => {
                "M8 5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Zm8 14a2.5 2.5 0 1 1 5 0 2.5 2.5 0 1 1-5 0ZM8 5h9a3.5 3.5 0 0 1 0 7H7a3.5 3.5 0 0 0 0 7h9"
            }
            Globe => {
                "M21.5 12a9.5 9.5 0 1 1-19 0 9.5 9.5 0 1 1 19 0ZM3 12h18M12 2.5Q3 12 12 21.5Q21 12 12 2.5Z"
            }
            Arrow => "M5 19 19 5M6 5h13v13",
            Lock => {
                "M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2ZM7 10V7a5 5 0 0 1 10 0v3M12 14v3"
            }
            Spark => "M10 4Q11 12 18 13Q11 14 10 22Q9 14 2 13Q9 12 10 4ZM19 2v6m-3-3h6",
            Moon => "M20.5 14A9 9 0 0 1 10 3a9 9 0 1 0 10.5 11Z",
            Sun => {
                "M16.5 12a4.5 4.5 0 1 1-9 0 4.5 4.5 0 1 1 9 0ZM12 1v3m0 16v3M1 12h3m16 0h3M4 4l2 2m12 12 2 2M4 20l2-2M18 6l2-2"
            }
            Screen => "M5 4h14q2 0 2 2v9q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM12 17v4M8 21h8",
            Palette => "M12 3a9 9 0 0 0 0 18q3 0 2-3t3-3q5 0 4-5t-9-7ZM7 11h.2M11 7h.2M16 8h.2",
            Spinner => "M21 12A9 9 0 1 1 12 3",
            Swap => "M7 20V4m-4 4 4-4 4 4m6-4v16m-4-4 4 4 4-4",
            Grip => "M9 5h.2M15 5h.2M9 12h.2M15 12h.2M9 19h.2M15 19h.2",
            Warning => "M10 4q2-3 4 0l8 14q1 3-2 3H4q-3 0-2-3ZM12 9v4m0 4h.1",
            List => "M4 5h1m4 0h12M4 12h1m4 0h12M4 19h1m4 0h12",
            Clear => "M4 6h16M9 6V3h6v3m3 0-1 15H7L6 6m4 4v7m4-7v7",
            Folder => "M3 5h7l2 3h9v12H3Z",
            Paste => "M9 5H5v16h14V5h-4M9 3h6v5H9ZM9 12h6m-6 4h4",
            Bolt => "M14 2 4 14h7l-1 8 10-13h-7Z",
            Shield => "m12 2 8 3v6q0 7-8 11-8-4-8-11V5Zm-4 10 3 3 5-6",
            Home => "M3 10l9-8 9 8v11h-7v-7h-4v7H3Z",
            Rules => "M3 5h8m-8 7h9M3 19h16m-6-8 3 3 6-8",
            Cable => "M8 3v5m8-5v5M5 8h14v4a7 7 0 0 1-14 0ZM12 19v3",
            Log => "M5 2h10l4 4v16H5ZM14 2v5h5M9 12h6m-6 5h6",
        }
    }
}
pub fn icon(glyph: Glyph, side: f32, color: u32) -> Svg {
    static SOURCES: [OnceLock<String>; Glyph::Log as usize + 1] =
        [const { OnceLock::new() }; Glyph::Log as usize + 1];
    let data=SOURCES[glyph as usize].get_or_init(||{
    let line = match glyph { Glyph::Grip => 3., Glyph::Spinner | Glyph::Tick => 2.4, _=>1.8 };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="{}" fill="none" stroke="black" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,glyph.strokes(),line)
    });
    svg()
        .data(data.as_bytes())
        .size(px(side))
        .flex_shrink_0()
        .text_color(rgb(color))
}
