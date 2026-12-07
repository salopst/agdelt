# agdelt — Detailed Workplan

This expands the high-level `TODO` and `TODO2` lists in `README.md` into ordered milestones with dependencies, design notes, and acceptance criteria.

See `docs/CONTEXT.md` for architecture/invariants and `agdelt-branding.md` for visual, palette, and icon rules.

---

## Milestone 1 — Foundation, Rename & Repo Launch

**Goal:** Align code, packaging metadata, licensing, docs, and GitHub hosting under the `agdelt` identity.

- [x] `git init` and `.gitignore` (exclude `/target`, editor swap files).
- [x] Complete rename from `micro-scratch` to `agdelt` across `Cargo.toml` and `src/` (`app_id = "io.github.salopst.agdelt"`, `AGDELT_SCRATCH_FILE`, `~/.config/agdelt/config.toml`, runtime dir `agdelt`).
- [x] Set default notes file to `$XDG_DATA_HOME/agdelt/00-scratch.md` (fallback `~/.local/share/agdelt/00-scratch.md`).
- [x] Audit dependency licenses and add `LICENSE` (MIT) + `assets/fonts/OFL.txt` (Fira Mono SIL OFL 1.1).
- [x] Add `docs/CONTEXT.md` and `docs/WORKPLAN.md`; clean up `README.md`.
- [x] Initial commit and push to `https://github.com/salopst/agdelt`.

**Acceptance criteria:** `cargo test` and `cargo build --release` succeed; `./target/release/agdelt --help` reflects `agdelt` paths and flags; repo is pushed to `main` on GitHub.

---

## Milestone 2 — Brand Icons, `.desktop` Integration & Brand Palette

**Blocks:** `.desktop` entry, Flatpak packaging, window icon.

### 2.1 Icons (`assets/icons/`)
- Craft separate, pixel-snapped vector sources per `agdelt-branding.md` §5–6 (never blindly downscale 128 → 16):
  - Sizes: `16`, `24`, `32`, `48`, `128` (plus `scalable/io.github.salopst.agdelt.svg` for Freedesktop hicolor theme).
  - Primary mark: **Recipe A (Delta tablet)** in `ink` (`#E8ECF4`) on `ground` (`#0B1020`) with `surface` (`#111A2E`) recess; verify legibility at 16px and in 1-bit monochrome. Keep **Recipe B (Crescent recess)** as fallback if 16px reads too close to a warning triangle.
  - Export clean raster PNGs for hicolor icon dirs and embed a small RGBA icon via `winit::window::Icon` on window creation.

### 2.2 Desktop Entry (`packaging/io.github.salopst.agdelt.desktop`)
- Standard Freedesktop `.desktop` file:
  - `Name=agdelt`
  - `GenericName=Scratch Notes`
  - `Comment=Silver tablet. Scratch notes.`
  - `Exec=agdelt %f`
  - `Icon=io.github.salopst.agdelt`
  - `Type=Application`, `Categories=Utility;TextEditor;`, `StartupWMClass=io.github.salopst.agdelt`, `MimeType=text/markdown;text/plain;`.
- Document local install paths (`~/.local/share/applications/` and `~/.local/share/icons/hicolor/`).

### 2.3 Brand Palette as Default Theme & Gold Saved Tick
- Make `agdelt` (the palette in `agdelt-branding.md` §4: ground `#0B1020`, surface `#111A2E`, ink `#E8ECF4`, lunar `#9AA6BD`, quicksilver `#CFE0F5`) the default dark theme.
- Reserve `gold` (`#B8912F`) strictly for the transient 400ms saved-tick indicator in the status bar (`agdelt-branding.md` §4 & §7).

**Acceptance criteria:** Icons pass pixel-grid & 16px legibility check; desktop launcher displays icon and matches running window `app_id`; status bar flashes gold saved tick on save.

---

## Milestone 3 — Backup Safety, Config Ergonomics & Startup Spike

### 3.1 Timestamped Quit Backups with Retention
- Location: `$XDG_STATE_HOME/agdelt/backups/` (fallback `~/.local/state/agdelt/backups/`).
- Trigger: On quit (`finalize_and_save`), only when the document was actually saved (`FinalizeOutcome::Saved` or `PrunedAndSaved` — skip when `PrunedUntouched`).
- Filename format: `<stem>-YYYYMMDD-HHMMSS.md` (e.g., `00-scratch-20261207-064500.md`).
- Config under `[backups]` (or `[document]`):
  - `enabled = true`
  - `max_count = 30` (keep last *N* backups per source file)
  - `max_age_days = 30` (optional age-based pruning; either or both)
- Pruning runs after backup write; errors are non-fatal (logged to stderr, never block saving the primary file).
- Unit tests covering backup creation, untouched skip, count-based pruning, and age-based pruning.

### 3.2 Open `config.toml` with `Ctrl+,`
- Bind `Ctrl-,` to a new `OpenConfig` action (configurable in `[keybindings]`).
- Behavior:
  - If `config.toml` does not exist yet, auto-create it from `Config::starter_template()` first (so the user lands on a documented file, not a blank buffer).
  - Open it cleanly — decide between opening inside `agdelt` (without prepending a scratch banner/timestamp, and auto-reloading config on save) vs. spawning `$EDITOR`/`xdg-open`. Opening in-app with no-banner mode + auto-reload on save keeps the zero-dependency promise and makes `Ctrl+,` → edit → `Ctrl-s` seamless.

