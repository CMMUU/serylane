// SPDX-License-Identifier: GPL-3.0-only
//! Data-only projection of a narrow Clash Verge Rev v2.5.10 appearance subset.

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Field<'a> {
    /// Adapter input: absent or null.
    #[default]
    Missing,
    /// Adapter input: a non-string value that was present.
    Malformed,
    Text(&'a str),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeSetting<'a> {
    #[default]
    Missing,
    Malformed,
    Fields {
        primary_color: Field<'a>,
    },
}

/// A caller-validated projection, not a file or upstream config document.
/// Unsupported settings are represented by presence only. Their values never enter the model.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectedAppearance<'a> {
    pub theme_mode: Field<'a>,
    pub menu_icon: Field<'a>,
    pub theme_setting: ThemeSetting<'a>,
    pub unsupported_fields_present: bool,
}

/// The app preference is distinct from its two native dark/light scheme classes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
    Purple,
    #[default]
    System,
}

impl ThemeMode {
    // Match Serylane src/theme.ts, including the actual Settings ordering.
    pub const ALL: [Self; 4] = [Self::Light, Self::Dark, Self::Purple, Self::System];

    pub const fn app_key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Purple => "purple",
            Self::System => "system",
        }
    }

    /// Serylane normalizeTheme, without a path, IO, unrecognized value, or rewrite.
    pub fn normalize_app_theme(raw: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|theme| raw == Some(theme.app_key()))
            .unwrap_or_default()
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Purple,
            Self::Purple => Self::System,
            Self::System => Self::Light,
        }
    }

    pub const fn scheme_for(self, hint: Option<Scheme>) -> Scheme {
        match (self, hint) {
            (Self::Light, _) => Scheme::Light,
            (Self::Dark | Self::Purple, _) | (Self::System, Some(Scheme::Dark)) => Scheme::Dark,
            (Self::System, _) => Scheme::Light,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedMode {
    Missing,
    Invalid,
    Explicit(ThemeMode),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Light,
    Dark,
}

/// Render intent for bundled navigation icons only. This never changes the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationIcons {
    BundledMonochrome,
    BundledColor,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    InvalidMode,
    InvalidNavigationIcons,
    InvalidThemeSetting,
    InvalidAccent,
    UnsupportedFields,
    LowContrast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(u32);

impl Rgb {
    pub const fn new(value: u32) -> Option<Self> {
        if value <= 0xFF_FF_FF {
            Some(Self(value))
        } else {
            None
        }
    }

    pub const fn value(self) -> u32 {
        self.0
    }

    /// Parse only opaque ASCII #RGB and #RRGGBB, without normalization of other inputs.
    pub fn from_hex(value: &str) -> Option<Self> {
        let digits = value.as_bytes().strip_prefix(b"#")?;
        if !matches!(digits.len(), 3 | 6) {
            return None;
        }
        let number = digits.iter().try_fold(0_u32, |acc, digit| {
            let digit = char::from(*digit).to_digit(16)?;
            Some((acc << 4) | digit)
        })?;
        let number = if digits.len() == 3 {
            let r = ((number >> 8) & 0xF) * 0x11;
            let g = ((number >> 4) & 0xF) * 0x11;
            let b = (number & 0xF) * 0x11;
            (r << 16) | (g << 8) | b
        } else {
            number
        };
        Self::new(number)
    }
}

/// Mirrors the existing GPUI palette at the boundary. Do not define new app defaults here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgb,
    pub panel: Rgb,
    pub soft: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub line: Rgb,
    pub accent: Rgb,
    pub success: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeDefaults {
    pub light: Palette,
    pub dark: Palette,
    pub purple: Palette,
    pub navigation_icons: NavigationIcons,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preference {
    mode: SavedMode,
    accent: Option<Rgb>,
    navigation_icons: Option<NavigationIcons>,
    notices: Vec<Notice>,
}

impl Preference {
    /// Typed app fixture intent. The upstream-text parser below stays independent.
    pub fn from_native_choice(
        mode: Option<ThemeMode>,
        accent: Option<Rgb>,
        navigation_icons: Option<NavigationIcons>,
    ) -> Self {
        Self {
            mode: mode.map_or(SavedMode::Missing, SavedMode::Explicit),
            accent,
            navigation_icons,
            notices: Vec::new(),
        }
    }

    pub fn read(input: ProjectedAppearance<'_>) -> Self {
        let mode = match input.theme_mode {
            Field::Missing => SavedMode::Missing,
            Field::Text("light") => SavedMode::Explicit(ThemeMode::Light),
            Field::Text("dark") => SavedMode::Explicit(ThemeMode::Dark),
            Field::Text("system") => SavedMode::Explicit(ThemeMode::System),
            Field::Text(_) | Field::Malformed => SavedMode::Invalid,
        };
        let mut notices = Vec::new();
        if mode == SavedMode::Invalid {
            notices.push(Notice::InvalidMode);
        }
        let navigation_icons = match input.menu_icon {
            Field::Missing => None,
            Field::Text("monochrome") => Some(NavigationIcons::BundledMonochrome),
            Field::Text("colorful") => Some(NavigationIcons::BundledColor),
            Field::Text("disable") => Some(NavigationIcons::Hidden),
            Field::Text(_) | Field::Malformed => {
                notices.push(Notice::InvalidNavigationIcons);
                None
            }
        };
        let accent = match input.theme_setting {
            ThemeSetting::Missing
            | ThemeSetting::Fields {
                primary_color: Field::Missing | Field::Text(""),
            } => None,
            ThemeSetting::Malformed => {
                notices.push(Notice::InvalidThemeSetting);
                None
            }
            ThemeSetting::Fields { primary_color } => {
                let rgb = match primary_color {
                    Field::Text(value) => Rgb::from_hex(value),
                    _ => None,
                };
                if rgb.is_none() {
                    notices.push(Notice::InvalidAccent);
                }
                rgb
            }
        };
        if input.unsupported_fields_present {
            notices.push(Notice::UnsupportedFields);
        }
        Self {
            mode,
            accent,
            navigation_icons,
            notices,
        }
    }

    pub fn saved_mode(&self) -> SavedMode {
        self.mode
    }

    pub fn candidate_accent(&self) -> Option<Rgb> {
        self.accent
    }

    /// An invalid present selection skips the startup hint. A missing OS sample falls back to light.
    pub fn startup_scheme(&self, system: Option<Scheme>, hint: Option<ThemeMode>) -> Scheme {
        let resolved = match self.mode {
            SavedMode::Explicit(mode) => Some(mode),
            SavedMode::Missing => hint,
            SavedMode::Invalid => None,
        };
        resolved.unwrap_or_default().scheme_for(system)
    }

    /// Follow later samples in explicit System only; missing samples retain the last paint.
    pub fn system_sample(&self, current: Scheme, system: Option<Scheme>) -> Scheme {
        if self.mode == SavedMode::Explicit(ThemeMode::System) {
            system.unwrap_or(current)
        } else {
            current
        }
    }

    pub fn paint(&self, effective: Scheme, defaults: &NativeDefaults) -> PaintReceipt {
        let (effective, mut palette) = match (self.mode, effective) {
            (SavedMode::Explicit(ThemeMode::Purple), _) => (Scheme::Dark, defaults.purple),
            (_, Scheme::Light) => (Scheme::Light, defaults.light),
            (_, Scheme::Dark) => (Scheme::Dark, defaults.dark),
        };
        let mut notices = self.notices.clone();
        if let Some(accent) = self.accent {
            let surfaces = [palette.bg, palette.panel, palette.soft];
            if surfaces
                .into_iter()
                .all(|surface| contrast(accent, surface) >= MIN_TEXT_CONTRAST)
            {
                palette.accent = accent;
            } else {
                notices.push(Notice::LowContrast);
            }
        }
        PaintReceipt {
            saved_mode: self.mode,
            effective_scheme: effective,
            palette,
            navigation_icons: self.navigation_icons.unwrap_or(defaults.navigation_icons),
            notices,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintReceipt {
    pub saved_mode: SavedMode,
    pub effective_scheme: Scheme,
    pub palette: Palette,
    pub navigation_icons: NavigationIcons,
    pub notices: Vec<Notice>,
}

/// WCAG 2.2 AA normal text threshold, evaluated against each of the three native surfaces.
pub const MIN_TEXT_CONTRAST: f64 = 4.5;

fn luminance(color: Rgb) -> f64 {
    fn linear(channel: u8) -> f64 {
        let srgb = f64::from(channel) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    }
    let [_, red, green, blue] = color.0.to_be_bytes();
    0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
}

pub fn contrast(left: Rgb, right: Rgb) -> f64 {
    let a = luminance(left);
    let b = luminance(right);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
