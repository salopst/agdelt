use crate::document::atomic_write;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_BANNER: &str =
    "# ───────────────────────── AGDELT SCRATCH ───────────────────────────";
pub const LEGACY_DEFAULT_BANNER: &str =
    "───────────────────────── agdelt scratch ───────────────────────────";
pub const DEFAULT_ENTRY_RULE: &str = "────────────────────────";
pub const DEFAULT_TIMESTAMP_FMT: &str = "##  %a %F %H:%M";
pub const DEFAULT_APP_ID: &str = "uk.yearl.agdelt";
pub const DEFAULT_TITLE: &str = "agdelt";

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub document: DocumentConfig,
    pub backups: BackupConfig,
    pub git: GitConfig,
    pub babel: BabelConfig,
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
            git: GitConfig::default(),
            babel: BabelConfig::default(),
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
pub struct GitConfig {
    /// Enable behind-the-scenes local `.git` commits inside your notes directory (strictly opt-in).
    pub enabled: bool,
    /// Automatically run `git init` inside `$XDG_DATA_HOME/agdelt/` on first save when enabled.
    pub auto_init: bool,
    /// Commit saved changes cleanly on quit (and when switching notes).
    pub auto_commit_on_quit: bool,
    /// Also commit on manual `Ctrl-s` saves (default false to keep one commit per session).
    pub auto_commit_on_save: bool,
    /// Commit message template (supports `{file}` and chrono strftime tokens).
    pub commit_message: String,
    /// Optional: run `git push --quiet` in the background after committing (if a remote is configured).
    pub auto_push: bool,
}

impl Default for GitConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_init: true,
            auto_commit_on_quit: true,
            auto_commit_on_save: false,
            commit_message: "agdelt: {file} (%Y-%m-%d %H:%M)".to_string(),
            auto_push: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BabelConfig {
    /// Master switch for Org Babel-style fenced code execution (`Ctrl-Enter` / `M-x babel-run`).
    /// STRICTLY OFF BY DEFAULT. Enabling lets agdelt execute code blocks with your user privileges.
    pub enabled: bool,
    /// Prompt with a confirmation dialog before running external interpreter blocks (default: true).
    pub confirm: bool,
    /// Always show a high-visibility warning confirmation when a block appears to touch the system
    /// (files, network, shell redirection, subprocesses, sudo/rm, secrets), even if `confirm = false`.
    pub confirm_system_access: bool,
    /// Hard execution timeout in seconds before terminating the child process.
    pub timeout_secs: u64,
    /// Maximum stdout/stderr bytes captured per run before truncating.
    pub max_output_bytes: usize,
    /// Optional allowlist of language tags (e.g. `["calc", "python"]`). Empty = all supported runners.
    pub allowed_languages: Vec<String>,
}

impl Default for BabelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            confirm: true,
            confirm_system_access: true,
            timeout_secs: 10,
            max_output_bytes: 65536,
            allowed_languages: Vec::new(),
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
    /// Maximum number of managed notes files in `$XDG_DATA_HOME/agdelt/` (0 = unlimited).
    pub max_files: usize,
    /// Extra directories scanned recursively by the fuzzy file finder (`Alt-o` / `Ctrl-p` / `M-x fzf`).
    pub search_dirs: Vec<String>,
}