### 3.3 Spike: Cold-Start Latency Measurement (Gate for Daemon Mode)
- **Rule:** Do **not** build a daemon until measured.
- Instrument startup milestones (process entry → config load → IPC lock → document open → `winit` window created → first frame presented) behind an opt-in env flag (e.g., `AGDELT_PROFILE_STARTUP=1`).
- Measure 20 cold/warm runs on release binary across Wayland and X11; record median and p95 in `docs/startup-benchmark.md`.
- Decision threshold: if median time-to-first-frame is already imperceptible (e.g., `< 50ms`), close out daemon mode as unnecessary; only design a systemd user service if font loading or compositor handshake dominates and can actually be amortized.

---

## Milestone 4 — Built-In Themes & Keybind Presets

### 4.1 Theme Pack (`src/config.rs` / `src/themes.rs`)
- Expand `ThemePreset` from `Dark | Light` to named dark + light themes (preserving `dark` / `light` as aliases for backward compatibility):
  - `agdelt` (default brand nocturnal palette) + `agdelt-light`
  - `catppuccin-mocha` / `catppuccin-latte`
  - `gruvbox-dark` / `gruvbox-light`
  - `solarized-dark` / `solarized-light`
  - `everforest-dark` / `everforest-light`
- Hex overrides in `[theme]` continue to layer cleanly on top of any selected preset.
- Extend `Alt-x` command `theme <name>` (and tab/prefix matching or listing).

### 4.2 Keybind Presets (`src/keymap.rs`)
- Add `[editor]` or `[keybindings]` setting `preset = "agdelt-default"`:
  - `agdelt-default` — current micro/Emacs hybrid
  - `cua` — standard desktop (`Ctrl-c/x/v/z/y/a/f/s/q`, `Shift+Arrows`)
  - `emacs` — Readline/Emacs-centric (`Ctrl-x Ctrl-s`/`Ctrl-x Ctrl-c` or single-chord equivalents, `Ctrl-a/e/p/n/b/f/k/u/w/y/g/s`)
  - `nano` — Nano-familiar (`Ctrl-o` save, `Ctrl-x` quit, `Ctrl-k` cut line, `Ctrl-u` uncut, `Ctrl-w` find, `Ctrl-g` help)
  - `micro` — close to stock `micro` defaults
- User `[keybindings]` table always applies **after** the chosen preset so individual keys can still be overridden or unbound (`""` / `"None"`).
- Help overlay (`Ctrl-h` / `F1`) dynamically reflects the active preset and user overrides rather than a hardcoded list.

---

## Milestone 5 — Minimal Menu & Multi-File Scratchpad

**Design constraint:** Keep the "Invoke. Type. Quit." chrome quiet. The menu should stay hidden until summoned (e.g., a keyboard shortcut like `Alt-m` / `F2` or a subtle clickable indicator in the status bar) and never add a permanent bulky menu bar.

### 5.1 Multi-File Notes Scheme
- Notes live in `$XDG_DATA_HOME/agdelt/` (e.g., `00-scratch.md`, `work.md`, `project-x.md`) up to configurable limit `max_files` (or arbitrary user-registered paths).
- Track open/save frequency (and recency tie-breaker) in `$XDG_STATE_HOME/agdelt/history.toml` (or `.json`).
- Switching files inside a running window:
  1. Finalize/save current document (and backup if modified).
  2. Acquire/update IPC lock for the new file (or focus existing window if already open elsewhere).
  3. Open target file, prepend fresh timestamp entry, reset scroll/undo.

### 5.2 Basic Menu Overlay / Drawer
- Compact keyboard-navigable overlay (`Up`/`Down`/`Enter`/`Esc`, plus mouse click) with three sections:
  1. **Notes** — top 5 files by frequency + "New scratch file…"
  2. **Theme** — live preview / select from built-in theme presets
  3. **Keybinds** — select predefined keybind preset or `custom`
- Selecting a theme or keybind preset persists cleanly to `config.toml` (updating the relevant key without clobbering unrelated user comments/settings — consider `toml_edit` if preserving comments cleanly is needed; `toml_edit` is already in `Cargo.lock` transitively!).

---

## Milestone 6 — Distribution & Future Input Model (`TODO2`)

### 6.1 Cargo & Flatpak Distribution
- **Depends on:** Milestone 2 (`.desktop` + icons).
- **Cargo:** Verify `cargo package --list` includes `LICENSE`, `assets/fonts/OFL.txt`, fonts, and icons; publish to crates.io (`cargo install agdelt`).
- **Flatpak:** Add `io.github.salopst.agdelt.yml` manifest, AppStream metainfo XML (`io.github.salopst.agdelt.metainfo.xml`), offline Cargo vendoring config (`flatpak-cargo-generator`), and sandbox permissions (`--socket=wayland`, `--socket=fallback-x11`, `--filesystem=xdg-data/agdelt:create`, etc.).

### 6.2 Vi-Like Modal Editing
- **Separate input model, not a keybind preset.**
- Requires an explicit `InputModel` (`Modeless` vs `Modal(ViMode::{Normal, Insert, Visual, VisualLine, Command})`), operator-pending state (`d`, `c`, `y` + motions like `w`, `$`, `dd`, `ciw`), count prefixes (`3j`), register/yank integration with the existing kill-ring, and block vs. bar cursor rendering.
- Keep it cleanly decoupled from `Editor`'s core buffer operations so modeless editing stays zero-overhead.
