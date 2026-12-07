# agdelt — Internal Workplan

Internal roadmap organized into milestones with dependencies, design notes, and acceptance criteria. (Keep TODO tracking here rather than in `README.md`.)

See `docs/CONTEXT.md` for architecture/invariants and `agdelt-branding.md` for visual, palette, and icon rules.

---

## Milestone 1 — Foundation, Rename & Repo Launch

**Goal:** Align code, packaging metadata, licensing, docs, and GitHub hosting under the `agdelt` identity.

- [x] `git init` and `.gitignore` (exclude `/target`, editor swap files).
- [x] Complete rename from `micro-scratch` to `agdelt` across `Cargo.toml` and `src/` (`app_id = "uk.yearl.agdelt"`, `AGDELT_SCRATCH_FILE`, `~/.config/agdelt/config.toml`, runtime dir `agdelt`).
- [x] Set default notes file to `$XDG_DATA_HOME/agdelt/00-scratch.md` (fallback `~/.local/share/agdelt/00-scratch.md`).
- [x] Audit dependency licenses and add `LICENSE` (MIT) + `assets/fonts/OFL.txt` (Fira Mono SIL OFL 1.1).
- [x] Add `docs/CONTEXT.md` and `docs/WORKPLAN.md`; clean up `README.md`.
- [x] Initial commit and push to `https://github.com/salopst/agdelt`.

**Acceptance criteria:** `cargo test` and `cargo build --release` succeed; `./target/release/agdelt --help` reflects `agdelt` paths and flags; repo is pushed to `main` on GitHub.

---

## Milestone 2 — Brand Icons, `.desktop` Integration & Brand Palette

**Blocks:** `.desktop` entry, Flatpak packaging, window icon.

### 2.1 Icons (`assets/icons/hicolor/` & `assets/brand/`)
- [x] Individually drawn, pixel-snapped vector & raster icons per `agdelt-branding.md` §5–6:
  - Sizes: `16`, `24`, `32`, `48`, `128` PNGs + `scalable/apps/uk.yearl.agdelt.svg` in `assets/icons/hicolor/`.
  - Recipe A (primary) and Recipe B (crescent alternate), state artwork, proofs, coordinates, lockup, and store promo in `assets/brand/`.
  - Embedded `48×48` RGBA icon into the binary via `winit::window::Icon` (`load_bundled_window_icon()`).

### 2.2 Desktop Entry (`packaging/uk.yearl.agdelt.desktop`)
- [x] Standard Freedesktop `.desktop` file (`Name=agdelt`, `Exec=agdelt %f`, `Icon=uk.yearl.agdelt`, `StartupWMClass=uk.yearl.agdelt`, `StartupNotify=true`, `Categories=Utility;TextEditor;`, `MimeType=text/markdown;text/plain;`).
- [x] Added `./packaging/install-launcher.sh` for local install into `$XDG_DATA_HOME/applications/` and `$XDG_DATA_HOME/icons/hicolor/` and starter `packaging/uk.yearl.agdelt.yml` Flatpak manifest.

### 2.3 Brand Palette as Default Theme & Gold Saved Tick
- [x] Made `agdelt` (`agdelt-branding.md` §4: ground `#0B1020`, surface `#111A2E`, ink `#E8ECF4`, lunar `#9AA6BD`, quicksilver `#CFE0F5`) the default dark theme in `src/themes.rs`.
- [x] Reserved `gold` (`#B8912F`) strictly for the transient 400ms geometric saved-tick indicator in the status bar (`agdelt-branding.md` §4 & §7).

**Acceptance criteria:** Icons pass pixel-grid & 16px legibility check; desktop launcher displays icon and matches running window `app_id`; status bar flashes gold saved tick on save.

---

## Milestone 3 — Backup Safety, Config Ergonomics & Startup Spike

### 3.1 Timestamped Quit Backups with Retention
- [x] Location: `$XDG_STATE_HOME/agdelt/backups/` (fallback `~/.local/state/agdelt/backups/`), overridable via `[backups] dir`.
- [x] Trigger: On quit (`finalize_with_backup`), only when the document was actually saved (`FinalizeOutcome::Saved` or `PrunedAndSaved`; skipped when `PrunedUntouched` or editing raw config).
- [x] Filename format: `<stem>-YYYYMMDD-HHMMSS[-N].<ext>` with collision-free suffixing and atomic writes.
- [x] Retention under `[backups]`: `enabled = true`, `max_count = 30`, `max_age_days = 30`, pruned strictly per source stem. Backup errors are non-fatal warnings on stderr.
- [x] Unit tests covering untouched skip, save backup, per-stem isolation, count retention, and age pruning.