impl Default for DocumentConfig {
    fn default() -> Self {
        Self {
            file: None,
            banner: DEFAULT_BANNER.to_string(),
            entry_rule: DEFAULT_ENTRY_RULE.to_string(),
            timestamp_format: DEFAULT_TIMESTAMP_FMT.to_string(),
            autosave_secs: 3,
            max_files: 10,
            search_dirs: Vec::new(),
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
    /// Maximum fraction of the editor viewport height an inline image preview may occupy (0.15..=0.90).
    pub max_height_ratio: f32,
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            assets_dir: "assets".to_string(),
            filename_format: "%Y-%m-%d-%H%M%S.png".to_string(),
            max_height_ratio: 0.55,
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

    /// Persist `[theme] preset = "<name>"` to `config_path` atomically, preserving comments & other settings.
    pub fn persist_theme_preset(config_path: &Path, preset: ThemePreset) -> std::io::Result<()> {
        persist_string_setting(config_path, "theme", "preset", preset.canonical_name(), None)
    }

    /// Persist `[editor] keybind_preset = "<name>"` to `config_path` atomically,
    /// removing any conflicting `[keybindings] preset = ...` alias.
    pub fn persist_keybind_preset(
        config_path: &Path,
        preset: KeybindPreset,
    ) -> std::io::Result<()> {
        persist_string_setting(
            config_path,
            "editor",
            "keybind_preset",
            preset.canonical_name(),
            Some(("keybindings", "preset")),
        )
    }

    pub fn starter_template() -> &'static str {
        r###"# agdelt configuration (~/.config/agdelt/config.toml)
# Every setting is optional — agdelt works with zero config files.

[document]
# Default target file (AGDELT_SCRATCH_FILE env var or CLI arg takes priority)
# Defaults to $XDG_DATA_HOME/agdelt/00-scratch.md (~/.local/share/agdelt/00-scratch.md)
# file = "~/.local/share/agdelt/00-scratch.md"
banner = "# ───────────────────────── AGDELT SCRATCH ───────────────────────────"
entry_rule = "────────────────────────"
timestamp_format = "##  %a %F %H:%M"
# Background autosave interval in seconds (0 disables; quit always saves)
autosave_secs = 3
# Max managed scratch files in $XDG_DATA_HOME/agdelt/ (0 = unlimited)
max_files = 10
# Extra directories for the fuzzy file finder (Alt-o / Ctrl-p / M-x fzf), e.g. ["~/Notes"]
search_dirs = []

[backups]
# Write a timestamped backup on quit whenever the document was saved
enabled = true
# Backup directory (defaults to $XDG_STATE_HOME/agdelt/backups)
# dir = "~/.local/state/agdelt/backups"
# Retention policy per notes file (0 disables that limit)
max_count = 30
max_age_days = 30

[git]
# Optional local .git repository inside $XDG_DATA_HOME/agdelt/ for versioned history & diffs.
# Uses the system `git` binary; strictly opt-in and never auto-inits outside your agdelt data dir.
enabled = false
auto_init = true
auto_commit_on_quit = true
auto_commit_on_save = false
commit_message = "agdelt: {file} (%Y-%m-%d %H:%M)"
# Optional: detach `git push --quiet` in the background after committing (if you added a remote)
auto_push = false

[babel]
# ==============================================================================
# MEGA WARNING — ARBITRARY CODE EXECUTION (ORG BABEL-STYLE, Ctrl-Enter)
# ==============================================================================
# Executing fenced code blocks is STRICTLY DISABLED by default (`enabled = false`).
# Setting `enabled = true` allows agdelt to execute code directly on your machine
# with YOUR full user privileges (no OS sandbox for external interpreters!).
#   - `calc` / `math` blocks run purely in-process (safe arithmetic only).
#   - External blocks (`python`, `sh`, `bash`, `node`, `ruby`, `perl`, `lua`,
#     `bc`, `awk`, `jq`, `php`, `r`) spawn local system interpreters.
# NEVER run untrusted or pasted code blocks without inspecting every line first.
# Caveat emptor — you own whatever your code blocks do to your system.
# ==============================================================================
enabled = false
# Prompt for confirmation before running every external code block (recommended: true)
confirm = true
# Always pop up a red system-access warning if a block looks like it touches files,
# network, subprocesses, privileges (rm/sudo/curl/etc.), or secrets — even if confirm = false
confirm_system_access = true
# Hard timeout (seconds) before killing runaway child processes
timeout_secs = 10
# Max captured stdout/stderr bytes per run
max_output_bytes = 65536
# Optional language allowlist (empty = all supported runners; e.g. ["calc", "python"])
allowed_languages = []

[window]
app_id = "uk.yearl.agdelt"
title = "agdelt"
cols = 120
rows = 26
decorations = true
padding_x = 18
padding_y = 12
# Behavior when invoked while already open ("focus" / --focus is default):
# | Mode                | Not running | Running & focused      | Running & unfocused (buried / other workspace) |
# | ------------------- | ----------- | ---------------------- | ---------------------------------------------- |
# | "focus"  (--focus)  | Opens       | Stays put (no-op)      | Requests focus / attention                     |
# | "reopen" (--reopen) | Opens       | Stays put (no stutter) | Saves & reopens at same cursor                 |
# | "toggle" (--toggle) | Opens       | Saves & quits          | Saves & quits (closes buried window)           |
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
# Keybind preset: "agdelt-default", "cua", "vscode", "emacs", "nano", or "micro"
keybind_preset = "agdelt-default"

[images]
# Subdirectory next to your notes file where pasted clipboard images are saved
assets_dir = "assets"
filename_format = "%Y-%m-%d-%H%M%S.png"
# Max fraction of editor viewport height for inline image previews (0.15..=0.90)
max_height_ratio = 0.55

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
# "Alt-m" = "Menu"          # Rebind or set to "None" to unbind the menu shortcut
# "Ctrl-," = "OpenConfig"   # Rebind or set to "None" to unbind config.toml toggle
"###
    }
}

fn persist_string_setting(
    config_path: &Path,
    section: &str,
    key: &str,
    value: &str,
    remove_key: Option<(&str, &str)>,
) -> std::io::Result<()> {
    if let Some(parent) = config_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let existing = match fs::read_to_string(config_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::starter_template().to_string(),
        Err(e) => return Err(e),
    };
    let mut updated = upsert_toml_string_key(&existing, section, key, value);
    if let Some((rem_sec, rem_key)) = remove_key {
        updated = remove_toml_key(&updated, rem_sec, rem_key);
    }
    atomic_write(config_path, updated.as_bytes())
}

fn parse_section_header(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
        let without_comment = trimmed.split('#').next().unwrap_or("").trim();
        if without_comment.starts_with('[') && without_comment.ends_with(']') {
            return Some(without_comment[1..without_comment.len() - 1].trim());
        }
    }
    None
}

