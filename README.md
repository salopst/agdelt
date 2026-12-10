
![agdelt — Invoke. Type. Quit.](assets/brand/agdelt-store-promo.png)
# agdelt


`agdelt` is a minimalist, portable single-binary Markdown scratchpad built in Rust (`winit` + `cosmic-text` + `softbuffer`), for the moment before a thought is lost.

Designed around **"Invoke. Type. Quit."**:
- **Zero external runtime dependencies** — no terminal emulator, no GTK/Qt, no GPU drivers required; bundled Fira Mono + Twemoji Mozilla colour emoji fallback; ~73 ms median cold start on Wayland.
- **Crash-safe capture** — prepends a timestamped Markdown entry on launch, prunes untouched empty entries without touching `mtime`, debounced atomic autosave, timestamped quit backups with retention (`$XDG_STATE_HOME/agdelt/backups/`), and an optional behind-the-scenes `.git` backup repo in `$XDG_DATA_HOME/agdelt/` (`[git] enabled = true`).
- **10 built-in themes** — `agdelt` nocturnal brand palette (with 400 ms gold saved tick), `agdelt-light`, Catppuccin, Gruvbox, Solarized, and Everforest (dark + light), plus hex overrides.
- **6 keybind presets + Vertico/Orderless `M-x`** — `agdelt-default`, `cua`, `vscode`, `emacs`, `nano`, and `micro`, live `Alt-x` (or `Ctrl-Shift-p` in `vscode`/`cua`) command completion (space-separated out-of-order + `!negation`), `F2` / `Alt-m` minimal menu (top-5 frequent notes, live theme preview, keybind switcher), `Ctrl-,` live-reloading `config.toml`, and clipboard PNG pasting into `./assets/`.

It's a rewrite by Google's Antigravity of an earlier bash script called `micro-scratch`, so `Ag` is also a nod of thanks.

## Features
- [x] Is itself a Markdown file
- [x] Millisecond start-time from cold
- [x] Zero configuration... but you can change everything you can see
- [x] Save-on-quit (with backups)
- [x] emoji support 🐱
- [x] Multiple themes built-in
- [x] Use `agdelt`, CUA, `readline`, or VSCode friendly keybinds 
- [x] Easy access to top *n* notes
- [x] Insert new time block
- [x] An extended command bar with vertico/orderless-like behaviour
- [x] Org-like header folding
- [x] Emacs-like narrowing/widening of scope
- [x] Multiple cursors
- [x] A show/hide image toggle
- [x] Syntax highlighting
- [x] `.git` of your notes
- [x] `fzf` fuzzy-file finder
- [x] Encrypted notes (ChaCha20-Poly1305)
- [x] Babel-like execution of codefences
- [x] Regex search and replace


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

To install the desktop launcher and hicolor icons (`uk.yearl.agdelt`) into `~/.local/share/`:

```sh
./packaging/install-launcher.sh
```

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

### Re-invocation Behaviour (`--focus` is default)

| Mode | Not running | Running & focused | Running & unfocused (buried / other workspace) |
|---|---|---|---|
| `--focus` (`"focus"`) | Opens | Stays put (no-op) | Requests focus / attention |
| `--reopen` (`"reopen"`) | Opens | Stays put (no stutter) | Saves & reopens at same cursor |
| `--toggle` (`"toggle"`) | Opens | Saves & quits | Saves & quits (closes buried window) |

### Wayland & GNOME Focus Behaviour

Wayland intentionally forbids an unfocused application from unilaterally stealing focus from another window—this is a compositor security boundary, not an `agdelt` bug.

On **GNOME (Mutter)**, built-in **Settings → Keyboard → Custom Shortcuts** spawn commands without issuing an `XDG_ACTIVATION_TOKEN`. As a result, invoking `agdelt` while another window is focused can trigger a *"agdelt is ready"* notification instead of focusing the window (including with `--reopen`, which skips restart when `agdelt` is already focused).

