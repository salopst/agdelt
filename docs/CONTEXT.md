# agdelt — Project & Agent Context

Read this file first before making changes. It captures settled decisions, architecture, invariants, and guardrails so new sessions do not re-litigate resolved questions or break subtle behavior.

## 1. What `agdelt` is

`agdelt` ("silver tablet") is a fast, minimalist, single-binary Markdown scratchpad written in Rust for Linux desktops (Wayland + X11, portable to other `winit` targets).

- **Workflow:** **"Invoke. Type. Quit."** Bound to a WM shortcut (e.g., `Super+n`), opens immediately onto a fresh timestamped Markdown entry at the top of a persistent scratch file, saves automatically, and dismisses cleanly.
- **Origin:** A zero-dependency Rust rewrite of a personal bash script (`micro-scratch.sh`) that launched a terminal running `micro`. The document format (banner, horizontal rule, timestamp heading, empty-entry pruning) preserves that workflow.
- **Zero external runtime dependencies:** No terminal emulator, no GTK/Qt, no GPU driver requirement (CPU rendering via `softbuffer` + `cosmic-text`), and a bundled monospace font (`Fira Mono`).

## 2. Settled Decisions

| Topic | Decision | Source / Notes |
|---|---|---|
| Name & casing | Always lowercase `agdelt` in UI, window titles, wordmarks, and CLI | `agdelt-branding.md` §8 |
| App ID | `uk.yearl.agdelt` | Reverse-DNS (author's domain, lowercase per branding) for Wayland `app_id`, X11 `WM_CLASS`, `.desktop`, icons, and Flatpak |
| Repository | `https://github.com/salopst/agdelt` | Public GitHub repo |
| License | **MIT** (`LICENSE`), with bundled **Fira Mono** under **SIL OFL 1.1** (`assets/fonts/OFL.txt`) | Audited `Cargo.lock`: all deps are permissive (or file-level weak copyleft `option-ext` MPL-2.0) |
| Config file | `$XDG_CONFIG_HOME/agdelt/config.toml` (fallback `~/.config/agdelt/config.toml`) | Optional; works with zero config |
| Default notes file | `$XDG_DATA_HOME/agdelt/00-scratch.md` (fallback `~/.local/share/agdelt/00-scratch.md`) | Precedence: CLI arg > `AGDELT_SCRATCH_FILE` > `document.file` > default |
| State / backups | `$XDG_STATE_HOME/agdelt/` (fallback `~/.local/state/agdelt/`) | Planned for quit backups (`backups/`) and file-frequency state |
| Runtime locks/IPC | `$XDG_RUNTIME_DIR/agdelt/` (fallback `/tmp/agdelt-<uid>/`) | Keyed by canonical target-file path hash |
| Brand & visual rules | Follow `agdelt-branding.md` strictly | Palette (`#0B1020`, `#111A2E`, `#E8ECF4`, `#9AA6BD`, `#CFE0F5`, `#B8912F` gold tick only), icon grid/recipes, terse voice |

## 3. Codebase Map

Total footprint is ~5.7k LOC across 9 modules in `src/` with no workspace sub-crates:

- `src/main.rs` — Manual zero-dep CLI parser (`-f/--file`, `-c/--config`, `--focus`, `--reopen`, `--toggle`, `--init-config`, `-V/--version`, `-h/--help`), startup wiring, and exit handling.
- `src/complete.rs` — Emacs Orderless + flex-fuzzy completion engine (space-separated out-of-order terms, `!negation`, matched-char indices) and dynamic `M-x` command catalog for the Vertico minibuffer popup.
- `src/config.rs` — `Config` TOML schema (`[document]`, `[backups]`, `[window]`, `[editor]`, `[images]`, `[theme]`, `[keybindings]`), XDG path helpers, comment-preserving setting persistence, and starter config template.
- `src/document.rs` — Target-file resolution, `ScratchDocument` load/banner/entry-prepending, empty-entry pruning, timestamped quit backups + retention, and crash-safe `atomic_write` (temp file in same directory + `sync_all` + `rename`).
- `src/history.rs` — Multi-file open-frequency tracking in `$XDG_STATE_HOME/agdelt/history.toml`, top-5 ranking with `$XDG_DATA_HOME/agdelt/*.md` discovery, note-name sanitization, and `document.max_files` enforcement.
- `src/editor.rs` — Pure, UI-independent text buffer & editing engine (`Editor`, `Cursor`, `EditorMode`, `ActionEffect`, kill-ring, grouped undo/redo up to 500 states, incremental find, Emacs mark mode, line duplication/movement, commenting).
- `src/keymap.rs` — `KeybindPreset` (`agdelt-default`, `cua`, `emacs`, `nano`, `micro`), `KeyStroke` parser (supports both `Ctrl-a` and micro-style `CtrlA` shorthand, plus comma-chained action lists), user override layering, and dynamic help-overlay entries.
- `src/syntax.rs` — Lightweight single-line Markdown and TOML tokenizers.
- `src/themes.rs` — Built-in theme presets (`agdelt`, `agdelt-light`, `catppuccin-mocha/latte`, `gruvbox-dark/light`, `solarized-dark/light`, `everforest-dark/light`), `Rgb`, `ResolvedTheme` (including gold `#B8912F` saved tick), and name/alias parsing.
- `src/clipboard.rs` — System clipboard wrapper (`arboard` with `wayland-data-control`) for text copy/paste and PNG image pasting into `./<assets_dir>/` with collision-free naming.
- `src/ipc.rs` — Single-instance per-file coordination on Unix using `flock` + Unix domain socket (`FOCUS [token]`, `TOGGLE`, `REOPEN` with cursor handoff).
- `src/profile.rs` — Opt-in startup latency profiler (`AGDELT_PROFILE_STARTUP=1`, `AGDELT_PROFILE_EXIT=1`).
- `src/ui.rs` — `winit` event loop (`ApplicationHandler`), `softbuffer` pixel framebuffer renderer, `cosmic-text` shaping/glyph rasterization with bundled `FiraMono-{Regular,Bold}.otf` (lazy system-font loading), in-app `Ctrl+,` `config.toml` editing, mouse/scroll handling, find/command/help overlays, debounced autosave, and Unix `SIGINT`/`SIGTERM` clean-save handler.

## 4. Key Invariants & Subtle Behaviors

Do not accidentally regress these when editing:

1. **Document layout & empty-entry pruning (`src/document.rs`):**
   - Line 0: banner; lines 1–2: blank; line 3: entry rule (`────...`); line 4: timestamp (`##  %a %F %H:%M`); line 5: blank; line 6: initial cursor line.
   - If the user opens and quits without typing in the new entry, `prune_empty_top_entry` drops lines `3..next_rule`. If nothing was written during the session, disk is **not touched** so file `mtime` is preserved (and non-existent files are not created empty).
   - `--reopen` hands off `(line, col)` over IPC and opens with `prepend_new_entry = false` so no duplicate timestamp is inserted.
2. **Cursor UTF-8 safety (`src/editor.rs`):**
   - `Cursor.col` is a byte offset within `lines[cursor.line]` and **must always lie on a valid UTF-8 char boundary**.
3. **Pure editor vs. side effects (`src/editor.rs` ↔ `src/ui.rs`):**
   - `Editor` methods never touch disk, clipboard, or windowing; they return `Vec<ActionEffect>` which `ScratchApp::handle_effects` executes. Keep new features following this boundary so unit tests stay fast and headless.
   - **Narrowing save safety:** All disk saves/finalizes must pass `&editor.full_lines()` (never `&editor.lines`) so narrowed buffers always splice hidden prefix/suffix back safely on save, autosave, quit, and backup.
4. **Atomic writes:**
   - All document and config writes should use temp-file-in-same-dir + `sync_all` + `rename` so crashes or power loss never truncate notes.
5. **Single-instance per file:**
   - Locks/sockets are hashed by target file path, allowing different scratch files to be open concurrently while preventing duplicate windows for the same file.
6. **Release profile (`Cargo.toml`):**
   - `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"` — intentionally optimized for binary size and fast cold start.

## 5. Build, Test & Verification

```sh
cargo test                 # Fast headless unit suite (document, editor, keymap, config, syntax, clipboard, ipc, font rendering)
cargo build --release      # Produces ./target/release/agdelt
./target/release/agdelt --help
./target/release/agdelt --version
```

- Prefer adding unit tests for all non-GUI logic (`config`, `document`, `editor`, `keymap`, `syntax`, `ipc`, backups, presets).
- Avoid adding external runtime dependencies or heavyweight crates (no `clap`, no `tokio` runtime, no GPU stack) unless there is a compelling, discussed reason.

## 6. Guardrails & Non-Goals

- **No daemon mode:** Startup benchmark (`docs/startup-benchmark.md`) showed `FontSystem::new()` was 90% of cold start (~467 ms); switching to bundled-only font loading by default dropped median time-to-first-frame to **73 ms** on Wayland. Keep bundled-only font loading as default (`editor.load_system_fonts = false`), and do not add a background daemon.
- **Respect `agdelt-branding.md`:** No gradients, drop shadows, or extra shapes in icons; gold (`#B8912F`) is reserved strictly for the saved tick; copy stays terse and free of exclamation marks or marketing fluff.
- **Vi modal editing is separate:** Do not try to fake Vim via a keybind preset; modal editing is its own future input-model feature (`TODO2`).
- **Keep `docs/WORKPLAN.md` as the single roadmap:** TODOs stay internal in `docs/WORKPLAN.md`, not in `README.md`. Keep `README.md` focused on user-facing usage and features.