### 3.2 Open `config.toml` with `Ctrl+,`
- [x] Bound `Ctrl-,` (and `Alt-x config`) to `OpenConfig` in `src/keymap.rs` and `src/editor.rs`.
- [x] Auto-creates `config.toml` from `Config::starter_template()` if missing, stashes the active scratch session (buffer, cursor, undo stack, scroll), and opens `config.toml` raw in-app with TOML highlighting and `# ` commenting.
- [x] `Ctrl-s` saves `config.toml` and hot-reloads config/theme/keybindings immediately; debounced autosave is disabled while editing config; `Ctrl-,` again saves (if dirty), reloads, and restores the exact scratch session.

### 3.3 Spike: Cold-Start Latency Measurement (Gate for Daemon Mode)
- [x] Added opt-in profiler (`src/profile.rs`, `AGDELT_PROFILE_STARTUP=1`, `AGDELT_PROFILE_EXIT=1`).
- [x] Measured real Wayland runs and documented findings in `docs/startup-benchmark.md`:
  - Baseline `FontSystem::new()` spent **466.75 ms** scanning system fonts (**524.72 ms** median to first frame).
  - Switching to bundled-only font loading by default (`editor.load_system_fonts = false`, auto-enabled when `font_family` is set) dropped `font_system_ready` to **0.94 ms** and median time-to-first-frame to **73.21 ms** (**7.2× faster**).
- [x] **Decision:** Daemon mode closed as unnecessary; cold launch is already sub-100ms without systemd complexity.

---

## Milestone 4 — Built-In Themes & Keybind Presets

### 4.1 Theme Pack (`src/themes.rs`, `src/config.rs`, `src/editor.rs`, `src/ui.rs`)
- [x] Expanded `ThemePreset` to 10 named dark + light presets (`agdelt` / `agdelt-light`, `catppuccin-mocha` / `catppuccin-latte`, `gruvbox-dark` / `gruvbox-light`, `solarized-dark` / `solarized-light`, `everforest-dark` / `everforest-light`), preserving `dark` / `light` and short family aliases.
- [x] Hex overrides in `[theme]` continue to layer cleanly on top of any selected preset.
- [x] Extended `Alt-x` commands: `theme` (toggle dark/light within current family), `theme <name>` (with alias & prefix matching), `theme next` / `theme prev`, and `theme list` / `themes`.

### 4.2 Keybind Presets (`src/keymap.rs`, `src/config.rs`, `src/editor.rs`, `src/ui.rs`)
- [x] Added `KeybindPreset` (`editor.keybind_preset`, also accepted as `[keybindings] preset = ...`):
  - `agdelt-default` — hybrid micro/Emacs defaults
  - `cua` — standard desktop (`Ctrl-a/c/x/v/z/y/d/f/s/q`, `Shift+Arrows`)
  - `emacs` — Emacs/Readline single-stroke bindings (`Ctrl-a/e/p/n/b/f/k/u/w/y/s/r/g`, `Alt-b/f/w/s/;`)
  - `nano` — Nano-familiar (`Ctrl-o` save, `Ctrl-x` quit, `Ctrl-k` cut, `Ctrl-u` uncut/yank, `Ctrl-w` find, `Ctrl-g` help)
  - `micro` — stock `micro` defaults (`Ctrl-e` command bar, `Ctrl-g` help, `Ctrl-y` redo, `Ctrl-d` duplicate)
- [x] User `[keybindings]` table always applies after the chosen preset; `Alt-x keymap <name|next|prev|list>` switches live.
- [x] Help overlay (`Ctrl-h` / `F1` / active help key) and status-bar help hint dynamically reflect the active preset and user overrides.

---

## Milestone 5 — Minimal Menu & Multi-File Scratchpad

**Design constraint:** Keep the "Invoke. Type. Quit." chrome quiet. The menu stays hidden until summoned (`F2`, `Alt-m`, or `Alt-x menu`) and never adds a permanent menu bar.