To get instant focus from any window on GNOME Wayland:
- **Recommended:** Bind your shortcut through the **Run or Raise** GNOME Shell extension (`run-or-raise@edvard.cz`) matching `app_id` `uk.yearl.agdelt`. Because it runs inside GNOME Shell, it raises the existing window directly without restarting it.
- **Alternative:** Keep GNOME's built-in Custom Shortcut with `--reopen` and install **Grand Theft Focus** or **NoAnnoyance v2** to allow newly mapped windows to take focus immediately.

## Default Keybindings

Choose a base preset (`agdelt-default`, `cua`, `vscode`, `emacs`, `nano`, or `micro`) via `editor.keybind_preset` in `~/.config/agdelt/config.toml` or live via `Alt-x keymap <name>` (in `vscode`, `Ctrl-Shift-p` opens the command bar and `Ctrl-d` adds the next match). Individual keys remain overridable under `[keybindings]` (including comma-chained actions like `"SelectToEndOfLine,Cut"` and `"Save,Quit"`, plus `magnars/multiple-cursors.el`-style `mc/*` action aliases):

| Key | Action |
|---|---|
| `Ctrl-q` | Save & Quit |
| `Ctrl-s` | Save now |
| `Ctrl-Space` | Toggle Emacs mark mode (`Enter` copies region to kill-ring + clipboard) |
| `Ctrl-g` / `Esc` | Cancel mark / collapse multiple cursors / close Find, Command, or Help overlay |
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
| `Ctrl-f` / `F3` / `Shift-F3` | Incremental regex-first Find (`Alt-r` regex/literal, `Alt-c` case, `Tab` opens Replace) / Next / Previous |
| `Alt-%` / `Ctrl-Shift-r` / `Ctrl-Shift-h` | Regex-first Search & Replace (`$1`/`$2`/`$0` capture groups, `Enter` replace one, `Alt-a` / `Ctrl-Enter` replace all, single-step undo) |
| `Alt-g` (`Ctrl-g` in `vscode`/`cua`) | Go to line (supports `line` or `line:col`, unfolds folded sections automatically) |
| `Alt-n` / `Alt-p` (`Ctrl-Down` / `Ctrl-Up`) | Jump to next / previous heading or entry block (wraps around) |
| `Alt-t` / `Ctrl-Shift-t` | Prepend a fresh timestamped entry at top / insert timestamped block at cursor |
| `Ctrl-Shift-n` | Emacs-style narrow to selection or current entry / widen (`[NARROW]`) |
| `Tab` / `Shift-Tab` (`Ctrl-Shift-[` / `]`) | Org-style contextual `Tab`: on headings cycles `FOLDED → CHILDREN → SUBTREE` (`Shift-Tab` global); on images cycles preview; in Markdown tables aligns columns & jumps to next/prev cell (appending a new row at the last cell) |
| `Alt-i` / `Ctrl-Shift-i` (`Tab` on image) | Inline PNG image preview cycle: `show this image → show all → text only` (auto-scaled to window) |
| `Ctrl-Shift-d` / `Alt-.` / `Alt-,` | Multiple cursors: select word & add cursor at next / previous match (`mc/mark-next/previous-like-this`) |
| `Ctrl-Shift-l` | Multiple cursors: add cursors on all matching occurrences (`mc/mark-all-like-this`) |
| `Shift-Alt-Up` / `Shift-Alt-Down` (`Ctrl-Alt-Up` / `Down`) | Multiple cursors: add columnar cursor on line above / below |
| `Alt-Shift-i` / `Alt+Click` | Multiple cursors: cursor on every selected line (`mc/edit-lines`) / toggle cursor at click |
| `Alt-x` | Command bar with Vertico/Orderless completion (`C-n/p`, `Tab`, space-separated / `!negation` filtering, `theme`, `keymap`, `find-file`, `fzf`, `note`, `new-secret`, `change-passphrase`, `lock-note`, `babel-run`, `babel-clear`, `format-md-table`, `format-all-tables`, `replace`, `new-entry`, `timestamp`, `narrow`, `widen`, `fold-*`, `images*`, `git-*`, `mc-*`, `wrap`, `linenums`, `config`, `reload`, `goto`, `menu`, `help`) |
| `Alt-o` (`Ctrl-p` in `vscode`/`cua`) | Built-in `fzf`-style fuzzy file finder over `$XDG_DATA_HOME/agdelt/` & `[document] search_dirs` (creates new note if no match) |
| `Ctrl-Enter` | Execute fenced code block at cursor (Org Babel-style — strictly **off by default**, opt-in via `[babel]`) |
| `F2` / `Alt-m` | Open minimal menu (top-5 frequent notes + create new, live theme picker, keybind preset / custom) |
| `Ctrl-,` | Open / return from `config.toml` (auto-creates starter config; `Ctrl-s` live-reloads) |
| `Ctrl-h` / `F1` | Toggle Help overlay |

