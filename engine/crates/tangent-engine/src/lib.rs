//! Tangent's independent rendering engine core.
//!
//! This crate is platform-independent: it owns one parsed, styled and laid-out document per
//! [`Page`] and rasterises it into a caller-provided RGBA buffer. It knows nothing about Android,
//! JNI, GeckoView or the browser chrome. The Android binding lives in `tangent-engine-android`.
//!
//! Component reuse (see `engine/DECISIONS.md`):
//! - HTML parsing: html5ever (via `blitz-html`)
//! - DOM, style resolution (Stylo), layout (Taffy), text (Parley): `blitz-dom`
//! - Painting: `blitz-paint` → `anyrender` → `vello_cpu` (CPU rasteriser)
//!
//! Energy model: the page is **event-driven**. Nothing runs unless the host calls in. Every
//! mutation (load, resize, scroll, input) records damage; [`Page::render`] is a no-op that returns
//! `None` when nothing visible changed, so a static page costs zero CPU per vsync. The host must
//! only schedule a frame (e.g. via Choreographer) when [`Page::needs_frame`] is true.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use anyrender::{ImageRenderer, PaintScene};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, DocumentConfig, LocalName};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};

pub mod damage;
pub mod probes;
pub mod resources;
pub use damage::Damage;
pub use resources::ResourceLoader;
#[cfg(feature = "js")]
pub use tangent_js::{NetRequest, NetResponse};

/// Physical-pixel viewport plus device scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportSize {
    pub width: u32,
    pub height: u32,
    /// Device pixels per CSS pixel (Android `DisplayMetrics.density`).
    pub scale: f32,
}

impl ViewportSize {
    pub fn new(width: u32, height: u32, scale: f32) -> Self {
        Self { width: width.max(1), height: height.max(1), scale: if scale > 0.0 { scale } else { 1.0 } }
    }
}

/// Result of a tap, resolved against layout. Navigation policy is the host's job: the engine
/// only reports what was hit.
#[derive(Debug, Clone, PartialEq)]
pub enum TapResult {
    /// Nothing interactive was hit.
    None,
    /// A link was tapped. `href` is resolved against the document base URL.
    Link { href: String },
}

/// Timing for one rasterised frame, used by benchmarks and the frame-pacing logic.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameStats {
    /// Style + layout time in microseconds (0 when only scrolled).
    pub resolve_us: u64,
    /// Display-list build + rasterisation time in microseconds.
    pub paint_us: u64,
    pub kind: FrameKind,
}

/// One document. Not `Send`-shared: a page is driven from a single engine thread.
pub struct Page {
    /// Shared with the script runtime (DOM bindings mutate it). Borrowed briefly, never across
    /// a call into script.
    doc: Rc<RefCell<HtmlDocument>>,
    #[cfg(feature = "js")]
    script: Option<tangent_js::ScriptHost>,
    renderer: VelloCpuImageRenderer,
    /// Second rasteriser sized to the exposed strip during scroll frames.
    strip_renderer: Option<VelloCpuImageRenderer>,
    viewport: ViewportSize,
    damage: Damage,
    /// Retained last frame (tightly packed RGBA). Scroll frames shift it and repaint only the
    /// newly exposed rows. Empty after `trim_memory` (next frame is a full repaint).
    frame: Vec<u8>,
    /// Physical-pixel scroll position `frame` was painted at.
    frame_scroll_px: (i64, i64),
    /// True when every painted pixel moves rigidly with the root scroll (no `position: fixed` /
    /// `sticky`, no `background-attachment: fixed`). Recomputed after each restyle/relayout.
    scroll_invariant: bool,
    /// Sub-pixel scroll not yet applied, in physical px. Scroll offsets are kept on whole physical
    /// pixels so a shifted frame is pixel-identical to a full repaint.
    scroll_remainder: (f32, f32),
    console: Vec<(String, String)>,
    load_stats: Option<std::sync::Arc<resources::LoadStats>>,
    host_net: Option<std::sync::Arc<resources::HostNetState>>,
    /// The document's net provider, reused to fetch external scripts.
    net: Option<std::sync::Arc<dyn blitz_traits::net::NetProvider>>,
    /// Classic scripts waiting to run in document order (external ones until they arrive).
    #[cfg(feature = "js")]
    /// Document scripts in order, each with its `<script>` element (for `document.currentScript`).
    script_queue: std::collections::VecDeque<(blitz_dom::NodeId, resources::ScriptSlot)>,
    #[cfg(feature = "js")]
    load_events_fired: bool,
    /// Script-initiated requests completed by the net provider, waiting to go back into script.
    #[cfg(feature = "js")]
    script_net_done: resources::ScriptNetDone,
    /// The viewport scrolled since script last heard about it (coalesced to once per frame).
    #[cfg(feature = "js")]
    viewport_moved: bool,
    /// Host-fetched pages: script requests for the embedder (see `take_script_requests`).
    #[cfg(feature = "js")]
    script_outbox: Vec<tangent_js::NetRequest>,
    /// (cookie view, localStorage JSON) applied when the script host starts.
    #[cfg(feature = "js")]
    page_context: (String, String),
}

