# Engine decision record

Research and decisions behind the independent Tangent engine. Each entry says what was **verified**
(source read, built, or run in this repo) versus **reported** (from upstream docs/metadata, not yet
checked by us). Dates are the iteration they were made in (2026-11). Revisit any decision when its
"revisit if" condition triggers.

## Status vocabulary

- **Implemented + tested** — code in this repo with automated tests that pass.
- **Built** — compiles for the stated target; not exercised on a device.
- **Proposed** — decided direction, no code yet.
- **Experimental** — code exists, behaviour or API expected to change.

## D1. Starting point: Blitz (html5ever + Stylo + Taffy + Parley), not Servo, not from scratch

**Decision.** Build the first engine on the `blitz-dom` / `blitz-html` / `blitz-paint` crates
(`=0.3.0-beta.6`, DioxusLabs), wrapped by our own `tangent-engine` crate that owns the page model,
damage tracking, frame production and the platform boundary.

**Why.** Blitz already integrates the components we would otherwise have to glue ourselves:
html5ever 0.40 (Servo's spec-compliant HTML parser), Stylo 0.24 (Firefox's production style
engine: full cascade, selectors, media queries, custom properties), Taffy 0.16 (block/flex/grid),
and Parley 0.13 (text layout, bidi, line breaking; fontique has an Android system-font backend that
parses `/system/etc/fonts.xml`). It has incremental, damage-driven relayout and defaults to
*sequential* Stylo traversal (`StyleThreading::Sequential`), which matches our energy priority.

**Verified.** Read the APIs we use (`HtmlDocument::from_html`, `resolve`, `set_viewport`,
`scroll_viewport_by_has_changed`, `element_from_point`, `paint_scene`). Built for host and
`aarch64-linux-android`. 9 pixel-level tests pass (backgrounds, block/flex layout, text shaping,
device scale, scrolling + clamping, hit-testing, stride handling, resize). Rendered the PoC page
(gradients, border-radius, box-shadow, flex, bold/italic/link text) — see `engine/README.md`.

**Alternatives.**
- *Servo as a library* (`servo` 0.8 on crates.io, reported). Brings a complete DOM + SpiderMonkey +
  WebRender + networking and an Android port, i.e. the fastest route to "real sites". Rejected as the
  *base* because it is a whole browser with its own process/threading model, embedding API and
  compositor; adopting it means adopting its architecture wholesale, which conflicts with
  designing scheduling/energy behaviour around Android ourselves. Kept as (a) a benchmark peer and
  (b) a source of DOM/bindings code to borrow (Blitz already shares Stylo/html5ever with it).
- *From scratch* (Ladybird-style). Rejected: years of work to reach Stylo's CSS coverage; the
  project brief explicitly prefers mature components.

**Risks.** Blitz is pre-1.0 and `0.3` is in beta; we pin exact versions and keep the dependency
behind `tangent-engine`'s small API so it can be forked. Blitz has no JS and no full DOM API.

**Revisit if** Blitz stalls upstream (fork it), or the JS decision (D3) forces Servo's DOM.

## D2. Rasterisation: CPU (`vello_cpu`) first, GPU later behind the same API

**Decision.** `blitz-paint` → `anyrender` → `anyrender_vello_cpu` (vello_cpu 0.4) into a buffer that
the Android binding copies into an `ANativeWindow` (SurfaceView layer).

**Why.** Zero GPU-device setup, no driver variance, deterministic tests, and on a static page the
energy cost is zero because nothing renders (damage gating). It gets a correct end-to-end pipeline
on a phone with the least code. Scrolling uses a retained frame that is shifted, with only the
exposed strip rasterised (~1.5 ms per fling frame on the host; see BENCHMARKS.md).

**Next (proposed).** Retained layers + scroll by compositing (move a cached texture, repaint only
newly exposed strips), then a GPU backend. Candidates: `anyrender_vello` (Vello on wgpu/Vulkan;
compute-shader heavy — energy must be measured, not assumed), or Skia via `anyrender_skia`.
WebRender (`webrender` 0.70, reported) is the proven browser compositor but couples to Servo's
display-list format. Decision deferred until we can measure energy per scrolled screen on device.

