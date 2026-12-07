use crate::clipboard::{PasteContent, SystemClipboard};
use crate::config::{Config, ResolvedTheme, Rgb, default_config_path};
use crate::document::ScratchDocument;
use crate::editor::{ActionEffect, Cursor, Editor, EditorMode};
use crate::ipc::{IpcCommand, InstanceGuard, ReopenReply};
use crate::keymap::{Action, Key, KeyMap, KeyStroke, KeybindPreset, Modifiers};
use crate::profile::StartupProfiler;
use crate::syntax::{highlight_markdown_line, highlight_toml_line};

use cosmic_text::{
    Attrs, Buffer, Color as CtColor, Family, FontSystem, Metrics, Shaping, SwashCache, Weight,
    Wrap,
};
use softbuffer::{Context, Surface};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, UserAttentionType, Window, WindowAttributes, WindowId};

#[cfg(target_os = "linux")]
use winit::platform::startup_notify::{
    EventLoopExtStartupNotify, WindowAttributesExtStartupNotify,
};
#[cfg(target_os = "linux")]
use winit::platform::wayland::WindowAttributesExtWayland;
#[cfg(target_os = "linux")]
use winit::platform::x11::WindowAttributesExtX11;

const BUNDLED_FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/FiraMono-Regular.otf");
const BUNDLED_FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/FiraMono-Bold.otf");

#[derive(Debug)]
pub enum AppEvent {
    Ipc(IpcCommand),
    SignalQuit,
}

pub struct AppLaunch {
    pub config: Config,
    pub config_path: Option<PathBuf>,
    pub startup_warning: Option<String>,
    pub document: ScratchDocument,
    pub editor: Editor,
    pub keymap: KeyMap,
    pub guard: InstanceGuard,
    pub profiler: StartupProfiler,
}

pub fn run_gui(mut launch: AppLaunch) -> Result<(), String> {
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|e| format!("Failed to create event loop: {e}"))?;
    launch.profiler.mark("event_loop_created");

    let proxy = event_loop.create_proxy();

    // Start single-instance IPC listener.
    let ipc_proxy = proxy.clone();
    if let Err(e) = launch.guard.start_listener(move |cmd| {
        let _ = ipc_proxy.send_event(AppEvent::Ipc(cmd));
    }) {
        eprintln!("agdelt: IPC listener warning: {e}");
    }

    // Listen for SIGINT / SIGTERM on Unix so quitting via signal still saves cleanly.
    #[cfg(unix)]
    install_signal_handler(proxy.clone());

    let mut app = ScratchApp::new(launch, proxy);
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("Event loop error: {e}"))?;

    // Guarantee finalization even if the event loop exited abnormally.
    app.finalize_once(false);
    Ok(())
}

#[cfg(unix)]
fn install_signal_handler(proxy: EventLoopProxy<AppEvent>) {
    use signal_hook::consts::{SIGINT, SIGTERM};
    use signal_hook::iterator::Signals;
    if let Ok(mut signals) = Signals::new([SIGINT, SIGTERM]) {
        let _ = std::thread::Builder::new()
            .name("agdelt-signals".into())
            .spawn(move || {
                if signals.forever().next().is_some() {
                    let _ = proxy.send_event(AppEvent::SignalQuit);
                }
            });
    }
}

fn detect_locale() -> String {
    let raw = std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()));
    if let Some(loc) = raw {
        let base = loc.split('.').next().unwrap_or(&loc).replace('_', "-");
        if !base.is_empty() && base != "C" && base != "POSIX" {
            return base;
        }
    }
    "en-US".to_string()
}

struct SuspendedScratch {
    document: ScratchDocument,
    editor: Editor,
    scroll_y: f32,
    scroll_x: f32,
}

struct ScratchApp {
    config: Config,
    config_path: Option<PathBuf>,
    theme: ResolvedTheme,
    document: ScratchDocument,
    editor: Editor,
    suspended_scratch: Option<SuspendedScratch>,
    keymap: KeyMap,
    clipboard: SystemClipboard,
    _guard: InstanceGuard,
    _proxy: EventLoopProxy<AppEvent>,
    profiler: StartupProfiler,
    first_frame_done: bool,

    font_system: FontSystem,
    system_fonts_loaded: bool,
    swash_cache: SwashCache,
    text_buffer: Buffer,
    cached_revision: u64,
    cached_layout_width: i32,
    cached_wrap: bool,
    cached_theme_rev: u64,
    theme_rev: u64,

    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    width: u32,
    height: u32,
    scale_factor: f64,

    modifiers: ModifiersState,
    scroll_y: f32,
    scroll_x: f32,
    mouse_pos: (f32, f32),
    dragging: bool,
    last_click_time: Instant,
    last_click_pos: (f32, f32),
    click_streak: u8,

    last_edit_time: Option<Instant>,
    status_time: Option<Instant>,
    saved_tick_until: Option<Instant>,
    focused: bool,
    last_unfocused: Option<Instant>,
    finalized: bool,
    reopen_reply: Option<std::sync::mpsc::Sender<ReopenReply>>,
}

impl ScratchApp {
    fn new(mut launch: AppLaunch, proxy: EventLoopProxy<AppEvent>) -> Self {
        let wants_system_fonts = launch.config.editor.load_system_fonts
            || launch
                .config
                .editor
                .font_family
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());

        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(BUNDLED_FONT_REGULAR.to_vec());
        db.load_font_data(BUNDLED_FONT_BOLD.to_vec());
        db.set_monospace_family("Fira Mono");
        if wants_system_fonts {
            db.load_system_fonts();
        }
        let locale = detect_locale();
        let mut font_system = FontSystem::new_with_locale_and_db(locale, db);
        launch.profiler.mark("font_system_ready");

        let theme = launch.config.resolve_theme();
        let font_px = launch.config.editor.font_size.max(8.0);
        let line_px = (font_px * launch.config.editor.line_height.max(1.0)).round();
        let text_buffer = Buffer::new(&mut font_system, Metrics::new(font_px, line_px));

        if let Some(warn) = launch.startup_warning.take() {
            launch.editor.set_status(warn);
        }

        let has_status = launch.editor.status_message.is_some();

