use crate::babel::{self, BabelOutcome, BlockLookup, CodeBlock, RiskLevel};
use crate::clipboard::{PasteContent, SystemClipboard};
use crate::complete::{
    CommandCandidate, ScoredCandidate, build_command_catalog, build_file_catalog, filter_orderless,
};
use crate::config::{
    Config, ReinvokeMode, ResolvedTheme, Rgb, ThemePreset, default_config_path, default_data_dir,
};
use crate::document::{DEFAULT_SCRATCH_FILENAME, ScratchDocument};
use crate::editor::{ActionEffect, Cursor, Editor, EditorMode};
use crate::history::{
    FileHistory, FileUsage, ViewStateStore, create_managed_note_path,
    create_managed_secret_note_path, file_label, normalize_path,
};
use crate::ipc::{AcquireOutcome, InstanceGuard, IpcCommand, ReopenReply, acquire_or_notify};
use crate::keymap::{Action, Key, KeyMap, KeyStroke, KeybindPreset, Modifiers};
use crate::profile::StartupProfiler;
use crate::syntax::{
    MarkdownHighlightState, fenced_line_mask, highlight_markdown_line_with_state, highlight_toml_line,
};

use cosmic_text::{
    Attrs, Buffer, Color as CtColor, Family, FontSystem, Metrics, Shaping, Style, SwashCache,
    Weight, Wrap,
};
use softbuffer::{Context, Surface};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, Icon, UserAttentionType, Window, WindowAttributes, WindowId};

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
const BUNDLED_FONT_EMOJI: &[u8] = include_bytes!("../assets/fonts/Twemoji.Mozilla.ttf");
const BUNDLED_ICON_48: &[u8] =
    include_bytes!("../assets/icons/hicolor/48x48/apps/uk.yearl.agdelt.png");

fn load_bundled_window_icon() -> Option<Icon> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(BUNDLED_ICON_48));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    Icon::from_rgba(buf, info.width, info.height).ok()
}

#[derive(Debug)]
pub struct BabelJobResult {
    pub doc_path: PathBuf,
    pub block_start_line: usize,
    pub block_code: String,
    pub outcome: BabelOutcome,
}

#[derive(Debug)]
pub enum AppEvent {
    Ipc(IpcCommand),
    SignalQuit,
    BabelDone(BabelJobResult),
}

pub struct AppLaunch {
    pub config: Config,
    pub config_path: Option<PathBuf>,
    pub startup_warning: Option<String>,
    pub document: ScratchDocument,
    pub editor: Editor,
    pub keymap: KeyMap,
    pub history: FileHistory,
    pub view_state: ViewStateStore,
    pub guard: InstanceGuard,
    pub profiler: StartupProfiler,
    pub pending_secret_unlock: Option<PathBuf>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuTab {
    Notes,
    Themes,
    Keybinds,
}

impl MenuTab {
    const ALL: &'static [MenuTab] = &[Self::Notes, Self::Themes, Self::Keybinds];

    const fn label(self) -> &'static str {
        match self {
            Self::Notes => "1 Notes",
            Self::Themes => "2 Themes",
            Self::Keybinds => "3 Keybinds",
        }
    }

    fn step(self, delta: isize) -> Self {
        let idx = Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as isize;
        let next = (idx + delta).rem_euclid(Self::ALL.len() as isize) as usize;
        Self::ALL[next]
    }
}

#[derive(Debug, Clone)]
struct MenuState {
    tab: MenuTab,
    selected: usize,
    notes: Vec<FileUsage>,
    creating_note: bool,
    new_note_input: String,
    preview_original_theme: Option<ThemePreset>,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            tab: MenuTab::Notes,
            selected: 0,
            notes: Vec::new(),
            creating_note: false,
            new_note_input: String::new(),
            preview_original_theme: None,
        }
    }
}

struct SuspendedScratch {
    document: ScratchDocument,
    editor: Editor,
    scroll_y: f32,
    scroll_x: f32,
}

const VERTICO_MAX_ROWS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PaletteKind {
    #[default]
    Command,
    FileFinder,
}

#[derive(Debug, Default)]
struct CommandPaletteState {
    kind: PaletteKind,
    catalog: Vec<CommandCandidate>,
    matches: Vec<ScoredCandidate>,
    file_paths: HashMap<String, PathBuf>,
    selected: usize,
    scroll_offset: usize,
}

#[derive(Clone)]
enum PassphraseFlow {
    UnlockExisting {
        path: PathBuf,
    },
    CreateNew {
        path: PathBuf,
        first_pass: Option<Zeroizing<String>>,
    },
    RekeyCurrent {
        first_pass: Option<Zeroizing<String>>,
    },
}

struct PassphrasePromptState {
    flow: Option<PassphraseFlow>,
    input: Zeroizing<String>,
    error: Option<String>,
}

impl Default for PassphrasePromptState {
    fn default() -> Self {
        Self {
            flow: None,
            input: Zeroizing::new(String::new()),
            error: None,
        }
    }
}

impl PassphrasePromptState {
    fn clear(&mut self) {
        self.flow = None;
        self.input = Zeroizing::new(String::new());
        self.error = None;
    }
}

struct PendingBabelConfirm {
    block: CodeBlock,
    risk: RiskLevel,
    runner: &'static str,
    doc_path: PathBuf,
    working_dir: PathBuf,
}

struct DecodedImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[derive(Default)]
struct LineDecorations {
    strikes: Vec<(usize, usize)>,
    highlights: Vec<(usize, usize)>,
    faux_italics: Vec<(usize, usize)>,
    subscripts: Vec<(usize, usize)>,
    superscripts: Vec<(usize, usize)>,
}

struct InlineImagePlacement {
    doc_line: usize,
    content_y: f32,
    reserved_h: f32,
    img_w: u32,
    img_h: u32,
    path: PathBuf,
    error: Option<String>,
}

struct ScratchApp {
    config: Config,
    config_path: Option<PathBuf>,
    theme: ResolvedTheme,
    document: ScratchDocument,
    editor: Editor,
    suspended_scratch: Option<SuspendedScratch>,
    keymap: KeyMap,
    history: FileHistory,
    view_state: ViewStateStore,
    menu: MenuState,
    cmd_palette: CommandPaletteState,
    passphrase: PassphrasePromptState,
    babel_confirm: Option<PendingBabelConfirm>,
    babel_running: Option<String>,
    clipboard: SystemClipboard,
    _guard: InstanceGuard,
    proxy: EventLoopProxy<AppEvent>,
    profiler: StartupProfiler,
    first_frame_done: bool,

    font_system: FontSystem,
    system_fonts_loaded: bool,
    swash_cache: SwashCache,
    text_buffer: Buffer,
    visible_lines: Vec<usize>,
    visible_decorations: Vec<LineDecorations>,
    doc_to_visual: Vec<Option<usize>>,
    vis_y_offset: Vec<f32>,
    inline_images: Vec<InlineImagePlacement>,
    image_cache: HashMap<PathBuf, DecodedImage>,
    scaled_image_cache: HashMap<(PathBuf, u32, u32), Vec<u8>>,
    cached_revision: u64,
    cached_layout_width: i32,
    cached_viewport_height: i32,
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
        db.load_font_data(BUNDLED_FONT_EMOJI.to_vec());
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

        let pending_secret = launch.pending_secret_unlock.take();
        let mut passphrase = PassphrasePromptState::default();
        if let Some(secret_path) = pending_secret {
            let flow = if secret_path.exists()
                && std::fs::metadata(&secret_path)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
            {
                PassphraseFlow::UnlockExisting { path: secret_path }
            } else {
                PassphraseFlow::CreateNew {
                    path: secret_path,
                    first_pass: None,
                }
            };
            passphrase.flow = Some(flow);
            launch.editor.mode = EditorMode::Passphrase;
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
            history: launch.history,
            view_state: launch.view_state,
            menu: MenuState::default(),
            cmd_palette: CommandPaletteState::default(),
            passphrase,
            babel_confirm: None,
            babel_running: None,
            clipboard: SystemClipboard::new(),
            _guard: launch.guard,
            proxy,
            profiler: launch.profiler,
            first_frame_done: false,
            font_system,
            system_fonts_loaded: wants_system_fonts,
            swash_cache: SwashCache::new(),
            text_buffer,
            visible_lines: Vec::new(),
            visible_decorations: Vec::new(),
            doc_to_visual: Vec::new(),
            vis_y_offset: Vec::new(),
            inline_images: Vec::new(),
            image_cache: HashMap::new(),
            scaled_image_cache: HashMap::new(),
            cached_revision: u64::MAX,
            cached_layout_width: -1,
            cached_viewport_height: -1,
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
        let max_line_num = (self.editor.narrow_line_offset() + self.editor.lines.len()).max(10);
        let digits = max_line_num.to_string().len().max(2);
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
        let viewport_h_px = self.viewport_text_height().round() as i32;

        if self.cached_revision == self.editor.revision
            && self.cached_layout_width == layout_w
            && self.cached_viewport_height == viewport_h_px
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
        let (hidden, fold_counts) = self.editor.fold_layout();
        self.visible_lines.clear();
        self.doc_to_visual.clear();
        self.doc_to_visual.resize(self.editor.lines.len(), None);
        for (doc_i, &is_hidden) in hidden.iter().enumerate() {
            if !is_hidden {
                let vis_i = self.visible_lines.len();
                self.visible_lines.push(doc_i);
                self.doc_to_visual[doc_i] = Some(vis_i);
            }
        }

        let is_toml = self.is_toml_document();
        self.visible_decorations = populate_text_buffer(
            &mut self.text_buffer,
            &mut self.font_system,
            &self.editor.lines,
            &hidden,
            &fold_counts,
            &family_name,
            font_px,
            line_px,
            wrap_w,
            &self.theme,
            is_toml,
        );

        self.recompute_inline_images();

        self.cached_revision = self.editor.revision;
        self.cached_layout_width = layout_w;
        self.cached_viewport_height = viewport_h_px;
        self.cached_wrap = self.config.editor.soft_wrap;
        self.cached_theme_rev = self.theme_rev;
    }

    fn recompute_inline_images(&mut self) {
        self.vis_y_offset.clear();
        self.inline_images.clear();
        let vis_len = self.visible_lines.len();
        self.vis_y_offset.resize(vis_len, 0.0);

        if self.is_toml_document() || self.editor.image_preview_badge().is_none() {
            return;
        }

        let mut vis_bottom = vec![0.0f32; vis_len];
        for run in self.text_buffer.layout_runs() {
            if let Some(slot) = vis_bottom.get_mut(run.line_i) {
                let b = run.line_top + run.line_height;
                if b > *slot {
                    *slot = b;
                }
            }
        }

        let fenced_mask = fenced_line_mask(&self.editor.lines);
        let scale = self.scale_factor as f32;
        let line_px = self.line_px();
        let max_w = (self.viewport_text_width() - 16.0 * scale).max(100.0);
        let ratio = self.config.images.max_height_ratio.clamp(0.15, 0.90);
        let max_h = (self.viewport_text_height() * ratio).max(80.0);
        let pad_top = (6.0 * scale).round();
        let pad_bot = (10.0 * scale).round();

        let mut extra_y = 0.0f32;
        for vis_i in 0..vis_len {
            self.vis_y_offset[vis_i] = extra_y;
            let doc_line = self.visible_lines[vis_i];
            if !self.editor.is_image_shown_on_line(doc_line)
                || fenced_mask.get(doc_line).copied().unwrap_or(false)
            {
                continue;
            }
            let Some((_alt, raw_target)) =
                crate::editor::parse_markdown_image(&self.editor.lines[doc_line])
            else {
                continue;
            };

            let content_y = vis_bottom[vis_i] + extra_y + pad_top;
            if raw_target.starts_with("http://") || raw_target.starts_with("https://") {
                let err_h = (line_px * 1.15).round();
                let reserved_h = pad_top + err_h + pad_bot;
                self.inline_images.push(InlineImagePlacement {
                    doc_line,
                    content_y,
                    reserved_h,
                    img_w: max_w.min(420.0 * scale).round() as u32,
                    img_h: err_h as u32,
                    path: PathBuf::new(),
                    error: Some(format!("Remote image not fetched: {raw_target}")),
                });
                extra_y += reserved_h;
                continue;
            }

            let resolved = resolve_image_path(&self.document.path, &raw_target);
            if !self.image_cache.contains_key(&resolved) {
                match decode_png_rgba(&resolved) {
                    Ok(decoded) => {
                        self.image_cache.insert(resolved.clone(), decoded);
                    }
                    Err(err) => {
                        let err_h = (line_px * 1.15).round();
                        let reserved_h = pad_top + err_h + pad_bot;
                        self.inline_images.push(InlineImagePlacement {
                            doc_line,
                            content_y,
                            reserved_h,
                            img_w: max_w.min(480.0 * scale).round() as u32,
                            img_h: err_h as u32,
                            path: resolved,
                            error: Some(format!("{raw_target} ({err})")),
                        });
                        extra_y += reserved_h;
                        continue;
                    }
                }
            }

            if let Some(decoded) = self.image_cache.get(&resolved) {
                let src_w = decoded.width.max(1) as f32;
                let src_h = decoded.height.max(1) as f32;
                let fit = (max_w / src_w).min(max_h / src_h).min(1.0);
                let img_w = (src_w * fit).round().max(1.0) as u32;
                let img_h = (src_h * fit).round().max(1.0) as u32;
                let key = (resolved.clone(), img_w, img_h);
                if !self.scaled_image_cache.contains_key(&key) {
                    let scaled = scale_rgba_area(decoded, img_w, img_h);
                    self.scaled_image_cache.insert(key, scaled);
                }
                let reserved_h = pad_top + img_h as f32 + pad_bot;
                self.inline_images.push(InlineImagePlacement {
                    doc_line,
                    content_y,
                    reserved_h,
                    img_w,
                    img_h,
                    path: resolved,
                    error: None,
                });
                extra_y += reserved_h;
            }
        }
    }

    fn content_height(&self) -> f32 {
        let text_h = self
            .text_buffer
            .layout_runs()
            .last()
            .map(|r| {
                let off = self.vis_y_offset.get(r.line_i).copied().unwrap_or(0.0);
                r.line_top + off + r.line_height
            })
            .unwrap_or_else(|| self.line_px());
        let img_h = self
            .inline_images
            .last()
            .map(|im| im.content_y + im.reserved_h)
            .unwrap_or(0.0);
        text_h.max(img_h)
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
        let vis_line = self
            .doc_to_visual
            .get(target.line)
            .copied()
            .flatten()
            .unwrap_or(0);
        let y_off = self.vis_y_offset.get(vis_line).copied().unwrap_or(0.0);
        let mut fallback = None;
        for run in self.text_buffer.layout_runs() {
            if run.line_i != vis_line {
                continue;
            }
            let top = run.line_top + y_off;
            // Empty visual run on this line
            if run.glyphs.is_empty() {
                return (0.0, top, run.line_height);
            }
            let first_start = run.glyphs.first().map(|g| g.start).unwrap_or(0);
            let last_end = run.glyphs.last().map(|g| g.end).unwrap_or(0);

            if target.col < first_start {
                return (0.0, top, run.line_height);
            }
            for glyph in run.glyphs {
                if target.col <= glyph.start {
                    return (glyph.x, top, run.line_height);
                }
                if target.col < glyph.end {
                    return (glyph.x, top, run.line_height);
                }
            }
            let end_x = run.glyphs.last().map(|g| g.x + g.w).unwrap_or(0.0);
            fallback = Some((end_x, top, run.line_height));
            if target.col <= last_end {
                return (end_x, top, run.line_height);
            }
        }
        fallback.unwrap_or((0.0, vis_line as f32 * self.line_px() + y_off, self.line_px()))
    }