## D3. JavaScript: V8 (decided 2026-11, project owner) — integrated

**Status: implemented + tested** (`engine/crates/tangent-js`). The owner chose V8 for its
optimisation work and because the web is tuned for it. One isolate per engine thread, one context
per page, created lazily only for documents with `<script>`; V8 runs single-threaded
(`--single-threaded`, single-threaded platform) so GC/compilation do not wake extra cores — to be
revisited with on-device energy and jank data. The DOM API is a JS prelude over native primitives
keyed by Blitz's versioned `NodeId`s (stale ids never alias), captured in a closure so page script
cannot reach them. A condvar watchdog terminates scripts after 10 s.

**Android build:** rusty_v8 ships no Android prebuilts and its from-source Android path is untested
upstream; `engine/tools/v8-android/cargo-ndk.sh` applies the needed local fixes (NDK path/version,
missing `.pydeps`, ICU data, proxy-aware GN download, Temporal disabled because the crate omits the
vendored Rust ICU4X crates). First build per ABI takes hours; `RUSTY_V8_ARCHIVE` can point at a
previously built `librusty_v8.a`. Pointer compression and the V8 sandbox are off (rusty_v8
defaults) — both matter (memory, security) and are tracked in ROADMAP.

### Original analysis (kept for context)

**Finding.** `v8` (rusty_v8) 152.2's `build.rs` supports `target_os = "android"` / `aarch64` via
a from-source GN build that downloads Chromium's clang and NDK r26c (verified by reading
`build.rs`). Prebuilt Android archives could not be verified from this environment (GitHub API
blocked). SpiderMonkey via `mozjs` 0.28 / `mozjs-sys` 153.8 (Servo's bindings) is the alternative and
comes with Servo's existing WebIDL→DOM binding generator.

**Trade-off being evaluated.**
- *V8*: best JIT and wasm performance, Chromium-identical behaviour (compat), but we must write
  the entire DOM binding layer (WebIDL codegen, GC tracing of DOM nodes, wrapper cache) ourselves,
  and its heap/GC must cooperate with Blitz's arena DOM. Large binary (tens of MB).
- *SpiderMonkey via Servo's `script` crate*: reuses a working, spec-tested binding generator and GC
  integration, but pulls Servo's DOM — which would replace Blitz's DOM, i.e. revisits D1.
- *Interpreter-first* (e.g. Boa 0.22, pure Rust): small, but far too slow/incompatible for the web.

**Next step (proposed).** A spike measuring, on device: binary size, cold-start, idle memory, and
Speedometer-subset energy for V8 (jitless and JIT) vs SpiderMonkey. Do not choose on reputation.

## D4. Engine boundary in the app: our own small Kotlin API, not mozilla `concept-engine`

**Finding (verified).** The app already reaches Gecko almost entirely through mozilla-components'
`concept-engine` abstraction (50 files import it); direct GeckoView types appear in only 5 files
(`Engine.kt`, `ContentHost.kt`, `ReaderExtractor.kt`, `AddonController.kt`,
`TangentLoginStorageDelegate.kt`).

**Decision.** Introduce `engine/api` (`BrowserEngine`, `EnginePage`, `EnginePageView`,
`PageLifecycle`, `EngineCapabilities`) with **no** Gecko or mozilla-components types, a
`GeckoBrowserEngine` adapter over `concept-engine`, and a `TangentBrowserEngine` backend.

**Why not implement `concept-engine` for Tangent instead?** It would let the whole UI run on Tangent
immediately, but its surface is Gecko-shaped (WebExtensions, Gecko prompts, tracking-protection
policies…) and would force us to fake large parts of it — which the brief forbids. The existing UI
migrates onto `engine/api` screen by screen; `EngineCapabilities` tells each screen what is real.

## D5. Frame production: event-driven, damage-gated, on a dedicated Looper thread

**Decision (implemented).** One `TangentEngine` `HandlerThread` owns all native pages. Choreographer
callbacks are posted on it only when the page has damage or a fling is running; an idle page posts
nothing, so the thread sleeps in `epoll`. `Page::render` returns `None` without work when
undamaged (measured: ~0.3 µs). Flings stop at document edges and below 40 px/s.

**Next (proposed).** `ANativeWindow_setFrameRate` votes (low rate when static, high during
interaction), ADPF `PerformanceHintManager` sessions for the engine thread, and
`SurfaceControl` transactions for zero-copy buffer submission (`AHardwareBuffer`).

## D6. Browser chrome stays Kotlin/Compose (GPUI dropped)

**Decision (2026-11, project owner).** The browser UI is already built in Jetpack Compose and stays
there; GPUI is no longer a goal. Tangent's engine only has to provide a surface and input handling
that Compose can host: `TangentPageView` is a `SurfaceView`, so the engine's frames are composited
by SurfaceFlinger as their own layer and never pass through Compose's RenderThread. Coordination
with the chrome goes through Android's normal mechanisms (Choreographer vsync, insets).

*Historical note:* before this decision, `gpui-mobile` was checked and did cross-compile for
`aarch64-linux-android`, but its host model (a `NativeActivity` owning the whole window) did not
fit an existing Compose app. No GPUI code was added to the repository.

## D9. User-selectable engine

Users choose Gecko or Tangent in Settings → Rendering engine (`EngineChoice`, stored in
`tangent_global_prefs`/`engineBackend`). Gecko is the default and the fallback for unknown values
or builds without the native library. Choosing Tangent needs a confirmation that lists its limits;
`MainActivity` then redirects to the Tangent browser in `onCreate` *before* `app.components` is
touched, so Gecko is not started on a cold launch. (When switching from a running Gecko session the
runtime stays resident until the process restarts.) The Tangent browser always shows
"Switch to Gecko". Custom Tabs (`CustomTabActivity`) still use Gecko regardless of the choice,
because the Tangent engine cannot load network URLs.

## D7. Threading: sequential by default

Stylo runs sequentially (Blitz default), vello_cpu `multithreading` is **off**. Parallel style/raster
will be enabled per-workload only after on-device energy measurements show a net win (parallel can
finish faster but keep big cores awake; we optimise energy per workload, not latency alone).

## D8. Unsafe and FFI

The core crate has zero `unsafe`. The JNI crate's unsafe is confined to handle dereference
(`page()`), `Box::from_raw` in destroy, and `NativeWindow::from_surface`; the invariants are stated
in its module docs and enforced by `TangentEnginePage` (single thread, destroy-once). Window buffer
memory is written via `MaybeUninit` (never read as `&[u8]`). Panics abort (`panic = "abort"`).

## D10. Vendored, patched Blitz and Stylo (container queries)

`engine/vendor/{blitz-dom,stylo}` are verbatim copies of the crates.io releases
(`blitz-dom 0.3.0-beta.6`, `stylo 0.24.0`) wired in with `[patch.crates-io]`, with small patches
marked `Tangent patch`. Reason: CSS container queries (`@container`, `container-type`, the
`container` shorthand) are gecko-only in Stylo's parser and unimplemented in Blitz
(`query_container_size` returned "unknown"), and real sites depend on them — cnn.com's whole mobile
layout is inside `@container` rules, so it rendered its desktop grid, wider than the phone.

How queries are answered: from the previous layout. A container reports its content-box size to
Stylo (`Node::container_answer` records the answer, "unknown" before its first layout); after layout
`BaseDocument::invalidate_stale_container_queries` restyles the subtree of every container whose
size changed, and `Page::ensure_resolved` resolves again (at most 3 extra passes, only on pages that
use `@container`). For `inline-size` containers only the width is compared — their height depends on
their content, so comparing it could oscillate. Pinned by `tests/container_queries.rs`.

Upgrading: re-copy the new releases and re-apply the `Tangent patch` hunks (grep for it); upstream
these changes when possible so the vendored copies can be dropped.
