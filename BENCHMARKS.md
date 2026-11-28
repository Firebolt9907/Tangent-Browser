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
`idle_frame_ns` (render call with no damage), `peak_rss_kib` (process VmHWM).
Viewport 1080×2400 @ 2.75 (a typical 412-CSS-px phone).

### Results — 2026-11-28, host, NOT representative of phones

x86_64 container, 4 vCPU, release build, sequential style, single-threaded raster, 10 iterations.

| Fixture | parse | style+layout | full paint | scroll frame | idle frame | peak RSS |
|---|---|---|---|---|---|---|
| `poc.html` (gradients, shadows, radii, flex) | 13.3 ms | 4.6 ms | 17.5 ms | 22.0 ms | 0.38 µs | 28 MiB |
| `text-heavy.html` (40 sections, ~11k words) | 8.4 ms | 17.3 ms | 7.6 ms | 8.1 ms | 0.27 µs | 35 MiB |

Reading: the idle path is effectively free (the energy contract holds). **Scroll frames repaint the
whole viewport**, so they cost as much as a first paint and exceed a 120 Hz budget on rich pages —
the main motivation for M2 (retained layers / compositor scrolling). Parse time on `poc.html` is
dominated by first-use Stylo/UA-stylesheet setup, not HTML size.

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