### 5.1 Multi-File Notes Scheme (`src/history.rs`, `src/config.rs`, `src/ui.rs`)
- [x] Notes live in `$XDG_DATA_HOME/agdelt/` (`00-scratch.md` default + user-created `<name>.md`) up to configurable `document.max_files` (default `10`, `0` = unlimited).
- [x] Track open frequency and recency in `$XDG_STATE_HOME/agdelt/history.toml` via atomic writes (`FileHistory`).
- [x] Live file switching inside a running window: acquires target IPC lock (or reports if already open in another window), finalizes/backs up current document, opens target with fresh timestamp entry, swaps IPC listener, and updates window title.

### 5.2 Basic Menu Overlay (`src/ui.rs`, `src/config.rs`)
- [x] Compact keyboard-navigable + mouse-clickable overlay (`F2` / `Alt-m` / `Alt-x menu`, `Tab` / `Left`/`Right` / `1-3` tabs, `Up`/`Down`/`j`/`k`, `Enter`, `Esc`):
  1. **Notes** — top 5 files by frequency + inline `+ New scratch file...` prompt.
  2. **Themes** — live preview across all 10 built-in presets; `Enter` persists `[theme] preset` to `config.toml` (preserving comments & overrides), `Esc` reverts preview.
  3. **Keybinds** — select any of the 5 presets (persisting `[editor] keybind_preset` to `config.toml`) or jump straight to `Custom (edit config.toml)`.

---

## Milestone 6 — Distribution & Future Input Model (`TODO2`)

### 6.1 Cargo & Flatpak Distribution
- **Depends on:** Milestone 2 (`.desktop` + icons).
- **Cargo:** Verify `cargo package --list` includes `LICENSE`, `assets/fonts/OFL.txt`, fonts, and icons; publish to crates.io (`cargo install agdelt`).
- **Flatpak:** Expand starter `packaging/uk.yearl.agdelt.yml` with pinned upstream sources, offline Cargo vendoring (`flatpak-cargo-generator`), and AppStream metainfo XML (`uk.yearl.agdelt.metainfo.xml`).

### 6.2 Vi-Like Modal Editing
- **Separate input model, not a keybind preset.**
- Requires an explicit `InputModel` (`Modeless` vs `Modal(ViMode::{Normal, Insert, Visual, VisualLine, Command})`), operator-pending state (`d`, `c`, `y` + motions like `w`, `$`, `dd`, `ciw`), count prefixes (`3j`), register/yank integration with the existing kill-ring, and block vs. bar cursor rendering.
- Keep it cleanly decoupled from `Editor`'s core buffer operations so modeless editing stays zero-overhead.

### 6.3 Search: Fuzzy Finder & Formal Regex
- **Formal Regex Search (in-buffer):**
  - Extend `Ctrl-f` Find mode with a regex toggle (e.g., `Alt-r` or `/pattern/` prefix) and case-sensitivity toggle (`Alt-c`), using `regex` (or `regex-lite` to keep binary size & compile time tiny — evaluate size delta first).
  - Highlight exact regex capture/match byte ranges across lines, surface invalid-regex errors quietly in the status bar without panicking, and support `F3` / `Shift-F3` match cycling (plus optional replace via `Alt-x replace`).
- **Fuzzy Finder (in-buffer & cross-note):**
  - Fast keyboard-driven picker overlay (matching the minimal Menu aesthetic) to fuzzy-search:
    1. Entries / headings / lines within the current note (jump directly to line).
    2. Across all managed notes files in `$XDG_DATA_HOME/agdelt/*.md` (preview matching line + filename, `Enter` switches to that note and jumps directly to the matching line).
  - Reuse the Orderless/flex-fuzzy scorer in `src/complete.rs`.

### 6.4 Canvas Navigation, Narrowing & Org-Style Folding
- [x] **Fast heading / entry navigation** (`Alt-n`/`Alt-p`, `Ctrl-Down`/`Ctrl-Up`, `M-x next-heading` / `prev-heading`): cycles forward & backward through Markdown headings and timestamped entries with wrap-around.
- [x] **Emacs-style narrowing & widening** (`Ctrl-Shift-n`, `M-x narrow` / `widen`): narrows to active selection or enclosing entry block with `[NARROW]` badge, real-file line numbers, and `editor.full_lines()` save safety across all save/autosave/quit/backup paths.
- [ ] **Org-style heading / date-stamp folding** (`Tab` local fold on heading line; `Shift-Tab` 3-state global cycle: Overview → Latest Open → All Open): display-row ↔ real-line mapping in `src/ui.rs`, `… (N lines)` indicator, and auto-unfold on find/edit.
