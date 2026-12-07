# Agdelt

**Silver tablet. Scratch notes.**

`agdelt` is a minimalist, portable single-binary Markdown scratchpad built in Rust (`winit` + `cosmic-text` + `softbuffer`), to capture the kind of fleeting thought you want to jot down before it evaporates.

Designed around **"Invoke. Type. Quit."**: zero external runtime dependencies (no terminal emulator, no `micro`, no GTK/Qt/GPU drivers required), bundled monospace font, customizable micro/Emacs keybindings, and clipboard PNG image pasting. It's a rewrite by Google's Antigravity of an earlier bash script called `micro-scratch`, so `Ag` is also a nod of thanks. 


## The name

**Agdelt** is a clipped form of **Agdeltos**, a Greco-Latin hybrid:

- **ag-** — from Latin *argentum*, "silver" (the same root that gives us the chemical symbol Ag)
- **δeltos** (*deltos*) — Ancient Greek for a writing tablet

Together: *silver tablet*—a small, bright surface you scratch words onto. It's a nod to the wax tablets the Greeks used for exactly this kind of casual capture: rough memoranda, quick jottings, thoughts not yet ready for formal record.

## Build

```sh
cargo build --release
# Binary: ./target/release/agdelt
```

Install anywhere on your `$PATH` (e.g. `~/bin/agdelt` or `~/.local/bin/agdelt`) and bind it to your WM shortcut (e.g. `Super+n`).

## Usage

```sh
agdelt [OPTIONS] [FILE]

  -f, --file <PATH>     Target Markdown file (overrides AGDELT_SCRATCH_FILE)
  -c, --config <PATH>   Path to config.toml (default: ~/.config/agdelt/config.toml)
      --focus           If already open, focus/raise existing window (default)
      --reopen          If already open, save & reopen at the same cursor position
      --toggle          If already open, cleanly save & close it
      --init-config     Write a documented starter config.toml and exit
  -V, --version         Print version information
  -h, --help            Print help
```

- **Default file:** `$XDG_DATA_HOME/agdelt/00-scratch.md` (override via `AGDELT_SCRATCH_FILE`, CLI arg, or `config.toml`).
- **Save on exit:** Always auto-saves atomically on quit (`Ctrl-q` or window close) plus debounced crash-safe autosave.

## Default Keybindings

All bindings are overridable in `~/.config/agdelt/config.toml` under `[keybindings]` (including micro-style comma-chained actions like `"SelectToEndOfLine,Cut"` and `"Save,Quit"`):

| Key | Action |
|---|---|
| `Ctrl-q` | Save & Quit |
| `Ctrl-s` | Save now |
| `Ctrl-Space` | Toggle Emacs mark mode (`Enter` copies region to kill-ring + clipboard) |
| `Ctrl-g` / `Esc` | Cancel mark / close Find, Command, or Help overlay |
| `Ctrl-a` / `Ctrl-e` | Start / End of line |
| `Ctrl-p` / `Ctrl-n` / `Ctrl-b` | Cursor Up / Down / Left |
| `Alt-b` / `Alt-f` | Word left / right |
| `Ctrl-k` / `Ctrl-u` | Kill to end / start of line (consecutive `Ctrl-k` appends to kill-ring) |
| `Ctrl-w` / `Ctrl-y` | Cut selection (or kill word left) / Yank |
| `Ctrl-c` / `Alt-w` | Copy selection (or current line) |
| `Ctrl-v` | Paste text, or save clipboard image as PNG into `./assets/` and insert `![](assets/...)` |
| `Ctrl-x` / `Alt-a` | Cut / Select all |
| `Ctrl-z` / `Ctrl-Shift-z` | Undo / Redo |
| `Ctrl-d` | Duplicate line(s) |
| `Alt-Up` / `Alt-Down` | Move line(s) up / down |
| `Ctrl-/` / `Alt-/` / `Ctrl-_` | Toggle comment (`<!-- ... -->` by default) |
| `Ctrl-f` / `F3` / `Shift-F3` | Incremental Find / Next / Previous |
| `Alt-x` | Command bar (`save`, `quit`, `wrap`, `linenums`, `theme dark\|light`, `reload`, `config`, `goto <N>`, `init-config`, `help`) |
| `Ctrl-,` | Open / return from `config.toml` (auto-creates starter config; `Ctrl-s` live-reloads) |
| `Ctrl-h` / `F1` | Toggle Help overlay |

## Docs

- [docs/CONTEXT.md](docs/CONTEXT.md) — architecture, invariants, and settled decisions
- [docs/WORKPLAN.md](docs/WORKPLAN.md) — internal roadmap and milestones
- [docs/startup-benchmark.md](docs/startup-benchmark.md) — Wayland cold-start measurements and daemon decision
- [agdelt-branding.md](agdelt-branding.md) — palette, icon grid, and voice spec

## License

MIT — see [LICENSE](LICENSE). Bundled Fira Mono font is licensed under SIL OFL 1.1 (see [assets/fonts/OFL.txt](assets/fonts/OFL.txt)).
