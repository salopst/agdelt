use crate::config::ThemeConfig;
use serde::Deserialize;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemePreset {
    AgdeltDark,
    AgdeltLight,
    CatppuccinMocha,
    CatppuccinLatte,
    GruvboxDark,
    GruvboxLight,
    SolarizedDark,
    SolarizedLight,
    EverforestDark,
    EverforestLight,
}

impl Default for ThemePreset {
    fn default() -> Self {
        Self::AgdeltDark
    }
}

impl ThemePreset {
    /// Ordered list of all built-in presets (used for cycling, listing, and menus).
    pub const ALL: &'static [ThemePreset] = &[
        Self::AgdeltDark,
        Self::AgdeltLight,
        Self::CatppuccinMocha,
        Self::CatppuccinLatte,
        Self::GruvboxDark,
        Self::GruvboxLight,
        Self::SolarizedDark,
        Self::SolarizedLight,
        Self::EverforestDark,
        Self::EverforestLight,
    ];

    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::AgdeltDark => "agdelt",
            Self::AgdeltLight => "agdelt-light",
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::CatppuccinLatte => "catppuccin-latte",
            Self::GruvboxDark => "gruvbox-dark",
            Self::GruvboxLight => "gruvbox-light",
            Self::SolarizedDark => "solarized-dark",
            Self::SolarizedLight => "solarized-light",
            Self::EverforestDark => "everforest-dark",
            Self::EverforestLight => "everforest-light",
        }
    }

    #[allow(dead_code)]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AgdeltDark => "agdelt (dark)",
            Self::AgdeltLight => "agdelt (light)",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::CatppuccinLatte => "Catppuccin Latte",
            Self::GruvboxDark => "Gruvbox Dark",
            Self::GruvboxLight => "Gruvbox Light",
            Self::SolarizedDark => "Solarized Dark",
            Self::SolarizedLight => "Solarized Light",
            Self::EverforestDark => "Everforest Dark",
            Self::EverforestLight => "Everforest Light",
        }
    }

    /// Toggle dark <-> light within the same theme family.
    pub const fn toggle_polarity(self) -> Self {
        match self {
            Self::AgdeltDark => Self::AgdeltLight,
            Self::AgdeltLight => Self::AgdeltDark,
            Self::CatppuccinMocha => Self::CatppuccinLatte,
            Self::CatppuccinLatte => Self::CatppuccinMocha,
            Self::GruvboxDark => Self::GruvboxLight,
            Self::GruvboxLight => Self::GruvboxDark,
            Self::SolarizedDark => Self::SolarizedLight,
            Self::SolarizedLight => Self::SolarizedDark,
            Self::EverforestDark => Self::EverforestLight,
            Self::EverforestLight => Self::EverforestDark,
        }
    }

    /// Cycle to the next built-in preset.
    pub fn step(self, delta: isize) -> Self {
        let idx = Self::ALL
            .iter()
            .position(|&p| p == self)
            .unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        let next = (idx + delta).rem_euclid(len) as usize;
        Self::ALL[next]
    }

    /// Parse a theme preset name (case-insensitive, supports aliases like `"dark"`, `"light"`,
    /// `"catppuccin"`, `"gruvbox"`, `"solarized"`, `"everforest"`, plus unambiguous prefixes).
    pub fn parse(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace(['_', ' '], "-");
        if norm.is_empty() {
            return None;
        }
        match norm.as_str() {
            "agdelt" | "agdelt-dark" | "dark" => Some(Self::AgdeltDark),
            "agdelt-light" | "light" => Some(Self::AgdeltLight),
            "catppuccin-mocha" | "catppuccin-dark" | "catppuccin" | "mocha" => {
                Some(Self::CatppuccinMocha)
            }
            "catppuccin-latte" | "catppuccin-light" | "latte" => Some(Self::CatppuccinLatte),
            "gruvbox-dark" | "gruvbox" => Some(Self::GruvboxDark),
            "gruvbox-light" => Some(Self::GruvboxLight),
            "solarized-dark" | "solarized" => Some(Self::SolarizedDark),
            "solarized-light" => Some(Self::SolarizedLight),
            "everforest-dark" | "everforest" => Some(Self::EverforestDark),
            "everforest-light" => Some(Self::EverforestLight),
            other => {
                let mut matches = Self::ALL
                    .iter()
                    .copied()
                    .filter(|p| p.canonical_name().starts_with(other));
                let first = matches.next()?;
                if matches.next().is_none() {
                    Some(first)
                } else {
                    None
                }
            }
        }
    }

    pub fn list_summary() -> String {
        Self::ALL
            .iter()
            .map(|p| p.canonical_name())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub const fn palette(self) -> ResolvedTheme {
        match self {
            Self::AgdeltDark => ResolvedTheme::agdelt_dark(),
            Self::AgdeltLight => ResolvedTheme::agdelt_light(),
            Self::CatppuccinMocha => ResolvedTheme::catppuccin_mocha(),
            Self::CatppuccinLatte => ResolvedTheme::catppuccin_latte(),
            Self::GruvboxDark => ResolvedTheme::gruvbox_dark(),
            Self::GruvboxLight => ResolvedTheme::gruvbox_light(),
            Self::SolarizedDark => ResolvedTheme::solarized_dark(),
            Self::SolarizedLight => ResolvedTheme::solarized_light(),
            Self::EverforestDark => ResolvedTheme::everforest_dark(),
            Self::EverforestLight => ResolvedTheme::everforest_light(),
        }
    }
}

