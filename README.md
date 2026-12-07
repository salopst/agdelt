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
      --reopen          If already open (and unfocused), save & reopen at same cursor
      --toggle          If already open, cleanly save & close it
      --init-config     Write a documented starter config.toml and exit
  -V, --version         Print version information
  -h, --help            Print help
```

- **Default file:** `$XDG_DATA_HOME/agdelt/00-scratch.md` (override via `AGDELT_SCRATCH_FILE`, CLI arg, or `config.toml`).
- **Save on exit:** Always auto-saves atomically on quit (`Ctrl-q` or window close) plus debounced crash-safe autosave.

### Wayland & GNOME Focus Behaviour

Wayland intentionally forbids an unfocused application from unilaterally stealing focus from another window—this is a compositor security boundary, not an `agdelt` bug.

On **GNOME (Mutter)**, built-in **Settings → Keyboard → Custom Shortcuts** spawn commands without issuing an `XDG_ACTIVATION_TOKEN`. As a result, invoking `agdelt` while another window is focused can trigger a *"agdelt is ready"* notification instead of focusing the window (including with `--reopen`, which skips restart when `agdelt` is already focused).

To get instant focus from any window on GNOME Wayland:
- **Recommended:** Bind your shortcut through the **Run or Raise** GNOME Shell extension (`run-or-raise@edvard.cz`) matching `app_id` `io.github.salopst.agdelt`. Because it runs inside GNOME Shell, it raises the existing window directly without restarting it.
- **Alternative:** Keep GNOME's built-in Custom Shortcut with `--reopen` and install **Grand Theft Focus** or **NoAnnoyance v2** to allow newly mapped windows to take focus immediately.

## Default Keybindings

Choose a base preset (`agdelt-default`, `cua`, `emacs`, `nano`, or `micro`) via `editor.keybind_preset` in `~/.config/agdelt/config.toml` or live via `Alt-x keymap <name>`. Individual keys remain overridable under `[keybindings]` (including comma-chained actions like `"SelectToEndOfLine,Cut"` and `"Save,Quit"`):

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
| `Alt-x` | Command bar (`save`, `quit`, `wrap`, `linenums`, `theme <name\|next\|prev\|list>`, `keymap <name\|next\|prev\|list>`, `menu`, `reload`, `config`, `goto <N>`, `init-config`, `help`) |
| `F2` / `Alt-m` | Open minimal menu (top-5 frequent notes + create new, live theme picker, keybind preset / custom) |
| `Ctrl-,` | Open / return from `config.toml` (auto-creates starter config; `Ctrl-s` live-reloads) |
| `Ctrl-h` / `F1` | Toggle Help overlay |

## Docs

- [docs/CONTEXT.md](docs/CONTEXT.md) — architecture, invariants, and settled decisions
- [docs/WORKPLAN.md](docs/WORKPLAN.md) — internal roadmap and milestones
- [docs/startup-benchmark.md](docs/startup-benchmark.md) — Wayland cold-start measurements and daemon decision
- [agdelt-branding.md](agdelt-branding.md) — palette, icon grid, and voice spec

## License

MIT — see [LICENSE](LICENSE). Bundled Fira Mono font is licensed under SIL OFL 1.1 (see [assets/fonts/OFL.txt](assets/fonts/OFL.txt)).
