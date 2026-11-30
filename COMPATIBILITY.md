# Web compatibility — Tangent engine

Applies to the experimental Tangent engine only. The production browser uses GeckoView and has
Gecko's compatibility. Legend: **tested** (automated test in `engine/crates/tangent-engine/tests`),
**works** (inherited from a reused component and seen working in the PoC render, not
individually tested by us), **no** (not implemented — the engine refuses or reports it).

| Area | Status | Notes |
|---|---|---|
| HTML parsing (html5ever, spec tree builder) | works | Full parser; only what layout/paint consume is exercised. |
| CSS cascade, selectors, inheritance, `var()` (Stylo) | works | Same style engine as Firefox. |
| `background-color`, block box layout, margins | tested | |
| Viewport-relative sizes, resize relayout | tested | `%` width re-resolves on resize. |
| Flexbox | works | Taffy; seen in PoC render. Grid: Taffy supports it; exercised by the container-query tests and cnn.com. |
| Container queries (`@container`, `container-type`, `container` shorthand) | tested | Patched Stylo + Blitz (DECISIONS D10): answered from the previous layout, re-resolved when a container's size changes. Fixed cnn.com rendering its desktop grid on phones. |
| Floats | no | Blitz `floats` feature not enabled yet. |
| Text shaping, wrapping, bold/italic, system fonts | tested (basic) | Parley + fontique Android `fonts.xml` backend. Complex scripts feature not enabled. |
| `linear-gradient`, `border-radius`, `box-shadow` | works | Seen in PoC render. |
| Device pixel ratio | tested | CSS px → physical px. |
| Root viewport scrolling, clamping | tested | Scroll frames repaint only the exposed strip; fixed/sticky pages repaint fully (BENCHMARKS.md). |
| Nested scroll containers (`overflow: scroll`) | no | Blitz supports it; not wired to touch input yet. |
| Link activation (tap → `<a href>` → navigation) | tested | Resolved against the base URL; navigation policy is the host's. |
| Forms, focus, text input, IME | no | |
| Images: `<img>` PNG / JPEG / GIF / WebP, intrinsic + CSS sizing | tested | Via the host `ResourceLoader` (Android: packaged assets through `AAssetManager`). CPU decode at full size — hardware decode + downsampling to display size is ROADMAP M4. SVG images (`<img src=*.svg>`) tested, via usvg (Blitz `svg` feature). |
| CSS `background-image: url(…)` | tested | |
| `<link rel=stylesheet>` (and images it references) | tested | Bounded re-resolve while referenced resources keep arriving. `@import` / `@font-face` untested. |
| Missing subresources | tested | Reported to the page console, never silently faked. |
| Network documents + subresources (`http:`, `https:`) | works | Fetched by the browser-process broker (`TangentFetcher`, platform TLS, manual redirects re-checked against policy, 32 MiB cap); delivered to the sandboxed renderer as file descriptors. Engine side tested (`host_fetched_*`); verified on the emulator with real sites (cnn.com: 6.4 MB document, 43 subresources). Hosts that answer our UA with a bot challenge (403/429/503, small 202, Cloudflare `cf-mitigated`) are retried once with Chrome for Android's reduced UA, remembered per host for the session. JS bot challenges (AWS WAF, Akamai) still fail: they need cookies. **No cookies, no HTTP cache, no `fetch`/XHR, no module scripts** — many script-heavy sites will not work. |
| JavaScript language (ES2025+, WebAssembly) | works | V8 152 (host prebuilt; Android built from source). `Temporal` is **not** available on Android builds (see DECISIONS D3). `javascript:` URLs refused. |
| Inline classic `<script>` | tested | Run in document order after parsing (not interleaved with parsing: `document.write` is unsupported). |
| External classic `<script src>` | tested | Fetched like other subresources (broker on network pages); executed in document order once all earlier scripts are available (defer-like: never interleaved with parsing). `async` is treated the same. Failures reported, later scripts still run. |
| Module scripts (`type=module`), dynamic `import()`, `import.meta.url` | tested | Async graph loading, deferred in document order; `nomodule` skipped. No import maps (bare specifiers report an error). |
| DOM: Node/Element/Text/Document, selectors, attributes, classList, dataset | tested | JS prelude over native primitives (`engine/crates/tangent-js`). |
| `innerHTML` / `outerHTML`, `createElement`, append/insert/remove | tested | |
| Inline `style` (`el.style.x`, `setProperty`, `cssText`) | tested | Computed style (`getComputedStyle`) not yet. |
| Events: `addEventListener`, bubbling, `preventDefault`, `once`, `on<type>` properties | tested | Taps dispatch `click`; no capture phase; no keyboard/pointer/touch events yet. Inline `onclick=""` attributes are not run. |
| Timers: `setTimeout`/`setInterval`/`requestAnimationFrame` | tested | Host-scheduled wakeups (no polling); background tabs coalesce to ≥ 1 s; frozen tabs never wake. |
| `URL`, `URLSearchParams`, `location` (read-only), `console`, `performance.now` | tested | |
| `document.currentScript`, reflected attributes (`src`, `type`, `async`, …) | tested | webpack's automatic publicPath depends on `currentScript.src`. |
| `innerWidth`/`innerHeight`/`devicePixelRatio`/`screen`, `matchMedia` | tested | From the document's real viewport. Media-query evaluator for a touch phone; unknown features never match; no `change` events yet (viewport changes don't notify). |
| DOM pre-insertion validity (`HierarchyRequestError`, `NotFoundError`) | tested | Invalid mutations throw instead of crashing the renderer (yahoo.com, pinterest.com aborted before). |
| `fetch`, `XMLHttpRequest` (async), `Headers`/`Request`/`Response`, `AbortController` | tested | Through the browser-process broker with CORS + private-network protection (SECURITY.md). All methods; bodies from strings, `URLSearchParams`, `FormData` (multipart), `Blob`, buffers. No cookies/credentials, no streaming bodies, no synchronous XHR (throws). |
| Inserted `<script>` (createElement/appendChild), `load`/`error` events | tested | Inline ones run immediately; external ones when fetched. Scripts created by `innerHTML` never run (spec). |
| Cookies (`Set-Cookie`, `document.cookie`, fetch/XHR credentials) | tested | First-party only (third-party blocked); jar in the browser process, persisted; HttpOnly hidden from script. JVM tests: `TangentCookieJarTest`. |
| `localStorage` / `sessionStorage` | tested | localStorage persisted per origin by the browser process (5 MB); sessionStorage per page. |
| `history.pushState`/`replaceState`/`back` | tested | The address bar follows same-origin route changes. |
| `<iframe>` (src, srcdoc, about:blank) | tested | Each frame has its own document and script realm, rendered in place. Same-origin frames are scriptable (`contentWindow`/`contentDocument`, shared V8 security token); cross-origin access is refused. Frame navigations go through the broker's policy. |
| `location` setters (`hash`, `href`, `assign`, `replace`, `reload`), `hashchange` | tested | Fragment-only changes are same-document; other changes ask the browser process to navigate. |
| `DOMParser`, `document.implementation.createHTMLDocument` | works | HTML parsed into a detached tree behind a Document-like object (no XML parser yet). |
| Speedometer 3.1 | works | Runs to completion and produces a score (host). Device timings: see BENCHMARKS.md. |
| `WebSocket` | tested | Socket owned by the browser process (OkHttp): ws/wss only, private-network protection, page Origin, first-party cookies, 32 sockets/page, 256 KB messages. |
| IndexedDB, Service Workers, Workers | no | |
| Custom elements, `MutationObserver`, `DocumentFragment`, `cloneNode`, `insertAdjacent*` | tested | Shadow DOM is approximated as light DOM (`attachShadow` returns the host): content renders, encapsulation and `<slot>` distribution do not. |
| Layout queries: `getBoundingClientRect`, `offset*`/`client*`, `getComputedStyle`, `elementFromPoint` | tested | Forced style + layout, like a browser. |
| `IntersectionObserver`, `ResizeObserver` | works | From real layout; re-checked when the viewport scrolls. |
| `TextEncoder`/`TextDecoder` (UTF-8), `atob`/`btoa`, `crypto.getRandomValues`/`randomUUID`, `structuredClone`, `MessageChannel` | tested | No `crypto.subtle`. |
| CSS-in-JS (`style.sheet.insertRule`), constructable stylesheets, `CSS.supports` | tested | `CSS.supports` answered by Stylo's parser. |
| Pinch zoom | no | |
| Accessibility tree | no | Blitz has AccessKit support (feature off); Android bridge not built. |
| Media (audio/video) | no | Planned via MediaCodec. |

## Browser features implemented natively (no page-script injection)

| Feature | Status | Notes |
|---|---|---|
| Theme colour (`<meta name="theme-color">`, light-scheme `media`) | tested | `probes::theme_color` — replaces the injected ThemeColorProbe script. |
| Login form detection (password + username, identifier-first step) | tested | `probes::login_fields` — port of LoginFieldProbe; visibility from real layout (hidden decoy passwords ignored). |
| One-time-code field detection | tested | `probes::otp_fields` — port of OtpAutofill's detector. |
| Not yet wired to Android autofill/SMS UI | — | The probes exist in the engine; the Tangent browser has no autofill surface yet. |
