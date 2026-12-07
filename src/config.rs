use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_BANNER: &str =
    "───────────────────────── agdelt scratch ───────────────────────────";
pub const DEFAULT_ENTRY_RULE: &str = "────────────────────────";
pub const DEFAULT_TIMESTAMP_FMT: &str = "##  %a %F %H:%M";
pub const DEFAULT_APP_ID: &str = "io.github.salopst.agdelt";
pub const DEFAULT_TITLE: &str = "agdelt";

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub document: DocumentConfig,
    pub backups: BackupConfig,
    pub window: WindowConfig,
    pub editor: EditorConfig,
    pub images: ImageConfig,
    pub theme: ThemeConfig,
    pub keybindings: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            document: DocumentConfig::default(),
            backups: BackupConfig::default(),
            window: WindowConfig::default(),
            editor: EditorConfig::default(),
            images: ImageConfig::default(),
            theme: ThemeConfig::default(),
            keybindings: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BackupConfig {
    pub enabled: bool,
    pub dir: Option<String>,
    /// Keep at most this many backups per notes file (0 = unlimited).
    pub max_count: usize,
    /// Prune backups older than this many days (0 = no age limit).
    pub max_age_days: u64,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: None,
            max_count: 30,
            max_age_days: 30,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct DocumentConfig {
    pub file: Option<String>,
    pub banner: String,
    pub entry_rule: String,
    pub timestamp_format: String,
    pub autosave_secs: u64,
}

impl Default for DocumentConfig {
    fn default() -> Self {
        Self {
            file: None,
            banner: DEFAULT_BANNER.to_string(),
            entry_rule: DEFAULT_ENTRY_RULE.to_string(),
            timestamp_format: DEFAULT_TIMESTAMP_FMT.to_string(),
            autosave_secs: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReinvokeMode {
    Focus,
    Reopen,
    Toggle,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub app_id: String,
    pub title: String,
    pub cols: usize,
    pub rows: usize,
    pub decorations: bool,
    pub padding_x: usize,
    pub padding_y: usize,
    pub on_reinvoke: ReinvokeMode,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            app_id: DEFAULT_APP_ID.to_string(),
            title: DEFAULT_TITLE.to_string(),
            cols: 120,
            rows: 26,
            decorations: true,
            padding_x: 18,
            padding_y: 12,
            on_reinvoke: ReinvokeMode::Focus,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct EditorConfig {
    pub font_family: Option<String>,
    /// Load system fonts at startup for fallback glyphs (adds ~400-500ms cold start;
    /// enabled automatically when `font_family` is set).
    pub load_system_fonts: bool,
    pub font_size: f32,
    pub line_height: f32,
    pub tab_width: usize,
    pub soft_wrap: bool,
    pub line_numbers: bool,
    pub status_bar: bool,
    /// Template using `%s` (e.g. `"<!-- %s -->"`) or a plain prefix (e.g. `"# "`).
    pub comment_format: String,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            font_family: None,
            load_system_fonts: false,
            font_size: 15.0,
            line_height: 1.45,
            tab_width: 4,
            soft_wrap: true,
            line_numbers: false,
            status_bar: true,
            comment_format: "<!-- %s -->".to_string(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ImageConfig {
    pub assets_dir: String,
    pub filename_format: String,
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            assets_dir: "assets".to_string(),
            filename_format: "%Y-%m-%d-%H%M%S.png".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreset {
    Dark,
    Light,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub preset: ThemePreset,
    pub background: Option<String>,
    pub foreground: Option<String>,
    pub cursor: Option<String>,
    pub mark_cursor: Option<String>,
    pub selection: Option<String>,
    pub active_line: Option<String>,
    pub gutter_fg: Option<String>,
    pub status_bg: Option<String>,
    pub status_fg: Option<String>,
    pub status_accent: Option<String>,
    pub scrollbar: Option<String>,
    pub heading: Option<String>,
    pub rule: Option<String>,
    pub bold: Option<String>,
    pub italic: Option<String>,
    pub code: Option<String>,
    pub link: Option<String>,
    pub list_bullet: Option<String>,
    pub quote: Option<String>,
    pub comment: Option<String>,
    pub find_match: Option<String>,
    pub find_active: Option<String>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            preset: ThemePreset::Dark,
            background: None,
            foreground: None,
            cursor: None,
            mark_cursor: None,
            selection: None,
            active_line: None,
            gutter_fg: None,
            status_bg: None,
            status_fg: None,
            status_accent: None,
            scrollbar: None,
            heading: None,
            rule: None,
            bold: None,
            italic: None,
            code: None,
            link: None,
            list_bullet: None,
            quote: None,
            comment: None,
            find_match: None,
            find_active: None,
        }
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

#[derive(Debug, Clone, Copy)]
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
}

impl ResolvedTheme {
    /// Clean Catppuccin-Mocha-inspired neutral dark palette.
    pub const fn dark() -> Self {
        Self {
            background: Rgb::new(0x1e, 0x1e, 0x2e),
            foreground: Rgb::new(0xcd, 0xd6, 0xf4),
            cursor: Rgb::new(0xf5, 0xe0, 0xdc),
            mark_cursor: Rgb::new(0xf9, 0xe2, 0xaf),
            selection: Rgb::new(0x3b, 0x42, 0x61),
            active_line: Rgb::new(0x25, 0x26, 0x38),
            gutter_fg: Rgb::new(0x58, 0x5b, 0x70),
            status_bg: Rgb::new(0x18, 0x18, 0x25),
            status_fg: Rgb::new(0xa6, 0xad, 0xc8),
            status_accent: Rgb::new(0x89, 0xb4, 0xfa),
            scrollbar: Rgb::new(0x45, 0x47, 0x5a),
            heading: Rgb::new(0x89, 0xb4, 0xfa),
            rule: Rgb::new(0x58, 0x5b, 0x70),
            bold: Rgb::new(0xf9, 0xe2, 0xaf),
            italic: Rgb::new(0xf2, 0xcd, 0xcd),
            code: Rgb::new(0xa6, 0xe3, 0xa1),
            link: Rgb::new(0x74, 0xc7, 0xec),
            list_bullet: Rgb::new(0xcb, 0xa6, 0xf7),
            quote: Rgb::new(0x93, 0x99, 0xb2),
            comment: Rgb::new(0x6c, 0x70, 0x86),
            find_match: Rgb::new(0x45, 0x47, 0x5a),
            find_active: Rgb::new(0x74, 0x5d, 0x38),
        }
    }

    /// Clean Catppuccin-Latte-inspired light palette.
    pub const fn light() -> Self {
        Self {
            background: Rgb::new(0xef, 0xf1, 0xf5),
            foreground: Rgb::new(0x4c, 0x4f, 0x69),
            cursor: Rgb::new(0xdc, 0x8a, 0x78),
            mark_cursor: Rgb::new(0xdf, 0x8e, 0x1d),
            selection: Rgb::new(0xcc, 0xd0, 0xda),
            active_line: Rgb::new(0xe6, 0xe9, 0xef),
            gutter_fg: Rgb::new(0x9c, 0xa0, 0xb0),
            status_bg: Rgb::new(0xe6, 0xe9, 0xef),
            status_fg: Rgb::new(0x5c, 0x5f, 0x77),
            status_accent: Rgb::new(0x1e, 0x66, 0xf5),
            scrollbar: Rgb::new(0xbc, 0xc0, 0xcc),
            heading: Rgb::new(0x1e, 0x66, 0xf5),
            rule: Rgb::new(0x9c, 0xa0, 0xb0),
            bold: Rgb::new(0xdf, 0x8e, 0x1d),
            italic: Rgb::new(0xdd, 0x78, 0x78),
            code: Rgb::new(0x40, 0xa0, 0x2b),
            link: Rgb::new(0x04, 0xa5, 0xe5),
            list_bullet: Rgb::new(0x88, 0x39, 0xef),
            quote: Rgb::new(0x6c, 0x6f, 0x85),
            comment: Rgb::new(0x8c, 0x8f, 0xa1),
            find_match: Rgb::new(0xdc, 0xe0, 0xe8),
            find_active: Rgb::new(0xf9, 0xe2, 0xaf),
        }
    }

    pub fn from_config(cfg: &ThemeConfig) -> Self {
        let mut t = match cfg.preset {
            ThemePreset::Dark => Self::dark(),
            ThemePreset::Light => Self::light(),
        };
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

pub fn default_config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("agdelt").join("config.toml");
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("agdelt")
        .join("config.toml")
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("agdelt");
    }
    dirs::data_dir()
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".local")
                .join("share")
        })
        .join("agdelt")
}

pub fn default_state_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("agdelt");
    }
    dirs::state_dir()
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".local")
                .join("state")
        })
        .join("agdelt")
}