fn matches_toml_key_line(line: &str, key: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix(key) {
        let rest = rest.trim_start();
        return rest.starts_with('=');
    }
    false
}

fn upsert_toml_string_key(content: &str, section: &str, key: &str, value: &str) -> String {
    let new_line = format!("{key} = \"{value}\"");
    let mut lines: Vec<String> = content.lines().map(String::from).collect();
    let mut current_section = String::new();
    let mut section_found = false;
    let mut section_insert_idx: Option<usize> = None;

    for (idx, line) in lines.iter_mut().enumerate() {
        if let Some(hdr) = parse_section_header(line) {
            if current_section == section && section_insert_idx.is_none() {
                section_insert_idx = Some(idx);
            }
            current_section = hdr.to_string();
            if current_section == section {
                section_found = true;
            }
            continue;
        }
        if current_section == section && matches_toml_key_line(line, key) {
            *line = new_line;
            let mut out = lines.join("\n");
            out.push('\n');
            return out;
        }
    }

    if section_found {
        let insert_at = section_insert_idx.unwrap_or(lines.len());
        // Insert before trailing blank lines of the section
        let mut pos = insert_at;
        while pos > 0 && lines[pos - 1].trim().is_empty() {
            pos -= 1;
        }
        lines.insert(pos, new_line);
    } else {
        if !lines.is_empty() && !lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("[{section}]"));
        lines.push(new_line);
    }

    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn remove_toml_key(content: &str, section: &str, key: &str) -> String {
    let mut out = Vec::new();
    let mut current_section = String::new();
    for line in content.lines() {
        if let Some(hdr) = parse_section_header(line) {
            current_section = hdr.to_string();
        } else if current_section == section && matches_toml_key_line(line, key) {
            continue;
        }
        out.push(line);
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_template_parses_cleanly() {
        let cfg: Config = toml::from_str(Config::starter_template()).expect("valid TOML");
        assert_eq!(cfg.window.cols, 120);
        assert_eq!(cfg.window.rows, 26);
        assert_eq!(cfg.window.app_id, "uk.yearl.agdelt");
        assert_eq!(cfg.window.title, "agdelt");
        assert!(cfg.backups.enabled);
        assert_eq!(cfg.backups.max_count, 30);
        assert_eq!(cfg.backups.max_age_days, 30);
        assert_eq!(cfg.window.on_reinvoke, ReinvokeMode::Focus);
        assert_eq!(cfg.theme.preset, ThemePreset::AgdeltDark);
        assert_eq!(cfg.editor.keybind_preset, KeybindPreset::AgdeltDefault);
        assert!(!cfg.babel.enabled);
        assert!(cfg.babel.confirm);
        assert!(cfg.babel.confirm_system_access);
        assert_eq!(cfg.babel.timeout_secs, 10);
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

    #[test]
    fn persists_theme_and_keybind_preset_preserving_comments_and_overrides() {
        let raw = r##"# Keep my header comment
[theme]
# My note
preset = "agdelt"
background = "#101820"

[keybindings]
preset = "nano"
"Ctrl-j" = "CursorDown"
"##;
        let with_theme = upsert_toml_string_key(raw, "theme", "preset", "gruvbox-dark");
        let with_kb = upsert_toml_string_key(&with_theme, "editor", "keybind_preset", "cua");
        let cleaned = remove_toml_key(&with_kb, "keybindings", "preset");

        assert!(cleaned.contains("# Keep my header comment"));
        assert!(cleaned.contains("# My note"));
        assert!(cleaned.contains("\"Ctrl-j\" = \"CursorDown\""));

        let cfg: Config = toml::from_str(&cleaned).expect("updated TOML parses cleanly");
        assert_eq!(cfg.theme.preset, ThemePreset::GruvboxDark);
        assert_eq!(cfg.theme.background.as_deref(), Some("#101820"));
        assert_eq!(cfg.editor.keybind_preset, KeybindPreset::Cua);
        assert!(!cfg.keybindings.contains_key("preset"));
        assert_eq!(
            cfg.keybindings.get("Ctrl-j").map(String::as_str),
            Some("CursorDown")
        );
    }
}
