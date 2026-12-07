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
    /// Base keybinding preset (`agdelt-default`, `cua`, `emacs`, `nano`, `micro`).
    pub keybind_preset: KeybindPreset,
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
            keybind_preset: KeybindPreset::AgdeltDefault,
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

pub use crate::keymap::KeybindPreset;
pub use crate::themes::{ResolvedTheme, Rgb, ThemePreset};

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
    pub saved_tick: Option<String>,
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
            preset: ThemePreset::AgdeltDark,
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
            saved_tick: None,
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
# Keybind preset: "agdelt-default", "cua", "emacs", "nano", or "micro"
keybind_preset = "agdelt-default"

[images]
# Subdirectory next to your notes file where pasted clipboard images are saved
assets_dir = "assets"
filename_format = "%Y-%m-%d-%H%M%S.png"

[theme]
# Built-in presets:
#   "agdelt" (default), "agdelt-light",
#   "catppuccin-mocha", "catppuccin-latte",
#   "gruvbox-dark", "gruvbox-light",
#   "solarized-dark", "solarized-light",
#   "everforest-dark", "everforest-light"
# ("dark" and "light" remain aliases for "agdelt" / "agdelt-light")
preset = "agdelt"
# Optional hex overrides:
# background = "#0B1020"
# foreground = "#E8ECF4"
# heading = "#CFE0F5"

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
        assert_eq!(cfg.theme.preset, ThemePreset::AgdeltDark);
        assert_eq!(cfg.editor.keybind_preset, KeybindPreset::AgdeltDefault);
    }

    #[test]
    fn hex_override_applies_to_theme() {
        let toml_str = r##"
[theme]
preset = "gruvbox-dark"
background = "#112233"
"##;
        let cfg: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(cfg.theme.preset, ThemePreset::GruvboxDark);
        let resolved = cfg.resolve_theme();
        assert_eq!(resolved.background, Rgb::new(0x11, 0x22, 0x33));
        assert_eq!(
            resolved.foreground,
            ResolvedTheme::gruvbox_dark().foreground
        );
    }

    #[test]
    fn legacy_dark_and_light_presets_still_deserialize() {
        let dark: Config = toml::from_str("[theme]\npreset = \"dark\"\n").unwrap();
        assert_eq!(dark.theme.preset, ThemePreset::AgdeltDark);
        let light: Config = toml::from_str("[theme]\npreset = \"light\"\n").unwrap();
        assert_eq!(light.theme.preset, ThemePreset::AgdeltLight);
        let mocha: Config = toml::from_str("[theme]\npreset = \"catppuccin-mocha\"\n").unwrap();
        assert_eq!(mocha.theme.preset, ThemePreset::CatppuccinMocha);
    }
}