/// How a frame was produced (exposed for tests and benchmarks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrameKind {
    #[default]
    Full,
    /// Old frame shifted; only `repainted_rows` rows were rasterised.
    ScrollShift { repainted_rows: u32 },
}

impl Page {
    /// Parse `html` and prepare it for rendering at `viewport`. `base_url` resolves relative links.
    ///
    /// No network: external resources are not fetched yet (no net provider is installed), so
    /// `<link rel=stylesheet>` and `<img>` with remote URLs are skipped. This is reported as
    /// unsupported in COMPATIBILITY.md rather than silently faked.
    pub fn load_html(html: &str, base_url: Option<&str>, viewport: ViewportSize) -> Self {
        Self::load_html_with(html, base_url, viewport, None)
    }

    /// Like [`load_html`](Self::load_html), resolving subresources (images, stylesheets, fonts)
    /// through `loader`. Without a loader, subresources are not fetched.
    pub fn load_html_with(
        html: &str,
        base_url: Option<&str>,
        viewport: ViewportSize,
        loader: Option<std::sync::Arc<dyn ResourceLoader>>,
    ) -> Self {
        let mut load_stats = None;
        let net_provider = loader.map(|l| {
            let (p, stats) = resources::LoaderNetProvider::new(l);
            load_stats = Some(stats);
            std::sync::Arc::new(p) as std::sync::Arc<dyn blitz_traits::net::NetProvider>
        });
        let mut page = Self::build(html, base_url, viewport, net_provider);
        page.load_stats = load_stats;
        page.drain_load_errors();
        #[cfg(feature = "js")]
        page.start_scripts();
        page
    }

    /// Load a document whose subresources the **host** fetches asynchronously: drain requests
    /// with [`take_resource_requests`](Self::take_resource_requests) (after load and after every
    /// frame) and answer with [`deliver_resource`](Self::deliver_resource).
    pub fn load_html_host_fetched(html: &str, base_url: Option<&str>, viewport: ViewportSize) -> Self {
        Self::load_html_host_fetched_ctx(html, base_url, viewport, "", "")
    }

    /// As [`load_html_host_fetched`](Self::load_html_host_fetched), with the embedder's page
    /// context applied before any script runs: the `document.cookie` view and the initial
    /// `localStorage` (a JSON object) for this document's origin.
    pub fn load_html_host_fetched_ctx(html: &str, base_url: Option<&str>, viewport: ViewportSize, cookies: &str, local_storage_json: &str) -> Self {
        let state = std::sync::Arc::new(resources::HostNetState::default());
        let provider = std::sync::Arc::new(resources::HostNetProvider(state.clone()));
        let mut page = Self::build(html, base_url, viewport, Some(provider));
        page.host_net = Some(state);
        #[cfg(feature = "js")]
        {
            page.page_context = (cookies.to_owned(), local_storage_json.to_owned());
            page.start_scripts();
        }
        #[cfg(not(feature = "js"))]
        let _ = (cookies, local_storage_json);
        page
    }

    /// Events for the embedder from page script: `(kind, data)` — `url` (history.pushState),
    /// `cookie` (a `document.cookie` write), `storage` (a localStorage op as JSON), `ws:*`.
    #[cfg(feature = "js")]
    pub fn take_host_events(&mut self) -> Vec<(String, String)> {
        self.script.as_ref().map(|h| h.take_host_events()).unwrap_or_default()
    }

    /// A message from the embedder to page script (`cookies` view refresh, WebSocket events).
    #[cfg(feature = "js")]
    pub fn host_message(&mut self, kind: &str, data: &str) {
        if let Some(h) = self.script.as_mut() {
            h.host_message(kind, data);
        }
        self.after_script();
    }

    /// Requests page script made (fetch/XHR, inserted scripts, ES modules) on a host-fetched page,
    /// with method, headers, body, mode and destination. The embedder must apply the fetch
    /// security rules (CORS for `mode == "cors"`, private-network protection, no credentials)
    /// before answering with [`deliver_script_response`](Self::deliver_script_response).
    #[cfg(feature = "js")]
    pub fn take_script_requests(&mut self) -> Vec<tangent_js::NetRequest> {
        self.pump_script_net();
        std::mem::take(&mut self.script_outbox)
    }

    /// Answer a request from [`take_script_requests`](Self::take_script_requests). A network or
    /// security failure is `Err` (script sees a network error); HTTP error statuses are `Ok`.
    #[cfg(feature = "js")]
    pub fn deliver_script_response(&mut self, id: u32, result: Result<tangent_js::NetResponse, String>) {
        if let Some(host) = self.script.as_mut() {
            host.complete_net_response(id, result);
        }
        self.pump_scripts();
    }

    /// Subresource requests made since the last call, as `(request id, absolute URL)`.
    pub fn take_resource_requests(&mut self) -> Vec<(u64, String)> {
        self.host_net.as_ref().map(|n| n.take_requests()).unwrap_or_default()
    }