    fn ensure_cursor_visible(&mut self) {
        self.rebuild_text_buffer_if_needed();
        let (cx, cy, ch) = self.cursor_visual_pos(self.editor.cursor);
        let vh = self.viewport_text_height();
        let margin_y = self.line_px() * 1.5;

        let mut target_bot = cy + ch;
        if let Some(img) = self
            .inline_images
            .iter()
            .find(|im| im.doc_line == self.editor.cursor.line)
        {
            let img_bot = img.content_y + img.reserved_h;
            if img_bot - cy < vh - margin_y {
                target_bot = target_bot.max(img_bot);
            }
        }

        if cy < self.scroll_y + margin_y {
            self.scroll_y = (cy - margin_y).max(0.0);
        } else if target_bot > self.scroll_y + vh - margin_y {
            self.scroll_y = (target_bot - vh + margin_y).max(0.0);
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

        // If user clicks directly on an inline image preview card, land cursor on its image line.
        for img in &self.inline_images {
            if local_y >= img.content_y && local_y <= img.content_y + img.reserved_h {
                let doc_line = img.doc_line.min(self.editor.lines.len().saturating_sub(1));
                return Cursor {
                    line: doc_line,
                    col: self.editor.lines[doc_line].len(),
                };
            }
        }

        // Fast path when no inline images offset the text buffer vertically.
        if self.inline_images.is_empty()
            && let Some(c) = self.text_buffer.hit(local_x, local_y)
        {
            let doc_line = self
                .visible_lines
                .get(c.line)
                .copied()
                .unwrap_or_else(|| self.editor.lines.len().saturating_sub(1))
                .min(self.editor.lines.len().saturating_sub(1));
            let col = crate::editor::clamp_char_boundary(&self.editor.lines[doc_line], c.index);
            return Cursor {
                line: doc_line,
                col,
            };
        }

        // General path: account for per-visual-line vertical image offsets.
        let mut best_line = self
            .visible_lines
            .last()
            .copied()
            .unwrap_or_else(|| self.editor.lines.len().saturating_sub(1));
        let mut best_col = self.editor.lines[best_line].len();
        for run in self.text_buffer.layout_runs() {
            let y_off = self.vis_y_offset.get(run.line_i).copied().unwrap_or(0.0);
            let shifted_top = run.line_top + y_off;
            if local_y >= shifted_top && local_y <= shifted_top + run.line_height {
                best_line = self
                    .visible_lines
                    .get(run.line_i)
                    .copied()
                    .unwrap_or(best_line)
                    .min(self.editor.lines.len().saturating_sub(1));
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
                            self.editor.paste_str(&text);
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
                                self.editor.paste_str(&kill);
                                self.on_buffer_edited();
                                self.set_timed_status("Pasted from kill-ring");
                            } else {
                                self.set_timed_status(err);
                            }
                        }
                    }
                }
                ActionEffect::RequestSave => {
                    let full = self.editor.full_lines();
                    match self.document.save_lines(&full) {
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
                            } else if self.config.git.enabled
                                && self.config.git.auto_commit_on_save
                            {
                                match crate::git::commit_note(
                                    &self.document.path,
                                    &self.config.images.assets_dir,
                                    &self.config.git,
                                    true,
                                ) {
                                    Ok(crate::git::GitCommitOutcome::Committed {
                                        short_hash,
                                        pushed_bg,
                                    }) => {
                                        let push_tag = if pushed_bg { " ↑" } else { "" };
                                        self.set_timed_status(format!(
                                            "Saved · git {short_hash}{push_tag}"
                                        ));
                                    }
                                    Ok(_) => self.set_timed_status("Saved"),
                                    Err(err) => self.set_timed_status(format!(
                                        "Saved (git warning: {err})"
                                    )),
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
                ActionEffect::OpenMenu => {
                    if self.editor.mode == EditorMode::Menu {
                        self.close_menu(true);
                    } else {
                        self.open_menu();
                    }
                }
                ActionEffect::OpenFileFinder => {
                    self.open_file_finder();
                }
                ActionEffect::OpenNote(name) => {
                    let data_dir = default_data_dir();
                    let active_path = self.active_scratch_path();
                    let known = self.history.top_files(&data_dir, &active_path, 50);
                    let target = known
                        .iter()
                        .find(|u| {
                            let lbl = file_label(&u.path);
                            lbl.eq_ignore_ascii_case(&name)
                                || lbl
                                    .strip_suffix(".md")
                                    .is_some_and(|s| s.eq_ignore_ascii_case(&name))
                        })
                        .map(|u| PathBuf::from(&u.path));
                    match target {
                        Some(path) => self.switch_to_scratch_file(path),
                        None => {
                            if name.ends_with(".enc") || name.ends_with(".ENC") {
                                match create_managed_secret_note_path(
                                    &name,
                                    self.config.document.max_files,
                                ) {
                                    Ok(path) => self.open_secret_create_prompt(path),
                                    Err(msg) => self.set_timed_status(msg),
                                }
                            } else {
                                match create_managed_note_path(
                                    &name,
                                    self.config.document.max_files,
                                ) {
                                    Ok(path) => self.switch_to_scratch_file(path),
                                    Err(msg) => self.set_timed_status(msg),
                                }
                            }
                        }
                    }
                }
                ActionEffect::NewSecretNote(name) => {
                    match create_managed_secret_note_path(&name, self.config.document.max_files) {
                        Ok(path) => {
                            if path.exists()
                                && std::fs::metadata(&path)
                                    .map(|m| m.len() > 0)
                                    .unwrap_or(false)
                            {
                                self.open_secret_unlock_prompt(path);
                            } else {
                                self.open_secret_create_prompt(path);
                            }
                        }
                        Err(msg) => self.set_timed_status(msg),
                    }
                }
                ActionEffect::ChangePassphrase => {
                    if self.is_editing_config() {
                        self.set_timed_status("Return to your secret note first (Esc / Ctrl-,)");
                    } else if !self.document.is_secret() {
                        self.set_timed_status(
                            "Current note is not encrypted (use M-x new-secret <name>)",
                        );
                    } else {
                        self.passphrase.clear();
                        self.passphrase.flow = Some(PassphraseFlow::RekeyCurrent {
                            first_pass: None,
                        });
                        self.editor.mode = EditorMode::Passphrase;
                    }
                }
                ActionEffect::LockNote => {
                    if self.is_editing_config() {
                        self.set_timed_status("Return to notes first (Esc / Ctrl-,)");
                    } else if !self.document.is_secret() {
                        self.set_timed_status("Current note is not encrypted");
                    } else {
                        let default_note = default_data_dir().join(DEFAULT_SCRATCH_FILENAME);
                        self.switch_to_scratch_file(default_note);
                        self.set_timed_status("Secret note saved, key wiped & locked");
                    }
                }
                ActionEffect::NewEntry => {
                    if self.is_editing_config() {
                        self.set_timed_status("Return to notes first (Ctrl-,)");
                    } else {
                        let stamp = chrono::Local::now()
                            .format(&self.config.document.timestamp_format)
                            .to_string();
                        self.editor
                            .prepend_timestamped_entry(&self.config.document.entry_rule, &stamp);
                        self.on_buffer_edited();
                        self.ensure_cursor_visible();
                    }
                }
                ActionEffect::InsertTimestamp => {
                    if self.is_editing_config() {
                        self.set_timed_status("Return to notes first (Ctrl-,)");
                    } else {
                        let stamp = chrono::Local::now()
                            .format(&self.config.document.timestamp_format)
                            .to_string();
                        self.editor
                            .insert_timestamped_block(&self.config.document.entry_rule, &stamp);
                        self.on_buffer_edited();
                        self.ensure_cursor_visible();
                    }
                }
                ActionEffect::GitInit => {
                    let target = self.active_scratch_path();
                    match crate::git::init_repo(&target) {
                        Ok(msg) => self.set_timed_status(msg),
                        Err(err) => self.set_timed_status(format!("git-init error: {err}")),
                    }
                }
                ActionEffect::GitCommit => {
                    if self.is_editing_config() {
                        self.set_timed_status("Return to notes first (Ctrl-,)");
                    } else {
                        if self.editor.dirty {
                            let full = self.editor.full_lines();
                            if let Err(e) = self.document.save_lines(&full) {
                                self.set_timed_status(format!("Save error: {e}"));
                                return;
                            }
                            self.editor.dirty = false;
                            self.last_edit_time = None;
                            self.saved_tick_until =
                                Some(Instant::now() + Duration::from_millis(400));
                        }
                        match crate::git::commit_note(
                            &self.document.path,
                            &self.config.images.assets_dir,
                            &self.config.git,
                            false,
                        ) {
                            Ok(crate::git::GitCommitOutcome::NotARepo) => {
                                self.set_timed_status(
                                    "No .git repo in notes dir — run M-x git-init first",
                                );
                            }
                            Ok(crate::git::GitCommitOutcome::Clean) => {
                                self.set_timed_status("git: working tree clean (nothing to commit)");
                            }
                            Ok(crate::git::GitCommitOutcome::Committed {
                                short_hash,
                                pushed_bg,
                            }) => {
                                let push_tag = if pushed_bg { " (pushing)" } else { "" };
                                self.set_timed_status(format!(
                                    "git: committed {short_hash}{push_tag}"
                                ));
                            }
                            Err(err) => self.set_timed_status(format!("git error: {err}")),
                        }
                    }
                }
                ActionEffect::GitStatus => {
                    let target = self.active_scratch_path();
                    match crate::git::repo_status_summary(&target) {
                        Ok(msg) => self.set_timed_status(msg),
                        Err(err) => self.set_timed_status(format!("git error: {err}")),
                    }
                }
                ActionEffect::GitLog => {
                    let target = self.active_scratch_path();
                    match crate::git::recent_log_summary(&target, 3) {
                        Ok(msg) => self.set_timed_status(msg),
                        Err(err) => self.set_timed_status(format!("git error: {err}")),
                    }
                }
                ActionEffect::BabelRun => self.trigger_babel_run(),
                ActionEffect::BabelClear => self.clear_babel_results(),
                ActionEffect::EscapeClean => {
                    if self.is_editing_config() {
                        self.toggle_open_config();
                    }
                }
            }
        }
    }

    fn trigger_babel_run(&mut self) {
        if self.is_editing_config() {
            self.set_timed_status("Return to notes first (Esc / Ctrl-,)");
            return;
        }
        if !self.config.babel.enabled {
            self.set_timed_status(
                "Babel off by default — set enabled = true under [babel] in Ctrl-, config.toml",
            );
            return;
        }
        if let Some(ref lang) = self.babel_running {
            self.set_timed_status(format!("Already running {lang} block..."));
            return;
        }

        let block = match babel::find_code_block_at_line(&self.editor.lines, self.editor.cursor.line)
        {
            BlockLookup::Found(b) => b,
            BlockLookup::NotInBlock => {
                self.set_timed_status("Place cursor inside a ```lang code fence to run");
                return;
            }
            BlockLookup::UnclosedFence => {
                self.set_timed_status("Code fence is not closed");
                return;
            }
            BlockLookup::InsideResultsBlock => {
                self.set_timed_status("Cursor is inside a results block — move into the source fence");
                return;
            }
        };

        if block.language.is_empty() {
            self.set_timed_status(
                "Add a language tag on the opening fence (e.g. ```calc, ```python, ```sh)",
            );
            return;
        }
        let Some(runner) = babel::runner_display_name(&block.language) else {
            self.set_timed_status(format!(
                "Unsupported language '{}' (supported: {})",
                block.language,
                babel::supported_languages_summary()
            ));
            return;
        };
        if !babel::is_language_allowed(&block.language, &self.config.babel) {
            self.set_timed_status(format!(
                "Language '{}' is not in [babel] allowed_languages",
                block.language
            ));
            return;
        }

        let risk = babel::assess_risk(&block.language, &block.code);
        let doc_path = self.document.path.clone();
        let working_dir = doc_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(default_data_dir);

        let needs_confirm = match &risk {
            RiskLevel::PureInProcess => false,
            RiskLevel::Standard => self.config.babel.confirm,
            RiskLevel::Elevated(_) => {
                self.config.babel.confirm || self.config.babel.confirm_system_access
            }
        };

        let pending = PendingBabelConfirm {
            block,
            risk,
            runner,
            doc_path,
            working_dir,
        };

        if needs_confirm {
            self.babel_confirm = Some(pending);
            self.editor.mode = EditorMode::BabelConfirm;
        } else {
            self.launch_babel_job(pending);
        }
    }

    fn launch_babel_job(&mut self, job: PendingBabelConfirm) {
        if matches!(job.risk, RiskLevel::PureInProcess) {
            let outcome = babel::execute_block(
                &job.block.language,
                &job.block.code,
                &job.working_dir,
                &self.config.babel,
            );
            self.apply_babel_outcome(BabelJobResult {
                doc_path: job.doc_path,
                block_start_line: job.block.start_line,
                block_code: job.block.code,
                outcome,
            });
            return;
        }

        let lang = job.block.language.clone();
        let code = job.block.code.clone();
        let block_start_line = job.block.start_line;
        let doc_path = job.doc_path;
        let working_dir = job.working_dir;
        let babel_cfg = self.config.babel.clone();
        let proxy = self.proxy.clone();

        self.babel_running = Some(lang.clone());
        self.set_timed_status(format!("Running {lang} ({})...", job.runner));

        std::thread::Builder::new()
            .name("agdelt-babel".into())
            .spawn(move || {
                let outcome = babel::execute_block(&lang, &code, &working_dir, &babel_cfg);
                let _ = proxy.send_event(AppEvent::BabelDone(BabelJobResult {
                    doc_path,
                    block_start_line,
                    block_code: code,
                    outcome,
                }));
            })
            .ok();
    }