### Secret Notes (`*.md.enc`)

Need a quick encrypted scratchpad for API keys or tokens? Create one with `Alt-x new-secret <name>` (or pass a `*.md.enc` path directly to `agdelt`):

- **Encryption:** Pure-Rust **Argon2id** key derivation (32 MiB, 3 iterations, random 16-byte salt) + **ChaCha20-Poly1305** AEAD with a fresh random 12-byte nonce on every save and authenticated `AGDELT01` header.
- **At-rest hygiene:** Written atomically with `0600` permissions, masked passphrase prompt, `zeroize` key wiping on lock/quit, and plaintext quit backups automatically skipped (`[SECRET]` badge shown in status bar; `M-x lock-note` saves & wipes key immediately; `M-x change-passphrase` re-keys).
- **Caveat emptor:** This is convenience encryption for quick scratch notes — **not a replacement for `pass`, KeePassXC, or a dedicated secrets manager.** Forgotten passphrases cannot be recovered.

### Org Babel Code Execution (Opt-in)

Place the cursor inside a fenced code block and press `Ctrl-Enter` (or `Alt-x babel-run`) to evaluate it and insert/update an idempotent `<!-- results -->` output fence right below (`Alt-x babel-clear` removes it, and `Ctrl-z` undoes in one step):

- **Off by default:** Disabled unless you explicitly set `enabled = true` under `[babel]` in `~/.config/agdelt/config.toml` (`Ctrl-,`).
- **Safe built-in math (`calc` / `math` / `expr`):** Runs purely in-process in Rust (arithmetic, variables, `sqrt`/`sin`/`cos`/`ln`/`min`/`max`, zero subprocesses).
- **External interpreters (`sh`, `bash`, `zsh`, `python`/`py`, `js`/`node`, `ruby`, `perl`, `lua`, `bc`, `awk`, `jq`, `php`, `r`):** Run asynchronously on a background thread with hard timeout (`timeout_secs = 10`) and output cap (`max_output_bytes = 65536`).
- **Confirmation & system-access warnings:** By default (`confirm = true`), every external block shows a confirmation modal before executing. A built-in risk scanner highlights potentially system-touching patterns (file deletion/writes, network calls, subprocesses, `sudo`, shell redirects, environment/secrets) in a prominent warning dialog (`confirm_system_access = true`, enforced even if `confirm = false`). **Caveat emptor:** external blocks execute unsandboxed with your user privileges — never run untrusted notes.

## Docs

- [docs/CONTEXT.md](docs/CONTEXT.md) — architecture, invariants, and settled decisions
- [docs/WORKPLAN.md](docs/WORKPLAN.md) — internal roadmap and milestones
- [docs/startup-benchmark.md](docs/startup-benchmark.md) — Wayland cold-start measurements and daemon decision
- [agdelt-branding.md](agdelt-branding.md) — palette, icon grid, and voice spec

## License

MIT — see [LICENSE](LICENSE). Bundled Fira Mono font is licensed under SIL OFL 1.1 (see [assets/fonts/OFL.txt](assets/fonts/OFL.txt)). Bundled Twemoji Mozilla colour emoji fallback uses Twemoji artwork by Twitter (CC-BY 4.0) packaged by Mozilla under Apache 2.0 (see [assets/fonts/TWEMOJI-LICENSE.txt](assets/fonts/TWEMOJI-LICENSE.txt)).
