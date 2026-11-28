# Benchmarks

## Principles

- Measure **energy per completed workload**, not just time. A faster run that keeps big cores
  awake can cost more battery.
- Never compare engines doing different amounts of work. The Tangent engine currently has no JS,
  no network and no images-from-network; comparisons against GeckoView/Chrome/WebView are only
  valid on fixtures that need none of those, and must say so.
- Record controls with every result: device + build fingerprint, brightness, refresh rate,
  battery temperature before/after, charging state, network state, warm/cold cache.

## Host micro-benchmark (implemented)

`cargo run --release -p tangent-engine --example bench -- <iterations> [fixtures…]` — one JSON line
per fixture with medians of: `parse_us` (HTML → DOM), `resolve_us` (style + layout), `paint_us`
(display list + raster of a full frame), `scroll_paint_us` (frame after a 200 px scroll),
`fling_frame_us` / `fling_60_total_us` (60 consecutive 24 px scroll frames), `idle_frame_ns` (render call with no damage), `peak_rss_kib` (process VmHWM).
Viewport 1080×2400 @ 2.75 (a typical 412-CSS-px phone).

### Results — 2026-11-28, host, NOT representative of phones

x86_64 container, 4 vCPU, release build, sequential style, single-threaded raster, 10 iterations.

| Fixture | parse | style+layout | full paint | scroll frame | idle frame | peak RSS |
|---|---|---|---|---|---|---|
| `poc.html` (gradients, shadows, radii, flex) | 13.3 ms | 4.6 ms | 17.5 ms | 22.0 ms | 0.38 µs | 28 MiB |
| `text-heavy.html` (40 sections, ~11k words) | 8.4 ms | 17.3 ms | 7.6 ms | 8.1 ms | 0.27 µs | 35 MiB |

Reading (at the time): the idle path was effectively free, but every scroll repainted the whole
viewport. Parse time on `poc.html` is dominated by first-use Stylo/UA-stylesheet setup.

### Scroll-shift rendering — 2026-11-28, same host, 5 iterations

`fling_frame_us` = median frame of 60 consecutive 24-physical-px scroll frames (a fling).

| Fixture | fling frame before | fling frame after | 60-frame fling before → after | peak RSS before → after |
|---|---|---|---|---|
| `poc.html` | 225.7 ms | **1.49 ms** | 12.93 s → **0.090 s** | 64 → **38 MiB** |
| `text-heavy.html` | 23.0 ms | **1.59 ms** | 1.50 s → **0.094 s** | 117 → **47 MiB** |

Two changes, both in `tangent-engine`:
1. **Bug fix:** vello_cpu keeps recorded commands until the scene is reset, and nothing reset it,
   so frame *N* re-rasterised every command from frames 1…*N*. Cost and memory grew per frame.
2. **Retained frame + scroll shift:** scroll offsets snap to whole physical pixels; a pure scroll
   moves the previous frame with `memmove` and rasterises only the newly exposed strip. Pages with
   `position: fixed/sticky` or `background-attachment: fixed`, horizontal scrolls, and any
   style/layout change take the full-repaint path. Shifted frames are checked against full
   repaints in `tests/render.rs` (≤ ±2 per channel on < 0.1 % of pixels — vello_cpu's f32
   coverage is not exactly translation-invariant).

Remaining per-frame cost is dominated by copying the retained frame into the window buffer
(~10 MB at 1080×2400); zero-copy buffer submission is ROADMAP M2 item 3.

### Rejected: vello_cpu glyph caching — 2026-11-28, same host, quiet CPU, 10 iterations ×2

| Fixture | full paint off → on | scroll frame off → on | peak RSS off → on |
|---|---|---|---|
| `poc.html` | 10.9–11.4 → 43.6–53.0 ms | 1.4 → 1.7–1.8 ms | 41 → 107 MiB |
| `text-heavy.html` | 8.2–8.4 → 47.0–48.9 ms | 1.8 → 41–44 ms | 50 → 182 MiB |

Glyph atlas caching (experimental upstream) is far worse on both time and memory here; it stays
off. Re-test when vello's atlas matures.

## Functional tests on an emulator (implemented, passing)

`tools/emulator/setup.sh` boots a headless x86_64 Android 15 ATD emulator and installs an
`-PtangentAbis=x86_64` build; `tools/emulator/functional_test.sh` drives real input through Android
(redirect to the Tangent browser, title over JNI, link tap → navigation, network link refused, back,
fling scroll, no crashes, Switch to Gecko). 9/9 pass as of 2026-11-28.

In the cloud container there is no KVM, so the emulator runs in software (TCG): boot ~6 min,
cold activity display ~36 s. **These timings say nothing about real performance** and must never be
used in comparisons — the device protocol below is the only valid source of performance numbers.

## Device protocol (implemented, not yet executed)

`tools/engine-bench/device_bench.sh [iterations]`:
1. Cross-compiles the same bench for arm64 and runs it on the device (adb), so host and device
   numbers are directly comparable.
2. Pins brightness, disables charging via `dumpsys battery unplug`, settles 60 s, logs battery
   temperature before/after.
3. Captures a Perfetto trace (sched, cpu_frequency, cpu_idle, wakeups, and ODPM power rails where
   available — Pixel 6 and later) for energy-per-workload and wakeup analysis.

Planned additions (M1/M2): an androidx Macrobenchmark module (`FrameTimingMetric` on the preview
activity's scroll, startup), the same fixtures loaded in GeckoView / Chrome / WebView via
`adb shell am start` for paint-time and energy comparison, idle-tab wakeup counts, and memory per
tab (`dumpsys meminfo`). Web Platform Tests / Speedometer / MotionMark only become meaningful
once JavaScript exists (M5).
