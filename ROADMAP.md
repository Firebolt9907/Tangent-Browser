# Roadmap — independent engine migration

The production browser stays on GeckoView throughout. The Tangent engine grows behind
`engine/api` and is only offered for real browsing once SECURITY.md's gates are met.
Status words: **done** (implemented + tested), **built** (compiles, not device-validated),
**next**, **later**. Decisions and alternatives: `engine/DECISIONS.md`.

## M0 — Foundations (this iteration)

| Item | Status |
|---|---|
| Baseline: app builds (`assembleDebug`), 554 JVM unit tests pass | done |
| Engine-neutral Kotlin API (`engine/api`) + GeckoView adapter | done (adapter compiles; not yet used by `TangentRoot`) |
| Rust core `tangent-engine` on Blitz: parse/style/layout/text/paint, damage-gated frames, scroll, tap→link | done (9 tests) |
| JNI binding → `libtangent_engine.so` (arm64, 9.4 MiB stripped / 13 MiB with symbols) | built; JNI marshalling tested from host JVM |
| Gradle integration (`:app:buildTangentEngine`, graceful without Rust) | done |
| `EnginePreviewActivity`: SurfaceView, Choreographer-on-engine-thread, fling, tap navigation, back, lifecycle | built — **not yet run on a device** |
| User choice of engine (Settings → Rendering engine; Gecko default, "Switch to Gecko" in Tangent) | built — not yet run on a device |
| Benchmark harness (host JSON bench; device Perfetto/ODPM script) | host done; device script unexecuted |

## M1 — Prove it on hardware (next)

1. Run `EnginePreviewActivity` on a physical arm64 device; fix whatever the first run exposes
   (surface format/premultiplication, density, font fallback, back-gesture interplay).
2. Execute `tools/engine-bench/device_bench.sh`; record the first device numbers in BENCHMARKS.md.
3. Idle verification on device: Perfetto shows zero engine-thread wakeups on a static page.
4. Androidx Macrobenchmark module for frame timing of scroll on the preview activity.

## M2 — Scrolling and frames that scale

1. ~~Retained frame; scroll by shifting + repaint of exposed strips only~~ — **done** (BENCHMARKS.md).
   Next: per-layer retention so fixed/sticky pages also avoid full repaints.
2. `ANativeWindow_setFrameRate` / `SurfaceControl` frame-rate votes: low when static, display rate
   while interacting. ADPF performance-hint session for the engine thread.
3. Zero-copy: render into `AHardwareBuffer`s submitted via `SurfaceControl.Transaction`.
4. GPU raster spike (Vello/wgpu vs Skia), decided by on-device energy per scrolled screen.

## M3 — Engine inside the Compose browser

The UI stays Compose (DECISIONS D6). Host `TangentPageView` inside `ContentHost` behind
`engine/api` for tabs whose engine is Tangent, so the real chrome (pill, tab grid, gestures) works
with either engine; the separate Tangent activity then goes away. Requires snapshot capture
(`PixelCopy` from the SurfaceView) for the tab overview.

## M4 — Network and resources

Fetching (hyper + rustls with platform roots, HTTP cache), `<link rel=stylesheet>`, images with
downsampled decode + bounded cache, fonts (`@font-face`), cookies/storage partitioned per
top-level site. Gate: same-origin policy and CSP implemented before any network origin is allowed.

## M5 — JavaScript (V8 integrated; next items)

Done: V8 with DOM bindings, events, timers (see COMPATIBILITY.md). Next: enable V8 sandbox +
pointer compression; external scripts (with M4 network); `getComputedStyle`/geometry APIs;
keyboard/pointer events; compile-cache; vendor ICU4X to restore `Temporal` on Android.

## M5 (original plan)

Spike V8 vs SpiderMonkey on device (DECISIONS D3), then DOM bindings (WebIDL codegen), event loop
with coalesced timers, and GC/DOM ownership design. Fuzzing (`cargo fuzz`) on parsers starts here.

## M6 — Process isolation and the tab lifecycle (renderer sandbox done)

Done: engine runs in an `isolatedProcess` renderer; browser process never loads it; crash →
reload. Next: site-per-process, network broker, seccomp audit, V8 sandbox (see M5).

## M6 (original plan)

Renderer processes (isolatedProcess services), site isolation, IPC; tiered lifecycle
(FOREGROUND/BACKGROUND/FROZEN/DISCARDED already modelled in `PageLifecycle`) with legitimate
background work (media, downloads, WebRTC) exempted.

## Migrating the existing UI onto `engine/api`

Order (lowest risk first): Custom Tabs surface → reader mode → tab overview thumbnails → main
`ContentHost`. Each screen consults `EngineCapabilities` and keeps Gecko as the fallback backend.
