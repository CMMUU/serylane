use serylane_appearance_projection::{Scheme, ThemeMode};

/// Effective painted skin, not the saved System preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    Purple,
}

pub struct Palette {
    pub bg: u32,
    pub panel: u32,
    pub soft: u32,
    pub text: u32,
    pub muted: u32,
    pub line: u32,
    pub accent: u32,
    pub success: u32,
}

impl Theme {
    pub fn resolve(mode: ThemeMode, hint: Option<Scheme>) -> Self {
        match (mode, mode.scheme_for(hint)) {
            (ThemeMode::Purple, _) => Self::Purple,
            (_, Scheme::Light) => Self::Light,
            (_, Scheme::Dark) => Self::Dark,
        }
    }

    pub fn colors(self) -> Palette {
        match self {
            Self::Dark => Palette {
                bg: 0x141925,
                panel: 0x242c3a,
                soft: 0x2b3444,
                text: 0xedf1f7,
                muted: 0xb2bdcf,
                line: 0x434e63,
                accent: 0x8eb6ff,
                success: 0x8ed9ab,
            },
            Self::Light => Palette {
                bg: 0xe8edfa,
                panel: 0xf6f8fd,
                soft: 0xffffff,
                text: 0x192231,
                muted: 0x58647a,
                line: 0xc9d2e2,
                accent: 0x2057d5,
                success: 0x176542,
            },
            // Actual WebView purple skin tokens. GPUI uses opaque surfaces:
            // panel-solid and the RGB channels of panel-soft, without CSS effects.
            Self::Purple => Palette {
                bg: 0x191522,
                panel: 0x2b223a,
                soft: 0x372b49,
                text: 0xf2eef8,
                muted: 0xc1b7d1,
                line: 0x58476e,
                accent: 0xd0b2ff,
                success: 0x8ed9ab,
            },
        }
    }
}

impl From<Palette> for crate::settings_adapter::PaletteTokens {
    fn from(value: Palette) -> Self {
        Self {
            bg: value.bg,
            panel: value.panel,
            soft: value.soft,
            text: value.text,
            muted: value.muted,
            line: value.line,
            accent: value.accent,
            success: value.success,
        }
    }
}

impl From<crate::settings_adapter::PaletteTokens> for Palette {
    fn from(value: crate::settings_adapter::PaletteTokens) -> Self {
        Self {
            bg: value.bg,
            panel: value.panel,
            soft: value.soft,
            text: value.text,
            muted: value.muted,
            line: value.line,
            accent: value.accent,
            success: value.success,
        }
    }
}
