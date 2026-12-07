# agdelt — Startup Latency Benchmark & Daemon Decision

**Date:** 2026-12-07
**Binary:** `./target/release/agdelt` (`v0.1.0`, `opt-level = "s"`, `lto = true`, `strip = true`)
**Environment:** Linux, native Wayland (`WAYLAND_DISPLAY=wayland-0`)
**Instrumentation:** `AGDELT_PROFILE_STARTUP=1 AGDELT_PROFILE_EXIT=1` (exits cleanly right after the first `softbuffer::Buffer::present()`)

## 1. Measurements

### Baseline — eager system font scan (`FontSystem::new()` / `load_system_fonts = true`, n = 10)

| Stage | Cumulative median | Stage delta median |
|---|---:|---:|
| `cli_parsed` | 0.01 ms | +0.01 ms |
| `config_loaded` | 0.11 ms | +0.10 ms |
| `ipc_acquired` | 0.13 ms | +0.02 ms |
| `document_opened` | 0.17 ms | +0.03 ms |
| `event_loop_created` | 10.86 ms | +10.70 ms |
| `font_system_ready` | **476.75 ms** | **+466.75 ms** |
| `window_created` | 516.50 ms | +40.12 ms |
| `surface_created` | 516.82 ms | +0.36 ms |
| `first_frame_presented` | **524.72 ms** | +9.21 ms |

- `first_frame_presented`: median **524.72 ms**, p95 **553.72 ms**, min **511.86 ms**, max **553.72 ms**
- Full process wall time (spawn → exit): median **601.15 ms**, p95 **636.80 ms**

### Optimized — bundled Fira Mono only (`load_system_fonts = false`, new default, n = 15)

| Stage | Cumulative median | Stage delta median |
|---|---:|---:|
| `cli_parsed` | 0.01 ms | +0.01 ms |
| `config_loaded` | 0.11 ms | +0.10 ms |
| `ipc_acquired` | 0.13 ms | +0.02 ms |
| `document_opened` | 0.17 ms | +0.03 ms |
| `event_loop_created` | 16.52 ms | +16.36 ms |
| `font_system_ready` | **17.49 ms** | **+0.94 ms** |
| `window_created` | 66.18 ms | +47.34 ms |
| `surface_created` | 66.65 ms | +0.52 ms |
| `first_frame_presented` | **73.21 ms** | +8.75 ms |

- `first_frame_presented`: median **73.21 ms**, p95 **97.30 ms**, min **61.19 ms**, max **119.09 ms**
- Full process wall time (spawn → exit): median **83.60 ms**, p95 **108.45 ms**

## 2. Finding

**90% of baseline startup time (+466.75 ms out of 524.72 ms)** was spent inside `cosmic_text::FontSystem::new()` scanning all system font directories on disk—even though `agdelt` bundles `FiraMono-Regular.otf` and `FiraMono-Bold.otf` in the binary.

Switching to `FontSystem::new_with_locale_and_db` with only the bundled fonts loaded by default (and lazily calling `db.load_system_fonts()` only when `editor.font_family` or `editor.load_system_fonts = true` is configured) reduced:
- `font_system_ready` delta from **466.75 ms → 0.94 ms** (**496× faster**)
- Time to first presented frame from **524.72 ms → 73.21 ms** (**7.2× faster**)

## 3. Verdict: Do Not Build Daemon Mode

- **Closed as unnecessary.** At **73 ms median** (below the ~100 ms perceptual instantaneity threshold), direct launch satisfies "Invoke. Type. Quit." without background RAM usage, systemd unit management, or Wayland hidden-surface activation quirks.
- Almost all of the remaining time (~64 ms) is Wayland compositor connection and window creation (`event_loop_created` + `window_created`), while app logic (`cli_parsed` + `config_loaded` + `ipc_acquired` + `document_opened` + `font_system_ready`) totals **1.11 ms**.
- **If custom system fonts ever need faster cold start:** rather than adding a daemon, resolve the single configured `font_family` file path via fontconfig (`fc-match` / `libfontconfig`) and load only that font file instead of scanning all system fonts.

## 4. Reproducing

```sh
AGDELT_PROFILE_STARTUP=1 AGDELT_PROFILE_EXIT=1 ./target/release/agdelt /tmp/agdelt-bench.md
```