    /// Answer a request from [`take_resource_requests`](Self::take_resource_requests). Records
    /// style/layout damage when the document consumed it; unknown ids are ignored.
    pub fn deliver_resource(&mut self, id: u64, result: Result<Vec<u8>, String>) {
        let Some(net) = self.host_net.clone() else { return };
        match net.deliver(id, result) {
            Ok(true) => self.damage |= Damage::STYLE | Damage::LAYOUT,
            Ok(false) => {}
            Err(msg) => self.console.push(("warn".to_owned(), msg)),
        }
        #[cfg(feature = "js")]
        self.pump_scripts();
    }

    fn build(
        html: &str,
        base_url: Option<&str>,
        viewport: ViewportSize,
        net_provider: Option<std::sync::Arc<dyn blitz_traits::net::NetProvider>>,
    ) -> Self {
        let net_provider_for_scripts = net_provider.clone();
        let config = DocumentConfig {
            net_provider,
            viewport: Some(blitz_viewport(viewport)),
            base_url: base_url.map(str::to_owned),
            // Needed for innerHTML from script.
            html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)),
            // Frames are loaded by the script host (so they get script); see tangent-js frames.rs.
            external_iframe_loading: cfg!(feature = "js"),
            ..Default::default()
        };
        let doc = Rc::new(RefCell::new(HtmlDocument::from_html(html, config)));
        Self {
            #[cfg(feature = "js")]
            script: None,
            doc,
            renderer: new_renderer(viewport.width, viewport.height),
            strip_renderer: None,
            viewport,
            damage: Damage::ALL,
            frame: Vec::new(),
            frame_scroll_px: (0, 0),
            scroll_invariant: false,
            scroll_remainder: (0.0, 0.0),
            console: Vec::new(),
            load_stats: None,
            host_net: None,
            net: net_provider_for_scripts,
            #[cfg(feature = "js")]
            script_queue: Default::default(),
            #[cfg(feature = "js")]
            load_events_fired: false,
            #[cfg(feature = "js")]
            script_net_done: Default::default(),
            #[cfg(feature = "js")]
            viewport_moved: false,
            #[cfg(feature = "js")]
            script_outbox: Vec::new(),
            #[cfg(feature = "js")]
            page_context: (String::new(), String::new()),
        }
    }

    pub fn viewport(&self) -> ViewportSize {
        self.viewport
    }

    /// True when the next [`render`](Self::render) would produce a different image.
    pub fn needs_frame(&self) -> bool {
        !self.damage.is_empty()
    }

    pub fn resize(&mut self, viewport: ViewportSize) {
        if viewport == self.viewport {
            return;
        }
        self.viewport = viewport;
        self.doc.borrow_mut().set_viewport(blitz_viewport(viewport));
        self.renderer.resize(viewport.width, viewport.height);
        self.frame.clear();
        self.damage |= Damage::ALL;
    }

    /// Scroll the root viewport offset by a delta in **physical pixels** (positive `dy` scrolls
    /// down, like `View.scrollBy`; a finger dragging up by N px is `dy = N`). Returns
    /// true when the scroll position actually changed (false at the document edges, or while
    /// less than one physical pixel has accumulated), so the host can stop flinging and avoid
    /// scheduling a pointless frame.
    pub fn scroll_by(&mut self, dx_px: f32, dy_px: f32) -> bool {
        self.ensure_resolved();
        let s = self.viewport.scale as f64;
        // Apply only whole physical pixels; carry the fraction to the next call so slow drags
        // still move and nothing drifts.
        self.scroll_remainder.0 += dx_px;
        self.scroll_remainder.1 += dy_px;
        let (wx, wy) = (self.scroll_remainder.0.trunc(), self.scroll_remainder.1.trunc());
        if wx == 0.0 && wy == 0.0 {
            return false;
        }
        let before = self.scroll_px();
        let mut doc = self.doc.borrow_mut();
        doc.scroll_viewport_by_has_changed(-wx as f64 / s, -wy as f64 / s);
        // Snap to the physical pixel grid (also absorbs float error and edge clamping).
        let p = doc.viewport_scroll();
        doc.set_viewport_scroll(blitz_dom::Point { x: (p.x * s).round() / s, y: (p.y * s).round() / s });
        drop(doc);
        let after = self.scroll_px();
        if after == before {
            self.scroll_remainder = (0.0, 0.0); // At an edge: don't bank movement against it.
            return false;
        }
        self.scroll_remainder.0 -= wx;
        self.scroll_remainder.1 -= wy;
        self.damage |= Damage::SCROLL;
        #[cfg(feature = "js")]
        {
            self.viewport_moved = self.script.is_some();
        }
        true
    }

    /// Current viewport scroll offset in CSS pixels.
    pub fn scroll_offset(&self) -> (f64, f64) {
        let p = self.doc.borrow().viewport_scroll();
        (p.x, p.y)
    }

    fn scroll_px(&self) -> (i64, i64) {
        let s = self.viewport.scale as f64;
        let p = self.doc.borrow().viewport_scroll();
        ((p.x * s).round() as i64, (p.y * s).round() as i64)
    }

    /// Total document height in CSS pixels (after layout).
    pub fn content_height(&mut self) -> f32 {
        self.ensure_resolved();
        self.doc.borrow().root_element().final_layout().size.height
    }

    /// Diagnostic: the outermost elements whose layout box extends past the viewport's right
    /// edge (the cause of horizontally overflowing pages), as "tag#id.class x+width" lines.
    #[doc(hidden)]
    pub fn debug_overflow(&mut self, limit: usize) -> Vec<String> {
        self.ensure_resolved();
        let vw = self.viewport.width as f32 / self.viewport.scale;
        let doc = self.doc.borrow();
        let doc: &BaseDocument = &doc;
        let mut out = Vec::new();
        let mut stack = vec![(doc.root_element().id, 0.0f32)];
        while let Some((id, parent_x)) = stack.pop() {
            if out.len() >= limit { break; }
            let Some(node) = doc.get_node(id) else { continue };
            let l = node.final_layout();
            let x = parent_x + l.location.x;
            if x + l.size.width > vw + 1.0 {
                if let Some(el) = node.element_data() {
                    out.push(format!(
                        "{}{}{} x={x:.0} w={:.0}",
                        el.name.local,
                        el.attr(blitz_dom::local_name!("id")).map(|v| format!("#{v}")).unwrap_or_default(),
                        el.attr(blitz_dom::local_name!("class")).map(|v| format!(".{}", v.split_whitespace().take(3).collect::<Vec<_>>().join("."))).unwrap_or_default(),
                        l.size.width,
                    ));
                }
            }
            if let Some(kids) = node.layout_children.borrow().as_ref() {
                for &k in kids.iter().rev() { stack.push((k, x)); }
            }
        }
        out
    }

    /// Diagnostic: the ancestor chain of the first element matching `selector`, one line per box
    /// with its display, width and grid-template-columns (to debug layout sizing on real sites).
    #[doc(hidden)]
    pub fn debug_chain(&mut self, selector: &str) -> Vec<String> {
        self.ensure_resolved();
        let doc = self.doc.borrow();
        let doc: &BaseDocument = &doc;
        let Some(mut id) = doc.query_selector(selector).ok().flatten() else { return vec![] };
        let mut out = Vec::new();
        loop {
            let Some(node) = doc.get_node(id) else { break };
            if let (Some(el), Some(st)) = (node.element_data(), node.primary_styles()) {
                let cols = format!("{:?}", st.get_position().grid_template_columns);
                out.push(format!(
                    "{}.{} display={:?} w={:.0} min-w={:?} cols={}",
                    el.name.local,
                    el.attr(blitz_dom::local_name!("class")).unwrap_or("").split_whitespace().next().unwrap_or(""),
                    st.get_box().display, node.final_layout().size.width,
                    st.get_position().min_width, &cols[..cols.len().min(160)],
                ));
            }
            match node.parent { Some(p) => id = p, None => break }
        }
        out
    }

    /// Resolve a tap at physical-pixel coordinates: dispatch a `click` to the hit element (page
    /// script may handle it or call `preventDefault()`), then report a link for the host to
    /// navigate unless the default action was prevented.
    pub fn tap(&mut self, x_px: f32, y_px: f32) -> TapResult {
        self.ensure_resolved();
        let s = self.viewport.scale;
        // `hit` takes document (layout) coordinates, so add the viewport scroll. (Blitz's
        // `element_from_point` does not account for scroll — taps landed on the wrong element.)
        let (sx, sy) = self.scroll_offset();
        let target = {
            let doc = self.doc.borrow();
            let Some(hit) = doc.hit(x_px / s + sx as f32, y_px / s + sy as f32) else {
                return TapResult::None;
            };
            // Events target elements; text nodes and anonymous boxes resolve to their element.
            let mut id = doc.nearest_non_anonymous_ancestor(hit.node_id).unwrap_or(hit.node_id);
            while let Some(node) = doc.get_node(id) {
                if node.is_element() {
                    break;
                }
                match node.parent {
                    Some(p) => id = p,
                    None => break,
                }
            }
            id
        };
        #[cfg(feature = "js")]
        if let Some(script) = self.script.as_mut() {
            let prevented = script.dispatch_click(target);
            self.after_script();
            if prevented {
                return TapResult::None;
            }
        }
        let doc = self.doc.borrow();
        let href_attr = LocalName::from("href");
        let mut id = target;
        loop {
            let Some(node) = doc.get_node(id) else { return TapResult::None };
            if let Some(el) = node.element_data()
                && &*el.name.local == "a"
                && let Some(href) = el.attr(href_attr.clone())
            {
                let resolved = doc
                    .base_url()
                    .join(href)
                    .map(|u| u.to_string())
                    .unwrap_or_else(|_| href.to_owned());
                return TapResult::Link { href: resolved };
            }
            match node.parent {
                Some(p) => id = p,
                None => return TapResult::None,
            }
        }
    }

    /// Milliseconds until the next script timer is due (`None`: no timers, schedule nothing).
    /// The host schedules a single wakeup for this and then calls [`run_timers`](Self::run_timers).
    pub fn next_timer_ms(&mut self) -> Option<f64> {
        #[cfg(feature = "js")]
        if let Some(script) = self.script.as_mut() {
            return script.next_timer_ms();
        }
        None
    }

    /// Run due script timers; records damage if they changed the DOM.
    pub fn run_timers(&mut self) {
        #[cfg(feature = "js")]
        if let Some(script) = self.script.as_mut() {
            script.run_timers();
            self.after_script();
        }
    }

    /// Evaluate script in the page (creating the runtime if needed). For host features and tests.
    #[cfg(feature = "js")]
    pub fn eval(&mut self, source: &str) -> Result<String, String> {
        let url = self.doc.borrow().base_url().to_string();
        let doc = self.doc.clone();
        let r = self.script.get_or_insert_with(|| tangent_js::ScriptHost::new(doc, &url)).eval(source);
        self.after_script();
        r
    }

    fn loads_completed(&self) -> usize {
        self.load_stats.as_ref().map_or(0, |s| s.completed.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn drain_load_errors(&mut self) {
        if let Some(stats) = &self.load_stats {
            let errors = std::mem::take(&mut *stats.errors.lock().unwrap());
            self.console.extend(errors.into_iter().map(|e| ("warn".to_owned(), e)));
        }
    }

    /// Declared `<meta name="theme-color">` (opaque RGBA). Native replacement for the injected
    /// ThemeColorProbe script.
    pub fn theme_color(&mut self) -> Option<[u8; 4]> {
        self.ensure_resolved();
        probes::theme_color(&self.doc.borrow())
    }

    /// Visible sign-in fields (native LoginFieldProbe), from the current layout.
    pub fn login_fields(&mut self) -> Option<probes::LoginFields> {
        self.ensure_resolved();
        probes::login_fields(&self.doc.borrow())
    }

    /// Visible one-time-code fields (native OtpAutofill detector), from the current layout.
    pub fn otp_fields(&mut self) -> Vec<blitz_dom::NodeId> {
        self.ensure_resolved();
        probes::otp_fields(&self.doc.borrow())
    }

    /// Whether a JavaScript runtime exists for this page (only documents with scripts get one).
    pub fn has_script_runtime(&self) -> bool {
        #[cfg(feature = "js")]
        return self.script.is_some();
        #[cfg(not(feature = "js"))]
        false
    }

    /// Console output from page script since the last call (`(level, text)`).
    pub fn take_console(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.console)
    }

    #[cfg(feature = "js")]
    fn after_script(&mut self) {
        #[cfg(feature = "js")]
        if let Some(h) = self.script.as_mut() {
            h.pump_frames();
        }
        if self.pump_script_net() {
            // A completed module/script may unblock the document script queue.
            #[cfg(feature = "js")]
            if !self.script_queue.is_empty() {
                self.run_ready_document_scripts();
                self.maybe_fire_load_events();
                self.pump_script_net();
            }
        }
        if let Some(script) = self.script.as_ref() {
            if script.take_mutated() {
                self.damage |= Damage::STYLE | Damage::LAYOUT;
            }
            self.console.extend(script.take_console().into_iter().map(|m| (m.level.to_owned(), m.text)));
        }
    }

    /// Perform requests page script made (fetch/XHR, inserted scripts, module sources) through the
    /// document's net provider — on Android, the browser-process broker and its URL policy — and
    /// hand finished ones back to script. Synchronous providers complete immediately, so loop
    /// until quiet (bounded).
    #[cfg(feature = "js")]
    fn pump_script_net(&mut self) -> bool {
        let doc_id = self.doc.borrow().id();
        let mut any = false;
        for _ in 0..1000 {
            let Some(host) = self.script.as_mut() else { return any };
            let requests = host.take_net_requests();
            let issued = !requests.is_empty();
            for r in requests {
                let refuse = |why: String| self.script_net_done.lock().unwrap().push((r.id, Err(why)));
                // data: URLs (e.g. `<script src="data:text/javascript;base64,...">`) carry their
                // bytes inline: decode here, never send them to the network.
                if r.url.starts_with("data:") {
                    let result = resources::decode_data_url(&r.url).ok_or_else(|| format!("Malformed data: URL"));
                    self.script_net_done.lock().unwrap().push((r.id, result));
                    continue;
                }
                // Host-fetched pages: the embedder performs it with full metadata and policy.
                if self.host_net.is_some() {
                    self.script_outbox.push(r);
                    continue;
                }
                if r.method != "GET" && r.method != "HEAD" {
                    refuse(format!("{} requests need a host-fetched page (this loader only does GET)", r.method));
                    continue;
                }
                let (Some(net), Ok(url)) = (self.net.as_ref(), blitz_traits::net::Url::parse(&r.url)) else {
                    refuse(format!("No network for {}", r.url));
                    continue;
                };
                let handler = resources::ScriptNetFetch { id: r.id, done: self.script_net_done.clone() };
                net.fetch(doc_id, blitz_traits::net::Request::get(url), Box::new(handler));
            }
            let done = std::mem::take(&mut *self.script_net_done.lock().unwrap());
            if done.is_empty() && !issued {
                break;
            }
            any |= !done.is_empty();
            for (id, result) in done {
                host.complete_net(id, result);
            }
        }
        any
    }

    #[cfg(not(feature = "js"))]
    fn pump_script_net(&mut self) -> bool { false }

    /// Start the script runtime only if the document has scripts: static pages never pay for a
    /// V8 context (memory) or script execution (energy). External scripts are requested through
    /// the document's net provider and run in document order as they arrive (like `defer`);
    /// `DOMContentLoaded`/`load` fire after the last one.
    #[cfg(feature = "js")]
    fn start_scripts(&mut self) {
        // Frames need the script host too (it loads them), even on pages without scripts.
        let has_scripts = self.doc.borrow().query_selector("script, iframe").ok().flatten().is_some();
        if !has_scripts {
            return;
        }
        let url = self.doc.borrow().base_url().to_string();
        let mut host = tangent_js::ScriptHost::new(self.doc.clone(), &url);
        host.set_page_context(&self.page_context.0, &self.page_context.1);
        let (net, viewport) = (self.net.clone(), self.viewport);
        host.set_frame_factory(std::rc::Rc::new(move |html: &str, url: &str| {
            let config = DocumentConfig {
                net_provider: net.clone(),
                // Provisional: the parent's layout sizes the frame's viewport on its next resolve.
                viewport: Some(blitz_viewport(viewport)),
                base_url: Some(url.to_owned()),
                html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)),
                external_iframe_loading: true,
                ..Default::default()
            };
            HtmlDocument::from_html(html, config)
        }));
        let doc_id = self.doc.borrow().id();
        for (node, s) in host.document_scripts() {
            let slot = match s {
                tangent_js::DocScript::Inline(text) => resources::ScriptSlot::Ready(Ok(text), None),
                tangent_js::DocScript::Module { url, source } => {
                    resources::ScriptSlot::Module(host.add_document_module(url.as_deref(), source.as_deref()))
                }
                tangent_js::DocScript::Unsupported(why) => resources::ScriptSlot::Ready(Err(why), None),
                tangent_js::DocScript::External(src) => match (&self.net, blitz_traits::net::Url::parse(&src)) {
                    (Some(net), Ok(u)) => {
                        let cell = std::sync::Arc::new(std::sync::Mutex::new(None));
                        net.fetch(doc_id, blitz_traits::net::Request::get(u), Box::new(resources::ScriptFetch(cell.clone())));
                        resources::ScriptSlot::Pending(src, cell)
                    }
                    _ => resources::ScriptSlot::Ready(Err(format!("External script not loaded: {src}")), None),
                },
            };
            self.script_queue.push_back((node, slot));
        }
        self.script = Some(host);
        self.pump_scripts();
    }

    /// Run queued scripts from the front while they are ready; fire load events at the end.
    #[cfg(feature = "js")]
    fn pump_scripts(&mut self) {
        // Module sources and inserted scripts arrive through the script network queue, so drain it
        // and re-check the document queue until neither makes progress.
        for _ in 0..64 {
            let progressed = self.run_ready_document_scripts();
            let net = self.pump_script_net();
            if !progressed && !net {
                break;
            }
        }
        self.maybe_fire_load_events();
        self.after_script();
    }

    /// `DOMContentLoaded` + `load`, once, after the last document script has run.
    #[cfg(feature = "js")]
    fn maybe_fire_load_events(&mut self) {
        if let Some(host) = self.script.as_mut() {
            if self.script_queue.is_empty() && !self.load_events_fired {
                self.load_events_fired = true;
                host.fire_load_events();
            }
        }
    }

    /// Run document scripts from the front of the queue while they are ready. Returns whether any ran.
    #[cfg(feature = "js")]
    fn run_ready_document_scripts(&mut self) -> bool {
        let Some(host) = self.script.as_mut() else { return false };
        let mut ran = false;
        while let Some((node, front)) = self.script_queue.front() {
            let node = *node;
            if let resources::ScriptSlot::Module(handle) = front {
                let handle = *handle;
                match host.document_module_status(handle) {
                    tangent_js::GraphStatus::Pending => break, // still downloading its imports
                    tangent_js::GraphStatus::Ready => host.run_document_module(handle),
                    tangent_js::GraphStatus::Failed(e) => self.console.push(("error".to_owned(), e)),
                }
                self.script_queue.pop_front();
                ran = true;
                continue;
            }
            let Some((result, url)) = front.take_ready() else { break }; // still downloading
            self.script_queue.pop_front();
            ran = true;
            if result.is_ok() { host.set_current_script(Some(node)); }
            match (result, url) {
                (Ok(src), None) => { let _ = host.eval(&src); }
                (Ok(src), Some(url)) => { let _ = host.eval_external(&src, &url); }
                (Err(why), _) => self.console.push(("warn".to_owned(), why)),
            }
            host.set_current_script(None);
        }
        ran
    }

    /// Document `<title>` text, if any.
    pub fn title(&self) -> Option<String> {
        let doc = self.doc.borrow();
        let doc: &BaseDocument = &doc;
        let title_id = doc.query_selector("title").ok().flatten()?;
        let text = doc.get_node(title_id)?.text_content();
        let t = text.trim();
        (!t.is_empty()).then(|| t.to_owned())
    }

    /// Rasterise into `out` (RGBA8, premultiplied, rows of `stride` bytes) if anything changed
    /// since the last frame. Returns `None` — doing no work — otherwise.
    ///
    /// `stride` may exceed `width * 4` (Android `ANativeWindow_Buffer.stride` padding).
    pub fn render(&mut self, out: &mut [u8], stride: usize) -> Option<FrameStats> {
        let ViewportSize { width, height, .. } = self.viewport;
        let row = width as usize * 4;
        assert!(stride >= row, "stride {stride} < row bytes {row}");
        assert!(out.len() >= stride * (height as usize - 1) + row, "output buffer too small");
        let stats = self.update_frame()?;
        if stride == row {
            out[..row * height as usize].copy_from_slice(&self.frame);
        } else {
            for (y, src) in self.frame.chunks_exact(row).enumerate() {
                out[y * stride..y * stride + row].copy_from_slice(src);
            }
        }
        Some(stats)
    }

    /// Like [`render`](Self::render) but hands each tightly-packed RGBA row of the retained frame
    /// to `sink(y, row)`. Used by platform bindings whose destination memory cannot soundly be
    /// viewed as `&mut [u8]` (e.g. a locked `ANativeWindow` buffer, which Rust must treat as
    /// possibly uninitialised).
    pub fn render_rows(&mut self, mut sink: impl FnMut(usize, &[u8])) -> Option<FrameStats> {
        let stats = self.update_frame()?;
        let row = self.viewport.width as usize * 4;
        for (y, r) in self.frame.chunks_exact(row).enumerate() {
            sink(y, r);
        }
        Some(stats)
    }

    /// Force the next frame to repaint everything (e.g. the host handed us a fresh, empty buffer).
    pub fn invalidate(&mut self) {
        self.damage |= Damage::PAINT;
    }

    /// Release rasteriser caches and the retained frame (Android `onTrimMemory`). The DOM,
    /// styles and layout are kept. The next frame is a full repaint.
    pub fn trim_memory(&mut self) {
        self.frame = Vec::new();
        self.strip_renderer = None;
        self.renderer.reset();
        self.damage |= Damage::PAINT;
    }

    /// Convenience for tests/benchmarks: force a full repaint into a fresh tightly-packed buffer.
    pub fn render_to_vec(&mut self) -> Vec<u8> {
        self.damage |= Damage::PAINT;
        let mut buf = vec![0u8; self.viewport.width as usize * self.viewport.height as usize * 4];
        let stride = self.viewport.width as usize * 4;
        self.render(&mut buf, stride);
        buf
    }

    /// Bring `self.frame` up to date with the document. `None` when nothing was damaged.
    fn update_frame(&mut self) -> Option<FrameStats> {
        // Scroll observers (IntersectionObserver lazy loading, `scroll` listeners): once per frame.
        #[cfg(feature = "js")]
        if std::mem::take(&mut self.viewport_moved) {
            if let Some(host) = self.script.as_mut() {
                host.viewport_changed();
            }
            self.after_script();
        }
        if self.damage.is_empty() {
            return None;
        }
        let t0 = Instant::now();
        let resolved = self.ensure_resolved();
        let t1 = Instant::now();
        let kind = if !self.damage.intersects(Damage::PAINT) {
            self.scroll_frame().unwrap_or_else(|| self.full_frame())
        } else {
            self.full_frame()
        };
        let t2 = Instant::now();
        self.damage = Damage::empty();
        Some(FrameStats {
            resolve_us: if resolved { (t1 - t0).as_micros() as u64 } else { 0 },
            paint_us: (t2 - t1).as_micros() as u64,
            kind,
        })
    }

    fn full_frame(&mut self) -> FrameKind {
        let ViewportSize { width, height, scale } = self.viewport;
        self.frame.resize(width as usize * height as usize * 4, 0);
        paint_rows(&mut self.renderer, &mut self.doc.borrow_mut(), scale, width, height, &mut self.frame);
        self.frame_scroll_px = self.scroll_px();
        FrameKind::Full
    }

    /// Shift the retained frame by the scroll delta and paint only the exposed strip. `None`
    /// when that would not be pixel-exact (fixed/sticky content, horizontal scroll, no frame).
    fn scroll_frame(&mut self) -> Option<FrameKind> {
        let ViewportSize { width, height, scale } = self.viewport;
        let row = width as usize * 4;
        let h = height as i64;
        if !self.scroll_invariant || self.frame.len() != row * height as usize {
            return None;
        }
        let (cx, cy) = self.scroll_px();
        let (fx, fy) = self.frame_scroll_px;
        let dy = cy - fy;
        if cx != fx || dy.abs() >= h {
            return None;
        }
        let n = dy.unsigned_abs() as usize;
        if n == 0 {
            return Some(FrameKind::ScrollShift { repainted_rows: 0 });
        }
        // Content moved up by dy (scrolling down): keep rows [dy, h) at the top, repaint the
        // bottom strip — and the mirror image when scrolling up.
        let top = if dy > 0 {
            self.frame.copy_within(n * row.., 0);
            height as usize - n
        } else {
            self.frame.copy_within(..(height as usize - n) * row, n * row);
            0
        };
        // Paint the strip as a viewport of height n whose scroll origin is `top` px further down.
        let mut doc = self.doc.borrow_mut();
        let saved = doc.viewport_scroll();
        doc.set_viewport_scroll(blitz_dom::Point { x: saved.x, y: saved.y + top as f64 / scale as f64 });
        let strip = self.strip_renderer.get_or_insert_with(|| new_renderer(width, n as u32));
        strip.resize(width, n as u32);
        paint_rows(strip, &mut doc, scale, width, n as u32, &mut self.frame[top * row..(top + n) * row]);
        doc.set_viewport_scroll(saved);
        drop(doc);
        self.frame_scroll_px = (cx, cy);
        Some(FrameKind::ScrollShift { repainted_rows: n as u32 })
    }

    /// Run style + layout if damage requires it. Returns true if it ran.
    fn ensure_resolved(&mut self) -> bool {
        if self.damage.intersects(Damage::STYLE | Damage::LAYOUT) {
            // Resources delivered during a pass (a stylesheet, then the images it references)
            // need another pass. Bounded: each round can only follow one more level of references.
            for _ in 0..4 {
                let before = self.loads_completed();
                self.doc.borrow_mut().resolve(0.0);
                if self.loads_completed() == before {
                    break;
                }
            }
            // Container queries are answered from the previous layout: when a container's size
            // changed, its subtree is restyled and laid out again. Bounded; usually one extra pass,
            // and only on pages that use @container.
            for _ in 0..3 {
                let mut doc = self.doc.borrow_mut();
                if !doc.invalidate_stale_container_queries() {
                    break;
                }
                doc.resolve(0.0);
            }
            self.drain_load_errors();
            self.damage.remove(Damage::STYLE | Damage::LAYOUT);
            self.damage |= Damage::PAINT;
            self.scroll_invariant = !has_viewport_anchored_content(&self.doc.borrow());
            true
        } else {
            false
        }
    }
}