        Self {
            config: launch.config,
            config_path: launch.config_path,
            theme,
            document: launch.document,
            editor: launch.editor,
            suspended_scratch: None,
            keymap: launch.keymap,
            clipboard: SystemClipboard::new(),
            _guard: launch.guard,
            _proxy: proxy,
            profiler: launch.profiler,
            first_frame_done: false,
            font_system,
            system_fonts_loaded: wants_system_fonts,
            swash_cache: SwashCache::new(),
            text_buffer,
            cached_revision: u64::MAX,
            cached_layout_width: -1,
            cached_wrap: true,
            cached_theme_rev: u64::MAX,
            theme_rev: 0,
            window: None,
            surface: None,
            width: 0,
            height: 0,
            scale_factor: 1.0,
            modifiers: ModifiersState::empty(),
            scroll_y: 0.0,
            scroll_x: 0.0,
            mouse_pos: (0.0, 0.0),
            dragging: false,
            last_click_time: Instant::now() - Duration::from_secs(10),
            last_click_pos: (0.0, 0.0),
            click_streak: 0,
            last_edit_time: None,
            status_time: if has_status {
                Some(Instant::now())
            } else {
                None
            },
            saved_tick_until: None,
            focused: false,
            last_unfocused: None,
            finalized: false,
            reopen_reply: None,
        }
    }

    fn font_family_name(&self) -> &str {
        self.config
            .editor
            .font_family
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Fira Mono")
    }

    fn font_px(&self) -> f32 {
        (self.config.editor.font_size.max(8.0) * self.scale_factor as f32).round()
    }

    fn line_px(&self) -> f32 {
        (self.font_px() * self.config.editor.line_height.max(1.0)).round()
    }

    fn pad_x(&self) -> f32 {
        (self.config.window.padding_x as f32 * self.scale_factor as f32).round()
    }

    fn pad_y(&self) -> f32 {
        (self.config.window.padding_y as f32 * self.scale_factor as f32).round()
    }

    fn status_bar_height(&self) -> f32 {
        if self.config.editor.status_bar
            || matches!(self.editor.mode, EditorMode::Find | EditorMode::Command)
        {
            (self.line_px() + 8.0 * self.scale_factor as f32).round()
        } else {
            0.0
        }
    }

    fn gutter_width(&self) -> f32 {
        if !self.config.editor.line_numbers {
            return 0.0;
        }
        let digits = self.editor.lines.len().max(10).to_string().len().max(2);
        let char_w = self.font_px() * 0.62;
        ((digits as f32 + 2.0) * char_w).round()
    }

    fn text_origin_x(&self) -> f32 {
        self.pad_x() + self.gutter_width()
    }

    fn text_origin_y(&self) -> f32 {
        self.pad_y()
    }

    fn viewport_text_height(&self) -> f32 {
        (self.height as f32 - self.status_bar_height() - self.pad_y() * 2.0).max(self.line_px())
    }

    fn viewport_text_width(&self) -> f32 {
        let scrollbar_reserve = (10.0 * self.scale_factor as f32).round();
        (self.width as f32 - self.text_origin_x() - self.pad_x() - scrollbar_reserve).max(60.0)
    }

    fn visible_rows(&self) -> usize {
        (self.viewport_text_height() / self.line_px()).floor().max(1.0) as usize
    }

    fn rebuild_text_buffer_if_needed(&mut self) {
        let layout_w = if self.config.editor.soft_wrap {
            self.viewport_text_width().round() as i32
        } else {
            0
        };

        if self.cached_revision == self.editor.revision
            && self.cached_layout_width == layout_w
            && self.cached_wrap == self.config.editor.soft_wrap
            && self.cached_theme_rev == self.theme_rev
        {
            return;
        }

        let family_name = self.font_family_name().to_string();
        let font_px = self.font_px();
        let line_px = self.line_px();
        let wrap_w = if self.config.editor.soft_wrap {
            Some(self.viewport_text_width())
        } else {
            None
        };
        populate_text_buffer(
            &mut self.text_buffer,
            &mut self.font_system,
            &self.editor.lines,
            &family_name,
            font_px,
            line_px,
            wrap_w,
            &self.theme,
            self.document.is_raw,
        );

        self.cached_revision = self.editor.revision;
        self.cached_layout_width = layout_w;
        self.cached_wrap = self.config.editor.soft_wrap;
        self.cached_theme_rev = self.theme_rev;
    }

    fn content_height(&self) -> f32 {
        self.text_buffer
            .layout_runs()
            .last()
            .map(|r| r.line_top + r.line_height)
            .unwrap_or_else(|| self.line_px())
    }

    fn clamp_scroll(&mut self) {
        let max_y = (self.content_height() - self.viewport_text_height()).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        if self.config.editor.soft_wrap {
            self.scroll_x = 0.0;
        } else if self.scroll_x < 0.0 {
            self.scroll_x = 0.0;
        }
    }

    fn cursor_visual_pos(&self, target: Cursor) -> (f32, f32, f32) {
        let mut fallback = None;
        for run in self.text_buffer.layout_runs() {
            if run.line_i != target.line {
                continue;
            }
            // Empty visual run on this line
            if run.glyphs.is_empty() {
                return (0.0, run.line_top, run.line_height);
            }
            let first_start = run.glyphs.first().map(|g| g.start).unwrap_or(0);
            let last_end = run.glyphs.last().map(|g| g.end).unwrap_or(0);

            if target.col < first_start {
                return (0.0, run.line_top, run.line_height);
            }
            for glyph in run.glyphs {
                if target.col <= glyph.start {
                    return (glyph.x, run.line_top, run.line_height);
                }
                if target.col < glyph.end {
                    return (glyph.x, run.line_top, run.line_height);
                }
            }
            let end_x = run.glyphs.last().map(|g| g.x + g.w).unwrap_or(0.0);
            fallback = Some((end_x, run.line_top, run.line_height));
            if target.col <= last_end {
                return (end_x, run.line_top, run.line_height);
            }
        }
        fallback.unwrap_or((0.0, target.line as f32 * self.line_px(), self.line_px()))
    }

    fn ensure_cursor_visible(&mut self) {
        self.rebuild_text_buffer_if_needed();
        let (cx, cy, ch) = self.cursor_visual_pos(self.editor.cursor);
        let vh = self.viewport_text_height();
        let margin_y = self.line_px() * 1.5;

        if cy < self.scroll_y + margin_y {
            self.scroll_y = (cy - margin_y).max(0.0);
        } else if cy + ch > self.scroll_y + vh - margin_y {
            self.scroll_y = (cy + ch - vh + margin_y).max(0.0);
        }

        if !self.config.editor.soft_wrap {
            let vw = self.viewport_text_width();
            let margin_x = self.font_px() * 3.0;
            if cx < self.scroll_x + margin_x {
                self.scroll_x = (cx - margin_x).max(0.0);
            } else if cx > self.scroll_x + vw - margin_x {
                self.scroll_x = (cx - vw + margin_x).max(0.0);
            }
        }
        self.clamp_scroll();
    }

    fn hit_test_cursor(&self, px: f32, py: f32) -> Cursor {
        let local_x = (px - self.text_origin_x() + self.scroll_x).max(0.0);
        let local_y = (py - self.text_origin_y() + self.scroll_y).max(0.0);

        if let Some(c) = self.text_buffer.hit(local_x, local_y) {
            let line = c.line.min(self.editor.lines.len().saturating_sub(1));
            let col = crate::editor::clamp_char_boundary(&self.editor.lines[line], c.index);
            return Cursor { line, col };
        }

        // Fallback: closest visual run vertically
        let mut best_line = self.editor.lines.len().saturating_sub(1);
        let mut best_col = self.editor.lines[best_line].len();
        for run in self.text_buffer.layout_runs() {
            if local_y >= run.line_top && local_y <= run.line_top + run.line_height {
                best_line = run.line_i.min(self.editor.lines.len().saturating_sub(1));
                best_col = self.editor.lines[best_line].len();
                for glyph in run.glyphs {
                    if local_x < glyph.x + glyph.w * 0.5 {
                        best_col = glyph.start;
                        break;
                    }
                    best_col = glyph.end;
                }
                break;
            }
        }
        Cursor {
            line: best_line,
            col: crate::editor::clamp_char_boundary(&self.editor.lines[best_line], best_col),
        }
    }

    fn handle_effects(&mut self, effects: Vec<ActionEffect>, event_loop: &ActiveEventLoop) {
        for effect in effects {
            match effect {
                ActionEffect::None => {}
                ActionEffect::CopyToClipboard(text) => {
                    self.clipboard.set_text(&text);
                }
                ActionEffect::RequestPaste => {
                    match self
                        .clipboard
                        .paste(&self.document.path, &self.config.images)
                    {
                        Ok(PasteContent::Text(text)) => {
                            self.editor.insert_str(&text);
                            self.on_buffer_edited();
                        }
                        Ok(PasteContent::ImageMarkdown { markdown, rel_path }) => {
                            self.editor.insert_str(&markdown);
                            self.on_buffer_edited();
                            self.set_timed_status(format!("Saved image -> {rel_path}"));
                        }
                        Err(err) => {
                            // Fall back to internal kill-ring if system clipboard is unavailable.
                            if let Some(kill) = self.editor.last_kill().map(str::to_string) {
                                self.editor.insert_str(&kill);
                                self.on_buffer_edited();
                                self.set_timed_status("Pasted from kill-ring");
                            } else {
                                self.set_timed_status(err);
                            }
                        }
                    }
                }
                ActionEffect::RequestSave => {
                    match self.document.save_lines(&self.editor.lines) {
                        Ok(()) => {
                            self.editor.dirty = false;
                            self.last_edit_time = None;
                            self.saved_tick_until =
                                Some(Instant::now() + Duration::from_millis(400));
                            if self.is_editing_config() {
                                if let Some(warn) = self.reload_config_from_disk() {
                                    self.set_timed_status(warn);
                                } else {
                                    self.set_timed_status("Saved & reloaded config");
                                }
                            } else {
                                self.set_timed_status("Saved");
                            }
                        }
                        Err(e) => self.set_timed_status(format!("Save error: {e}")),
                    }
                }
                ActionEffect::RequestQuit => {
                    self.finalize_once(false);
                    event_loop.exit();
                }
                ActionEffect::ToggleLineNumbers => {
                    self.config.editor.line_numbers = !self.config.editor.line_numbers;
                    self.cached_layout_width = -1;
                    let state = if self.config.editor.line_numbers {
                        "on"
                    } else {
                        "off"
                    };
                    self.set_timed_status(format!("Line numbers: {state}"));
                }
                ActionEffect::ToggleWordWrap => {
                    self.config.editor.soft_wrap = !self.config.editor.soft_wrap;
                    let state = if self.config.editor.soft_wrap {
                        "on"
                    } else {
                        "off"
                    };
                    self.set_timed_status(format!("Word wrap: {state}"));
                }
                ActionEffect::ToggleTheme => {
                    self.config.theme.preset = self.config.theme.preset.toggle_polarity();
                    self.theme = self.config.resolve_theme();
                    self.theme_rev = self.theme_rev.wrapping_add(1);
                    self.set_timed_status(format!(
                        "Theme: {}",
                        self.config.theme.preset.canonical_name()
                    ));
                }
                ActionEffect::CycleTheme(delta) => {
                    self.config.theme.preset = self.config.theme.preset.step(delta);
                    self.theme = self.config.resolve_theme();
                    self.theme_rev = self.theme_rev.wrapping_add(1);
                    self.set_timed_status(format!(
                        "Theme: {}",
                        self.config.theme.preset.canonical_name()
                    ));
                }
                ActionEffect::SetThemePreset(preset) => {
                    self.config.theme.preset = preset;
                    self.theme = self.config.resolve_theme();
                    self.theme_rev = self.theme_rev.wrapping_add(1);
                    self.set_timed_status(format!("Theme: {}", preset.canonical_name()));
                }
                ActionEffect::SetKeybindPreset(preset) => {
                    self.apply_keybind_preset(preset);
                }
                ActionEffect::CycleKeybindPreset(delta) => {
                    let next = self.keymap.preset().step(delta);
                    self.apply_keybind_preset(next);
                }
                ActionEffect::ReloadConfig => {
                    if let Some(w) = self.reload_config_from_disk() {
                        self.set_timed_status(w);
                    } else {
                        self.set_timed_status("Config reloaded");
                    }
                }
                ActionEffect::InitConfig => {
                    let path = self.active_config_path();
                    if path.exists() {
                        self.set_timed_status(format!("Config exists: {}", path.display()));
                    } else {
                        if let Some(p) = path.parent() {
                            let _ = std::fs::create_dir_all(p);
                        }
                        match std::fs::write(&path, Config::starter_template()) {
                            Ok(()) => {
                                self.set_timed_status(format!("Wrote {}", path.display()));
                            }
                            Err(e) => self.set_timed_status(format!("Init config error: {e}")),
                        }
                    }
                }
                ActionEffect::OpenConfig => {
                    self.toggle_open_config();
                }
            }
        }
    }

    fn is_editing_config(&self) -> bool {
        self.suspended_scratch.is_some()
    }

    fn active_config_path(&self) -> PathBuf {
        self.config_path.clone().unwrap_or_else(default_config_path)
    }

    fn apply_keybind_preset(&mut self, preset: KeybindPreset) {
        self.config.editor.keybind_preset = preset;
        // Clear any `[keybindings] preset = ...` entry in memory so runtime switching takes effect.
        self.config
            .keybindings
            .retain(|k, _| !k.eq_ignore_ascii_case("preset"));
        let (new_km, _) = KeyMap::from_preset_and_overrides(preset, &self.config.keybindings);
        self.keymap = new_km;
        self.set_timed_status(format!("Keymap: {}", preset.canonical_name()));
    }

    fn reload_config_from_disk(&mut self) -> Option<String> {
        let (new_cfg, warn) = Config::load(self.config_path.as_deref());
        let (new_km, km_warns) =
            KeyMap::from_preset_and_overrides(new_cfg.editor.keybind_preset, &new_cfg.keybindings);
        self.config = new_cfg;
        let wants_system_fonts = self.config.editor.load_system_fonts
            || self
                .config
                .editor
                .font_family
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
        if wants_system_fonts && !self.system_fonts_loaded {
            self.font_system.db_mut().load_system_fonts();
            self.system_fonts_loaded = true;
        }
        self.theme = self.config.resolve_theme();
        self.keymap = new_km;
        let tab_width = self.config.editor.tab_width.max(1);
        self.editor.tab_width = tab_width;
        if !self.is_editing_config() {
            self.editor.comment_format = self.config.editor.comment_format.clone();
        }
        if let Some(prev) = &mut self.suspended_scratch {
            prev.editor.tab_width = tab_width;
            prev.editor.comment_format = self.config.editor.comment_format.clone();
        }
        self.theme_rev = self.theme_rev.wrapping_add(1);
        self.cached_layout_width = -1;
        warn.or_else(|| km_warns.into_iter().next())
    }

    fn toggle_open_config(&mut self) {
        if let Some(mut prev) = self.suspended_scratch.take() {
            // Returning from config.toml -> save if edited, reload, restore scratch session.
            let mut msg = "Returned to notes".to_string();
            if self.editor.dirty {
                match self.document.save_lines(&self.editor.lines) {
                    Ok(()) => {
                        if let Some(warn) = self.reload_config_from_disk() {
                            msg = warn;
                        } else {
                            msg = "Saved config & returned to notes".to_string();
                        }
                    }
                    Err(e) => {
                        msg = format!("Config save error: {e}");
                    }
                }
            }
            prev.editor.tab_width = self.config.editor.tab_width.max(1);
            prev.editor.comment_format = self.config.editor.comment_format.clone();
            self.document = prev.document;
            self.editor = prev.editor;
            self.scroll_y = prev.scroll_y;
            self.scroll_x = prev.scroll_x;
            self.last_edit_time = None;
            self.cached_revision = u64::MAX;
            self.cached_layout_width = -1;
            self.set_timed_status(msg);
            self.ensure_cursor_visible();
            return;
        }

        // Opening config.toml in-app
        let path = self.active_config_path();
        if !path.exists() {
            if let Some(parent) = path.parent()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                self.set_timed_status(format!("Config dir error: {e}"));
                return;
            }
            if let Err(e) = std::fs::write(&path, Config::starter_template()) {
                self.set_timed_status(format!("Init config error: {e}"));
                return;
            }
        }

        // Persist any dirty scratch edits before switching buffers
        if self.editor.dirty {
            if let Err(e) = self.document.save_lines(&self.editor.lines) {
                self.set_timed_status(format!("Save error: {e}"));
                return;
            }
            self.editor.dirty = false;
            self.last_edit_time = None;
        }

        let (cfg_doc, cfg_lines) = match ScratchDocument::open_raw(path) {
            Ok(res) => res,
            Err(e) => {
                self.set_timed_status(format!("Open config error: {e}"));
                return;
            }
        };

        let cfg_editor = Editor::new(
            cfg_lines,
            0,
            self.config.editor.tab_width,
            "# %s".to_string(),
        );
        let prev_doc = std::mem::replace(&mut self.document, cfg_doc);
        let prev_editor = std::mem::replace(&mut self.editor, cfg_editor);
        self.suspended_scratch = Some(SuspendedScratch {
            document: prev_doc,
            editor: prev_editor,
            scroll_y: self.scroll_y,
            scroll_x: self.scroll_x,
        });
        self.scroll_y = 0.0;
        self.scroll_x = 0.0;
        self.cached_revision = u64::MAX;
        self.cached_layout_width = -1;
        self.set_timed_status("Editing config.toml — Ctrl-s reloads, Ctrl-, returns");
        self.ensure_cursor_visible();
    }

    /// Returns true if this window is currently focused, or lost keyboard focus
    /// within the last 150ms (which happens on Wayland/GNOME when a global WM
    /// shortcut grabs the keyboard briefly right before spawning `agdelt --reopen`).
    fn is_effectively_focused(&self) -> bool {
        self.focused
            || self
                .last_unfocused
                .is_some_and(|t| t.elapsed() < Duration::from_millis(150))
    }

    fn set_timed_status(&mut self, msg: impl Into<String>) {
        self.editor.set_status(msg);
        self.status_time = Some(Instant::now());
    }

    fn on_buffer_edited(&mut self) {
        self.last_edit_time = Some(Instant::now());
        if !self.editor.find_query.is_empty() {
            self.editor.recompute_find_matches(false);
        }
    }

    /// Save atomically (and prune empty entry + write backup unless `preserve_for_reopen` is true).
    fn finalize_once(&mut self, preserve_for_reopen: bool) {
        if self.finalized {
            return;
        }
        self.finalized = true;

        if let Some(mut prev) = self.suspended_scratch.take() {
            if self.editor.dirty
                && let Err(e) = self.document.save_lines(&self.editor.lines)
            {
                eprintln!("agdelt: failed to save config on exit: {e}");
            }
            if preserve_for_reopen {
                if let Err(e) = prev.document.save_lines(&prev.editor.lines) {
                    eprintln!("agdelt: failed to save on reopen: {e}");
                }
                if let Some(tx) = self.reopen_reply.take() {
                    let _ = tx.send(ReopenReply::ClosingAt(
                        prev.editor.cursor.line,
                        prev.editor.cursor.col,
                    ));
                }
            } else {
                match prev
                    .document
                    .finalize_with_backup(&prev.editor.lines, &self.config.backups)
                {
                    Ok((_, Some(warn))) => eprintln!("agdelt: {warn}"),
                    Ok((_, None)) => {}
                    Err(e) => eprintln!("agdelt: failed to save on exit: {e}"),
                }
            }
            return;
        }

        if preserve_for_reopen {
            if let Err(e) = self.document.save_lines(&self.editor.lines) {
                eprintln!("agdelt: failed to save on reopen: {e}");
            }
            if let Some(tx) = self.reopen_reply.take() {
                let _ = tx.send(ReopenReply::ClosingAt(
                    self.editor.cursor.line,
                    self.editor.cursor.col,
                ));
            }
        } else {
            match self
                .document
                .finalize_with_backup(&self.editor.lines, &self.config.backups)
            {
                Ok((_, Some(warn))) => eprintln!("agdelt: {warn}"),
                Ok((_, None)) => {}
                Err(e) => eprintln!("agdelt: failed to save on exit: {e}"),
            }
        }
    }

    fn handle_key_event(&mut self, event: KeyEvent, event_loop: &ActiveEventLoop) {
        if event.state != ElementState::Pressed {
            return;
        }

        let stroke = winit_to_keystroke(&event, self.modifiers);

        // Mode-specific handling (Help / Find / Command)
        match self.editor.mode {
            EditorMode::Help => {
                if let Some(ks) = &stroke {
                    let bound_close = self.keymap.lookup(ks).is_some_and(|acts| {
                        acts.iter()
                            .any(|a| matches!(a, Action::Help | Action::Escape))
                    });
                    if bound_close
                        || ks.key == Key::Escape
                        || ks.key == Key::Char('q')
                        || (ks.mods.ctrl && matches!(ks.key, Key::Char('g') | Key::Char('h')))
                        || ks.key == Key::F(1)
                    {
                        self.editor.mode = EditorMode::Normal;
                    }
                }
                return;
            }
            EditorMode::Find => {
                self.handle_find_key(&event, stroke.as_ref());
                return;
            }
            EditorMode::Command => {
                let eff = self.handle_command_key(&event, stroke.as_ref());
                if eff != ActionEffect::None {
                    self.handle_effects(vec![eff], event_loop);
                }
                return;
            }
            EditorMode::Normal => {}
        }

        let rev_before = self.editor.revision;

        // 1. Check keymap first
        if let Some(ks) = &stroke
            && let Some(actions) = self.keymap.lookup(ks)
        {
            let actions = actions.to_vec();
            let page_rows = self.visible_rows().saturating_sub(2).max(1);
            let effects = self.editor.perform_chain(&actions, page_rows);
            if self.editor.status_message.is_some() {
                self.status_time = Some(Instant::now());
            }
            if self.editor.revision != rev_before {
                self.on_buffer_edited();
            }
            self.handle_effects(effects, event_loop);
            self.ensure_cursor_visible();
            return;
        }

        // 2. Plain printable text input (when no Ctrl/Alt/Super held)
        if !self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && !self.modifiers.super_key()
            && let Some(text) = &event.text
        {
            let filtered: String = text
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            if !filtered.is_empty() {
                self.editor.insert_str(&filtered);
                self.on_buffer_edited();
                self.ensure_cursor_visible();
            }
        }
    }

    fn handle_find_key(&mut self, event: &KeyEvent, stroke: Option<&KeyStroke>) {
        if let Some(ks) = stroke {
            if ks.key == Key::Escape || (ks.mods.ctrl && ks.key == Key::Char('g')) {
                self.editor.mode = EditorMode::Normal;
                return;
            }
            if ks.key == Key::Enter {
                if ks.mods.shift {
                    self.editor.jump_find(-1);
                } else {
                    self.editor.jump_find(1);
                }
                self.ensure_cursor_visible();
                return;
            }
            if ks.key == Key::F(3) {
                self.editor.jump_find(if ks.mods.shift { -1 } else { 1 });
                self.ensure_cursor_visible();
                return;
            }
            if ks.key == Key::Backspace {
                self.editor.find_query.pop();
                self.editor.recompute_find_matches(true);
                self.ensure_cursor_visible();
                return;
            }
            if ks.mods.ctrl && ks.key == Key::Char('u') {
                self.editor.find_query.clear();
                self.editor.recompute_find_matches(false);
                return;
            }
        }
        if !self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && let Some(text) = &event.text
        {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                self.editor.find_query.push_str(&filtered);
                self.editor.recompute_find_matches(true);
                self.ensure_cursor_visible();
            }
        }
    }

    fn handle_command_key(&mut self, event: &KeyEvent, stroke: Option<&KeyStroke>) -> ActionEffect {
        if let Some(ks) = stroke {
            if ks.key == Key::Escape || (ks.mods.ctrl && ks.key == Key::Char('g')) {
                self.editor.mode = EditorMode::Normal;
                self.editor.command_input.clear();
                return ActionEffect::None;
            }
            if ks.key == Key::Enter {
                let eff = self.editor.execute_command();
                if self.editor.status_message.is_some() {
                    self.status_time = Some(Instant::now());
                }
                self.ensure_cursor_visible();
                return eff;
            }
            if ks.key == Key::Backspace {
                self.editor.command_input.pop();
                return ActionEffect::None;
            }
            if ks.mods.ctrl && ks.key == Key::Char('u') {
                self.editor.command_input.clear();
                return ActionEffect::None;
            }
        }
        if !self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && let Some(text) = &event.text
        {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                self.editor.command_input.push_str(&filtered);
            }
        }
        ActionEffect::None
    }

    fn request_redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn render(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        self.rebuild_text_buffer_if_needed();
        self.clamp_scroll();

        let width = self.width as usize;
        let height = self.height as usize;

        let text_origin_x = self.text_origin_x();
        let text_origin_y = self.text_origin_y();
        let status_h = self.status_bar_height();
        let editor_bottom = (self.height as f32 - status_h).max(0.0);
        let scroll_x = self.scroll_x;
        let scroll_y = self.scroll_y;
        let theme = self.theme;
        let cursor = self.editor.cursor;
        let selection = self.editor.selection_range();
        let mark_mode = self.editor.mark_mode;
        let show_line_numbers = self.config.editor.line_numbers;
        let pad_x = self.pad_x();
        let pad_y = self.pad_y();
        let gutter_w = self.gutter_width();
        let font_px = self.font_px();
        let line_px = self.line_px();
        let scale = self.scale_factor as f32;
        let family_name = self.font_family_name().to_string();

        // Precompute visual rectangles we need to draw before borrowing surface buffer.
        let (cursor_x, cursor_y, cursor_h) = self.cursor_visual_pos(cursor);
        let content_h = self.content_height();
        let viewport_h = self.viewport_text_height();

        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };

        // 1. Clear background
        buffer.fill(theme.background.to_u32());

        // 2. Highlight active line(s), find matches, and selection/mark region
        for run in self.text_buffer.layout_runs() {
            let screen_top = text_origin_y + run.line_top - scroll_y;
            let screen_bot = screen_top + run.line_height;
            if screen_bot < 0.0 || screen_top > editor_bottom {
                continue;
            }

            // Subtle active line highlight
            if run.line_i == cursor.line && selection.is_none() {
                fill_rect(
                    &mut buffer,
                    width,
                    height,
                    0,
                    screen_top.round() as i32,
                    width as i32,
                    run.line_height.round() as i32,
                    theme.active_line,
                    0,
                    editor_bottom as i32,
                );
            }

            // Find match highlights on this run
            if !self.editor.find_matches.is_empty() {
                for (m_idx, &(m_line, m_start, m_end)) in self.editor.find_matches.iter().enumerate()
                {
                    if m_line != run.line_i {
                        continue;
                    }
                    if let Some((rx1, rx2)) = byte_span_x_range(&run, m_start, m_end, false) {
                        let color = if self.editor.find_current == Some(m_idx) {
                            theme.find_active
                        } else {
                            theme.find_match
                        };
                        fill_rect(
                            &mut buffer,
                            width,
                            height,
                            (text_origin_x + rx1 - scroll_x).round() as i32,
                            screen_top.round() as i32,
                            (rx2 - rx1).round().max(2.0) as i32,
                            run.line_height.round() as i32,
                            color,
                            0,
                            editor_bottom as i32,
                        );
                    }
                }
            }

            // Selection / Emacs mark highlight on this run
            if let Some((sel_start, sel_end)) = selection
                && run.line_i >= sel_start.line
                && run.line_i <= sel_end.line
            {
                let b_start = if run.line_i == sel_start.line {
                    sel_start.col
                } else {
                    0
                };
                let b_end = if run.line_i == sel_end.line {
                    sel_end.col
                } else {
                    usize::MAX
                };
                let extends_past_eol = run.line_i < sel_end.line;
                if let Some((rx1, rx2)) =
                    byte_span_x_range(&run, b_start, b_end, extends_past_eol)
                {
                    let extra = if extends_past_eol {
                        font_px * 0.55
                    } else {
                        0.0
                    };
                    fill_rect(
                        &mut buffer,
                        width,
                        height,
                        (text_origin_x + rx1 - scroll_x).round() as i32,
                        screen_top.round() as i32,
                        (rx2 - rx1 + extra).round().max(4.0) as i32,
                        run.line_height.round() as i32,
                        theme.selection,
                        0,
                        editor_bottom as i32,
                    );
                }
            }
        }

        // 3. Draw text glyphs + optional line numbers
        let mut last_numbered_line: Option<usize> = None;
        for run in self.text_buffer.layout_runs() {
            let screen_top = text_origin_y + run.line_top - scroll_y;
            let screen_bot = screen_top + run.line_height;
            if screen_bot < 0.0 || screen_top > editor_bottom {
                continue;
            }

            if show_line_numbers && last_numbered_line != Some(run.line_i) {
                last_numbered_line = Some(run.line_i);
                let num_str = format!("{}", run.line_i + 1);
                let num_color = if run.line_i == cursor.line {
                    theme.status_accent
                } else {
                    theme.gutter_fg
                };
                draw_single_line_text(
                    &mut buffer,
                    width,
                    height,
                    &mut self.font_system,
                    &mut self.swash_cache,
                    &num_str,
                    &family_name,
                    font_px * 0.88,
                    line_px,
                    pad_x,
                    screen_top,
                    gutter_w - font_px * 0.6,
                    num_color,
                    false,
                    true,
                    0,
                    editor_bottom as i32,
                );
            }

            for glyph in run.glyphs {
                let physical = glyph.physical(
                    (text_origin_x - scroll_x, text_origin_y + run.line_y - scroll_y),
                    1.0,
                );
                let glyph_color = glyph
                    .color_opt
                    .map(|c| Rgb::new(c.r(), c.g(), c.b()))
                    .unwrap_or(theme.foreground);

                self.swash_cache.with_pixels(
                    &mut self.font_system,
                    physical.cache_key,
                    rgb_to_ct(glyph_color),
                    |gx, gy, color| {
                        let a = color.a();
                        if a == 0 {
                            return;
                        }
                        let px = physical.x + gx;
                        let py = physical.y + gy;
                        if px >= (text_origin_x - 2.0) as i32
                            && px < width as i32
                            && py >= 0
                            && py < editor_bottom as i32
                        {
                            let idx = py as usize * width + px as usize;
                            let bg = u32_to_rgb(buffer[idx]);
                            let fg = Rgb::new(color.r(), color.g(), color.b());
                            buffer[idx] = bg.blend(fg, a).to_u32();
                        }
                    },
                );
            }
        }

        // 4. Draw cursor (thicker warm accent bar when Emacs MARK mode is active!)
        if self.editor.mode == EditorMode::Normal {
            let cx = (text_origin_x + cursor_x - scroll_x).round() as i32;
            let cy = (text_origin_y + cursor_y - scroll_y).round() as i32;
            let cw = if mark_mode {
                (3.0 * scale).round().max(3.0) as i32
            } else {
                (2.0 * scale).round().max(2.0) as i32
            };
            let c_color = if mark_mode {
                theme.mark_cursor
            } else {
                theme.cursor
            };
            fill_rect(
                &mut buffer,
                width,
                height,
                cx,
                cy + 1,
                cw,
                (cursor_h.round() as i32 - 2).max(4),
                c_color,
                0,
                editor_bottom as i32,
            );
        }

        // 5. Subtle scrollbar when document overflows viewport
        if content_h > viewport_h + 1.0 {
            let track_h = editor_bottom - pad_y;
            let thumb_h = ((viewport_h / content_h) * track_h).clamp(24.0 * scale, track_h);
            let max_scroll = (content_h - viewport_h).max(1.0);
            let thumb_y = pad_y * 0.5 + (scroll_y / max_scroll) * (track_h - thumb_h);
            let sb_w = (4.0 * scale).round().max(3.0) as i32;
            fill_rect(
                &mut buffer,
                width,
                height,
                width as i32 - sb_w - (4.0 * scale).round() as i32,
                thumb_y.round() as i32,
                sb_w,
                thumb_h.round() as i32,
                theme.scrollbar,
                0,
                editor_bottom as i32,
            );
        }

        // 6. Ultra-minimal 1-line bottom status bar (doubles as Find / Command bar)
        if status_h > 0.0 {
            let bar_y = editor_bottom.round() as i32;
            let bar_h = height as i32 - bar_y;
            fill_rect(
                &mut buffer,
                width,
                height,
                0,
                bar_y,
                width as i32,
                bar_h,
                theme.status_bg,
                0,
                height as i32,
            );
            // Hairline top border
            fill_rect(
                &mut buffer,
                width,
                height,
                0,
                bar_y,
                width as i32,
                1,
                theme.rule,
                0,
                height as i32,
            );

            let status_font = (font_px * 0.88).max(10.0);
            let text_y = bar_y as f32 + (bar_h as f32 - line_px) * 0.5;
            let left_x = pad_x;

            match self.editor.mode {
                EditorMode::Find => {
                    let count_str = if self.editor.find_query.is_empty() {
                        String::new()
                    } else if self.editor.find_matches.is_empty() {
                        "  (no matches)".to_string()
                    } else {
                        let cur = self.editor.find_current.map(|i| i + 1).unwrap_or(0);
                        format!("  ({cur}/{})", self.editor.find_matches.len())
                    };
                    let prompt = format!("Find: {}█{}", self.editor.find_query, count_str);
                    draw_single_line_text(
                        &mut buffer,
                        width,
                        height,
                        &mut self.font_system,
                        &mut self.swash_cache,
                        &prompt,
                        &family_name,
                        status_font,
                        line_px,
                        left_x,
                        text_y,
                        width as f32 - left_x * 2.0,
                        theme.status_accent,
                        false,
                        false,
                        bar_y,
                        height as i32,
                    );
                }
                EditorMode::Command => {
                    let prompt = format!("M-x {}█", self.editor.command_input);
                    draw_single_line_text(
                        &mut buffer,
                        width,
                        height,
                        &mut self.font_system,
                        &mut self.swash_cache,
                        &prompt,
                        &family_name,
                        status_font,
                        line_px,
                        left_x,
                        text_y,
                        width as f32 - left_x * 2.0,
                        theme.status_accent,
                        false,
                        false,
                        bar_y,
                        height as i32,
                    );
                }
                EditorMode::Normal | EditorMode::Help => {
                    let fname = self
                        .document
                        .path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("00-scratch.md");
                    let dirty_dot = if self.editor.dirty { " •" } else { "" };
                    let mark_badge = if mark_mode { "  [MARK]" } else { "" };
                    let status_note = self
                        .editor
                        .status_message
                        .as_deref()
                        .map(|m| format!("  —  {m}"))
                        .unwrap_or_default();

                    let show_saved_tick = self
                        .saved_tick_until
                        .is_some_and(|until| Instant::now() < until);
                    let label_x = if show_saved_tick {
                        let tick_size = (status_font * 0.78).round().max(8.0);
                        let tick_y = bar_y as f32 + (bar_h as f32 - tick_size) * 0.5;
                        draw_saved_tick(
                            &mut buffer,
                            width,
                            height,
                            left_x,
                            tick_y,
                            tick_size,
                            theme.saved_tick,
                            bar_y,
                            height as i32,
                        );
                        left_x + tick_size + (6.0 * scale).round()
                    } else {
                        left_x
                    };

                    let left_label = format!("{fname}{dirty_dot}{mark_badge}{status_note}");
                    let left_color = if mark_mode {
                        theme.mark_cursor
                    } else {
                        theme.status_fg
                    };
                    draw_single_line_text(
                        &mut buffer,
                        width,
                        height,
                        &mut self.font_system,
                        &mut self.swash_cache,
                        &left_label,
                        &family_name,
                        status_font,
                        line_px,
                        label_x,
                        text_y,
                        (width as f32 * 0.72).max(100.0),
                        left_color,
                        false,
                        false,
                        bar_y,
                        height as i32,
                    );

                    let col_chars = self.editor.lines[cursor.line][..cursor.col].chars().count() + 1;
                    let help_hint = self.keymap.help_key_hint();
                    let right_label = format!(
                        "Ln {}, Col {}  |  {help_hint} help",
                        cursor.line + 1,
                        col_chars
                    );
                    draw_single_line_text(
                        &mut buffer,
                        width,
                        height,
                        &mut self.font_system,
                        &mut self.swash_cache,
                        &right_label,
                        &family_name,
                        status_font,
                        line_px,
                        width as f32 * 0.5,
                        text_y,
                        width as f32 * 0.5 - pad_x,
                        theme.gutter_fg,
                        false,
                        true,
                        bar_y,
                        height as i32,
                    );
                }
            }
        }

        // 7. Quick Help overlay
        if self.editor.mode == EditorMode::Help {
            draw_help_overlay(
                &mut buffer,
                width,
                height,
                &mut self.font_system,
                &mut self.swash_cache,
                &family_name,
                font_px,
                line_px,
                scale,
                &theme,
                self.keymap.preset(),
                self.keymap.help_entries(),
            );
        }

        let _ = buffer.present();
        if !self.first_frame_done {
            self.first_frame_done = true;
            self.profiler.mark("first_frame_presented");
            self.profiler.report_once();
        }
    }
}