    fn apply_babel_outcome(&mut self, res: BabelJobResult) {
        self.babel_running = None;
        if self.is_editing_config()
            || normalize_path(&self.document.path) != normalize_path(&res.doc_path)
        {
            self.set_timed_status(format!(
                "babel: {} finished in background (note closed)",
                res.outcome.language
            ));
            return;
        }

        let BlockLookup::Found(blk) =
            babel::find_code_block_at_line(&self.editor.lines, res.block_start_line)
        else {
            self.set_timed_status("babel: code fence moved before completion — result discarded");
            return;
        };
        if blk.code != res.block_code {
            self.set_timed_status("babel: code fence edited while running — result discarded");
            return;
        }

        let formatted = babel::format_result_lines(&res.outcome);
        let (replace_start, replace_end) = match blk.existing_results {
            Some((r_start, r_end)) => (r_start, r_end + 1),
            None => (blk.end_line + 1, blk.end_line + 1),
        };
        self.editor
            .replace_line_range(replace_start, replace_end, formatted);
        self.on_buffer_edited();

        let status = if let Some(err) = &res.outcome.error {
            format!("babel error: {err}")
        } else if res.outcome.timed_out {
            format!(
                "babel: {} timed out ({}s)",
                res.outcome.language,
                self.config.babel.timeout_secs.max(1)
            )
        } else if res.outcome.is_success() {
            format!(
                "babel: {} ok ({}ms)",
                res.outcome.language, res.outcome.elapsed_ms
            )
        } else {
            format!(
                "babel: {} exit {} ({}ms)",
                res.outcome.language,
                res.outcome
                    .exit_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "?".into()),
                res.outcome.elapsed_ms
            )
        };
        self.set_timed_status(status);
        self.ensure_cursor_visible();
    }

    fn clear_babel_results(&mut self) {
        if self.is_editing_config() {
            self.set_timed_status("Return to notes first (Esc / Ctrl-,)");
            return;
        }
        let lookup = babel::find_code_block_at_line(&self.editor.lines, self.editor.cursor.line);
        let block = match lookup {
            BlockLookup::Found(b) => Some(b),
            BlockLookup::InsideResultsBlock => {
                // Walk up from current results fence to locate the owning source fence right above it.
                let mut probe = self.editor.cursor.line;
                let mut found = None;
                while probe > 0 {
                    probe -= 1;
                    if let BlockLookup::Found(b) =
                        babel::find_code_block_at_line(&self.editor.lines, probe)
                    {
                        found = Some(b);
                        break;
                    }
                }
                found
            }
            _ => None,
        };
        let Some(blk) = block else {
            self.set_timed_status("Place cursor in a code fence or results block");
            return;
        };
        let Some((r_start, r_end)) = blk.existing_results else {
            self.set_timed_status("No Babel results below this code fence");
            return;
        };
        self.editor
            .replace_line_range(r_start, r_end + 1, Vec::new());
        self.on_buffer_edited();
        self.set_timed_status("Cleared Babel results");
        self.ensure_cursor_visible();
    }

    fn handle_babel_confirm_key(&mut self, stroke: Option<&KeyStroke>) {
        let Some(ks) = stroke else {
            return;
        };
        let confirm = ks.key == Key::Enter
            || (!ks.mods.ctrl && !ks.mods.alt && ks.key == Key::Char('y'));
        let cancel = ks.key == Key::Escape
            || (ks.mods.ctrl && ks.key == Key::Char('g'))
            || (!ks.mods.ctrl && !ks.mods.alt && ks.key == Key::Char('n'));
        if confirm {
            self.editor.mode = EditorMode::Normal;
            if let Some(pending) = self.babel_confirm.take() {
                self.launch_babel_job(pending);
            }
        } else if cancel {
            self.babel_confirm = None;
            self.editor.mode = EditorMode::Normal;
            self.set_timed_status("Cancelled code execution");
        }
    }

    fn active_scratch_path(&self) -> PathBuf {
        if let Some(prev) = &self.suspended_scratch {
            prev.document.path.clone()
        } else {
            self.document.path.clone()
        }
    }

    fn open_menu(&mut self) {
        let active_path = self.active_scratch_path();
        self.menu.notes = self
            .history
            .top_files(&default_data_dir(), &active_path, 5);
        self.menu.tab = MenuTab::Notes;
        self.menu.creating_note = false;
        self.menu.new_note_input.clear();
        self.menu.preview_original_theme = Some(self.config.theme.preset);
        let active_norm = normalize_path(&active_path);
        self.menu.selected = self
            .menu
            .notes
            .iter()
            .position(|u| normalize_path(std::path::Path::new(&u.path)) == active_norm)
            .unwrap_or(0);
        self.editor.mode = EditorMode::Menu;
    }

    fn close_menu(&mut self, revert_theme_preview: bool) {
        if revert_theme_preview
            && let Some(orig) = self.menu.preview_original_theme.take()
            && self.config.theme.preset != orig
        {
            self.config.theme.preset = orig;
            self.theme = self.config.resolve_theme();
            self.theme_rev = self.theme_rev.wrapping_add(1);
        } else {
            self.menu.preview_original_theme = None;
        }
        self.menu.creating_note = false;
        self.menu.new_note_input.clear();
        if self.editor.mode == EditorMode::Menu {
            self.editor.mode = EditorMode::Normal;
        }
    }

    fn menu_item_count(&self) -> usize {
        match self.menu.tab {
            MenuTab::Notes => self.menu.notes.len() + 1,
            MenuTab::Themes => ThemePreset::ALL.len(),
            MenuTab::Keybinds => KeybindPreset::ALL.len() + 1,
        }
    }

    fn menu_select_tab(&mut self, tab: MenuTab) {
        if self.menu.tab == MenuTab::Themes && tab != MenuTab::Themes {
            // Revert unconfirmed live preview when leaving Themes tab
            if let Some(orig) = self.menu.preview_original_theme
                && self.config.theme.preset != orig
            {
                self.config.theme.preset = orig;
                self.theme = self.config.resolve_theme();
                self.theme_rev = self.theme_rev.wrapping_add(1);
            }
        }
        self.menu.tab = tab;
        self.menu.creating_note = false;
        self.menu.new_note_input.clear();
        match tab {
            MenuTab::Notes => {
                let active_norm = normalize_path(&self.active_scratch_path());
                self.menu.selected = self
                    .menu
                    .notes
                    .iter()
                    .position(|u| normalize_path(std::path::Path::new(&u.path)) == active_norm)
                    .unwrap_or(0);
            }
            MenuTab::Themes => {
                self.menu.preview_original_theme = Some(self.config.theme.preset);
                self.menu.selected = ThemePreset::ALL
                    .iter()
                    .position(|&p| p == self.config.theme.preset)
                    .unwrap_or(0);
            }
            MenuTab::Keybinds => {
                self.menu.selected = KeybindPreset::ALL
                    .iter()
                    .position(|&p| p == self.keymap.preset())
                    .unwrap_or(0);
            }
        }
    }

    fn menu_move(&mut self, delta: isize) {
        let len = self.menu_item_count();
        if len == 0 {
            return;
        }
        let next = (self.menu.selected as isize + delta).rem_euclid(len as isize) as usize;
        self.menu.selected = next;
        if self.menu.tab == MenuTab::Themes
            && let Some(&preset) = ThemePreset::ALL.get(next)
        {
            self.config.theme.preset = preset;
            self.theme = self.config.resolve_theme();
            self.theme_rev = self.theme_rev.wrapping_add(1);
        }
    }

    fn menu_confirm(&mut self) {
        match self.menu.tab {
            MenuTab::Notes => {
                if let Some(entry) = self.menu.notes.get(self.menu.selected).cloned() {
                    self.close_menu(true);
                    self.switch_to_scratch_file(PathBuf::from(entry.path));
                } else {
                    self.menu.creating_note = true;
                    self.menu.new_note_input.clear();
                }
            }
            MenuTab::Themes => {
                if let Some(&preset) = ThemePreset::ALL.get(self.menu.selected) {
                    self.config.theme.preset = preset;
                    self.theme = self.config.resolve_theme();
                    self.theme_rev = self.theme_rev.wrapping_add(1);
                    self.menu.preview_original_theme = None;
                    let cfg_path = self.active_config_path();
                    let status = match Config::persist_theme_preset(&cfg_path, preset) {
                        Ok(()) => format!("Theme saved: {}", preset.canonical_name()),
                        Err(e) => format!(
                            "Theme: {} (config write failed: {e})",
                            preset.canonical_name()
                        ),
                    };
                    self.close_menu(false);
                    self.set_timed_status(status);
                }
            }
            MenuTab::Keybinds => {
                if let Some(&preset) = KeybindPreset::ALL.get(self.menu.selected) {
                    self.apply_keybind_preset(preset);
                    let cfg_path = self.active_config_path();
                    let status = match Config::persist_keybind_preset(&cfg_path, preset) {
                        Ok(()) => format!("Keymap saved: {}", preset.canonical_name()),
                        Err(e) => format!(
                            "Keymap: {} (config write failed: {e})",
                            preset.canonical_name()
                        ),
                    };
                    self.close_menu(true);
                    self.set_timed_status(status);
                } else {
                    // "custom — edit config.toml"
                    self.close_menu(true);
                    if !self.is_editing_config() {
                        self.toggle_open_config();
                    }
                }
            }
        }
    }

    fn switch_to_scratch_file(&mut self, target: PathBuf) {
        if self.is_editing_config() {
            self.toggle_open_config();
        }
        if normalize_path(&target) == normalize_path(&self.document.path) {
            self.set_timed_status(format!(
                "Active: {}",
                file_label(&target.to_string_lossy())
            ));
            return;
        }
        if crate::crypto::is_secret_path(&target) {
            if target.exists()
                && std::fs::metadata(&target)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
            {
                self.open_secret_unlock_prompt(target);
            } else {
                self.open_secret_create_prompt(target);
            }
            return;
        }

        let new_guard = match acquire_or_notify(&target, ReinvokeMode::Focus) {
            Ok(AcquireOutcome::HandledByExisting) => {
                self.set_timed_status("Already open in another window");
                return;
            }
            Ok(AcquireOutcome::Primary { guard, .. }) => guard,
            Err(e) => {
                self.set_timed_status(format!("Switch failed: {e}"));
                return;
            }
        };

        // Persist current note's folded headings & inline-image visibility (never narrowing).
        if !self.document.is_secret() {
            let st = self.editor.capture_view_state();
            self.view_state.update(&self.document.path, st);
        }

        // Finalize current document (pruning empty entry + writing backup + optional git commit)
        let full = self.editor.full_lines();
        match self
            .document
            .finalize_with_backup(&full, &self.config.backups)
        {
            Ok((outcome, warn)) => {
                if let Some(w) = warn {
                    eprintln!("agdelt: {w}");
                }
                if self.config.git.enabled
                    && self.config.git.auto_commit_on_quit
                    && matches!(
                        outcome,
                        crate::document::FinalizeOutcome::Saved
                            | crate::document::FinalizeOutcome::PrunedAndSaved
                    )
                    && let Err(e) = crate::git::commit_note(
                        &self.document.path,
                        &self.config.images.assets_dir,
                        &self.config.git,
                        true,
                    )
                {
                    eprintln!("agdelt: git warning: {e}");
                }
            }
            Err(e) => {
                self.set_timed_status(format!("Save current failed: {e}"));
                return;
            }
        }

        let is_managed = is_inside_dir(&target, &default_data_dir());
        let (new_doc, lines, initial_line) = if is_managed {
            match ScratchDocument::open(target.clone(), &self.config.document, true) {
                Ok(res) => res,
                Err(e) => {
                    self.set_timed_status(format!("Open failed: {e}"));
                    return;
                }
            }
        } else {
            match ScratchDocument::open_raw(target.clone()) {
                Ok((doc, lines)) => (doc, lines, 0),
                Err(e) => {
                    self.set_timed_status(format!("Open failed: {e}"));
                    return;
                }
            }
        };

        let ipc_proxy = self.proxy.clone();
        if let Err(e) = new_guard.start_listener(move |cmd| {
            let _ = ipc_proxy.send_event(AppEvent::Ipc(cmd));
        }) {
            eprintln!("agdelt: IPC listener warning: {e}");
        }

        self._guard = new_guard;
        self.document = new_doc;
        let is_toml = self.is_toml_document();
        let mut new_editor = Editor::new(
            lines,
            initial_line,
            self.config.editor.tab_width,
            if is_toml {
                "# %s".to_string()
            } else {
                self.config.editor.comment_format.clone()
            },
        );
        new_editor.fold_enabled = !is_toml;
        if !is_toml
            && let Some(saved) = self.view_state.get(&self.document.path)
        {
            new_editor.apply_view_state(saved);
        }
        self.editor = new_editor;
        self.scroll_y = 0.0;
        self.scroll_x = 0.0;
        self.last_edit_time = None;
        self.cached_revision = u64::MAX;
        self.cached_layout_width = -1;

        self.history.record_open(&self.document.path);
        let label = file_label(&self.document.path.to_string_lossy());
        if let Some(w) = &self.window {
            let title = if label == DEFAULT_SCRATCH_FILENAME {
                self.config.window.title.clone()
            } else {
                format!("{} — {label}", self.config.window.title)
            };
            w.set_title(&title);
        }
        self.set_timed_status(format!("Switched to {label}"));
        self.ensure_cursor_visible();
    }

    fn open_secret_unlock_prompt(&mut self, path: PathBuf) {
        self.passphrase.clear();
        self.passphrase.flow = Some(PassphraseFlow::UnlockExisting { path });
        self.editor.mode = EditorMode::Passphrase;
    }

    fn open_secret_create_prompt(&mut self, path: PathBuf) {
        self.passphrase.clear();
        self.passphrase.flow = Some(PassphraseFlow::CreateNew {
            path,
            first_pass: None,
        });
        self.editor.mode = EditorMode::Passphrase;
    }

    fn open_unlocked_secret_file(&mut self, target: PathBuf, passphrase: &str) -> Result<(), String> {
        if self.is_editing_config() {
            self.toggle_open_config();
        }
        // Verify decryption (or key derivation for new note) BEFORE finalizing current note or taking IPC guard!
        let (new_doc, lines, initial_line) =
            ScratchDocument::open_secret(target.clone(), passphrase, &self.config.document, true)?;

        let new_guard = match acquire_or_notify(&target, ReinvokeMode::Focus) {
            Ok(AcquireOutcome::HandledByExisting) => {
                return Err("Already open in another window".to_string());
            }
            Ok(AcquireOutcome::Primary { guard, .. }) => guard,
            Err(e) => return Err(format!("Switch failed: {e}")),
        };

        // Persist previous non-secret note's fold & image state before switching into a secret note.
        if !self.document.is_secret() {
            let st = self.editor.capture_view_state();
            self.view_state.update(&self.document.path, st);
        }

        // Finalize current document (skipping plaintext backup if previous doc was also secret)
        let full = self.editor.full_lines();
        if let Err(e) = self
            .document
            .finalize_with_backup(&full, &self.config.backups)
        {
            return Err(format!("Save current failed: {e}"));
        }

        let ipc_proxy = self.proxy.clone();
        if let Err(e) = new_guard.start_listener(move |cmd| {
            let _ = ipc_proxy.send_event(AppEvent::Ipc(cmd));
        }) {
            eprintln!("agdelt: IPC listener warning: {e}");
        }

        self._guard = new_guard;
        self.document = new_doc;
        let mut new_editor = Editor::new(
            lines,
            initial_line,
            self.config.editor.tab_width,
            self.config.editor.comment_format.clone(),
        );
        new_editor.fold_enabled = true;
        self.editor = new_editor;
        self.scroll_y = 0.0;
        self.scroll_x = 0.0;
        self.last_edit_time = None;
        self.cached_revision = u64::MAX;
        self.cached_layout_width = -1;

        self.history.record_open(&self.document.path);
        let label = file_label(&self.document.path.to_string_lossy());
        if let Some(w) = &self.window {
            w.set_title(&format!("{} — {label} [SECRET]", self.config.window.title));
        }
        self.set_timed_status(format!("Unlocked secret note {label} (M-x lock-note to lock)"));
        self.ensure_cursor_visible();
        Ok(())
    }

    fn handle_passphrase_key(&mut self, event: &KeyEvent, stroke: Option<&KeyStroke>) {
        if let Some(ks) = stroke {
            if ks.key == Key::Escape || (ks.mods.ctrl && ks.key == Key::Char('g')) {
                self.passphrase.clear();
                self.editor.mode = EditorMode::Normal;
                self.set_timed_status("Cancelled");
                return;
            }
            if ks.key == Key::Backspace {
                self.passphrase.input.pop();
                self.passphrase.error = None;
                return;
            }
            if ks.mods.ctrl && ks.key == Key::Char('u') {
                self.passphrase.input = Zeroizing::new(String::new());
                self.passphrase.error = None;
                return;
            }
            if ks.key == Key::Enter {
                let entered = std::mem::replace(&mut self.passphrase.input, Zeroizing::new(String::new()));
                if entered.is_empty() {
                    self.passphrase.error = Some("Passphrase cannot be empty".to_string());
                    return;
                }
                let Some(flow) = self.passphrase.flow.clone() else {
                    self.passphrase.clear();
                    self.editor.mode = EditorMode::Normal;
                    return;
                };
                match flow {
                    PassphraseFlow::UnlockExisting { path } => {
                        match self.open_unlocked_secret_file(path, &entered) {
                            Ok(()) => {
                                self.passphrase.clear();
                                self.editor.mode = EditorMode::Normal;
                            }
                            Err(msg) => {
                                self.passphrase.error = Some(msg);
                            }
                        }
                    }
                    PassphraseFlow::CreateNew { path, first_pass } => match first_pass {
                        None => {
                            self.passphrase.flow = Some(PassphraseFlow::CreateNew {
                                path,
                                first_pass: Some(entered),
                            });
                            self.passphrase.error = None;
                        }
                        Some(first) => {
                            if *first != *entered {
                                self.passphrase.flow = Some(PassphraseFlow::CreateNew {
                                    path,
                                    first_pass: None,
                                });
                                self.passphrase.error =
                                    Some("Passphrases did not match — try again".to_string());
                            } else {
                                match self.open_unlocked_secret_file(path, &entered) {
                                    Ok(()) => {
                                        self.passphrase.clear();
                                        self.editor.mode = EditorMode::Normal;
                                    }
                                    Err(msg) => {
                                        self.passphrase.error = Some(msg);
                                    }
                                }
                            }
                        }
                    },
                    PassphraseFlow::RekeyCurrent { first_pass } => match first_pass {
                        None => {
                            self.passphrase.flow = Some(PassphraseFlow::RekeyCurrent {
                                first_pass: Some(entered),
                            });
                            self.passphrase.error = None;
                        }
                        Some(first) => {
                            if *first != *entered {
                                self.passphrase.flow = Some(PassphraseFlow::RekeyCurrent {
                                    first_pass: None,
                                });
                                self.passphrase.error =
                                    Some("Passphrases did not match — try again".to_string());
                            } else {
                                match crate::crypto::SecretKey::from_new_passphrase(&entered) {
                                    Ok(new_key) => {
                                        self.document.set_secret_key(new_key);
                                        let full = self.editor.full_lines();
                                        match self.document.save_lines(&full) {
                                            Ok(()) => {
                                                self.editor.dirty = false;
                                                self.last_edit_time = None;
                                                self.saved_tick_until = Some(
                                                    Instant::now() + Duration::from_millis(400),
                                                );
                                                self.passphrase.clear();
                                                self.editor.mode = EditorMode::Normal;
                                                self.set_timed_status(
                                                    "Passphrase updated & re-encrypted",
                                                );
                                            }
                                            Err(e) => {
                                                self.passphrase.error =
                                                    Some(format!("Re-encrypt save failed: {e}"));
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        self.passphrase.error = Some(e);
                                    }
                                }
                            }
                        }
                    },
                }
                return;
            }
        }
        if !self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && !self.modifiers.super_key()
            && let Some(text) = &event.text
        {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                self.passphrase.input.push_str(&filtered);
                self.passphrase.error = None;
            }
        }
    }

    fn handle_menu_key(&mut self, event: &KeyEvent, stroke: Option<&KeyStroke>) {
        if self.menu.creating_note {
            if let Some(ks) = stroke {
                match (&ks.mods, &ks.key) {
                    (_, Key::Escape) | (Modifiers { ctrl: true, .. }, Key::Char('g')) => {
                        self.menu.creating_note = false;
                        self.menu.new_note_input.clear();
                        return;
                    }
                    (_, Key::Enter) => {
                        let raw = self.menu.new_note_input.clone();
                        match create_managed_note_path(&raw, self.config.document.max_files) {
                            Ok(path) => {
                                self.close_menu(true);
                                self.switch_to_scratch_file(path);
                            }
                            Err(msg) => {
                                self.set_timed_status(msg);
                            }
                        }
                        return;
                    }
                    (_, Key::Backspace) => {
                        self.menu.new_note_input.pop();
                        return;
                    }
                    _ => {}
                }
            }
            if !self.modifiers.control_key()
                && !self.modifiers.alt_key()
                && !self.modifiers.super_key()
                && let Some(text) = &event.text
            {
                let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                if !clean.is_empty() && self.menu.new_note_input.len() + clean.len() <= 64 {
                    self.menu.new_note_input.push_str(&clean);
                }
            }
            return;
        }

        if let Some(ks) = stroke {
            let is_menu_toggle = self
                .keymap
                .lookup(ks)
                .is_some_and(|acts| acts.iter().any(|a| matches!(a, Action::Menu | Action::Escape)));
            if is_menu_toggle
                || ks.key == Key::Escape
                || ks.key == Key::F(2)
                || (ks.mods.ctrl && ks.key == Key::Char('g'))
                || (!ks.mods.ctrl && !ks.mods.alt && ks.key == Key::Char('q'))
            {
                self.close_menu(true);
                return;
            }
            match (&ks.mods, &ks.key) {
                (m, Key::Left) if !m.ctrl && !m.alt => {
                    self.menu_select_tab(self.menu.tab.step(-1));
                }
                (m, Key::Right) if !m.ctrl && !m.alt => {
                    self.menu_select_tab(self.menu.tab.step(1));
                }
                (m, Key::Tab) if !m.ctrl && !m.alt => {
                    let delta = if m.shift { -1 } else { 1 };
                    self.menu_select_tab(self.menu.tab.step(delta));
                }
                (m, Key::Char('h')) if !m.ctrl && !m.alt => {
                    self.menu_select_tab(self.menu.tab.step(-1));
                }
                (m, Key::Char('l')) if !m.ctrl && !m.alt => {
                    self.menu_select_tab(self.menu.tab.step(1));
                }
                (m, Key::Char('1')) if !m.ctrl && !m.alt => self.menu_select_tab(MenuTab::Notes),
                (m, Key::Char('2')) if !m.ctrl && !m.alt => self.menu_select_tab(MenuTab::Themes),
                (m, Key::Char('3')) if !m.ctrl && !m.alt => {
                    self.menu_select_tab(MenuTab::Keybinds);
                }
                (_, Key::Up)
                | (Modifiers { ctrl: true, .. }, Key::Char('p'))
                | (
                    Modifiers {
                        ctrl: false,
                        alt: false,
                        ..
                    },
                    Key::Char('k'),
                ) => self.menu_move(-1),
                (_, Key::Down)
                | (Modifiers { ctrl: true, .. }, Key::Char('n'))
                | (
                    Modifiers {
                        ctrl: false,
                        alt: false,
                        ..
                    },
                    Key::Char('j'),
                ) => self.menu_move(1),
                (_, Key::Enter) => self.menu_confirm(),
                _ => {}
            }
        }
    }

    fn handle_menu_click(&mut self, mx: f32, my: f32) {
        let geom = menu_card_geometry(
            self.width as usize,
            self.height as usize,
            self.font_px(),
            self.line_px(),
            self.scale_factor as f32,
            self.menu_item_count(),
        );
        let x = mx as i32;
        let y = my as i32;
        if x < geom.card_x
            || x >= geom.card_x + geom.card_w
            || y < geom.card_y
            || y >= geom.card_y + geom.card_h
        {
            self.close_menu(true);
            return;
        }
        // Check tab bar hit
        if my >= geom.tab_y && my < geom.tab_y + geom.row_h {
            let tab_w = (geom.card_w as f32 - geom.pad * 2.0) / MenuTab::ALL.len() as f32;
            let rel_x = mx - (geom.card_x as f32 + geom.pad);
            if rel_x >= 0.0 {
                let idx = (rel_x / tab_w) as usize;
                if let Some(&tab) = MenuTab::ALL.get(idx) {
                    self.menu_select_tab(tab);
                }
            }
            return;
        }
        // Check list item hit
        if !self.menu.creating_note && my >= geom.list_y {
            let idx = ((my - geom.list_y) / geom.row_h) as usize;
            if idx < self.menu_item_count() {
                self.menu.selected = idx;
                self.menu_confirm();
            }
        }
    }

    fn is_editing_config(&self) -> bool {
        self.suspended_scratch.is_some()
    }

    fn is_toml_document(&self) -> bool {
        self.is_editing_config()
            || self
                .document
                .path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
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
                let full = self.editor.full_lines();
                match self.document.save_lines(&full) {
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
            let full = self.editor.full_lines();
            if let Err(e) = self.document.save_lines(&full) {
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

        let mut cfg_editor = Editor::new(
            cfg_lines,
            0,
            self.config.editor.tab_width,
            "# %s".to_string(),
        );
        cfg_editor.fold_enabled = false;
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
        self.set_timed_status("Editing config.toml — Ctrl-s reloads, Esc / Ctrl-, returns");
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
            if !prev.document.is_secret() {
                let st = prev.editor.capture_view_state();
                self.view_state.update(&prev.document.path, st);
            }
            if self.editor.dirty {
                let cfg_full = self.editor.full_lines();
                if let Err(e) = self.document.save_lines(&cfg_full) {
                    eprintln!("agdelt: failed to save config on exit: {e}");
                }
            }
            let prev_full = prev.editor.full_lines();
            if preserve_for_reopen {
                if let Err(e) = prev.document.save_lines(&prev_full) {
                    eprintln!("agdelt: failed to save on reopen: {e}");
                }
                if let Some(tx) = self.reopen_reply.take() {
                    let _ = tx.send(ReopenReply::ClosingAt(
                        prev.editor.narrow_line_offset() + prev.editor.cursor.line,
                        prev.editor.cursor.col,
                    ));
                }
            } else {
                match prev
                    .document
                    .finalize_with_backup(&prev_full, &self.config.backups)
                {
                    Ok((outcome, warn)) => {
                        if let Some(w) = warn {
                            eprintln!("agdelt: {w}");
                        }
                        if self.config.git.enabled
                            && self.config.git.auto_commit_on_quit
                            && matches!(
                                outcome,
                                crate::document::FinalizeOutcome::Saved
                                    | crate::document::FinalizeOutcome::PrunedAndSaved
                            )
                            && let Err(e) = crate::git::commit_note(
                                &prev.document.path,
                                &self.config.images.assets_dir,
                                &self.config.git,
                                true,
                            )
                        {
                            eprintln!("agdelt: git warning: {e}");
                        }
                    }
                    Err(e) => eprintln!("agdelt: failed to save on exit: {e}"),
                }
            }
            return;
        }

        if !self.document.is_secret() && !self.is_toml_document() {
            let st = self.editor.capture_view_state();
            self.view_state.update(&self.document.path, st);
        }

        let full = self.editor.full_lines();
        if preserve_for_reopen {
            if let Err(e) = self.document.save_lines(&full) {
                eprintln!("agdelt: failed to save on reopen: {e}");
            }
            if let Some(tx) = self.reopen_reply.take() {
                let _ = tx.send(ReopenReply::ClosingAt(
                    self.editor.narrow_line_offset() + self.editor.cursor.line,
                    self.editor.cursor.col,
                ));
            }
        } else {
            match self
                .document
                .finalize_with_backup(&full, &self.config.backups)
            {
                Ok((outcome, warn)) => {
                    if let Some(w) = warn {
                        eprintln!("agdelt: {w}");
                    }
                    if self.config.git.enabled
                        && self.config.git.auto_commit_on_quit
                        && matches!(
                            outcome,
                            crate::document::FinalizeOutcome::Saved
                                | crate::document::FinalizeOutcome::PrunedAndSaved
                        )
                        && let Err(e) = crate::git::commit_note(
                            &self.document.path,
                            &self.config.images.assets_dir,
                            &self.config.git,
                            true,
                        )
                    {
                        eprintln!("agdelt: git warning: {e}");
                    }
                }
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
            EditorMode::Menu => {
                self.handle_menu_key(&event, stroke.as_ref());
                return;
            }
            EditorMode::Passphrase => {
                self.handle_passphrase_key(&event, stroke.as_ref());
                return;
            }
            EditorMode::BabelConfirm => {
                self.handle_babel_confirm_key(stroke.as_ref());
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
            if self.editor.mode == EditorMode::Command {
                self.refresh_command_catalog();
            }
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
            if ks.key == Key::Tab {
                if !self.editor.replace_active {
                    self.editor.replace_active = true;
                    self.editor.replace_focus_replace = true;
                } else {
                    self.editor.replace_focus_replace = !self.editor.replace_focus_replace;
                }
                return;
            }
            if ks.mods.alt && !ks.mods.ctrl && ks.key == Key::Char('r') {
                self.editor.find_regex = !self.editor.find_regex;
                self.editor.recompute_find_matches(true);
                self.ensure_cursor_visible();
                return;
            }
            if ks.mods.alt && !ks.mods.ctrl && ks.key == Key::Char('c') {
                self.editor.find_case_sensitive = !self.editor.find_case_sensitive;
                self.editor.recompute_find_matches(true);
                self.ensure_cursor_visible();
                return;
            }
            if self.editor.replace_active
                && ((ks.mods.alt && !ks.mods.ctrl && ks.key == Key::Char('a'))
                    || (ks.mods.ctrl && ks.key == Key::Enter))
            {
                let count = self.editor.replace_all_matches();
                if count > 0 {
                    self.on_buffer_edited();
                }
                self.editor.mode = EditorMode::Normal;
                self.status_time = Some(Instant::now());
                self.ensure_cursor_visible();
                return;
            }
            if ks.key == Key::Enter {
                if self.editor.replace_active && self.editor.replace_focus_replace {
                    if self.editor.replace_current_match() {
                        self.on_buffer_edited();
                    }
                    if self.editor.status_message.is_some() {
                        self.status_time = Some(Instant::now());
                    }
                } else if ks.mods.shift {
                    self.editor.jump_find(-1);
                } else {
                    self.editor.jump_find(1);
                }
                self.ensure_cursor_visible();
                return;
            }
            if ks.key == Key::F(3) || ks.key == Key::Down || ks.key == Key::Up {
                let delta = if ks.key == Key::Up || (ks.key == Key::F(3) && ks.mods.shift) {
                    -1
                } else {
                    1
                };
                self.editor.jump_find(delta);
                self.ensure_cursor_visible();
                return;
            }
            if ks.mods.ctrl && !ks.mods.alt && ks.key == Key::Char('v') {
                if let Some(txt) = self.clipboard.get_text() {
                    let single: String = txt
                        .chars()
                        .take_while(|&c| c != '\n' && c != '\r')
                        .filter(|c| !c.is_control())
                        .collect();
                    if !single.is_empty() {
                        if self.editor.replace_active && self.editor.replace_focus_replace {
                            self.editor.replace_query.push_str(&single);
                        } else {
                            self.editor.find_query.push_str(&single);
                            self.editor.recompute_find_matches(true);
                            self.ensure_cursor_visible();
                        }
                    }
                }
                return;
            }
            if ks.key == Key::Backspace {
                if self.editor.replace_active && self.editor.replace_focus_replace {
                    self.editor.replace_query.pop();
                } else {
                    self.editor.find_query.pop();
                    self.editor.recompute_find_matches(true);
                    self.ensure_cursor_visible();
                }
                return;
            }
            if ks.mods.ctrl && ks.key == Key::Char('u') {
                if self.editor.replace_active && self.editor.replace_focus_replace {
                    self.editor.replace_query.clear();
                } else {
                    self.editor.find_query.clear();
                    self.editor.recompute_find_matches(false);
                }
                return;
            }
        }
        if !self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && let Some(text) = &event.text
        {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                if self.editor.replace_active && self.editor.replace_focus_replace {
                    self.editor.replace_query.push_str(&filtered);
                } else {
                    self.editor.find_query.push_str(&filtered);
                    self.editor.recompute_find_matches(true);
                    self.ensure_cursor_visible();
                }
            }
        }
    }

    fn refresh_command_catalog(&mut self) {
        let active_path = self.active_scratch_path();
        let notes = self
            .history
            .top_files(&default_data_dir(), &active_path, 50);
        self.cmd_palette.kind = PaletteKind::Command;
        self.cmd_palette.file_paths.clear();
        self.cmd_palette.catalog =
            build_command_catalog(&self.config, self.keymap.preset(), &notes);
        self.update_command_matches();
    }

    fn open_file_finder(&mut self) {
        let active_path = self.active_scratch_path();
        let (catalog, path_map) = build_file_catalog(
            &default_data_dir(),
            &self.config.document.search_dirs,
            &active_path,
            &self.history,
        );
        self.editor.mode = EditorMode::Command;
        self.editor.command_input.clear();
        self.cmd_palette.kind = PaletteKind::FileFinder;
        self.cmd_palette.catalog = catalog;
        self.cmd_palette.file_paths = path_map;
        self.update_command_matches();
    }

    fn update_command_matches(&mut self) {
        self.cmd_palette.matches =
            filter_orderless(&self.editor.command_input, &self.cmd_palette.catalog);
        self.cmd_palette.selected = 0;
        self.cmd_palette.scroll_offset = 0;
    }

    fn cmd_palette_move(&mut self, delta: isize) {
        let len = self.cmd_palette.matches.len();
        if len == 0 {
            return;
        }
        let next = (self.cmd_palette.selected as isize + delta).rem_euclid(len as isize) as usize;
        self.cmd_palette.selected = next;
        let visible = VERTICO_MAX_ROWS.min(len);
        if next < self.cmd_palette.scroll_offset {
            self.cmd_palette.scroll_offset = next;
        } else if next >= self.cmd_palette.scroll_offset + visible {
            self.cmd_palette.scroll_offset = next + 1 - visible;
        }
    }

    fn execute_selected_command_candidate(&mut self) -> ActionEffect {
        if self.cmd_palette.kind == PaletteKind::FileFinder {
            let selected_path = self
                .cmd_palette
                .matches
                .get(self.cmd_palette.selected)
                .and_then(|s| self.cmd_palette.file_paths.get(&s.candidate.command))
                .cloned();
            let raw_query = self.editor.command_input.trim().to_string();
            self.editor.command_input.clear();
            self.editor.mode = EditorMode::Normal;
            if let Some(path) = selected_path {
                self.switch_to_scratch_file(path);
            } else if !raw_query.is_empty() {
                match create_managed_note_path(&raw_query, self.config.document.max_files) {
                    Ok(path) => self.switch_to_scratch_file(path),
                    Err(msg) => self.set_timed_status(msg),
                }
            }
            return ActionEffect::None;
        }
        if let Some(scored) = self.cmd_palette.matches.get(self.cmd_palette.selected) {
            let cmd = scored.candidate.command.clone();
            let needs_arg = scored.candidate.needs_arg;
            if needs_arg {
                let trimmed = self.editor.command_input.trim();
                let prefix = cmd.trim();
                // If user already typed e.g. `goto 42`, execute it directly; otherwise fill prefix.
                if !(trimmed.starts_with(prefix) && trimmed.len() > prefix.len()) {
                    self.editor.command_input = cmd;
                    self.update_command_matches();
                    return ActionEffect::None;
                }
            } else {
                self.editor.command_input = cmd;
            }
        }
        let eff = self.editor.execute_command();
        if self.editor.status_message.is_some() {
            self.status_time = Some(Instant::now());
        }
        self.ensure_cursor_visible();
        eff
    }

    fn handle_command_key(&mut self, event: &KeyEvent, stroke: Option<&KeyStroke>) -> ActionEffect {
        if let Some(ks) = stroke {
            if ks.key == Key::Escape || (ks.mods.ctrl && ks.key == Key::Char('g')) {
                self.editor.mode = EditorMode::Normal;
                self.editor.command_input.clear();
                return ActionEffect::None;
            }
            if ks.key == Key::Down || (ks.mods.ctrl && ks.key == Key::Char('n')) {
                self.cmd_palette_move(1);
                return ActionEffect::None;
            }
            if ks.key == Key::Up || (ks.mods.ctrl && ks.key == Key::Char('p')) {
                self.cmd_palette_move(-1);
                return ActionEffect::None;
            }
            if ks.key == Key::Tab {
                if ks.mods.shift {
                    self.cmd_palette_move(-1);
                } else if let Some(scored) =
                    self.cmd_palette.matches.get(self.cmd_palette.selected)
                {
                    let cmd = scored.candidate.command.clone();
                    if self.editor.command_input != cmd {
                        self.editor.command_input = cmd;
                        self.update_command_matches();
                    } else {
                        self.cmd_palette_move(1);
                    }
                }
                return ActionEffect::None;
            }
            if ks.key == Key::Enter {
                return self.execute_selected_command_candidate();
            }
            if ks.key == Key::Backspace {
                self.editor.command_input.pop();
                self.update_command_matches();
                return ActionEffect::None;
            }
            if ks.mods.ctrl && ks.key == Key::Char('u') {
                self.editor.command_input.clear();
                self.update_command_matches();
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
                self.update_command_matches();
            }
        }
        ActionEffect::None
    }

    fn handle_command_click(
        &mut self,
        mx: f32,
        my: f32,
        event_loop: &ActiveEventLoop,
    ) {
        let status_h = self.status_bar_height();
        let bar_y = (self.height as f32 - status_h).round() as i32;
        let visible = self.cmd_palette.matches.len().min(VERTICO_MAX_ROWS);
        let g = vertico_geometry(
            self.width as usize,
            bar_y,
            self.font_px(),
            self.line_px(),
            self.scale_factor as f32,
            self.pad_x(),
            visible,
        );
        let x = mx as i32;
        let y = my as i32;
        if visible > 0
            && x >= g.box_x
            && x < g.box_x + g.box_w
            && y >= g.box_y
            && y < g.box_y + g.box_h
        {
            let row = ((my - g.list_y) / g.row_h) as isize;
            if row >= 0 && (row as usize) < visible {
                self.cmd_palette.selected = self.cmd_palette.scroll_offset + row as usize;
                let eff = self.execute_selected_command_candidate();
                if eff != ActionEffect::None {
                    self.handle_effects(vec![eff], event_loop);
                }
            }
            return;
        }
        // Clicking outside popup & minibuffer cancels command mode
        if y < bar_y {
            self.editor.mode = EditorMode::Normal;
            self.editor.command_input.clear();
        }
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
        let all_cursors = self.editor.all_cursors();
        let all_selections = self.editor.all_selection_ranges();
        let has_extra_cursors = self.editor.has_extra_cursors();
        let cursor_count = self.editor.cursor_count();
        let mark_mode = self.editor.mark_mode;
        let show_line_numbers = self.config.editor.line_numbers;
        let narrow_offset = self.editor.narrow_line_offset();
        let is_narrowed = self.editor.is_narrowed();
        let pad_x = self.pad_x();
        let pad_y = self.pad_y();
        let gutter_w = self.gutter_width();
        let font_px = self.font_px();
        let line_px = self.line_px();
        let scale = self.scale_factor as f32;
        let family_name = self.font_family_name().to_string();

        // Precompute visual rectangles we need to draw before borrowing surface buffer.
        let cursor_positions: Vec<(f32, f32, f32)> = all_cursors
            .iter()
            .map(|&c| self.cursor_visual_pos(c))
            .collect();
        let fenced_mask = if self.is_editing_config() {
            Vec::new()
        } else {
            fenced_line_mask(&self.editor.lines)
        };
        let code_block_bg = theme.background.blend(theme.active_line, 130);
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

        // 2. Highlight fenced code blocks, active line(s), find matches, and selection/mark region(s)
        for run in self.text_buffer.layout_runs() {
            let Some(&doc_line) = self.visible_lines.get(run.line_i) else {
                continue;
            };
            let y_off = self.vis_y_offset.get(run.line_i).copied().unwrap_or(0.0);
            let screen_top = text_origin_y + run.line_top + y_off - scroll_y;
            let screen_bot = screen_top + run.line_height;
            if screen_bot < 0.0 || screen_top > editor_bottom {
                continue;
            }

            // Subtle recessed surface behind fenced code block lines
            if fenced_mask.get(doc_line).copied().unwrap_or(false) {
                fill_rect(
                    &mut buffer,
                    width,
                    height,
                    (text_origin_x - (6.0 * scale)).round().max(0.0) as i32,
                    screen_top.round() as i32,
                    (width as f32 - text_origin_x - pad_x + (12.0 * scale))
                        .round()
                        .max(0.0) as i32,
                    run.line_height.round() as i32,
                    code_block_bg,
                    0,
                    editor_bottom as i32,
                );
            }

            // Subtle active line highlight
            if all_selections.is_empty() && all_cursors.iter().any(|c| c.line == doc_line) {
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
                    if m_line != doc_line {
                        continue;
                    }
                    if let Some((rx1, rx2)) = byte_span_x_range(&run, m_start, m_end, false) {
                        let is_active = self.editor.find_current == Some(m_idx);
                        let color = if is_active {
                            theme.find_active
                        } else {
                            theme.find_match
                        };
                        let box_x = (text_origin_x + rx1 - scroll_x).round() as i32;
                        let box_y = screen_top.round() as i32;
                        let box_w = (rx2 - rx1).round().max(2.0) as i32;
                        let box_h = run.line_height.round() as i32;
                        fill_rect(
                            &mut buffer,
                            width,
                            height,
                            box_x,
                            box_y,
                            box_w,
                            box_h,
                            color,
                            0,
                            editor_bottom as i32,
                        );
                        if is_active {
                            // Crisp 1px quicksilver focus ring + 2px bottom bar so the
                            // active find match pops unmistakably while cycling.
                            let ring = theme.cursor;
                            let border = (1.0 * scale).round().max(1.0) as i32;
                            let under = (2.0 * scale).round().max(2.0) as i32;
                            fill_rect(
                                &mut buffer,
                                width,
                                height,
                                box_x - border,
                                box_y,
                                box_w + border * 2,
                                border,
                                ring,
                                0,
                                editor_bottom as i32,
                            );
                            fill_rect(
                                &mut buffer,
                                width,
                                height,
                                box_x - border,
                                box_y + box_h - under,
                                box_w + border * 2,
                                under,
                                ring,
                                0,
                                editor_bottom as i32,
                            );
                            fill_rect(
                                &mut buffer,
                                width,
                                height,
                                box_x - border,
                                box_y,
                                border,
                                box_h,
                                ring,
                                0,
                                editor_bottom as i32,
                            );
                            fill_rect(
                                &mut buffer,
                                width,
                                height,
                                box_x + box_w,
                                box_y,
                                border,
                                box_h,
                                ring,
                                0,
                                editor_bottom as i32,
                            );
                        }
                    }
                }
            }

            // Selection / Emacs mark highlight(s) on this run (supports multiple cursors)
            for &(sel_start, sel_end) in &all_selections {
                if doc_line < sel_start.line || doc_line > sel_end.line {
                    continue;
                }
                let b_start = if doc_line == sel_start.line {
                    sel_start.col
                } else {
                    0
                };
                let b_end = if doc_line == sel_end.line {
                    sel_end.col
                } else {
                    usize::MAX
                };
                let extends_past_eol = doc_line < sel_end.line;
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
            let Some(&doc_line) = self.visible_lines.get(run.line_i) else {
                continue;
            };
            let y_off = self.vis_y_offset.get(run.line_i).copied().unwrap_or(0.0);
            let screen_top = text_origin_y + run.line_top + y_off - scroll_y;
            let screen_bot = screen_top + run.line_height;
            if screen_bot < 0.0 || screen_top > editor_bottom {
                continue;
            }

            if show_line_numbers && last_numbered_line != Some(doc_line) {
                last_numbered_line = Some(doc_line);
                let num_str = format!("{}", doc_line + narrow_offset + 1);
                let num_color = if all_cursors.iter().any(|c| c.line == doc_line) {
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

            let empty_dec = LineDecorations::default();
            let dec = self.visible_decorations.get(run.line_i).unwrap_or(&empty_dec);
            let strike_y = (screen_top + line_px * 0.50).round() as i32;
            let strike_h = (1.0 * scale).round().max(1.0) as i32;
            let italic_mid_y = (screen_top + line_px * 0.55).round() as i32;
            let sub_y_shift = (font_px * 0.22).round().max(2.0) as i32;
            let sup_y_shift = -(font_px * 0.24).round().max(2.0) as i32;
            let hl_bg = theme.background.blend(theme.status_accent, 58);
            let hl_y = (screen_top + 1.0 * scale).round() as i32;
            let hl_h = (line_px - 2.0 * scale).round().max(4.0) as i32;

            for glyph in run.glyphs {
                let is_highlighted = !dec.highlights.is_empty()
                    && dec
                        .highlights
                        .iter()
                        .any(|&(s, e)| glyph.start < e && glyph.end > s);
                if is_highlighted {
                    let sx = (text_origin_x - scroll_x + glyph.x).floor() as i32;
                    let sw = glyph.w.ceil().max(1.0) as i32;
                    let clip_left = (text_origin_x - 2.0) as i32;
                    let x0 = sx.max(clip_left);
                    let x1 = (sx + sw).min(width as i32);
                    if x1 > x0 {
                        fill_rect(
                            &mut buffer,
                            width,
                            height,
                            x0,
                            hl_y,
                            x1 - x0,
                            hl_h,
                            hl_bg,
                            0,
                            editor_bottom as i32,
                        );
                    }
                }

                let physical = glyph.physical(
                    (
                        text_origin_x - scroll_x,
                        text_origin_y + run.line_y + y_off - scroll_y,
                    ),
                    1.0,
                );
                let glyph_color = glyph
                    .color_opt
                    .map(|c| Rgb::new(c.r(), c.g(), c.b()))
                    .unwrap_or(theme.foreground);
                let is_faux_italic = !dec.faux_italics.is_empty()
                    && dec
                        .faux_italics
                        .iter()
                        .any(|&(s, e)| glyph.start < e && glyph.end > s);
                let script_y_shift = if !dec.subscripts.is_empty()
                    && dec
                        .subscripts
                        .iter()
                        .any(|&(s, e)| glyph.start < e && glyph.end > s)
                {
                    sub_y_shift
                } else if !dec.superscripts.is_empty()
                    && dec
                        .superscripts
                        .iter()
                        .any(|&(s, e)| glyph.start < e && glyph.end > s)
                {
                    sup_y_shift
                } else {
                    0
                };

                self.swash_cache.with_pixels(
                    &mut self.font_system,
                    physical.cache_key,
                    rgb_to_ct(glyph_color),
                    |gx, gy, color| {
                        let a = color.a();
                        if a == 0 {
                            return;
                        }
                        let py = physical.y + gy + script_y_shift;
                        let shear = if is_faux_italic {
                            ((italic_mid_y - py) as f32 * 0.18).round() as i32
                        } else {
                            0
                        };
                        let px = physical.x + gx + shear;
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

                if !dec.strikes.is_empty()
                    && dec
                        .strikes
                        .iter()
                        .any(|&(s, e)| glyph.start < e && glyph.end > s)
                {
                    let sx = (text_origin_x - scroll_x + glyph.x).floor() as i32;
                    let sw = glyph.w.ceil().max(1.0) as i32;
                    let clip_left = (text_origin_x - 2.0) as i32;
                    let x0 = sx.max(clip_left);
                    let x1 = (sx + sw).min(width as i32);
                    if x1 > x0 {
                        fill_rect(
                            &mut buffer,
                            width,
                            height,
                            x0,
                            strike_y,
                            x1 - x0,
                            strike_h,
                            glyph_color,
                            0,
                            editor_bottom as i32,
                        );
                    }
                }
            }
        }

        // 3.5. Draw inline image previews (scaled cleanly to window dimensions)
        if !self.inline_images.is_empty() {
            let border = (1.0 * scale).round().max(1.0) as i32;
            let img_x = (text_origin_x - scroll_x).round() as i32;
            for img in &self.inline_images {
                let img_y = (text_origin_y + img.content_y - scroll_y).round() as i32;
                let img_w = img.img_w as i32;
                let img_h = img.img_h as i32;
                if img_y + img_h + border < 0 || img_y - border > editor_bottom as i32 {
                    continue;
                }

                // Crisp 1px silver/rule frame
                fill_rect(
                    &mut buffer,
                    width,
                    height,
                    img_x - border,
                    img_y - border,
                    img_w + border * 2,
                    img_h + border * 2,
                    theme.rule,
                    0,
                    editor_bottom as i32,
                );

                if let Some(err_msg) = &img.error {
                    fill_rect(
                        &mut buffer,
                        width,
                        height,
                        img_x,
                        img_y,
                        img_w,
                        img_h,
                        theme.active_line,
                        0,
                        editor_bottom as i32,
                    );
                    draw_single_line_text(
                        &mut buffer,
                        width,
                        height,
                        &mut self.font_system,
                        &mut self.swash_cache,
                        &format!("[image: {err_msg}]"),
                        &family_name,
                        font_px * 0.85,
                        line_px,
                        img_x as f32 + 8.0 * scale,
                        img_y as f32 + (img_h as f32 - line_px) * 0.5,
                        (img_w as f32 - 16.0 * scale).max(20.0),
                        theme.comment,
                        false,
                        false,
                        0,
                        editor_bottom as i32,
                    );
                } else if let Some(pixels) =
                    self.scaled_image_cache
                        .get(&(img.path.clone(), img.img_w, img.img_h))
                {
                    fill_rect(
                        &mut buffer,
                        width,
                        height,
                        img_x,
                        img_y,
                        img_w,
                        img_h,
                        theme.active_line,
                        0,
                        editor_bottom as i32,
                    );
                    blit_rgba(
                        &mut buffer,
                        width,
                        height,
                        img_x,
                        img_y,
                        img.img_w,
                        img.img_h,
                        pixels,
                        text_origin_x.round() as i32 - border,
                        0,
                        editor_bottom as i32,
                    );
                }
            }
        }

        // 4. Draw cursor(s) (thicker warm accent bar when Emacs MARK mode is active!)
        if self.editor.mode == EditorMode::Normal {
            for (idx, &(cursor_x, cursor_y, cursor_h)) in cursor_positions.iter().enumerate() {
                let cx = (text_origin_x + cursor_x - scroll_x).round() as i32;
                let cy = (text_origin_y + cursor_y - scroll_y).round() as i32;
                let is_primary = idx == 0;
                let cw = if is_primary && mark_mode {
                    (3.0 * scale).round().max(3.0) as i32
                } else {
                    (2.0 * scale).round().max(2.0) as i32
                };
                let c_color = if is_primary && mark_mode {
                    theme.mark_cursor
                } else if is_primary {
                    theme.cursor
                } else {
                    theme.status_accent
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
                    let mode_tag = if self.editor.find_regex { "RE" } else { "LIT" };
                    let case_tag = if self.editor.find_case_sensitive {
                        " Aa"
                    } else {
                        ""
                    };
                    let count_str = if let Some(ref err) = self.editor.find_error {
                        format!("  [! {err}]")
                    } else if self.editor.find_query.is_empty() {
                        String::new()
                    } else if self.editor.find_matches.is_empty() {
                        "  (0)".to_string()
                    } else {
                        let cur = self.editor.find_current.map(|i| i + 1).unwrap_or(0);
                        format!("  ({cur}/{})", self.editor.find_matches.len())
                    };
                    let prompt = if self.editor.replace_active {
                        let (fc, rc) = if self.editor.replace_focus_replace {
                            ("", "█")
                        } else {
                            ("█", "")
                        };
                        format!(
                            "Replace [{mode_tag}{case_tag}]: {}{fc}  →  {}{rc}{count_str}",
                            self.editor.find_query, self.editor.replace_query
                        )
                    } else {
                        format!(
                            "Find [{mode_tag}{case_tag}]: {}█{count_str}",
                            self.editor.find_query
                        )
                    };
                    let prompt_color = if self.editor.find_error.is_some() {
                        theme.syn_variable
                    } else {
                        theme.status_accent
                    };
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
                        (width as f32 * 0.64).max(160.0),
                        prompt_color,
                        false,
                        false,
                        bar_y,
                        height as i32,
                    );
                    let hint = if self.editor.replace_active {
                        "Tab field  |  Enter 1  |  Alt-a all  |  Alt-r mode  |  Esc"
                    } else {
                        "Tab replace  |  Alt-r regex/lit  |  Alt-c case  |  Esc"
                    };
                    draw_single_line_text(
                        &mut buffer,
                        width,
                        height,
                        &mut self.font_system,
                        &mut self.swash_cache,
                        hint,
                        &family_name,
                        status_font,
                        line_px,
                        width as f32 * 0.45,
                        text_y,
                        width as f32 * 0.55 - pad_x,
                        theme.gutter_fg,
                        false,
                        true,
                        bar_y,
                        height as i32,
                    );
                }
                EditorMode::Command => {
                    let prompt = match self.cmd_palette.kind {
                        PaletteKind::Command => format!("M-x {}█", self.editor.command_input),
                        PaletteKind::FileFinder => {
                            format!("Find file: {}█", self.editor.command_input)
                        }
                    };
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
                        (width as f32 * 0.62).max(120.0),
                        theme.status_accent,
                        false,
                        false,
                        bar_y,
                        height as i32,
                    );
                    let total = self.cmd_palette.catalog.len();
                    let matched = self.cmd_palette.matches.len();
                    let count_hint = if matched == 0 {
                        match self.cmd_palette.kind {
                            PaletteKind::Command => {
                                format!("0/{total}  |  Enter raw  |  Esc cancel")
                            }
                            PaletteKind::FileFinder => {
                                format!("0/{total}  |  Enter create note  |  Esc cancel")
                            }
                        }
                    } else {
                        let cur = self.cmd_palette.selected + 1;
                        format!("{cur}/{matched} ({total})  |  C-n/p  Tab  Enter")
                    };
                    draw_single_line_text(
                        &mut buffer,
                        width,
                        height,
                        &mut self.font_system,
                        &mut self.swash_cache,
                        &count_hint,
                        &family_name,
                        status_font,
                        line_px,
                        width as f32 * 0.45,
                        text_y,
                        width as f32 * 0.55 - pad_x,
                        theme.gutter_fg,
                        false,
                        true,
                        bar_y,
                        height as i32,
                    );
                }
                EditorMode::Normal
                | EditorMode::Help
                | EditorMode::Menu
                | EditorMode::Passphrase
                | EditorMode::BabelConfirm => {
                    let fname = self
                        .document
                        .path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("00-scratch.md");
                    let dirty_dot = if self.editor.dirty { " •" } else { "" };
                    let is_secret = self.document.is_secret();
                    let secret_badge = if is_secret { "  [SECRET]" } else { "" };
                    let is_running_babel = self.babel_running.is_some();
                    let babel_badge = self
                        .babel_running
                        .as_deref()
                        .map(|l| format!("  [RUNNING {l}...]"))
                        .unwrap_or_default();
                    let narrow_badge = if is_narrowed { "  [NARROW]" } else { "" };
                    let has_folds = self.editor.has_folds();
                    let fold_badge = if has_folds {
                        format!("  [{} FOLDED]", self.editor.folded_count())
                    } else {
                        String::new()
                    };
                    let img_badge_opt = self.editor.image_preview_badge();
                    let has_img_badge = img_badge_opt.is_some();
                    let img_badge = img_badge_opt
                        .map(|b| format!("  {b}"))
                        .unwrap_or_default();
                    let mc_badge = if has_extra_cursors {
                        format!("  [{cursor_count} CURSORS]")
                    } else {
                        String::new()
                    };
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

                    let left_label = format!(
                        "{fname}{dirty_dot}{secret_badge}{babel_badge}{narrow_badge}{fold_badge}{img_badge}{mc_badge}{mark_badge}{status_note}"
                    );
                    let left_color = if mark_mode {
                        theme.mark_cursor
                    } else if is_secret
                        || is_running_babel
                        || is_narrowed
                        || has_folds
                        || has_img_badge
                        || has_extra_cursors
                    {
                        theme.status_accent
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
                    let keymap_badge = self.keymap.status_badge();
                    let help_hint = self.keymap.help_key_hint();
                    let display_line = narrow_offset + cursor.line + 1;
                    let right_label = if let Some(menu_hint) = self.keymap.menu_key_hint() {
                        format!(
                            "Ln {display_line}, Col {col_chars}  |  {keymap_badge}  |  {menu_hint} menu  |  {help_hint} help"
                        )
                    } else {
                        format!(
                            "Ln {display_line}, Col {col_chars}  |  {keymap_badge}  |  {help_hint} help"
                        )
                    };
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
                        width as f32 * 0.40,
                        text_y,
                        width as f32 * 0.60 - pad_x,
                        theme.gutter_fg,
                        false,
                        true,
                        bar_y,
                        height as i32,
                    );
                }
            }
        }

        // 7. Quick Help, Menu, or Vertico Command Completion overlay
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
        } else if self.editor.mode == EditorMode::Menu {
            let active_scratch = self
                .suspended_scratch
                .as_ref()
                .map(|s| s.document.path.as_path())
                .unwrap_or_else(|| self.document.path.as_path());
            draw_menu_overlay(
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
                &self.menu,
                active_scratch,
                self.config.theme.preset,
                self.keymap.preset(),
            );
        } else if self.editor.mode == EditorMode::Passphrase {
            draw_passphrase_overlay(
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
                &self.passphrase,
            );
        } else if self.editor.mode == EditorMode::BabelConfirm
            && let Some(ref pending) = self.babel_confirm
        {
            draw_babel_confirm_overlay(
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
                pending,
                self.config.babel.timeout_secs.max(1),
            );
        } else if self.editor.mode == EditorMode::Command && !self.cmd_palette.matches.is_empty() {
            let bar_y = (height as f32 - status_h).round() as i32;
            draw_vertico_popup(
                &mut buffer,
                width,
                height,
                bar_y,
                &mut self.font_system,
                &mut self.swash_cache,
                &family_name,
                font_px,
                line_px,
                scale,
                pad_x,
                &theme,
                &self.cmd_palette,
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
        if let Some(icon) = load_bundled_window_icon() {
            attrs = attrs.with_window_icon(Some(icon));
        }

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
            AppEvent::BabelDone(res) => {
                self.apply_babel_outcome(res);
                self.request_redraw();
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
                            if self.editor.mode == EditorMode::Menu {
                                self.handle_menu_click(self.mouse_pos.0, self.mouse_pos.1);
                                self.request_redraw();
                                return;
                            }
                            if matches!(
                                self.editor.mode,
                                EditorMode::Passphrase | EditorMode::BabelConfirm
                            ) {
                                return;
                            }
                            if self.editor.mode == EditorMode::Command {
                                self.handle_command_click(
                                    self.mouse_pos.0,
                                    self.mouse_pos.1,
                                    event_loop,
                                );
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
                            if self.modifiers.alt_key() {
                                self.editor.toggle_cursor_at(target.line, target.col);
                            } else {
                                self.editor.clear_extra_cursors();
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
                let full = self.editor.full_lines();
                if let Err(e) = self.document.save_lines(&full) {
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

struct VerticoGeometry {
    box_x: i32,
    box_y: i32,
    box_w: i32,
    box_h: i32,
    row_h: f32,
    small_font: f32,
    list_y: f32,
    pad: f32,
}

fn vertico_geometry(
    buf_w: usize,
    bar_y: i32,
    font_px: f32,
    line_px: f32,
    scale: f32,
    pad_x: f32,
    visible_rows: usize,
) -> VerticoGeometry {
    let small_font = (font_px * 0.90).max(10.5);
    let row_h = (line_px * 0.98).round();
    let pad = (6.0 * scale).round();
    let box_x = (pad_x * 0.5).round() as i32;
    let box_w = (buf_w as i32 - box_x * 2).max(200);
    let box_h = (visible_rows as f32 * row_h + pad * 2.0)
        .min((bar_y as f32 - 8.0).max(row_h))
        .round() as i32;
    let box_y = (bar_y - box_h).max(4);
    let list_y = box_y as f32 + pad;
    VerticoGeometry {
        box_x,
        box_y,
        box_w,
        box_h,
        row_h,
        small_font,
        list_y,
        pad,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_highlighted_command_text(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    prefix: &str,
    text: &str,
    matched_chars: &[usize],
    family_name: &str,
    font_px: f32,
    line_px: f32,
    x: f32,
    y: f32,
    max_w: f32,
    base_color: Rgb,
    match_color: Rgb,
    clip_top: i32,
    clip_bottom: i32,
) {
    if text.is_empty() || max_w <= 4.0 {
        return;
    }
    let mut tb = Buffer::new(font_system, Metrics::new(font_px, line_px));
    tb.set_wrap(font_system, Wrap::None);
    tb.set_size(font_system, Some(max_w), Some(line_px * 1.5));

    let base_attrs = Attrs::new()
        .family(Family::Name(family_name))
        .color(rgb_to_ct(base_color));
    let match_attrs = Attrs::new()
        .family(Family::Name(family_name))
        .color(rgb_to_ct(match_color))
        .weight(Weight::BOLD);

    let mut owned: Vec<(String, Attrs<'_>)> = Vec::new();
    if !prefix.is_empty() {
        owned.push((prefix.to_string(), base_attrs));
    }
    let mut cur_run = String::new();
    let mut cur_is_match = false;
    for (ci, ch) in text.chars().enumerate() {
        let is_match = matched_chars.binary_search(&ci).is_ok();
        if !cur_run.is_empty() && is_match != cur_is_match {
            owned.push((
                std::mem::take(&mut cur_run),
                if cur_is_match {
                    match_attrs
                } else {
                    base_attrs
                },
            ));
        }
        cur_is_match = is_match;
        cur_run.push(ch);
    }
    if !cur_run.is_empty() {
        owned.push((
            cur_run,
            if cur_is_match {
                match_attrs
            } else {
                base_attrs
            },
        ));
    }

    let borrowed: Vec<(&str, Attrs<'_>)> = owned.iter().map(|(s, a)| (s.as_str(), *a)).collect();
    tb.set_rich_text(font_system, borrowed, base_attrs, Shaping::Advanced);
    tb.shape_until_scroll(font_system, false);

    for run in tb.layout_runs() {
        for glyph in run.glyphs {
            if glyph.x + glyph.w > max_w {
                break;
            }
            let color = glyph.color_opt.unwrap_or_else(|| rgb_to_ct(base_color));
            let physical = glyph.physical((x, y + run.line_y), 1.0);
            swash_cache.with_pixels(font_system, physical.cache_key, color, |gx, gy, c| {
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
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_vertico_popup(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    bar_y: i32,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    family_name: &str,
    font_px: f32,
    line_px: f32,
    scale: f32,
    pad_x: f32,
    theme: &ResolvedTheme,
    palette: &CommandPaletteState,
) {
    let visible = palette.matches.len().min(VERTICO_MAX_ROWS);
    if visible == 0 {
        return;
    }
    let g = vertico_geometry(buf_w, bar_y, font_px, line_px, scale, pad_x, visible);

    // 1px accent frame (top + sides, resting seamlessly on top of the M-x bar)
    fill_rect(
        buf,
        buf_w,
        buf_h,
        g.box_x - 1,
        g.box_y - 1,
        g.box_w + 2,
        g.box_h + 1,
        theme.status_accent,
        0,
        bar_y,
    );
    fill_rect(
        buf,
        buf_w,
        buf_h,
        g.box_x,
        g.box_y,
        g.box_w,
        g.box_h,
        theme.status_bg,
        0,
        bar_y,
    );

    let content_x = g.box_x as f32 + g.pad;
    let content_w = (g.box_w as f32 - g.pad * 2.0).max(80.0);
    let cmd_col_w = content_w * 0.48;
    let desc_x = content_x + cmd_col_w;
    let desc_w = (content_w - cmd_col_w - 8.0 * scale).max(60.0);

    let end_idx = (palette.scroll_offset + visible).min(palette.matches.len());
    for (row_i, idx) in (palette.scroll_offset..end_idx).enumerate() {
        let scored = &palette.matches[idx];
        let y = g.list_y + row_i as f32 * g.row_h;
        if y + g.row_h > bar_y as f32 {
            break;
        }
        let is_sel = idx == palette.selected;
        if is_sel {
            fill_rect(
                buf,
                buf_w,
                buf_h,
                content_x.round() as i32,
                y.round() as i32,
                content_w.round() as i32,
                g.row_h.round() as i32,
                theme.selection,
                g.box_y,
                bar_y,
            );
        }
        let prefix = if is_sel { "› " } else { "  " };
        let base_color = if is_sel {
            theme.foreground
        } else {
            theme.status_fg
        };
        draw_highlighted_command_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            prefix,
            &scored.candidate.command,
            &scored.matched_chars,
            family_name,
            g.small_font,
            g.row_h,
            content_x + 4.0 * scale,
            y + (g.row_h - g.small_font) * 0.14,
            cmd_col_w - 10.0 * scale,
            base_color,
            theme.status_accent,
            g.box_y,
            bar_y,
        );
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            &scored.candidate.description,
            family_name,
            (g.small_font * 0.90).max(10.0),
            g.row_h,
            desc_x,
            y + (g.row_h - g.small_font) * 0.16,
            desc_w,
            if is_sel {
                theme.status_fg
            } else {
                theme.gutter_fg
            },
            false,
            true,
            g.box_y,
            bar_y,
        );
    }
}

struct MenuCardGeometry {
    card_x: i32,
    card_y: i32,
    card_w: i32,
    card_h: i32,
    pad: f32,
    row_h: f32,
    small_font: f32,
    tab_y: f32,
    list_y: f32,
}

fn menu_card_geometry(
    buf_w: usize,
    buf_h: usize,
    font_px: f32,
    line_px: f32,
    scale: f32,
    item_count: usize,
) -> MenuCardGeometry {
    let small_font = (font_px * 0.90).max(11.0);
    let row_h = (line_px * 1.06).round();
    let pad = (18.0 * scale).round();
    let card_w = ((buf_w as f32 * 0.68).clamp(320.0 * scale, 560.0 * scale)).round() as i32;
    let rows_total = item_count.max(3) as f32 + 3.2;
    let card_h = ((rows_total * row_h + pad * 2.0).min(buf_h as f32 * 0.86)).round() as i32;
    let card_x = ((buf_w as i32 - card_w) / 2).max(8);
    let card_y = ((buf_h as i32 - card_h) / 2).max(8);
    let tab_y = card_y as f32 + pad;
    let list_y = tab_y + row_h * 1.45;
    MenuCardGeometry {
        card_x,
        card_y,
        card_w,
        card_h,
        pad,
        row_h,
        small_font,
        tab_y,
        list_y,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_menu_overlay(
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
    menu: &MenuState,
    active_scratch: &std::path::Path,
    active_theme: ThemePreset,
    active_keymap: KeybindPreset,
) {
    // Dim background subtly
    for px in buf.iter_mut() {
        let bg = u32_to_rgb(*px);
        *px = bg.blend(theme.status_bg, 150).to_u32();
    }

    let item_count = match menu.tab {
        MenuTab::Notes => menu.notes.len() + 1,
        MenuTab::Themes => ThemePreset::ALL.len(),
        MenuTab::Keybinds => KeybindPreset::ALL.len() + 1,
    };
    let g = menu_card_geometry(buf_w, buf_h, font_px, line_px, scale, item_count);

    // 1px accent border + card background
    fill_rect(
        buf,
        buf_w,
        buf_h,
        g.card_x - 1,
        g.card_y - 1,
        g.card_w + 2,
        g.card_h + 2,
        theme.status_accent,
        0,
        buf_h as i32,
    );
    fill_rect(
        buf,
        buf_w,
        buf_h,
        g.card_x,
        g.card_y,
        g.card_w,
        g.card_h,
        theme.background,
        0,
        buf_h as i32,
    );

    // Tab bar
    let tab_area_w = g.card_w as f32 - g.pad * 2.0;
    let tab_w = tab_area_w / MenuTab::ALL.len() as f32;
    for (i, &tab) in MenuTab::ALL.iter().enumerate() {
        let tx = g.card_x as f32 + g.pad + i as f32 * tab_w;
        let is_active = tab == menu.tab;
        if is_active {
            fill_rect(
                buf,
                buf_w,
                buf_h,
                tx.round() as i32,
                g.tab_y.round() as i32,
                (tab_w - 4.0 * scale).round() as i32,
                g.row_h.round() as i32,
                theme.active_line,
                g.card_y,
                g.card_y + g.card_h,
            );
            // Subtle bottom accent underline on active tab
            fill_rect(
                buf,
                buf_w,
                buf_h,
                tx.round() as i32,
                (g.tab_y + g.row_h - 2.0 * scale).round() as i32,
                (tab_w - 4.0 * scale).round() as i32,
                (2.0 * scale).round().max(1.0) as i32,
                theme.status_accent,
                g.card_y,
                g.card_y + g.card_h,
            );
        }
        let color = if is_active {
            theme.heading
        } else {
            theme.status_fg
        };
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            tab.label(),
            family_name,
            g.small_font,
            g.row_h,
            tx + 8.0 * scale,
            g.tab_y + (g.row_h - g.small_font) * 0.15,
            tab_w - 14.0 * scale,
            color,
            is_active,
            false,
            g.card_y,
            g.card_y + g.card_h,
        );
    }

    // Build rows for active tab
    let mut rows: Vec<(String, String, bool)> = Vec::new();
    match menu.tab {
        MenuTab::Notes => {
            let active_norm = normalize_path(active_scratch);
            for usage in &menu.notes {
                let is_cur = normalize_path(std::path::Path::new(&usage.path)) == active_norm;
                let left = file_label(&usage.path);
                let right = if is_cur {
                    format!("active · {}×", usage.count)
                } else if usage.count > 0 {
                    format!("{}×", usage.count)
                } else {
                    "note".to_string()
                };
                rows.push((left, right, is_cur));
            }
            rows.push((
                "+ New scratch file...".to_string(),
                "create".to_string(),
                false,
            ));
        }
        MenuTab::Themes => {
            for &preset in ThemePreset::ALL {
                let is_cur = preset == active_theme;
                let right = if is_cur { "active" } else { "" };
                rows.push((
                    preset.display_name().to_string(),
                    right.to_string(),
                    is_cur,
                ));
            }
        }
        MenuTab::Keybinds => {
            for &preset in KeybindPreset::ALL {
                let is_cur = preset == active_keymap;
                let right = if is_cur { "active" } else { "" };
                rows.push((
                    preset.display_name().to_string(),
                    right.to_string(),
                    is_cur,
                ));
            }
            rows.push((
                "Custom (edit config.toml)".to_string(),
                "Ctrl-,".to_string(),
                false,
            ));
        }
    }

    let content_x = g.card_x as f32 + g.pad;
    let content_w = g.card_w as f32 - g.pad * 2.0;
    let footer_y = (g.card_y + g.card_h) as f32 - g.pad - g.row_h * 0.9;

    if menu.creating_note {
        let prompt = format!("New note name: {}█", menu.new_note_input);
        fill_rect(
            buf,
            buf_w,
            buf_h,
            content_x.round() as i32,
            g.list_y.round() as i32,
            content_w.round() as i32,
            g.row_h.round() as i32,
            theme.selection,
            g.card_y,
            g.card_y + g.card_h,
        );
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            &prompt,
            family_name,
            g.small_font,
            g.row_h,
            content_x + 8.0 * scale,
            g.list_y + (g.row_h - g.small_font) * 0.15,
            content_w - 16.0 * scale,
            theme.status_accent,
            true,
            false,
            g.card_y,
            g.card_y + g.card_h,
        );
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            "Saved under $XDG_DATA_HOME/agdelt/<name>.md",
            family_name,
            (g.small_font * 0.9).max(10.0),
            g.row_h,
            content_x + 8.0 * scale,
            g.list_y + g.row_h * 1.35,
            content_w - 16.0 * scale,
            theme.gutter_fg,
            false,
            false,
            g.card_y,
            g.card_y + g.card_h,
        );
    } else {
        for (i, (left, right, is_active)) in rows.iter().enumerate() {
            let y = g.list_y + i as f32 * g.row_h;
            if y + g.row_h > footer_y {
                break;
            }
            let is_sel = i == menu.selected;
            if is_sel {
                fill_rect(
                    buf,
                    buf_w,
                    buf_h,
                    content_x.round() as i32,
                    y.round() as i32,
                    content_w.round() as i32,
                    g.row_h.round() as i32,
                    theme.selection,
                    g.card_y,
                    g.card_y + g.card_h,
                );
            }
            let left_color = if is_sel {
                theme.foreground
            } else if *is_active {
                theme.heading
            } else {
                theme.status_fg
            };
            let prefix = if is_sel { "› " } else { "  " };
            let label = format!("{prefix}{left}");
            draw_single_line_text(
                buf,
                buf_w,
                buf_h,
                font_system,
                swash_cache,
                &label,
                family_name,
                g.small_font,
                g.row_h,
                content_x + 6.0 * scale,
                y + (g.row_h - g.small_font) * 0.15,
                content_w * 0.70,
                left_color,
                is_sel || *is_active,
                false,
                g.card_y,
                g.card_y + g.card_h,
            );
            if !right.is_empty() {
                let right_color = if *is_active {
                    theme.status_accent
                } else {
                    theme.gutter_fg
                };
                draw_single_line_text(
                    buf,
                    buf_w,
                    buf_h,
                    font_system,
                    swash_cache,
                    right,
                    family_name,
                    (g.small_font * 0.90).max(10.0),
                    g.row_h,
                    content_x + content_w * 0.55,
                    y + (g.row_h - g.small_font) * 0.18,
                    content_w * 0.45 - 8.0 * scale,
                    right_color,
                    false,
                    true,
                    g.card_y,
                    g.card_y + g.card_h,
                );
            }
        }
    }

    // Footer hint
    let footer = if menu.creating_note {
        "Enter create  ·  Esc cancel"
    } else if menu.tab == MenuTab::Themes {
        "Up/Down preview  ·  Enter save  ·  Tab switch  ·  Esc cancel"
    } else {
        "Up/Down move  ·  Enter select  ·  Tab / 1-3 switch  ·  Esc close"
    };
    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        footer,
        family_name,
        (g.small_font * 0.86).max(10.0),
        g.row_h,
        content_x + 6.0 * scale,
        footer_y,
        content_w - 12.0 * scale,
        theme.gutter_fg,
        false,
        false,
        g.card_y,
        g.card_y + g.card_h,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_passphrase_overlay(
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
    state: &PassphrasePromptState,
) {
    for px in buf.iter_mut() {
        let bg = u32_to_rgb(*px);
        *px = bg.blend(theme.status_bg, 185).to_u32();
    }

    let small_font = (font_px * 0.88).max(11.0);
    let tiny_font = (font_px * 0.78).max(10.0);
    let row_h = (line_px * 1.05).round();
    let pad = (20.0 * scale).round();
    let card_w = ((buf_w as f32 * 0.74).clamp(360.0 * scale, 620.0 * scale)).round() as i32;
    let card_h = (row_h * 5.6 + pad * 2.0).round() as i32;
    let card_x = ((buf_w as i32 - card_w) / 2).max(8);
    let card_y = ((buf_h as i32 - card_h) / 2).max(8);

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

    let (title, prompt_label, caveat) = match &state.flow {
        Some(PassphraseFlow::UnlockExisting { path }) => (
            format!("Unlock secret note — {}", file_label(&path.to_string_lossy())),
            "Passphrase:",
            "Argon2id + ChaCha20-Poly1305 · Enter unlocks · Esc cancels",
        ),
        Some(PassphraseFlow::CreateNew { path, first_pass }) => (
            format!("New secret note — {}", file_label(&path.to_string_lossy())),
            if first_pass.is_some() {
                "Confirm passphrase:"
            } else {
                "Set passphrase:"
            },
            "Caveat emptor: convenience encryption (0600, no plaintext backups) — not a replacement for pass.",
        ),
        Some(PassphraseFlow::RekeyCurrent { first_pass }) => (
            "Change secret note passphrase".to_string(),
            if first_pass.is_some() {
                "Confirm new passphrase:"
            } else {
                "New passphrase:"
            },
            "Caveat emptor: lost passphrases cannot be recovered — not a replacement for pass.",
        ),
        None => (
            "Secret note".to_string(),
            "Passphrase:",
            "Esc cancels",
        ),
    };

    let content_x = card_x as f32 + pad;
    let content_w = (card_w as f32 - pad * 2.0).max(80.0);
    let mut y = card_y as f32 + pad;

    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        &title,
        family_name,
        font_px,
        line_px,
        content_x,
        y,
        content_w,
        theme.heading,
        true,
        false,
        card_y,
        card_y + card_h,
    );
    y += row_h * 1.15;

    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        prompt_label,
        family_name,
        small_font,
        line_px,
        content_x,
        y,
        content_w,
        theme.status_fg,
        false,
        false,
        card_y,
        card_y + card_h,
    );
    y += row_h * 0.95;

    // Masked input box (`••••••█`)
    let box_y = y.round() as i32;
    let box_h = (row_h * 1.05).round() as i32;
    fill_rect(
        buf,
        buf_w,
        buf_h,
        content_x.round() as i32,
        box_y,
        content_w.round() as i32,
        box_h,
        theme.active_line,
        card_y,
        card_y + card_h,
    );
    let masked = format!("{}█", "•".repeat(state.input.chars().count()));
    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        &masked,
        family_name,
        font_px,
        line_px,
        content_x + 8.0 * scale,
        y + (box_h as f32 - line_px) * 0.5,
        (content_w - 16.0 * scale).max(40.0),
        theme.foreground,
        false,
        false,
        card_y,
        card_y + card_h,
    );
    y += row_h * 1.35;

    if let Some(err) = &state.error {
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            err,
            family_name,
            small_font,
            line_px,
            content_x,
            y,
            content_w,
            theme.syn_variable,
            true,
            false,
            card_y,
            card_y + card_h,
        );
    } else {
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            caveat,
            family_name,
            tiny_font,
            line_px,
            content_x,
            y,
            content_w,
            theme.comment,
            false,
            false,
            card_y,
            card_y + card_h,
        );
    }
    y += row_h * 1.0;

    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        "Enter submit  ·  Ctrl-u clear  ·  Esc cancel",
        family_name,
        tiny_font,
        line_px,
        content_x,
        y,
        content_w,
        theme.gutter_fg,
        false,
        false,
        card_y,
        card_y + card_h,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_babel_confirm_overlay(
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
    pending: &PendingBabelConfirm,
    timeout_secs: u64,
) {
    // Dim backdrop
    let backdrop = Rgb::new(0, 0, 0);
    for px in buf.iter_mut() {
        *px = u32_to_rgb(*px).blend(backdrop, 150).to_u32();
    }

    let elevated = pending.risk.is_elevated();
    let pad = (18.0 * scale).round();
    let small_font = (font_px * 0.88).max(10.5);
    let tiny_font = (font_px * 0.78).max(9.5);
    let row_h = (line_px * 0.98).round();

    let code_lines: Vec<&str> = pending.block.code.lines().collect();
    let preview_count = code_lines.len().clamp(1, 6);
    let extra_lines = code_lines.len().saturating_sub(6);

    let extra_risk_rows = if elevated { 2.0 } else { 1.0 };
    let preview_h = (preview_count as f32 + if extra_lines > 0 { 1.0 } else { 0.0 }) * row_h * 0.92
        + 12.0 * scale;

    let card_w = ((buf_w as f32 * 0.76).min(740.0 * scale).max(340.0 * scale))
        .min((buf_w as f32 - 24.0).max(160.0))
        .round() as i32;
    let card_h = (pad * 2.0 + row_h * (3.6 + extra_risk_rows) + preview_h)
        .min((buf_h as f32 - 24.0).max(180.0))
        .round() as i32;
    let card_x = (buf_w as i32 - card_w) / 2;
    let card_y = (buf_h as i32 - card_h) / 2;

    let border_color = if elevated {
        theme.syn_variable
    } else {
        theme.status_accent
    };
    fill_rect(
        buf,
        buf_w,
        buf_h,
        card_x - 2,
        card_y - 2,
        card_w + 4,
        card_h + 4,
        border_color,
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

    let content_x = card_x as f32 + pad;
    let content_w = (card_w as f32 - pad * 2.0).max(100.0);
    let mut y = card_y as f32 + pad;

    let title = if elevated {
        format!(
            "⚠ SYSTEM-TOUCHING CODE — run ```{} via {}?",
            pending.block.language, pending.runner
        )
    } else {
        format!(
            "Execute ```{} code block via {}?",
            pending.block.language, pending.runner
        )
    };
    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        &title,
        family_name,
        font_px,
        line_px,
        content_x,
        y,
        content_w,
        if elevated {
            theme.syn_variable
        } else {
            theme.heading
        },
        true,
        false,
        card_y,
        card_y + card_h,
    );
    y += row_h * 1.15;

    if elevated {
        let reasons = pending.risk.reasons().join(", ");
        let warn_line = format!("Detected: {reasons}");
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            &warn_line,
            family_name,
            small_font,
            line_px,
            content_x,
            y,
            content_w,
            theme.syn_variable,
            true,
            false,
            card_y,
            card_y + card_h,
        );
        y += row_h * 0.95;
    }

    let cwd_str = pending.working_dir.to_string_lossy();
    let notice = format!(
        "Runs unsandboxed with YOUR user privileges · cwd: {cwd_str} · timeout: {timeout_secs}s"
    );
    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        &notice,
        family_name,
        tiny_font,
        line_px,
        content_x,
        y,
        content_w,
        theme.comment,
        false,
        false,
        card_y,
        card_y + card_h,
    );
    y += row_h * 1.05;

    // Code preview box
    let box_y = y.round() as i32;
    let box_h = preview_h.round() as i32;
    fill_rect(
        buf,
        buf_w,
        buf_h,
        content_x.round() as i32,
        box_y,
        content_w.round() as i32,
        box_h,
        theme.active_line,
        card_y,
        card_y + card_h,
    );
    let mut py = y + 6.0 * scale;
    if code_lines.is_empty() {
        draw_single_line_text(
            buf,
            buf_w,
            buf_h,
            font_system,
            swash_cache,
            "(empty code block)",
            family_name,
            small_font,
            line_px,
            content_x + 8.0 * scale,
            py,
            (content_w - 16.0 * scale).max(60.0),
            theme.gutter_fg,
            false,
            false,
            box_y,
            box_y + box_h,
        );
    } else {
        for line in code_lines.iter().take(6) {
            draw_single_line_text(
                buf,
                buf_w,
                buf_h,
                font_system,
                swash_cache,
                line,
                family_name,
                small_font,
                line_px,
                content_x + 8.0 * scale,
                py,
                (content_w - 16.0 * scale).max(60.0),
                theme.code,
                false,
                false,
                box_y,
                box_y + box_h,
            );
            py += row_h * 0.92;
        }
        if extra_lines > 0 {
            let more = format!("... (+{extra_lines} more line(s))");
            draw_single_line_text(
                buf,
                buf_w,
                buf_h,
                font_system,
                swash_cache,
                &more,
                family_name,
                tiny_font,
                line_px,
                content_x + 8.0 * scale,
                py,
                (content_w - 16.0 * scale).max(60.0),
                theme.gutter_fg,
                false,
                false,
                box_y,
                box_y + box_h,
            );
        }
    }
    y += preview_h + row_h * 0.45;

    draw_single_line_text(
        buf,
        buf_w,
        buf_h,
        font_system,
        swash_cache,
        "y / Enter execute  ·  n / Esc cancel  ·  configured in [babel] (Ctrl-,)",
        family_name,
        tiny_font,
        line_px,
        content_x,
        y,
        content_w,
        theme.status_fg,
        false,
        false,
        card_y,
        card_y + card_h,
    );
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

fn is_inside_dir(path: &Path, dir: &Path) -> bool {
    if path.starts_with(dir) {
        return true;
    }
    if let (Ok(cp), Ok(cd)) = (std::fs::canonicalize(path), std::fs::canonicalize(dir)) {
        return cp.starts_with(&cd);
    }
    if let (Some(parent), Ok(cd)) = (path.parent(), std::fs::canonicalize(dir))
        && let Ok(cp) = std::fs::canonicalize(parent)
    {
        return cp.starts_with(&cd);
    }
    false
}

fn resolve_image_path(doc_path: &Path, raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else if let Some(parent) = doc_path.parent() {
        parent.join(p)
    } else {
        p
    }
}

fn decode_png_rgba(path: &Path) -> Result<DecodedImage, String> {
    let file = std::fs::File::open(path).map_err(|_| "file not found".to_string())?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(
        png::Transformations::EXPAND
            | png::Transformations::STRIP_16
            | png::Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|_| "not a valid PNG".to_string())?;
    let info = reader.info();
    let w = info.width;
    let h = info.height;
    if w == 0 || h == 0 || (w as u64) * (h as u64) > 40_000_000 {
        return Err("image dimensions out of range".to_string());
    }
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let out_info = reader
        .next_frame(&mut buf)
        .map_err(|_| "PNG decode failed".to_string())?;
    let bytes = &buf[..out_info.buffer_size()];

    let rgba = match out_info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for chunk in bytes.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for chunk in bytes.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return Err("unsupported PNG color type".to_string()),
    };

    Ok(DecodedImage {
        width: out_info.width,
        height: out_info.height,
        rgba,
    })
}

/// Crisp area-averaged downsampler (keeps screenshots and UI text sharp) with 1:1 fast copy.
fn scale_rgba_area(src: &DecodedImage, dst_w: u32, dst_h: u32) -> Vec<u8> {
    if src.width == dst_w && src.height == dst_h {
        return src.rgba.clone();
    }
    let sw = src.width.max(1) as usize;
    let sh = src.height.max(1) as usize;
    let dw = dst_w.max(1) as usize;
    let dh = dst_h.max(1) as usize;
    let mut out = vec![0u8; dw * dh * 4];

    for dy in 0..dh {
        let y0 = (dy * sh) / dh;
        let y1 = (((dy + 1) * sh).div_ceil(dh)).min(sh).max(y0 + 1);
        for dx in 0..dw {
            let x0 = (dx * sw) / dw;
            let x1 = (((dx + 1) * sw).div_ceil(dw)).min(sw).max(x0 + 1);
            let mut r_sum = 0u64;
            let mut g_sum = 0u64;
            let mut b_sum = 0u64;
            let mut a_sum = 0u64;
            let mut count = 0u64;
            for sy in y0..y1 {
                let row_off = sy * sw * 4;
                for sx in x0..x1 {
                    let off = row_off + sx * 4;
                    r_sum += src.rgba[off] as u64;
                    g_sum += src.rgba[off + 1] as u64;
                    b_sum += src.rgba[off + 2] as u64;
                    a_sum += src.rgba[off + 3] as u64;
                    count += 1;
                }
            }
            let dst_off = (dy * dw + dx) * 4;
            out[dst_off] = (r_sum / count) as u8;
            out[dst_off + 1] = (g_sum / count) as u8;
            out[dst_off + 2] = (b_sum / count) as u8;
            out[dst_off + 3] = (a_sum / count) as u8;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn blit_rgba(
    buf: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    img_w: u32,
    img_h: u32,
    rgba: &[u8],
    clip_min_x: i32,
    clip_min_y: i32,
    clip_max_y: i32,
) {
    let min_x = x.max(clip_min_x.max(0));
    let max_x = (x + img_w as i32).min(buf_w as i32);
    let min_y = y.max(clip_min_y.max(0));
    let max_y = (y + img_h as i32).min(clip_max_y.min(buf_h as i32));
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    let iw = img_w as usize;
    for py in min_y..max_y {
        let sy = (py - y) as usize;
        let src_row = sy * iw * 4;
        let dst_row = py as usize * buf_w;
        for px in min_x..max_x {
            let sx = (px - x) as usize;
            let s = src_row + sx * 4;
            let a = rgba[s + 3];
            if a == 0 {
                continue;
            }
            let fg = Rgb::new(rgba[s], rgba[s + 1], rgba[s + 2]);
            let dst_idx = dst_row + px as usize;
            if a == 255 {
                buf[dst_idx] = fg.to_u32();
            } else {
                let bg = u32_to_rgb(buf[dst_idx]);
                buf[dst_idx] = bg.blend(fg, a).to_u32();
            }
        }
    }
}

fn font_has_italic_face(db: &cosmic_text::fontdb::Database, family_name: &str) -> bool {
    db.faces().any(|f| {
        matches!(
            f.style,
            cosmic_text::fontdb::Style::Italic | cosmic_text::fontdb::Style::Oblique
        ) && f
            .families
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(family_name))
    })
}

#[allow(clippy::too_many_arguments)]
fn populate_text_buffer(
    text_buffer: &mut Buffer,
    font_system: &mut FontSystem,
    lines: &[String],
    hidden: &[bool],
    fold_counts: &std::collections::HashMap<usize, usize>,
    family_name: &str,
    font_px: f32,
    line_px: f32,
    wrap_width: Option<f32>,
    theme: &ResolvedTheme,
    is_toml: bool,
) -> Vec<LineDecorations> {
    let has_native_italic = font_has_italic_face(font_system.db(), family_name);
    let base_attrs = Attrs::new()
        .family(Family::Name(family_name))
        .color(rgb_to_ct(theme.foreground));
    let fold_badge_attrs = base_attrs.color(rgb_to_ct(theme.comment));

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
    let mut md_state = MarkdownHighlightState::default();
    let visible_total = hidden.iter().filter(|&&h| !h).count().max(1);
    let mut decorations: Vec<LineDecorations> = Vec::with_capacity(visible_total);
    let mut emitted_visible = 0usize;

    for (idx, line) in lines.iter().enumerate() {
        // Always advance Markdown fence state even across hidden lines so fenced blocks
        // inside a folded heading never corrupt syntax highlighting below the fold.
        let hl = if is_toml {
            if hidden.get(idx).copied().unwrap_or(false) {
                Vec::new()
            } else {
                highlight_toml_line(line)
            }
        } else {
            highlight_markdown_line_with_state(line, &mut md_state)
        };

        if hidden.get(idx).copied().unwrap_or(false) {
            continue;
        }

        let mut line_dec = LineDecorations::default();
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
                if span.kind.is_italic() {
                    if has_native_italic {
                        attrs = attrs.style(Style::Italic);
                    } else {
                        line_dec.faux_italics.push((span.start, span.end));
                    }
                }
                if span.kind.is_strikethrough() {
                    line_dec.strikes.push((span.start, span.end));
                }
                if span.kind.is_highlight() {
                    line_dec.highlights.push((span.start, span.end));
                }
                if span.kind.is_subscript() {
                    line_dec.subscripts.push((span.start, span.end));
                }
                if span.kind.is_superscript() {
                    line_dec.superscripts.push((span.start, span.end));
                }
                owned_spans.push((line[span.start..span.end].to_string(), attrs));
            }
        }
        decorations.push(line_dec);
        if let Some(&hidden_n) = fold_counts.get(&idx) {
            owned_spans.push((format!("  ··· ({hidden_n})"), fold_badge_attrs));
        }

        emitted_visible += 1;
        if emitted_visible < visible_total {
            owned_spans.push(("\n".to_string(), base_attrs));
        }
    }

    let borrowed: Vec<(&str, Attrs<'_>)> = owned_spans
        .iter()
        .map(|(s, a)| (s.as_str(), *a))
        .collect();

    text_buffer.set_rich_text(font_system, borrowed, base_attrs, Shaping::Advanced);

    // Ensure cosmic-text retains trailing empty visible lines (set_rich_text omits an empty line after final '\n').
    while text_buffer.lines.len() < visible_total {
        text_buffer.lines.push(cosmic_text::BufferLine::new(
            "",
            cosmic_text::LineEnding::Lf,
            cosmic_text::AttrsList::new(base_attrs),
            Shaping::Advanced,
        ));
    }
    text_buffer.shape_until_scroll(font_system, false);
    decorations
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
            "# ───────────────────────── AGDELT SCRATCH ───────────────────────────",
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
        let hidden = vec![false; lines.len()];
        let fold_counts = std::collections::HashMap::new();
        populate_text_buffer(
            &mut buf,
            &mut font_system,
            &lines,
            &hidden,
            &fold_counts,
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

    #[test]
    fn bundled_window_icon_decodes_cleanly() {
        assert!(load_bundled_window_icon().is_some());
    }

    #[test]
    fn inline_png_decoder_and_area_downsampler_produce_expected_dimensions() {
        let tmp = std::env::temp_dir().join("agdelt_test_inline_img.png");
        std::fs::write(&tmp, BUNDLED_ICON_48).unwrap();
        let decoded = decode_png_rgba(&tmp).expect("bundled PNG should decode");
        assert_eq!(decoded.width, 48);
        assert_eq!(decoded.height, 48);
        assert_eq!(decoded.rgba.len(), 48 * 48 * 4);

        let scaled = scale_rgba_area(&decoded, 24, 16);
        assert_eq!(scaled.len(), 24 * 16 * 4);
        assert!(scaled.iter().any(|&b| b > 0));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn bundled_twemoji_renders_full_color_rgba_emoji_pixels() {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(BUNDLED_FONT_REGULAR.to_vec());
        db.load_font_data(BUNDLED_FONT_BOLD.to_vec());
        db.load_font_data(BUNDLED_FONT_EMOJI.to_vec());
        db.set_monospace_family("Fira Mono");
        let mut font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        let mut swash_cache = SwashCache::new();

        // Render pure white foreground text containing colour emojis in both regular and bold runs
        let w = 260usize;
        let h = 64usize;
        let mut pixels = vec![0u32; w * h];
        draw_single_line_text(
            &mut pixels,
            w,
            h,
            &mut font_system,
            &mut swash_cache,
            "Ship 🚀 🎉 ✅",
            "Fira Mono",
            18.0,
            24.0,
            8.0,
            12.0,
            240.0,
            Rgb::new(0xFF, 0xFF, 0xFF),
            true,
            false,
            0,
            h as i32,
        );

        // If Content::Color COLRv0 emoji glyphs rendered properly, pixels must include genuinely
        // chromatic colours (r != g or g != b), NOT just white/grey monochrome masks!
        let chromatic_pixels = pixels
            .iter()
            .filter(|&&px| {
                if px == 0 {
                    return false;
                }
                let rgb = u32_to_rgb(px);
                rgb.r != rgb.g || rgb.g != rgb.b
            })
            .count();
        assert!(
            chromatic_pixels > 40,
            "expected full-colour Twemoji pixels, found only {chromatic_pixels} chromatic pixels"
        );
    }

    #[test]
    fn inline_markdown_styling_renders_without_panicking() {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(BUNDLED_FONT_REGULAR.to_vec());
        db.load_font_data(BUNDLED_FONT_BOLD.to_vec());
        db.load_font_data(BUNDLED_FONT_EMOJI.to_vec());
        db.set_monospace_family("Fira Mono");
        let mut font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        let mut swash_cache = SwashCache::new();
        let mut text_buffer = Buffer::new(&mut font_system, Metrics::new(15.0, 22.0));
        let theme = ResolvedTheme::agdelt_dark();

        let lines: Vec<String> = vec![
            "*k*",
            "*kkkkkkk*",
            "**strong**",
            "***both***",
            "~~wrong~~",
            "*****",
            "*kkkkkkk",
            "**",
            "***",
            "****",
            "~~",
            "~~~",
            "~~~~",
            "==highlighted== H~2~O 2^10^",
            "*a* **b** ***c*** ~~d~~ __e__",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let hidden = vec![false; lines.len()];
        let fold_counts = std::collections::HashMap::new();
        let decs = populate_text_buffer(
            &mut text_buffer,
            &mut font_system,
            &lines,
            &hidden,
            &fold_counts,
            "Fira Mono",
            15.0,
            22.0,
            Some(600.0),
            &theme,
            false,
        );
        assert_eq!(decs.len(), lines.len());
        assert!(!decs[0].faux_italics.is_empty(), "expected faux italic range on *k*");
        assert!(!decs[4].strikes.is_empty(), "expected strikethrough range on ~~wrong~~");
        assert!(!decs[13].highlights.is_empty(), "expected highlight range on ==highlighted==");
        assert!(!decs[13].subscripts.is_empty(), "expected subscript range on H~2~O");
        assert!(!decs[13].superscripts.is_empty(), "expected superscript range on 2^10^");

        let mut glyph_count = 0usize;
        for run in text_buffer.layout_runs() {
            for glyph in run.glyphs {
                let phys = glyph.physical((0.0, run.line_y), 1.0);
                swash_cache.with_pixels(
                    &mut font_system,
                    phys.cache_key,
                    rgb_to_ct(theme.foreground),
                    |_, _, _| {
                        glyph_count += 1;
                    },
                );
            }
        }
        assert!(glyph_count > 0);
    }
}
