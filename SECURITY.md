# Security Policy

Tangent Browser is a web browser: it handles untrusted content, stores encrypted credentials, and
integrates with Firefox Sync. Security reports are taken seriously.

## Reporting a vulnerability

**Do not open a public issue for security vulnerabilities.**

Instead, use GitHub's **private vulnerability reporting** ("Report a vulnerability" under the
repository's *Security* tab) so the report stays confidential until a fix is available. Please
include:

- affected version / commit and device + Android version,
- a clear description and, ideally, a minimal reproduction,
- the impact you believe it has.

You'll get an acknowledgement as soon as is practical. This is a volunteer-run project, so please
allow reasonable time for a fix before any public disclosure.

## Scope and caveats

- **Not distribution-hardened.** Release builds are signed with a local **debug** keystore and
  minification/shrinking are off. Tangent is not published to any store. Treat self-built APKs
  accordingly.
- **Credentials** are stored via Mozilla's `PlacesLoginsStorage` (encrypted at rest). Sync data uses
  the Sync 1.5 crypto path; keys are derived from the Firefox account and never committed.
- **Passkeys / WebAuthn** go through GeckoView's native FIDO2 / Credential Manager path. Do not
  report the absence of a JavaScript `navigator.credentials` shim as a bug — that is intentional
  (see [`AGENTS.md`](AGENTS.md), invariant #12).
- **Firefox account push (FxA)** is intentionally inert on a personal Firebase project; this is
  documented behavior, not a vulnerability (see [`AGENTS.md`](AGENTS.md) → *Firefox Sync*).
- Underlying engine vulnerabilities in **GeckoView** / `mozilla-components` should be reported to
  Mozilla; keeping the `mozilla-components` version current is the mitigation on our side.

## Secrets

Never commit `google-services.json`, keystores, or account tokens. `google-services.json` is
gitignored; the build degrades gracefully without it.

## Experimental Tangent engine — threat model and current limits

The independent engine (`engine/`, `EnginePreviewActivity`) is **not a security boundary today and
must not be used for real browsing.** `EngineCapabilities.safeForSensitiveBrowsing` is `false` and
every UI that could route real web content to it must check that flag.

What keeps it safe *now* is scope, not sandboxing:
- **Inputs are app-packaged only.** `TangentUrlPolicy` accepts `file:///android_asset/…` (with
  `..` traversal rejected) and `about:blank`; `http(s)`, `javascript:`, `file:` outside assets and
  `content:` are refused with an explicit message. Unit-tested in `TangentUrlPolicyTest`.
- **Script runs only code we ship.** V8 executes page JavaScript, but the URL policy admits only
  packaged pages, so no third-party script reaches it. The DOM primitives are hidden from page
  script; a watchdog terminates scripts after 10 s. V8's own sandbox and pointer compression are
  currently **disabled** (rusty_v8 defaults) — must be enabled before untrusted script is allowed.
- **Network only through the browser-process broker** (`TangentFetcher`): the renderer asks, the
  browser decides (http/https only, no URL credentials, every redirect re-checked, size-capped) and
  passes back a read-only fd.
- **Cookies and storage live in the browser process** (`TangentCookieJar`, `TangentLocalStorage`,
  separate from Gecko's). **First-party only**: a cookie is stored or sent only when the request's
  site (eTLD+1, Mozilla's public suffix list) equals the top-level document's site — third-party
  cookies are blocked outright. RFC 6265bis rules (host-only/Domain, Path, Secure, HttpOnly,
  SameSite, `__Secure-`/`__Host-`, public-suffix Domain rejected). The renderer never holds the
  jar: it gets a `document.cookie` view *without HttpOnly cookies* and asks the browser to write
  (script cannot create or overwrite HttpOnly cookies). fetch/XHR follow the credentials mode;
  credentialed cross-origin reads need `Access-Control-Allow-Origin: <exact origin>` and
  `Access-Control-Allow-Credentials: true`. `localStorage` is per origin, 5 MB, persisted by the
  browser process. Private pages use in-memory jars/stores. Known gap: a compromised
  renderer can make the broker fetch arbitrary public http(s) URLs, though it cannot attach credentials.
- **Script networking (fetch/XHR, inserted scripts, ES modules)** goes through the same broker with
  the web's fetch security rules applied in the browser process, *before* any response bytes reach
  the renderer (`TangentScriptFetch`): **Private Network Access** — a page served from a public
  address cannot reach loopback / RFC 1918 / link-local / CGNAT / ULA addresses (checked on every
  redirect hop; subresources of public pages too); **CORS** for `cors`-mode requests (fetch/XHR,
  module scripts): non-simple cross-origin requests are preflighted, responses need a matching
  `Access-Control-Allow-Origin`, and only CORS-exposed headers are passed on; forbidden request
  headers (Cookie, Origin, Referer, Authorization, Sec-*, Proxy-*, …) are stripped in both
  processes; `Set-Cookie` is never forwarded. Classic `<script src>` is `no-cors` (executable,
  like browsers). Known gap: DNS is resolved for the check and again by the connection (a DNS-
  rebinding race), and redirects to private addresses are only caught at the next hop's check.
- **Sandboxed renderer process.** The engine (parsing, V8, layout, paint) runs only in
  `TangentRendererService`, an `android:isolatedProcess` (`:tangent_renderer`): its own UID with no
  permissions, no network, no access to app data or other apps, and no binder services beyond what
  the app passes it. The browser process never loads `libtangent_engine.so`. The renderer draws into
  a `Surface` the app hands over; input and documents arrive over a narrow AIDL interface
  (`ITangentRenderer`); link activations come back as *requests* the app checks against
  `TangentUrlPolicy` before anything loads. A crash (Rust panic → abort, V8 OOM) kills only the
  renderer; the app sees the binder die, says so, and reloads the page. Not yet done: site-per-
  process (all pages share one renderer), and a seccomp/syscall audit of the isolated process.
- **Unsafe Rust** is limited to the JNI binding (handle deref, `Box::from_raw`,
  `ANativeWindow` acquisition) with stated invariants (`engine/DECISIONS.md` D8); the core crate has
  none. Third-party crates (264, all permissive/MPL-2.0) contain their own unsafe and are unaudited.

`safeForSensitiveBrowsing` is currently advisory: no code path yet routes real web content to
the Tangent engine, so nothing enforces it. Whoever adds such a path must gate it on that flag.

Gates before any untrusted (network) content may reach the engine (ROADMAP M4–M6):
1. ~~Renderer in an `android:isolatedProcess` service; IPC with validated, typed messages~~ — done
   (subresources are still read by the renderer from APK assets; with networking they must go
   through an app-process broker).
2. Site isolation (process per site) and partitioned storage/cookies per top-level site.
3. Same-origin policy, CSP, mixed-content blocking; TLS via rustls with Android trust roots,
   certificate errors fail closed.
4. Continuous fuzzing of HTML/CSS/image/font parsers (`cargo fuzz`), `cargo audit`/`cargo deny` in CI.
5. Private pages never persist state (`EnginePage.isPrivate`).