pub fn default_backup_dir() -> PathBuf {
    default_state_dir().join("backups")
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    if raw == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    PathBuf::from(raw)
}

impl Config {
    pub fn load(path: Option<&Path>) -> (Self, Option<String>) {
        let cfg_path = path
            .map(PathBuf::from)
            .unwrap_or_else(default_config_path);
        match fs::read_to_string(&cfg_path) {
            Ok(content) => match toml::from_str::<Config>(&content) {
                Ok(cfg) => (cfg, None),
                Err(err) => (
                    Config::default(),
                    Some(format!(
                        "Config parse error in {}: {err}",
                        cfg_path.display()
                    )),
                ),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if path.is_some() {
                    (
                        Config::default(),
                        Some(format!("Config file not found: {}", cfg_path.display())),
                    )
                } else {
                    (Config::default(), None)
                }
            }
            Err(err) => (
                Config::default(),
                Some(format!("Could not read {}: {err}", cfg_path.display())),
            ),
        }
    }

    pub fn resolve_theme(&self) -> ResolvedTheme {
        ResolvedTheme::from_config(&self.theme)
    }

    pub fn starter_template() -> &'static str {
        r###"# agdelt configuration (~/.config/agdelt/config.toml)
# Every setting is optional — agdelt works with zero config files.

[document]
# Default target file (AGDELT_SCRATCH_FILE env var or CLI arg takes priority)
# Defaults to $XDG_DATA_HOME/agdelt/00-scratch.md (~/.local/share/agdelt/00-scratch.md)
# file = "~/.local/share/agdelt/00-scratch.md"
banner = "───────────────────────── agdelt scratch ───────────────────────────"
entry_rule = "────────────────────────"
timestamp_format = "##  %a %F %H:%M"
# Background autosave interval in seconds (0 disables; quit always saves)
autosave_secs = 3

[backups]
# Write a timestamped backup on quit whenever the document was saved
enabled = true
# Backup directory (defaults to $XDG_STATE_HOME/agdelt/backups)
# dir = "~/.local/state/agdelt/backups"
# Retention policy per notes file (0 disables that limit)
max_count = 30
max_age_days = 30

[window]
app_id = "io.github.salopst.agdelt"
title = "agdelt"
cols = 120
rows = 26
decorations = true
padding_x = 18
padding_y = 12
# Behavior when invoked while already open: "focus" | "reopen" | "toggle"
on_reinvoke = "focus"

[editor]
# Leave unset to use the bundled Fira Mono font, or specify any installed system font
# font_family = "JetBrains Mono"
# Load system fonts at startup for extra fallback glyphs (automatic if font_family is set)
load_system_fonts = false
font_size = 15.0
line_height = 1.45
tab_width = 4
soft_wrap = true
line_numbers = false
status_bar = true
# Template with %s (e.g. "<!-- %s -->") or plain prefix (e.g. "# ")
comment_format = "<!-- %s -->"

[images]
# Subdirectory next to your notes file where pasted clipboard images are saved
assets_dir = "assets"
filename_format = "%Y-%m-%d-%H%M%S.png"

[theme]
# "dark" or "light"
preset = "dark"
# Optional hex overrides:
# background = "#1e1e2e"
# foreground = "#cdd6f4"
# heading = "#89b4fa"

[keybindings]
# Override or add keybindings (comma-separated action chains supported).
# Set a key to "" or "None" to unbind it.
# Examples:
# "Ctrl-q" = "Save,Quit"
# "Ctrl-k" = "SelectToEndOfLine,Cut"
# "Ctrl-d" = "DuplicateLine"
# "Ctrl-Space" = "ToggleMark"
# "Alt-Up" = "MoveLinesUp"
# "Alt-Down" = "MoveLinesDown"
# "Ctrl-/" = "ToggleComment"
"###
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_template_parses_cleanly() {
        let cfg: Config = toml::from_str(Config::starter_template()).expect("valid TOML");
        assert_eq!(cfg.window.cols, 120);
        assert_eq!(cfg.window.rows, 26);
        assert_eq!(cfg.window.app_id, "io.github.salopst.agdelt");
        assert_eq!(cfg.window.title, "agdelt");
        assert!(cfg.backups.enabled);
        assert_eq!(cfg.backups.max_count, 30);
        assert_eq!(cfg.backups.max_age_days, 30);
        assert_eq!(cfg.window.on_reinvoke, ReinvokeMode::Focus);
        assert_eq!(cfg.theme.preset, ThemePreset::Dark);
    }

    #[test]
    fn hex_override_applies_to_theme() {
        let toml_str = r##"
[theme]
preset = "light"
background = "#112233"
"##;
        let cfg: Config = toml::from_str(toml_str).unwrap();
        let resolved = cfg.resolve_theme();
        assert_eq!(resolved.background, Rgb::new(0x11, 0x22, 0x33));
        assert_eq!(resolved.foreground, ResolvedTheme::light().foreground);
    }
}
