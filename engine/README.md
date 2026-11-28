# Tangent engine (experimental)

An independent, mobile-first rendering engine for Tangent Browser. Rust, Android-first.
**Not safe for real browsing** — static local documents only, no JavaScript, no network, no
sandbox (see `../SECURITY.md`, `../COMPATIBILITY.md`). Decisions and alternatives: `DECISIONS.md`.

```
crates/tangent-engine          platform-independent core: Page = parse → style → layout → paint
                               (Blitz: html5ever + Stylo + Taffy + Parley; vello_cpu raster)
crates/tangent-engine-android  JNI cdylib → libtangent_engine.so (ANativeWindow output)
fixtures/                      benchmark/visual fixtures
tools/jni-smoke/               drives the JNI symbols from a host JVM
```

Android side: `app/src/main/java/.../engine/api` (engine-neutral interface),
`engine/tangent` (this engine's backend: `TangentEnginePage`, `TangentPageView`),
`engine/gecko` (GeckoView adapter), `EnginePreviewActivity` (Settings → Advanced → Experimental).

## Prerequisites

Rust ≥ 1.91, `rustup target add aarch64-linux-android`, `cargo install cargo-ndk`, Android NDK
(any recent side-by-side NDK under `$ANDROID_HOME/ndk`; tested with 29.0.14206865).
Linux hosts need fontconfig for the host tests (system fonts).

## Build / test

```sh
cd engine
cargo test                                   # core tests (host)
tools/jni-smoke/run.sh                       # JNI marshalling smoke test (host JVM)
cargo run --release --example render_png -- fixtures/poc.html out.png 540 1200 1.5
cargo run --release --example bench -- 20    # JSON lines: parse/resolve/paint/scroll/idle/RSS
```

The app build runs `:app:buildTangentEngine` (cargo-ndk) automatically before native-lib merging.
Without a Rust toolchain it warns and the APK ships without the engine; the browser is unaffected.
`-PtangentEngine=false` skips it explicitly.

Device benchmark: `tools/engine-bench/device_bench.sh` (see BENCHMARKS.md).

## Rules

- `tangent-engine` must not depend on Android, JNI, or any UI toolkit. Platform code goes in a
  binding crate.
- Every mutation must record damage; `Page::render` must stay a no-op without damage (tested by
  `idle_when_nothing_changed`). Do not add timers or polling to the engine.
- Unsupported features are refused or reported, never faked.
- New `unsafe` requires a `SAFETY:` comment and an entry in `DECISIONS.md` D8.
