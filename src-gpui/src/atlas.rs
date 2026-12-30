//! Atlas visual language. Everything is embedded; no remote fonts, icons, or images.
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};

pub const PRODUCT: &str = "Serylane Atlas";
pub const WINDOW_TITLE: &str = "Serylane Atlas · Preview";
const LOGO: &[u8] = include_bytes!("../../src-tauri/icons/128x128@2x.png");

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

// The halo never animates. Each pair of cached alpha masks has an independent
// transform in GPUI's retained scene, not a 60 Hz render callback on Dashboard.
fn halo() -> Arc<Image> {
    static DATA: OnceLock<Arc<Image>> = OnceLock::new();
    DATA.get_or_init(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../assets/atlas/orbit.png").to_vec(),
        ))
    })
    .clone()
}

const WEST: [&str; 2] = ["left-cool.svgz", "left-warm.svgz"];
const EAST: [&str; 2] = ["right-cool.svgz", "right-warm.svgz"];

/// Static names are cache keys. Using `Svg::data` here would copy and hash
/// several hundred KiB on every keystroke or table interaction.
pub struct AtlasAssets;
impl AssetSource for AtlasAssets {
    fn load(&self, name: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let data: &[u8] = match name {
            "left-cool.svgz" => include_bytes!("../assets/atlas/orbit-left-cool.svgz"),
            "left-warm.svgz" => include_bytes!("../assets/atlas/orbit-left-warm.svgz"),
            "right-cool.svgz" => include_bytes!("../assets/atlas/orbit-right-cool.svgz"),
            "right-warm.svgz" => include_bytes!("../assets/atlas/orbit-right-warm.svgz"),
            _ => return Ok(None),
        };
        Ok(Some(std::borrow::Cow::Borrowed(data)))
    }
    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(if path.is_empty() {
            WEST.into_iter()
                .chain(EAST)
                .map(SharedString::from)
                .collect()
        } else {
            Vec::new()
        })
    }
}

pub fn orbit(height: f32, moving: bool, dark: bool) -> Div {
    use std::time::Duration;
    let width = height * (736. / 464.);
    let side = height * (384. / 464.);
    // Use one physical tile per ink and display scale, including through
    // continuous resize. Scaling the geometry must not invalidate the atlas.
    const TILE: f32 = 256.;
    let factor = side / TILE;
    let mut scene = div()
        .relative()
        .flex_shrink_0()
        .h(px(height))
        .w(px(width))
        .child(
            img(halo())
                .absolute()
                .size_full()
                .inset_0()
                .object_fit(ObjectFit::Fill),
        );
    for (parts, direction, seconds) in [(WEST, -1., 13), (EAST, 1., 16)] {
        let phase = |angle: f32, sx, sy, dx: f32| {
            Transformation::rotate(radians(angle * direction))
                .with_scaling(size(sx * factor, sy * factor))
                .with_translation(point(px(direction * side * dx), px(0.)))
        };
        let transform = TimedTransformation::new(Duration::from_secs(seconds))
            .from(phase(-0.153, 0.949, 1.032, 0.027))
            .to(phase(0.17, 1.034, 0.955, -0.027))
            .with_easing(Easing::EaseInOut)
            .alternate()
            .with_max_fps(24.);
        let ink = if dark {
            [0x7dbaff, 0xee87fe]
        } else {
            [0x5577ca, 0x9851cb]
        };
        for (mask, color) in parts.into_iter().zip(ink) {
            scene = scene.child(
                svg()
                    .path(mask)
                    .absolute()
                    .size(px(TILE))
                    .left(px((width - TILE) / 2.))
                    .top(px((height - TILE) / 2.))
                    .with_transformation(Transformation::scale(size(factor, factor)))
                    .text_color(rgb(color))
                    .when(moving, |el| el.with_timed_transformation(transform)),
            );
        }
    }
    let ring = height * 442. / 464.;
    const LIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="442" height="442"><circle cx="221" cy="11" r="2.8"/><circle cx="221" cy="431" r="2.8"/></svg>"#;
    scene.child(
        svg()
            .data(LIGHT)
            .absolute()
            .size(px(ring))
            .left(px((width - ring) / 2.))
            .top(px((height - ring) / 2.))
            .text_color(rgb(if dark { 0xc5efff } else { 0x665cdd }))
            .when(moving, |el| {
                el.with_timed_transformation(
                    TimedTransformation::rotation(
                        Duration::from_secs(21),
                        Transformation::default(),
                    )
                    .with_max_fps(24.),
                )
            }),
    )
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub on_fill: u32,
    pub pressed: u32,
    pub positive: u32,
    pub success_bg: u32,
    pub danger: u32,
    pub warning_bg: u32,
}

pub const DAY: Ink = Ink {
    dark: false,
    canvas: 0xf6f5fb,
    rail: 0xeeecf7,
    card: 0xffffff,
    soft: 0xf1eff9,
    hover: 0xeae7f6,
    line: 0xdedbee,
    strong: 0x201e32,
    body: 0x504b68,
    quiet: 0x676181,
    blue: 0x5e45b0,
    tint: 0xe4dbff,
    fill: 0x6543bf,
    on_fill: 0xffffff,
    pressed: 0x593ab0,
    positive: 0x03795e,
    success_bg: 0xddf6ef,
    danger: 0xab402c,
    warning_bg: 0xffede5,
};
pub const NIGHT: Ink = Ink {
    dark: true,
    canvas: 0x12111b,
    rail: 0x181723,
    card: 0x1b1a29,
    soft: 0x232133,
    hover: 0x2a273c,
    line: 0x333047,
    strong: 0xf4f3ff,
    body: 0xcecae4,
    quiet: 0xa39ebb,
    blue: 0xc3b1ff,
    tint: 0x3c315b,
    fill: 0xc1afff,
    on_fill: 0x211c37,
    pressed: 0xd2c4ff,
    positive: 0x65e8c1,
    success_bg: 0x173537,
    danger: 0xffad98,
    warning_bg: 0x432832,
};
pub const IRIS: Ink = Ink {
    canvas: 0x181624,
    rail: 0x201c30,
    card: 0x241f35,
    soft: 0x2e2842,
    hover: 0x39314f,
    line: 0x413755,
    strong: 0xf7f3ff,
    body: 0xd7d0ea,
    quiet: 0xb8aeca,
    blue: 0xc6abff,
    tint: 0x40335f,
    fill: 0xc9acff,
    pressed: 0xd7c4fc,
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