impl fmt::Display for ThemePreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_name())
    }
}

impl<'de> Deserialize<'de> for ThemePreset {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        ThemePreset::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "unknown theme preset '{s}' (expected one of: {})",
                ThemePreset::list_summary()
            ))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    pub fn parse_hex(s: &str) -> Option<Self> {
        let s = s.trim().strip_prefix('#').unwrap_or(s.trim());
        if s.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    pub fn blend(self, fg: Rgb, alpha: u8) -> Rgb {
        let a = alpha as u32;
        let inv = 255 - a;
        Rgb {
            r: ((fg.r as u32 * a + self.r as u32 * inv + 127) / 255) as u8,
            g: ((fg.g as u32 * a + self.g as u32 * inv + 127) / 255) as u8,
            b: ((fg.b as u32 * a + self.b as u32 * inv + 127) / 255) as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedTheme {
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub mark_cursor: Rgb,
    pub selection: Rgb,
    pub active_line: Rgb,
    pub gutter_fg: Rgb,
    pub status_bg: Rgb,
    pub status_fg: Rgb,
    pub status_accent: Rgb,
    pub saved_tick: Rgb,
    pub scrollbar: Rgb,
    pub heading: Rgb,
    pub rule: Rgb,
    pub bold: Rgb,
    pub italic: Rgb,
    pub code: Rgb,
    pub link: Rgb,
    pub list_bullet: Rgb,
    pub quote: Rgb,
    pub comment: Rgb,
    pub find_match: Rgb,
    pub find_active: Rgb,
    // Dedicated syntax highlighting slots (used inside fenced code blocks via syntect)
    pub syn_keyword: Rgb,
    pub syn_string: Rgb,
    pub syn_number: Rgb,
    pub syn_function: Rgb,
    pub syn_type: Rgb,
    pub syn_variable: Rgb,
    pub syn_operator: Rgb,
}

impl ResolvedTheme {
    /// Brand nocturnal palette (`agdelt-branding.md` §4 & `agdelt-brand-kit`):
    /// ground `#0B1020`, surface `#111A2E`, ink `#E8ECF4`, lunar `#9AA6BD`,
    /// quicksilver `#CFE0F5`, gold `#B8912F` (saved tick only).
    pub const fn agdelt_dark() -> Self {
        Self {
            background: Rgb::new(0x0B, 0x10, 0x20),
            foreground: Rgb::new(0xE8, 0xEC, 0xF4),
            cursor: Rgb::new(0xCF, 0xE0, 0xF5),
            mark_cursor: Rgb::new(0xCF, 0xE0, 0xF5),
            selection: Rgb::new(0x23, 0x35, 0x58),
            active_line: Rgb::new(0x11, 0x1A, 0x2E),
            gutter_fg: Rgb::new(0x5E, 0x6A, 0x82),
            status_bg: Rgb::new(0x11, 0x1A, 0x2E),
            status_fg: Rgb::new(0x9A, 0xA6, 0xBD),
            status_accent: Rgb::new(0xCF, 0xE0, 0xF5),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0x2B, 0x3A, 0x58),
            heading: Rgb::new(0xCF, 0xE0, 0xF5),
            rule: Rgb::new(0x46, 0x54, 0x6E),
            bold: Rgb::new(0xE8, 0xEC, 0xF4),
            italic: Rgb::new(0xC5, 0xD0, 0xE3),
            code: Rgb::new(0xB8, 0xCC, 0xE6),
            link: Rgb::new(0xCF, 0xE0, 0xF5),
            list_bullet: Rgb::new(0x9A, 0xA6, 0xBD),
            quote: Rgb::new(0x9A, 0xA6, 0xBD),
            comment: Rgb::new(0x63, 0x70, 0x88),
            find_match: Rgb::new(0x21, 0x33, 0x54),
            find_active: Rgb::new(0x3D, 0x5E, 0x8F),
            syn_keyword: Rgb::new(0xB4, 0xA4, 0xF8),
            syn_string: Rgb::new(0x8B, 0xD5, 0xB5),
            syn_number: Rgb::new(0xF0, 0xA4, 0x8C),
            syn_function: Rgb::new(0x82, 0xB8, 0xFA),
            syn_type: Rgb::new(0x78, 0xDC, 0xE8),
            syn_variable: Rgb::new(0xE5, 0xA9, 0xC9),
            syn_operator: Rgb::new(0x9A, 0xA6, 0xBD),
        }
    }

    /// Daylight silver-tablet counterpart to `agdelt`.
    pub const fn agdelt_light() -> Self {
        Self {
            background: Rgb::new(0xF2, 0xF4, 0xF8),
            foreground: Rgb::new(0x13, 0x1B, 0x2E),
            cursor: Rgb::new(0x2A, 0x4B, 0x7C),
            mark_cursor: Rgb::new(0x2A, 0x4B, 0x7C),
            selection: Rgb::new(0xCF, 0xE0, 0xF5),
            active_line: Rgb::new(0xE7, 0xEC, 0xF4),
            gutter_fg: Rgb::new(0x7B, 0x87, 0x9E),
            status_bg: Rgb::new(0xE7, 0xEC, 0xF4),
            status_fg: Rgb::new(0x46, 0x54, 0x6E),
            status_accent: Rgb::new(0x2A, 0x4B, 0x7C),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0xB7, 0xC2, 0xD4),
            heading: Rgb::new(0x1E, 0x3A, 0x66),
            rule: Rgb::new(0x9A, 0xA6, 0xBD),
            bold: Rgb::new(0x0B, 0x10, 0x20),
            italic: Rgb::new(0x36, 0x46, 0x66),
            code: Rgb::new(0x2B, 0x47, 0x6E),
            link: Rgb::new(0x2A, 0x4B, 0x7C),
            list_bullet: Rgb::new(0x5E, 0x6A, 0x82),
            quote: Rgb::new(0x5E, 0x6A, 0x82),
            comment: Rgb::new(0x7B, 0x87, 0x9E),
            find_match: Rgb::new(0xD8, 0xE2, 0xF0),
            find_active: Rgb::new(0xA6, 0xC3, 0xE8),
            syn_keyword: Rgb::new(0x66, 0x43, 0xC7),
            syn_string: Rgb::new(0x1D, 0x7A, 0x56),
            syn_number: Rgb::new(0xB8, 0x4A, 0x27),
            syn_function: Rgb::new(0x1D, 0x5B, 0xBF),
            syn_type: Rgb::new(0x0E, 0x74, 0x90),
            syn_variable: Rgb::new(0x9D, 0x2F, 0x6A),
            syn_operator: Rgb::new(0x46, 0x54, 0x6E),
        }
    }

    /// Catppuccin Mocha (dark).
    pub const fn catppuccin_mocha() -> Self {
        Self {
            background: Rgb::new(0x1E, 0x1E, 0x2E),
            foreground: Rgb::new(0xCD, 0xD6, 0xF4),
            cursor: Rgb::new(0xF5, 0xE0, 0xDC),
            mark_cursor: Rgb::new(0xF9, 0xE2, 0xAF),
            selection: Rgb::new(0x3B, 0x42, 0x61),
            active_line: Rgb::new(0x25, 0x26, 0x38),
            gutter_fg: Rgb::new(0x58, 0x5B, 0x70),
            status_bg: Rgb::new(0x18, 0x18, 0x25),
            status_fg: Rgb::new(0xA6, 0xAD, 0xC8),
            status_accent: Rgb::new(0x89, 0xB4, 0xFA),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0x45, 0x47, 0x5A),
            heading: Rgb::new(0x89, 0xB4, 0xFA),
            rule: Rgb::new(0x58, 0x5B, 0x70),
            bold: Rgb::new(0xF9, 0xE2, 0xAF),
            italic: Rgb::new(0xF2, 0xCD, 0xCD),
            code: Rgb::new(0xA6, 0xE3, 0xA1),
            link: Rgb::new(0x74, 0xC7, 0xEC),
            list_bullet: Rgb::new(0xCB, 0xA6, 0xF7),
            quote: Rgb::new(0x93, 0x99, 0xB2),
            comment: Rgb::new(0x6C, 0x70, 0x86),
            find_match: Rgb::new(0x45, 0x47, 0x5A),
            find_active: Rgb::new(0x74, 0x5D, 0x38),
            syn_keyword: Rgb::new(0xCB, 0xA6, 0xF7),
            syn_string: Rgb::new(0xA6, 0xE3, 0xA1),
            syn_number: Rgb::new(0xFA, 0xB3, 0x87),
            syn_function: Rgb::new(0x89, 0xB4, 0xFA),
            syn_type: Rgb::new(0xF9, 0xE2, 0xAF),
            syn_variable: Rgb::new(0xF3, 0x8B, 0xA8),
            syn_operator: Rgb::new(0x89, 0xDC, 0xEB),
        }
    }

    /// Catppuccin Latte (light).
    pub const fn catppuccin_latte() -> Self {
        Self {
            background: Rgb::new(0xEF, 0xF1, 0xF5),
            foreground: Rgb::new(0x4C, 0x4F, 0x69),
            cursor: Rgb::new(0xDC, 0x8A, 0x78),
            mark_cursor: Rgb::new(0xDF, 0x8E, 0x1D),
            selection: Rgb::new(0xCC, 0xD0, 0xDA),
            active_line: Rgb::new(0xE6, 0xE9, 0xEF),
            gutter_fg: Rgb::new(0x9C, 0xA0, 0xB0),
            status_bg: Rgb::new(0xE6, 0xE9, 0xEF),
            status_fg: Rgb::new(0x5C, 0x5F, 0x77),
            status_accent: Rgb::new(0x1E, 0x66, 0xF5),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0xBC, 0xC0, 0xCC),
            heading: Rgb::new(0x1E, 0x66, 0xF5),
            rule: Rgb::new(0x9C, 0xA0, 0xB0),
            bold: Rgb::new(0xDF, 0x8E, 0x1D),
            italic: Rgb::new(0xDD, 0x78, 0x78),
            code: Rgb::new(0x40, 0xA0, 0x2B),
            link: Rgb::new(0x04, 0xA5, 0xE5),
            list_bullet: Rgb::new(0x88, 0x39, 0xEF),
            quote: Rgb::new(0x6C, 0x6F, 0x85),
            comment: Rgb::new(0x8C, 0x8F, 0xA1),
            find_match: Rgb::new(0xDC, 0xE0, 0xE8),
            find_active: Rgb::new(0xF9, 0xE2, 0xAF),
            syn_keyword: Rgb::new(0x88, 0x39, 0xEF),
            syn_string: Rgb::new(0x40, 0xA0, 0x2B),
            syn_number: Rgb::new(0xFE, 0x64, 0x0B),
            syn_function: Rgb::new(0x1E, 0x66, 0xF5),
            syn_type: Rgb::new(0xDF, 0x8E, 0x1D),
            syn_variable: Rgb::new(0xD2, 0x0F, 0x39),
            syn_operator: Rgb::new(0x04, 0xA5, 0xE5),
        }
    }

    /// Gruvbox Dark (medium).
    pub const fn gruvbox_dark() -> Self {
        Self {
            background: Rgb::new(0x28, 0x28, 0x28),
            foreground: Rgb::new(0xEB, 0xDB, 0xB2),
            cursor: Rgb::new(0xFE, 0x80, 0x19),
            mark_cursor: Rgb::new(0xFA, 0xBD, 0x2F),
            selection: Rgb::new(0x50, 0x49, 0x45),
            active_line: Rgb::new(0x32, 0x30, 0x2F),
            gutter_fg: Rgb::new(0x7C, 0x6F, 0x64),
            status_bg: Rgb::new(0x1D, 0x20, 0x21),
            status_fg: Rgb::new(0xBD, 0xAE, 0x93),
            status_accent: Rgb::new(0x83, 0xA5, 0x98),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0x50, 0x49, 0x45),
            heading: Rgb::new(0x83, 0xA5, 0x98),
            rule: Rgb::new(0x66, 0x5C, 0x54),
            bold: Rgb::new(0xFA, 0xBD, 0x2F),
            italic: Rgb::new(0xD3, 0x86, 0x9B),
            code: Rgb::new(0xB8, 0xBB, 0x26),
            link: Rgb::new(0x8E, 0xC0, 0x7C),
            list_bullet: Rgb::new(0xFE, 0x80, 0x19),
            quote: Rgb::new(0xA8, 0x99, 0x84),
            comment: Rgb::new(0x92, 0x83, 0x74),
            find_match: Rgb::new(0x50, 0x49, 0x45),
            find_active: Rgb::new(0x68, 0x55, 0x24),
            syn_keyword: Rgb::new(0xFB, 0x49, 0x34),
            syn_string: Rgb::new(0xB8, 0xBB, 0x26),
            syn_number: Rgb::new(0xD3, 0x86, 0x9B),
            syn_function: Rgb::new(0x8E, 0xC0, 0x7C),
            syn_type: Rgb::new(0xFA, 0xBD, 0x2F),
            syn_variable: Rgb::new(0xFE, 0x80, 0x19),
            syn_operator: Rgb::new(0x83, 0xA5, 0x98),
        }
    }

    /// Gruvbox Light (medium).
    pub const fn gruvbox_light() -> Self {
        Self {
            background: Rgb::new(0xFB, 0xF1, 0xC7),
            foreground: Rgb::new(0x3C, 0x38, 0x36),
            cursor: Rgb::new(0xAF, 0x3A, 0x03),
            mark_cursor: Rgb::new(0xB5, 0x76, 0x14),
            selection: Rgb::new(0xD5, 0xC4, 0xA1),
            active_line: Rgb::new(0xF2, 0xE5, 0xBC),
            gutter_fg: Rgb::new(0x92, 0x83, 0x74),
            status_bg: Rgb::new(0xEB, 0xDB, 0xB2),
            status_fg: Rgb::new(0x50, 0x49, 0x45),
            status_accent: Rgb::new(0x07, 0x66, 0x78),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0xBD, 0xAE, 0x93),
            heading: Rgb::new(0x07, 0x66, 0x78),
            rule: Rgb::new(0xBD, 0xAE, 0x93),
            bold: Rgb::new(0xB5, 0x76, 0x14),
            italic: Rgb::new(0x8F, 0x3F, 0x71),
            code: Rgb::new(0x79, 0x74, 0x0E),
            link: Rgb::new(0x42, 0x7B, 0x58),
            list_bullet: Rgb::new(0xAF, 0x3A, 0x03),
            quote: Rgb::new(0x66, 0x5C, 0x54),
            comment: Rgb::new(0x92, 0x83, 0x74),
            find_match: Rgb::new(0xEB, 0xDB, 0xB2),
            find_active: Rgb::new(0xFA, 0xBD, 0x2F),
            syn_keyword: Rgb::new(0x9D, 0x00, 0x06),
            syn_string: Rgb::new(0x79, 0x74, 0x0E),
            syn_number: Rgb::new(0x8F, 0x3F, 0x71),
            syn_function: Rgb::new(0x42, 0x7B, 0x58),
            syn_type: Rgb::new(0xB5, 0x76, 0x14),
            syn_variable: Rgb::new(0xAF, 0x3A, 0x03),
            syn_operator: Rgb::new(0x07, 0x66, 0x78),
        }
    }

    /// Solarized Dark.
    pub const fn solarized_dark() -> Self {
        Self {
            background: Rgb::new(0x00, 0x2B, 0x36),
            foreground: Rgb::new(0x93, 0xA1, 0xA1),
            cursor: Rgb::new(0x26, 0x8B, 0xD2),
            mark_cursor: Rgb::new(0xB5, 0x89, 0x00),
            selection: Rgb::new(0x07, 0x36, 0x42),
            active_line: Rgb::new(0x07, 0x36, 0x42),
            gutter_fg: Rgb::new(0x58, 0x6E, 0x75),
            status_bg: Rgb::new(0x07, 0x36, 0x42),
            status_fg: Rgb::new(0x83, 0x94, 0x96),
            status_accent: Rgb::new(0x2A, 0xA1, 0x98),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0x58, 0x6E, 0x75),
            heading: Rgb::new(0x26, 0x8B, 0xD2),
            rule: Rgb::new(0x58, 0x6E, 0x75),
            bold: Rgb::new(0xB5, 0x89, 0x00),
            italic: Rgb::new(0xD3, 0x36, 0x82),
            code: Rgb::new(0x85, 0x99, 0x00),
            link: Rgb::new(0x2A, 0xA1, 0x98),
            list_bullet: Rgb::new(0x6C, 0x71, 0xC4),
            quote: Rgb::new(0x65, 0x7B, 0x83),
            comment: Rgb::new(0x58, 0x6E, 0x75),
            find_match: Rgb::new(0x0E, 0x46, 0x54),
            find_active: Rgb::new(0x5E, 0x4A, 0x0C),
            syn_keyword: Rgb::new(0x85, 0x99, 0x00),
            syn_string: Rgb::new(0x2A, 0xA1, 0x98),
            syn_number: Rgb::new(0xD3, 0x36, 0x82),
            syn_function: Rgb::new(0x26, 0x8B, 0xD2),
            syn_type: Rgb::new(0xB5, 0x89, 0x00),
            syn_variable: Rgb::new(0xCB, 0x4B, 0x16),
            syn_operator: Rgb::new(0x6C, 0x71, 0xC4),
        }
    }

    /// Solarized Light.
    pub const fn solarized_light() -> Self {
        Self {
            background: Rgb::new(0xFD, 0xF6, 0xE3),
            foreground: Rgb::new(0x58, 0x6E, 0x75),
            cursor: Rgb::new(0x26, 0x8B, 0xD2),
            mark_cursor: Rgb::new(0xB5, 0x89, 0x00),
            selection: Rgb::new(0xEE, 0xE8, 0xD5),
            active_line: Rgb::new(0xEE, 0xE8, 0xD5),
            gutter_fg: Rgb::new(0x93, 0xA1, 0xA1),
            status_bg: Rgb::new(0xEE, 0xE8, 0xD5),
            status_fg: Rgb::new(0x65, 0x7B, 0x83),
            status_accent: Rgb::new(0x26, 0x8B, 0xD2),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0x93, 0xA1, 0xA1),
            heading: Rgb::new(0x26, 0x8B, 0xD2),
            rule: Rgb::new(0x93, 0xA1, 0xA1),
            bold: Rgb::new(0xB5, 0x89, 0x00),
            italic: Rgb::new(0xD3, 0x36, 0x82),
            code: Rgb::new(0x85, 0x99, 0x00),
            link: Rgb::new(0x2A, 0xA1, 0x98),
            list_bullet: Rgb::new(0x6C, 0x71, 0xC4),
            quote: Rgb::new(0x83, 0x94, 0x96),
            comment: Rgb::new(0x93, 0xA1, 0xA1),
            find_match: Rgb::new(0xE2, 0xDB, 0xC3),
            find_active: Rgb::new(0xE8, 0xD3, 0x8B),
            syn_keyword: Rgb::new(0x85, 0x99, 0x00),
            syn_string: Rgb::new(0x2A, 0xA1, 0x98),
            syn_number: Rgb::new(0xD3, 0x36, 0x82),
            syn_function: Rgb::new(0x26, 0x8B, 0xD2),
            syn_type: Rgb::new(0xB5, 0x89, 0x00),
            syn_variable: Rgb::new(0xCB, 0x4B, 0x16),
            syn_operator: Rgb::new(0x6C, 0x71, 0xC4),
        }
    }

    /// Everforest Dark (medium).
    pub const fn everforest_dark() -> Self {
        Self {
            background: Rgb::new(0x2D, 0x35, 0x3B),
            foreground: Rgb::new(0xD3, 0xC6, 0xAA),
            cursor: Rgb::new(0xA7, 0xC0, 0x80),
            mark_cursor: Rgb::new(0xDB, 0xBC, 0x7F),
            selection: Rgb::new(0x47, 0x52, 0x58),
            active_line: Rgb::new(0x34, 0x3F, 0x44),
            gutter_fg: Rgb::new(0x7A, 0x84, 0x78),
            status_bg: Rgb::new(0x23, 0x2A, 0x2E),
            status_fg: Rgb::new(0x9D, 0xA9, 0xA0),
            status_accent: Rgb::new(0x7F, 0xBB, 0xB3),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0x4F, 0x58, 0x5E),
            heading: Rgb::new(0x7F, 0xBB, 0xB3),
            rule: Rgb::new(0x56, 0x63, 0x5F),
            bold: Rgb::new(0xDB, 0xBC, 0x7F),
            italic: Rgb::new(0xD6, 0x99, 0xB6),
            code: Rgb::new(0xA7, 0xC0, 0x80),
            link: Rgb::new(0x83, 0xC0, 0x92),
            list_bullet: Rgb::new(0xE6, 0x98, 0x75),
            quote: Rgb::new(0x85, 0x92, 0x89),
            comment: Rgb::new(0x7A, 0x84, 0x78),
            find_match: Rgb::new(0x42, 0x50, 0x47),
            find_active: Rgb::new(0x5D, 0x52, 0x32),
            syn_keyword: Rgb::new(0xE6, 0x7E, 0x80),
            syn_string: Rgb::new(0xA7, 0xC0, 0x80),
            syn_number: Rgb::new(0xD6, 0x99, 0xB6),
            syn_function: Rgb::new(0x83, 0xC0, 0x92),
            syn_type: Rgb::new(0xDB, 0xBC, 0x7F),
            syn_variable: Rgb::new(0xE6, 0x98, 0x75),
            syn_operator: Rgb::new(0x7F, 0xBB, 0xB3),
        }
    }

    /// Everforest Light (medium).
    pub const fn everforest_light() -> Self {
        Self {
            background: Rgb::new(0xFD, 0xF6, 0xE3),
            foreground: Rgb::new(0x5C, 0x6A, 0x72),
            cursor: Rgb::new(0x8D, 0xA1, 0x01),
            mark_cursor: Rgb::new(0xDF, 0xA0, 0x00),
            selection: Rgb::new(0xE6, 0xE2, 0xCC),
            active_line: Rgb::new(0xF4, 0xF0, 0xD9),
            gutter_fg: Rgb::new(0x93, 0x9F, 0x91),
            status_bg: Rgb::new(0xEF, 0xEB, 0xD4),
            status_fg: Rgb::new(0x70, 0x80, 0x89),
            status_accent: Rgb::new(0x3A, 0x94, 0xC5),
            saved_tick: Rgb::new(0xB8, 0x91, 0x2F),
            scrollbar: Rgb::new(0xBD, 0xC3, 0xAF),
            heading: Rgb::new(0x3A, 0x94, 0xC5),
            rule: Rgb::new(0xA6, 0xB0, 0xA0),
            bold: Rgb::new(0xDF, 0xA0, 0x00),
            italic: Rgb::new(0xDF, 0x69, 0xBA),
            code: Rgb::new(0x8D, 0xA1, 0x01),
            link: Rgb::new(0x35, 0xA7, 0x7C),
            list_bullet: Rgb::new(0xF5, 0x7D, 0x26),
            quote: Rgb::new(0x82, 0x91, 0x81),
            comment: Rgb::new(0x93, 0x9F, 0x91),
            find_match: Rgb::new(0xE6, 0xE2, 0xCC),
            find_active: Rgb::new(0xFA, 0xED, 0xB8),
            syn_keyword: Rgb::new(0xF8, 0x55, 0x52),
            syn_string: Rgb::new(0x8D, 0xA1, 0x01),
            syn_number: Rgb::new(0xDF, 0x69, 0xBA),
            syn_function: Rgb::new(0x35, 0xA7, 0x7C),
            syn_type: Rgb::new(0xDF, 0xA0, 0x00),
            syn_variable: Rgb::new(0xF5, 0x7D, 0x26),
            syn_operator: Rgb::new(0x3A, 0x94, 0xC5),
        }
    }

    #[allow(dead_code)]
    pub const fn dark() -> Self {
        Self::agdelt_dark()
    }

    #[allow(dead_code)]
    pub const fn light() -> Self {
        Self::agdelt_light()
    }

    pub fn from_config(cfg: &ThemeConfig) -> Self {
        let mut t = cfg.preset.palette();
        let apply = |slot: &mut Rgb, opt: &Option<String>| {
            if let Some(hex) = opt
                && let Some(rgb) = Rgb::parse_hex(hex)
            {
                *slot = rgb;
            }
        };
        apply(&mut t.background, &cfg.background);
        apply(&mut t.foreground, &cfg.foreground);
        apply(&mut t.cursor, &cfg.cursor);
        apply(&mut t.mark_cursor, &cfg.mark_cursor);
        apply(&mut t.selection, &cfg.selection);
        apply(&mut t.active_line, &cfg.active_line);
        apply(&mut t.gutter_fg, &cfg.gutter_fg);
        apply(&mut t.status_bg, &cfg.status_bg);
        apply(&mut t.status_fg, &cfg.status_fg);
        apply(&mut t.status_accent, &cfg.status_accent);
        apply(&mut t.saved_tick, &cfg.saved_tick);
        apply(&mut t.scrollbar, &cfg.scrollbar);
        apply(&mut t.heading, &cfg.heading);
        apply(&mut t.rule, &cfg.rule);
        apply(&mut t.bold, &cfg.bold);
        apply(&mut t.italic, &cfg.italic);
        apply(&mut t.code, &cfg.code);
        apply(&mut t.link, &cfg.link);
        apply(&mut t.list_bullet, &cfg.list_bullet);
        apply(&mut t.quote, &cfg.quote);
        apply(&mut t.comment, &cfg.comment);
        apply(&mut t.find_match, &cfg.find_match);
        apply(&mut t.find_active, &cfg.find_active);
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_canonical_names_aliases_and_prefixes() {
        for &preset in ThemePreset::ALL {
            assert_eq!(ThemePreset::parse(preset.canonical_name()), Some(preset));
        }
        assert_eq!(ThemePreset::parse("dark"), Some(ThemePreset::AgdeltDark));
        assert_eq!(ThemePreset::parse("light"), Some(ThemePreset::AgdeltLight));
        assert_eq!(
            ThemePreset::parse("catppuccin"),
            Some(ThemePreset::CatppuccinMocha)
        );
        assert_eq!(
            ThemePreset::parse("mocha"),
            Some(ThemePreset::CatppuccinMocha)
        );
        assert_eq!(
            ThemePreset::parse("latte"),
            Some(ThemePreset::CatppuccinLatte)
        );
        assert_eq!(
            ThemePreset::parse("Gruvbox_Light"),
            Some(ThemePreset::GruvboxLight)
        );
        assert_eq!(
            ThemePreset::parse("everforest-d"),
            Some(ThemePreset::EverforestDark)
        );
        // Ambiguous prefix returns None
        assert_eq!(ThemePreset::parse("solarized-"), None);
        assert_eq!(ThemePreset::parse("unknown-theme"), None);
    }

    #[test]
    fn toggle_polarity_stays_within_family_and_roundtrips() {
        for &preset in ThemePreset::ALL {
            let flipped = preset.toggle_polarity();
            assert_ne!(flipped, preset);
            assert_eq!(flipped.toggle_polarity(), preset);
        }
    }

    #[test]
    fn agdelt_palette_matches_brand_tokens_and_reserves_gold_for_saved_tick() {
        let p = ThemePreset::AgdeltDark.palette();
        let gold = Rgb::new(0xB8, 0x91, 0x2F);
        assert_eq!(p.background, Rgb::new(0x0B, 0x10, 0x20));
        assert_eq!(p.active_line, Rgb::new(0x11, 0x1A, 0x2E));
        assert_eq!(p.status_bg, Rgb::new(0x11, 0x1A, 0x2E));
        assert_eq!(p.foreground, Rgb::new(0xE8, 0xEC, 0xF4));
        assert_eq!(p.status_fg, Rgb::new(0x9A, 0xA6, 0xBD));
        assert_eq!(p.cursor, Rgb::new(0xCF, 0xE0, 0xF5));
        assert_eq!(p.saved_tick, gold);
        // Gold must not leak into any non-saved-tick token
        for slot in [
            p.background,
            p.foreground,
            p.cursor,
            p.mark_cursor,
            p.selection,
            p.active_line,
            p.gutter_fg,
            p.status_bg,
            p.status_fg,
            p.status_accent,
            p.scrollbar,
            p.heading,
            p.rule,
            p.bold,
            p.italic,
            p.code,
            p.link,
            p.list_bullet,
            p.quote,
            p.comment,
            p.find_match,
            p.find_active,
            p.syn_keyword,
            p.syn_string,
            p.syn_number,
            p.syn_function,
            p.syn_type,
            p.syn_variable,
            p.syn_operator,
        ] {
            assert_ne!(slot, gold);
        }
    }
}