impl ApplicationHandler<AppEvent> for ScratchApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        // Size window from configured cols x rows (matching the original 120x26 terminal feel).
        let est_char_w = self.config.editor.font_size * 0.61;
        let est_line_h = self.config.editor.font_size * self.config.editor.line_height;
        let logical_w = (self.config.window.cols as f64 * est_char_w as f64
            + self.config.window.padding_x as f64 * 2.0
            + 12.0)
            .clamp(360.0, 2400.0);
        let logical_h = (self.config.window.rows as f64 * est_line_h as f64
            + self.config.window.padding_y as f64 * 2.0
            + est_line_h as f64
            + 10.0)
            .clamp(220.0, 1600.0);

        #[allow(unused_mut)]
        let mut attrs = WindowAttributes::default()
            .with_title(self.config.window.title.clone())
            .with_inner_size(LogicalSize::new(logical_w, logical_h))
            .with_decorations(self.config.window.decorations);

        #[cfg(target_os = "linux")]
        {
            let app_id = self.config.window.app_id.clone();
            attrs = WindowAttributesExtWayland::with_name(attrs, app_id.clone(), app_id.clone());
            attrs = WindowAttributesExtX11::with_name(attrs, app_id.clone(), app_id);
            if let Some(token) = event_loop.read_token_from_env() {
                attrs = attrs.with_activation_token(token);
            }
        }

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("agdelt: failed to create window: {e}");
                event_loop.exit();
                return;
            }
        };
        self.profiler.mark("window_created");

        window.set_cursor(CursorIcon::Text);
        self.scale_factor = window.scale_factor();
        let size = window.inner_size();
        self.width = size.width;
        self.height = size.height;

        let context = match Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("agdelt: softbuffer context error: {e}");
                event_loop.exit();
                return;
            }
        };
        let mut surface = match Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("agdelt: softbuffer surface error: {e}");
                event_loop.exit();
                return;
            }
        };
        if let (Some(w), Some(h)) = (NonZeroU32::new(self.width), NonZeroU32::new(self.height)) {
            let _ = surface.resize(w, h);
        }
        self.profiler.mark("surface_created");

        window.focus_window();
        window.request_redraw();
        self.window = Some(window);
        self.surface = Some(surface);
        self.ensure_cursor_visible();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::SignalQuit => {
                self.finalize_once(false);
                event_loop.exit();
            }
            AppEvent::Ipc(cmd) => match cmd {
                IpcCommand::Focus { activation_token } => {
                    if let Some(tok) = activation_token {
                        unsafe {
                            std::env::set_var("XDG_ACTIVATION_TOKEN", tok);
                        }
                    }
                    if let Some(w) = &self.window {
                        w.set_minimized(false);
                        w.focus_window();
                        if !self.is_effectively_focused() {
                            // On Wayland, winit's `focus_window()` is a no-op; request
                            // compositor attention as the best non-destructive fallback.
                            w.request_user_attention(Some(UserAttentionType::Informational));
                        }
                        w.request_redraw();
                    }
                }
                IpcCommand::ToggleQuit => {
                    self.finalize_once(false);
                    event_loop.exit();
                }
                IpcCommand::ReopenRequest { reply_tx } => {
                    if self.is_effectively_focused() {
                        let _ = reply_tx.send(ReopenReply::AlreadyFocused);
                        return;
                    }
                    self.reopen_reply = Some(reply_tx);
                    self.finalize_once(true);
                    event_loop.exit();
                }
            },
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.finalize_once(false);
                event_loop.exit();
            }
            WindowEvent::Focused(is_focused) => {
                self.focused = is_focused;
                if is_focused {
                    self.last_unfocused = None;
                } else {
                    self.last_unfocused = Some(Instant::now());
                }
            }
            WindowEvent::Resized(new_size) => {
                self.width = new_size.width;
                self.height = new_size.height;
                if let (Some(surface), Some(w), Some(h)) = (
                    self.surface.as_mut(),
                    NonZeroU32::new(self.width),
                    NonZeroU32::new(self.height),
                ) {
                    let _ = surface.resize(w, h);
                }
                self.cached_layout_width = -1;
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale_factor = scale_factor;
                self.cached_layout_width = -1;
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                self.handle_key_event(event, event_loop);
                self.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse_pos = (position.x as f32, position.y as f32);
                if self.dragging && self.editor.mode == EditorMode::Normal {
                    let target = self.hit_test_cursor(self.mouse_pos.0, self.mouse_pos.1);
                    self.editor.set_cursor(target.line, target.col, true);
                    self.ensure_cursor_visible();
                    self.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left {
                    match state {
                        ElementState::Pressed => {
                            if self.editor.mode == EditorMode::Help {
                                self.editor.mode = EditorMode::Normal;
                                self.request_redraw();
                                return;
                            }
                            let now = Instant::now();
                            let dist = (self.mouse_pos.0 - self.last_click_pos.0).hypot(
                                self.mouse_pos.1 - self.last_click_pos.1,
                            );
                            if now.duration_since(self.last_click_time) < Duration::from_millis(400)
                                && dist < 8.0 * self.scale_factor as f32
                            {
                                self.click_streak = (self.click_streak % 3) + 1;
                            } else {
                                self.click_streak = 1;
                            }
                            self.last_click_time = now;
                            self.last_click_pos = self.mouse_pos;

                            let target = self.hit_test_cursor(self.mouse_pos.0, self.mouse_pos.1);
                            match self.click_streak {
                                2 => self.editor.select_word_at(target.line, target.col),
                                3 => self.editor.select_line_at(target.line),
                                _ => {
                                    let extend =
                                        self.modifiers.shift_key() || self.editor.mark_mode;
                                    self.editor.set_cursor(target.line, target.col, extend);
                                    self.dragging = true;
                                }
                            }
                            self.request_redraw();
                        }
                        ElementState::Released => {
                            self.dragging = false;
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * self.line_px() * 3.0,
                    MouseScrollDelta::PixelDelta(pos) => -pos.y as f32,
                };
                self.scroll_y += dy;
                self.clamp_scroll();
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                self.render();
                if self.first_frame_done && self.profiler.should_exit_after_first_frame() {
                    self.finalize_once(false);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut next_wakeup: Option<Instant> = None;

        // Debounced crash-safe autosave (only wakes up if dirty; disabled while editing config.toml)
        if !self.is_editing_config()
            && self.config.document.autosave_secs > 0
            && self.editor.dirty
            && let Some(last_edit) = self.last_edit_time
        {
            let due = last_edit + Duration::from_secs(self.config.document.autosave_secs);
            if now >= due {
                if let Err(e) = self.document.save_lines(&self.editor.lines) {
                    self.set_timed_status(format!("Autosave failed: {e}"));
                } else {
                    self.editor.dirty = false;
                    self.last_edit_time = None;
                    self.saved_tick_until = Some(now + Duration::from_millis(400));
                }
                self.request_redraw();
            } else {
                next_wakeup = Some(due);
            }
        }

        // Expire transient 400ms gold saved tick
        if let Some(until) = self.saved_tick_until {
            if now >= until {
                self.saved_tick_until = None;
                self.request_redraw();
            } else {
                next_wakeup = Some(match next_wakeup {
                    Some(prev) => prev.min(until),
                    None => until,
                });
            }
        }

        // Auto-clear transient status messages after 4 seconds
        if let Some(st) = self.status_time {
            let expire = st + Duration::from_secs(4);
            if now >= expire {
                self.editor.clear_status();
                self.status_time = None;
                self.request_redraw();
            } else {
                next_wakeup = Some(match next_wakeup {
                    Some(prev) => prev.min(expire),
                    None => expire,
                });
            }
        }

        match next_wakeup {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn winit_to_keystroke(event: &KeyEvent, mods: ModifiersState) -> Option<KeyStroke> {
    let m = Modifiers {
        ctrl: mods.control_key(),
        alt: mods.alt_key(),
        shift: mods.shift_key(),
        super_key: mods.super_key(),
    };

    // Prefer `key_without_modifiers` when Ctrl or Alt is held so Shift/Ctrl combos
    // (like `Ctrl-Shift-z`, `Ctrl-Space`, `Ctrl-/`, `Ctrl-_`) match cleanly.
    let raw_key = if m.ctrl || m.alt {
        event.key_without_modifiers()
    } else {
        event.logical_key.clone()
    };

    let key = match raw_key {
        WKey::Named(named) => match named {
            NamedKey::Enter => Key::Enter,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Tab => Key::Tab,
            NamedKey::Escape => Key::Escape,
            NamedKey::Space => Key::Space,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::F1 => Key::F(1),
            NamedKey::F2 => Key::F(2),
            NamedKey::F3 => Key::F(3),
            NamedKey::F4 => Key::F(4),
            NamedKey::F5 => Key::F(5),
            NamedKey::F6 => Key::F(6),
            NamedKey::F7 => Key::F(7),
            NamedKey::F8 => Key::F(8),
            NamedKey::F9 => Key::F(9),
            NamedKey::F10 => Key::F(10),
            NamedKey::F11 => Key::F(11),
            NamedKey::F12 => Key::F(12),
            _ => return None,
        },
        WKey::Character(s) => {
            if s == " " {
                Key::Space
            } else {
                let mut chars = s.chars();
                let c = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                // Handle Ctrl-Shift-- producing '_' on US keyboards
                if m.ctrl && c == '-' && m.shift {
                    return Some(KeyStroke::new(
                        Modifiers {
                            shift: false,
                            ..m
                        },
                        Key::Char('_'),
                    ));
                }
                Key::Char(c)
            }
        }
        _ => return None,
    };

    Some(KeyStroke::new(m, key))
}

fn byte_span_x_range(
    run: &cosmic_text::LayoutRun<'_>,
    start_byte: usize,
    end_byte: usize,
    include_empty_line: bool,
) -> Option<(f32, f32)> {
    if run.glyphs.is_empty() {
        return if include_empty_line && start_byte == 0 {
            Some((0.0, 0.0))
        } else {
            None
        };
    }
    let mut min_x: Option<f32> = None;
    let mut max_x: Option<f32> = None;
    for g in run.glyphs {
        if g.end <= start_byte || g.start >= end_byte {
            continue;
        }
        min_x = Some(min_x.map_or(g.x, |m| m.min(g.x)));
        max_x = Some(max_x.map_or(g.x + g.w, |m| m.max(g.x + g.w)));
    }
    match (min_x, max_x) {
        (Some(x1), Some(x2)) => Some((x1, x2)),
        _ => {
            if include_empty_line {
                let last_end = run.glyphs.last().map(|g| g.end).unwrap_or(0);
                if start_byte <= last_end {
                    let end_x = run.glyphs.last().map(|g| g.x + g.w).unwrap_or(0.0);
                    return Some((end_x, end_x));
                }
            }
            None
        }
    }
}

fn rgb_to_ct(c: Rgb) -> CtColor {
    CtColor::rgb(c.r, c.g, c.b)
}

fn u32_to_rgb(px: u32) -> Rgb {
    Rgb::new(((px >> 16) & 0xff) as u8, ((px >> 8) & 0xff) as u8, (px & 0xff) as u8)
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: Rgb,
    clip_top: i32,
    clip_bottom: i32,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let x0 = x.max(0) as usize;
    let y0 = y.max(clip_top).max(0) as usize;
    let x1 = (x + w).min(buf_w as i32).max(0) as usize;
    let y1 = (y + h).min(clip_bottom).min(buf_h as i32).max(0) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let pixel = color.to_u32();
    for row in y0..y1 {
        let start = row * buf_w + x0;
        let end = row * buf_w + x1;
        buf[start..end].fill(pixel);
    }
}

/// Draw a crisp pixel-snapped geometric checkmark in `color` (gold `#B8912F` saved tick).
#[allow(clippy::too_many_arguments)]
fn draw_saved_tick(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x: f32,
    y: f32,
    size: f32,
    color: Rgb,
    clip_top: i32,
    clip_bottom: i32,
) {
    let stroke = (size * 0.16).round().max(1.0) as i32;
    let p0 = (x + size * 0.10, y + size * 0.56);
    let p1 = (x + size * 0.38, y + size * 0.84);
    let p2 = (x + size * 0.92, y + size * 0.20);
    for (a, b) in [(p0, p1), (p1, p2)] {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let px = (a.0 + dx * t).round() as i32;
            let py = (a.1 + dy * t).round() as i32;
            fill_rect(
                buf,
                buf_w,
                buf_h,
                px,
                py,
                stroke,
                stroke,
                color,
                clip_top,
                clip_bottom,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_single_line_text(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    text: &str,
    family_name: &str,
    font_px: f32,
    line_px: f32,
    x: f32,
    y: f32,
    max_w: f32,
    color: Rgb,
    bold: bool,
    right_align: bool,
    clip_top: i32,
    clip_bottom: i32,
) {
    if text.is_empty() || max_w <= 4.0 {
        return;
    }
    let mut tb = Buffer::new(font_system, Metrics::new(font_px, line_px));
    tb.set_wrap(font_system, Wrap::None);
    tb.set_size(font_system, Some(max_w), Some(line_px * 1.5));
    let mut attrs = Attrs::new()
        .family(Family::Name(family_name))
        .color(rgb_to_ct(color));
    if bold {
        attrs = attrs.weight(Weight::BOLD);
    }
    tb.set_text(font_system, text, attrs, Shaping::Advanced);
    tb.shape_until_scroll(font_system, false);

    for run in tb.layout_runs() {
        let run_w = run.glyphs.last().map(|g| g.x + g.w).unwrap_or(0.0);
        let draw_x = if right_align {
            x + (max_w - run_w).max(0.0)
        } else {
            x
        };
        for glyph in run.glyphs {
            if !right_align && glyph.x + glyph.w > max_w {
                break;
            }
            let physical = glyph.physical((draw_x, y + run.line_y), 1.0);
            swash_cache.with_pixels(
                font_system,
                physical.cache_key,
                rgb_to_ct(color),
                |gx, gy, c| {
                    let a = c.a();
                    if a == 0 {
                        return;
                    }
                    let px = physical.x + gx;
                    let py = physical.y + gy;
                    if px >= 0
                        && px < buf_w as i32
                        && py >= clip_top
                        && py < clip_bottom.min(buf_h as i32)
                    {
                        let idx = py as usize * buf_w + px as usize;
                        let bg = u32_to_rgb(buf[idx]);
                        let fg = Rgb::new(c.r(), c.g(), c.b());
                        buf[idx] = bg.blend(fg, a).to_u32();
                    }
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_help_overlay(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    family_name: &str,
    font_px: f32,
    line_px: f32,
    scale: f32,
    theme: &ResolvedTheme,
    preset: KeybindPreset,
    entries: &[(String, String)],
) {
    // Dim background subtly
    for px in buf.iter_mut() {
        let bg = u32_to_rgb(*px);
        *px = bg.blend(theme.status_bg, 150).to_u32();
    }

    let small_font = (font_px * 0.88).max(11.0);
    let row_h = (line_px * 0.92).round();
    let pad = (18.0 * scale).round();
    let card_w = ((buf_w as f32 * 0.78).clamp(320.0 * scale, 680.0 * scale)).round() as i32;
    let card_h = (((entries.len() as f32 + 2.4) * row_h + pad * 2.0)
        .min(buf_h as f32 * 0.88))
        .round() as i32;
    let card_x = ((buf_w as i32 - card_w) / 2).max(8);
    let card_y = ((buf_h as i32 - card_h) / 2).max(8);

    // Border + card fill
    fill_rect(
        buf,
        buf_w,
        buf_h,
        card_x - 1,
        card_y - 1,
        card_w + 2,
        card_h + 2,
        theme.status_accent,
        0,
        buf_h as i32,
    );
    fill_rect(
        buf,
        buf_w,
        buf_h,
        card_x,
        card_y,
        card_w,
        card_h,
        theme.background,
        0,
        buf_h as i32,
    );

    let title = format!(
        "agdelt keybindings [{}]  (Esc / F1 to close)",
        preset.canonical_name()
    );
    let title_y = card_y as f32 + pad;
    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        &title,
        family_name,
        small_font,
        row_h,
        card_x as f32 + pad,
        title_y,
        card_w as f32 - pad * 2.0,
        theme.heading,
        true,
        false,
        card_y,
        card_y + card_h,
    );

    let key_col_w = (card_w as f32 * 0.36).round();
    let desc_x = card_x as f32 + pad + key_col_w;
    let desc_w = (card_w as f32 - pad * 2.0 - key_col_w).max(80.0);

    for (i, (k, desc)) in entries.iter().enumerate() {
        let y = title_y + row_h * (i as f32 + 1.5);
        if y + row_h > (card_y + card_h) as f32 - pad * 0.5 {
            break;
        }
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            k,
            family_name,
            small_font,
            row_h,
            card_x as f32 + pad,
            y,
            key_col_w - 8.0 * scale,
            theme.bold,
            true,
            false,
            card_y,
            card_y + card_h,
        );
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            desc,
            family_name,
            small_font,
            row_h,
            desc_x,
            y,
            desc_w,
            theme.foreground,
            false,
            false,
            card_y,
            card_y + card_h,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn populate_text_buffer(
    text_buffer: &mut Buffer,
    font_system: &mut FontSystem,
    lines: &[String],
    family_name: &str,
    font_px: f32,
    line_px: f32,
    wrap_width: Option<f32>,
    theme: &ResolvedTheme,
    is_toml: bool,
) {
    let base_attrs = Attrs::new()
        .family(Family::Name(family_name))
        .color(rgb_to_ct(theme.foreground));

    text_buffer.set_metrics(font_system, Metrics::new(font_px, line_px));
    text_buffer.set_wrap(
        font_system,
        if wrap_width.is_some() {
            Wrap::WordOrGlyph
        } else {
            Wrap::None
        },
    );
    text_buffer.set_size(font_system, wrap_width, None);

    let mut owned_spans: Vec<(String, Attrs<'_>)> = Vec::with_capacity(lines.len() * 2 + 1);
    let line_count = lines.len();
    for (idx, line) in lines.iter().enumerate() {
        let hl = if is_toml {
            highlight_toml_line(line)
        } else {
            highlight_markdown_line(line)
        };
        if hl.is_empty() {
            if !line.is_empty() {
                owned_spans.push((line.clone(), base_attrs));
            }
        } else {
            for span in hl {
                let mut attrs = base_attrs.color(rgb_to_ct(span.kind.color(theme)));
                if span.bold {
                    attrs = attrs.weight(Weight::BOLD);
                }
                owned_spans.push((line[span.start..span.end].to_string(), attrs));
            }
        }
        if idx + 1 < line_count {
            owned_spans.push(("\n".to_string(), base_attrs));
        }
    }

    let borrowed: Vec<(&str, Attrs<'_>)> = owned_spans
        .iter()
        .map(|(s, a)| (s.as_str(), *a))
        .collect();

    text_buffer.set_rich_text(font_system, borrowed, base_attrs, Shaping::Advanced);

    // Ensure cosmic-text retains trailing empty lines (set_rich_text omits an empty line after final '\n').
    while text_buffer.lines.len() < lines.len() {
        text_buffer.lines.push(cosmic_text::BufferLine::new(
            "",
            cosmic_text::LineEnding::Lf,
            cosmic_text::AttrsList::new(base_attrs),
            Shaping::Advanced,
        ));
    }
    text_buffer.shape_until_scroll(font_system, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_font_renders_pixels_at_expected_y_and_preserves_trailing_empty_line() {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(BUNDLED_FONT_REGULAR.to_vec());
        db.load_font_data(BUNDLED_FONT_BOLD.to_vec());
        let mut font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        let mut swash_cache = SwashCache::new();

        // 7 lines matching a brand-new scratch file (0..=6, with line 6 empty)
        let lines: Vec<String> = vec![
            "───────────────────────── agdelt scratch ───────────────────────────",
            "",
            "",
            "────────────────────────",
            "##  Sun 2026-12-06 23:45",
            "",
            "",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let theme = ResolvedTheme::dark();
        let mut buf = Buffer::new(&mut font_system, Metrics::new(15.0, 22.0));
        populate_text_buffer(
            &mut buf,
            &mut font_system,
            &lines,
            "Fira Mono",
            15.0,
            22.0,
            Some(800.0),
            &theme,
            false,
        );

        let runs: Vec<usize> = buf.layout_runs().map(|r| r.line_i).collect();
        assert_eq!(runs, vec![0, 1, 2, 3, 4, 5, 6]);

        // Verify draw_single_line_text places visible pixels inside [y, y + line_px]
        let w = 240usize;
        let h = 80usize;
        let mut pixels = vec![0u32; w * h];
        draw_single_line_text(
            &mut pixels,
            w,
            h,
            &mut font_system,
            &mut swash_cache,
            "Hello ────",
            "Fira Mono",
            15.0,
            22.0,
            10.0,
            20.0,
            200.0,
            Rgb::new(0xff, 0xff, 0xff),
            false,
            false,
            0,
            h as i32,
        );
        let lit_rows: Vec<usize> = (0..h)
            .filter(|&row| pixels[row * w..(row + 1) * w].iter().any(|&p| p != 0))
            .collect();
        assert!(!lit_rows.is_empty(), "expected non-empty rendered glyphs");
        assert!(
            *lit_rows.first().unwrap() >= 20 && *lit_rows.last().unwrap() <= 45,
            "glyph pixels should land inside [20, 45], got {:?}",
            lit_rows
        );
    }
}