/// Paint the current viewport (`width` x `height` physical px at the document's scroll origin)
/// into `out`, starting from an empty scene.
fn paint_rows(
    renderer: &mut VelloCpuImageRenderer,
    doc: &mut BaseDocument,
    scale: f32,
    width: u32,
    height: u32,
    out: &mut [u8],
) {
    renderer.render(
        |scene| {
            // vello_cpu keeps recorded commands until reset: without this every frame would also
            // re-rasterise all previous frames' commands (cost and memory grew per frame).
            scene.reset();
            // The CSS canvas defaults to white when the root sets no background. Painting it also
            // keeps every pixel opaque, which the opaque SurfaceView layer requires.
            let canvas = kurbo::Rect::new(0.0, 0.0, width as f64, height as f64);
            scene.fill(
                peniko::Fill::NonZero,
                kurbo::Affine::IDENTITY,
                peniko::Color::WHITE,
                None,
                &canvas,
                anyrender::AntiAliasing::default(),
            );
            blitz_paint::paint_scene(scene, doc, scale as f64, width, height, 0, 0)
        },
        out,
    );
}

/// Whether any box is positioned relative to the viewport rather than the document, so a scroll
/// is not a rigid translation of the previous frame.
fn has_viewport_anchored_content(doc: &BaseDocument) -> bool {
    use style::computed_values::background_attachment::single_value::T as Attachment;
    use style::computed_values::position::T as Position;
    doc.tree().iter().any(|(_, node)| {
        node.primary_styles().is_some_and(|s| {
            matches!(s.get_box().position, Position::Fixed | Position::Sticky)
                || s.get_background().background_attachment.0.iter().any(|a| *a == Attachment::Fixed)
        })
    })
}

/// CPU rasteriser. Glyph caching stays OFF: measured 4-6x slower full paints and ~3.6x peak RSS
/// on the fixtures (BENCHMARKS.md, 2026-11-28).
fn new_renderer(width: u32, height: u32) -> VelloCpuImageRenderer {
    VelloCpuImageRenderer::new(width, height)
}

fn blitz_viewport(v: ViewportSize) -> Viewport {
    Viewport::new(v.width, v.height, v.scale, ColorScheme::Light)
}
