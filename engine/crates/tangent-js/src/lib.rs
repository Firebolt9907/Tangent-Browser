//! JavaScript for the Tangent engine: V8 (via the `v8` crate) bound to Blitz's DOM.
//!
//! Architecture (see `engine/DECISIONS.md` D3):
//! - **One V8 isolate per engine thread** (thread-local), one *context* per page. Contexts are far
//!   cheaper than isolates, which matters for per-tab memory.
//! - The web-facing DOM API (`Node`/`Element`/`Document`, wrapper identity, events, timers) lives in
//!   a JavaScript prelude (`prelude.js`) on top of a small set of **native primitives keyed by node
//!   id** implemented here against Blitz's `DocumentMutator`. The prelude captures the primitives
//!   in a closure and removes them from the global object, so page script cannot call them.
//! - **No polling.** Timers are kept by the prelude; the host asks [`ScriptHost::next_timer_ms`]
//!   and schedules one wakeup, then calls [`ScriptHost::run_timers`].
//! - **Watchdog.** A long-running script is terminated after [`SCRIPT_TIMEOUT`] by a helper thread
//!   that sleeps on a condition variable (no periodic wakeups while idle).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, Once};
use std::time::{Duration, Instant};

use blitz_dom::{local_name, ns, BaseDocument, LocalName, NodeData, NodeId, QualName};
use blitz_html::HtmlDocument;

pub use v8;

mod frames;
mod net;
pub use frames::FrameFactory;
pub use net::{is_forbidden_request_header, GraphStatus, NetRequest, NetResponse};
use net::{ModRoot, ModState, NetKind, RootKind};

/// Maximum time a single script task may run before it is terminated.
pub const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);

/// The DOM prelude with the web platform APIs (`web.js`) spliced in at `/*@WEB_APIS@*/`.
static PRELUDE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    include_str!("prelude.js").replacen("/*@WEB_APIS@*/", include_str!("web.js"), 1)
});

/// A `<script>` element, classified.
#[derive(Debug, Clone, PartialEq)]
pub enum DocScript {
    Inline(String),
    /// Absolute URL of a classic external script.
    External(String),
    /// `<script type=module>`: external (absolute URL) or inline source.
    Module { url: Option<String>, source: Option<String> },
    /// Not executed, with the reason (reported to the console, never skipped silently).
    Unsupported(String),
}

/// A console message produced by page script (or an uncaught exception).
#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleMessage {
    pub level: &'static str,
    pub text: String,
}

/// Per-page state reachable from native callbacks through the context slot.
struct State {
    doc: Rc<RefCell<HtmlDocument>>,
    /// Set by every DOM-mutating primitive; the engine turns it into style/layout damage.
    mutated: Cell<bool>,
    console: RefCell<Vec<ConsoleMessage>>,
    start: Instant,
    url: String,
    /// Requests made by script, waiting for the embedder ([`ScriptHost::take_net_requests`]).
    net: RefCell<net::Net>,
    /// ES module map and pending module roots.
    modules: RefCell<net::Modules>,
    /// Events for the embedder (URL changes, cookie writes, storage writes, WebSocket ops).
    host_events: RefCell<Vec<(String, String)>>,
    /// `document.cookie` view (non-HttpOnly cookies for this document), kept by the browser.
    cookies: RefCell<String>,
    /// Initial `localStorage` contents for this origin (JSON object), from the embedder.
    local_storage: RefCell<String>,
    /// `<iframe>` element id -> the frame's V8 context (for `contentWindow`).
    frame_contexts: RefCell<std::collections::HashMap<u64, v8::Global<v8::Context>>>,
    /// Frame pipelines: external script bodies by request id.
    doc_script_results: RefCell<std::collections::HashMap<u32, Result<String, String>>>,
    /// Promise rejections without a handler, reported after the microtask checkpoint unless a
    /// handler is attached by then (identity hash, message).
    rejections: RefCell<Vec<(i32, String)>>,
}

thread_local! {
    static ISOLATE: RefCell<Option<v8::OwnedIsolate>> = const { RefCell::new(None) };
    static WATCHDOG: Watchdog = Watchdog::spawn();
}

fn init_v8() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // Single-threaded platform + flag: no V8 worker threads (concurrent GC/compilation) waking
        // extra cores. The flag is required with this platform — without it the heap posts tasks to
        // non-existent workers (crashed on isolate teardown). Revisit with on-device energy data.
        v8::V8::set_flags_from_string("--single-threaded");
        let platform = v8::new_single_threaded_default_platform(false).make_shared();
        v8::V8::initialize_platform(platform);
        v8::V8::initialize();
    });
}

fn with_isolate<R>(f: impl FnOnce(&mut v8::OwnedIsolate) -> R) -> R {
    init_v8();
    ISOLATE.with_borrow_mut(|slot| {
        let iso = slot.get_or_insert_with(|| {
            let mut iso = v8::Isolate::new(v8::CreateParams::default());
            // Microtasks (promise reactions, queueMicrotask) run at the end of every task we
            // enter (ScriptHost::enter), as HTML's event loop specifies.
            iso.set_microtasks_policy(v8::MicrotasksPolicy::Explicit);
            iso.set_host_import_module_dynamically_callback(dynamic_import_cb);
            iso.set_host_initialize_import_meta_object_callback(import_meta_cb);
            iso.set_promise_reject_callback(promise_reject_cb);
            iso
        });
        f(iso)
    })
}

/// JavaScript runtime for one page.
pub struct ScriptHost {
    context: v8::Global<v8::Context>,
    /// Object returned by the prelude: host entry points (dispatch, timers, lifecycle).
    hooks: v8::Global<v8::Object>,
    state: Rc<State>,
    /// Re-entrancy guard for [`settle_modules`](Self::settle_modules).
    settling: Cell<bool>,
    /// Child `<iframe>` documents (each with its own host).
    frames: Vec<frames::ChildFrame>,
    /// Builds frame documents; frames are not loaded without one.
    frame_factory: Option<FrameFactory>,
    /// This host's own document-script pipeline (frame documents; the engine drives the root's).
    pipeline: Option<frames::DocPipeline>,
    /// Request id -> the iframe whose (descendant) host made it.
    routes: std::collections::HashMap<u32, NodeId>,
    depth: usize,
    /// V8 security token (the document's origin).
    token: String,
}

impl ScriptHost {
    /// Create a context for `doc` and install the DOM prelude. `url` is exposed as `location.href`.
    pub fn new(doc: Rc<RefCell<HtmlDocument>>, url: &str) -> Self {
        let state = Rc::new(State {
            doc,
            mutated: Cell::new(false),
            console: RefCell::new(Vec::new()),
            start: Instant::now(),
            url: url.to_owned(),
            net: RefCell::new(net::Net::default()),
            modules: RefCell::new(net::Modules::default()),
            host_events: RefCell::new(Vec::new()),
            cookies: RefCell::new(String::new()),
            local_storage: RefCell::new(String::new()),
            frame_contexts: RefCell::new(Default::default()),
            doc_script_results: RefCell::new(Default::default()),
            rejections: RefCell::new(Vec::new()),
        });
        // Same-origin documents share a security token so frames are scriptable from their parent.
        let token = frames::origin_of(url).unwrap_or_else(|| format!("opaque:{:p}", Rc::as_ptr(&state)));
        with_isolate(|isolate| {
            v8::scope!(let hs, isolate);
            let context = v8::Context::new(hs, Default::default());
            context.set_slot(state.clone());
            // Internalized: V8 compares tokens by identity, so equal origins must be one string.
            let tok = v8::String::new_from_utf8(hs, token.as_bytes(), v8::NewStringType::Internalized).unwrap();
            context.set_security_token(tok.into());
            let scope = &mut v8::ContextScope::new(hs, context);
            let natives = build_natives(scope);
            let src = v8::String::new(scope, &PRELUDE).unwrap();
            let script = v8::Script::compile(scope, src, None).expect("prelude compiles");
            let factory = script.run(scope).expect("prelude evaluates");
            let factory = v8::Local::<v8::Function>::try_from(factory).expect("prelude returns a function");
            let global = context.global(scope);
            let hooks = factory
                .call(scope, global.into(), &[natives.into()])
                .expect("prelude installs");
            let hooks = v8::Local::<v8::Object>::try_from(hooks).unwrap();
            Self {
                context: v8::Global::new(scope, context),
                hooks: v8::Global::new(scope, hooks),
                state,
                settling: Cell::new(false),
                frames: Vec::new(),
                frame_factory: None,
                pipeline: None,
                routes: Default::default(),
                depth: 0,
                token,
            }
        })
    }

/// Run the document's scripts: inline ones only (external scripts need a loader — the engine's
    /// `Page` drives [`document_scripts`](Self::document_scripts) itself), then fire
    /// `DOMContentLoaded` and `load`.
    pub fn run_document_scripts(&mut self) {
        for (node, s) in self.document_scripts() {
            match s {
                DocScript::Inline(text) => {
                    self.set_current_script(Some(node));
                    let _ = self.eval(&text);
                    self.set_current_script(None);
                }
                DocScript::External(src) => self.report("warn", format!("External script not loaded: {src}")),
                DocScript::Module { .. } => self.report("warn", "Module script not loaded (no loader)".into()),
                DocScript::Unsupported(why) => self.report("warn", why),
            }
        }
        self.fire_load_events();
    }

    /// The document's `<script>` elements in tree order with their element ids, classified. Data
    /// blocks (`application/json`, templates, …) are not scripts and are omitted.
    pub fn document_scripts(&self) -> Vec<(NodeId, DocScript)> {
        let doc = self.state.doc.borrow();
        let base: &BaseDocument = &doc;
        let Ok(ids) = base.query_selector_all("script") else { return vec![] };
        ids.iter()
            .filter_map(|&id| {
                let node = base.get_node(id)?;
                let el = node.element_data()?;
                let ty = el.attr(local_name!("type")).unwrap_or("").trim().to_ascii_lowercase();
                let src = el.attr(local_name!("src")).map(str::to_owned);
                if !(ty.is_empty() || ty.contains("javascript") || ty == "module") {
                    return None;
                }
                if ty == "module" {
                    return Some((id, match src {
                        Some(src) => DocScript::Module {
                            url: Some(base.base_url().join(&src).map(|u| u.to_string()).unwrap_or(src)),
                            source: None,
                        },
                        None => DocScript::Module { url: None, source: Some(node.text_content()) },
                    }));
                }
                // A module-capable browser must skip `nomodule` fallbacks (often legacy bundles).
                if el.attr(local_name!("nomodule")).is_some() {
                    return None;
                }
                Some((id, match src {
                    Some(src) => DocScript::External(base.base_url().join(&src).map(|u| u.to_string()).unwrap_or(src)),
                    None => DocScript::Inline(node.text_content()),
                }))
            })
            .collect()
    }

    /// Evaluate a script fetched from `url` (named in error messages).
    pub fn eval_external(&mut self, source: &str, url: &str) -> Result<String, String> {
        self.eval_with_name(source, Some(url)).map_err(|e| {
            let msg = format!("{e} [{url}]");
            if let Some(last) = self.state.console.borrow_mut().last_mut() {
                last.text = msg.clone();
            }
            msg
        })
    }

    /// Set `document.currentScript` (the `<script>` element now executing; `None` between
    /// scripts). Bundlers such as webpack derive their asset base URL from it ("Automatic
    /// publicPath is not supported in this browser" without it — seen on cnn.com).
    pub fn set_current_script(&mut self, node: Option<NodeId>) {
        self.call_hook("setCurrentScript", |s| vec![v8::Number::new(s, node.map_or(-1.0, id_js)).into()]);
    }

    /// The viewport scrolled (or resized): re-evaluate intersection/resize observers and fire
    /// `scroll`. Cheap when the page registered none.
    pub fn viewport_changed(&mut self) {
        self.call_hook("viewportChanged", |_| vec![]);
    }

    /// Fire `DOMContentLoaded` then `load` (after all scripts have run).
    pub fn fire_load_events(&mut self) {
        self.call_hook("lifecycle", |s| vec![v8::String::new(s, "DOMContentLoaded").unwrap().into()]);
        self.call_hook("lifecycle", |s| vec![v8::String::new(s, "load").unwrap().into()]);
    }

    /// Evaluate `source` as a classic script. Returns the completion value as a string, or the
    /// exception message (which is also logged to the console).
    pub fn eval(&mut self, source: &str) -> Result<String, String> {
        self.eval_with_name(source, None)
    }

    /// Evaluate a classic script; `name` (its URL) is the base for `import()` inside it.
    fn eval_with_name(&mut self, source: &str, name: Option<&str>) -> Result<String, String> {
        let state = self.state.clone();
        let r = self.enter(|scope| {
            v8::tc_scope!(let tc, scope);
            let Some(code) = v8::String::new(tc, source) else { return Err("source too large".into()) };
            let origin = name.and_then(|n| v8::String::new(tc, n)).map(|n| {
                v8::ScriptOrigin::new(tc, n.into(), 0, 0, false, 0, None, false, false, false, None)
            });
            let result = v8::Script::compile(tc, code, origin.as_ref()).and_then(|s| s.run(tc));
            match result {
                Some(v) => Ok(v.to_rust_string_lossy(tc)),
                None => {
                    let msg = exception_text(tc);
                    state.console.borrow_mut().push(ConsoleMessage { level: "error", text: msg.clone() });
                    Err(msg)
                }
            }
        });
        self.settle_modules();
        r
    }

    // ---- embedder channel ---------------------------------------------------------------------

    /// Set the `document.cookie` view and the initial `localStorage` (JSON object) before any
    /// script runs. Both are owned by the embedder (the trusted browser process).
    pub fn set_page_context(&self, cookies: &str, local_storage_json: &str) {
        *self.state.cookies.borrow_mut() = cookies.to_owned();
        *self.state.local_storage.borrow_mut() = local_storage_json.to_owned();
    }

    /// Events for the embedder since the last call: `(kind, data)`, e.g. `("url", href)` after
    /// `history.pushState`, `("cookie", "a=b; Path=/")`, `("storage", json)`, WebSocket ops.
    pub fn take_host_events(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.state.host_events.borrow_mut())
    }

    /// A message from the embedder: `("cookies", view)` refreshes `document.cookie`; other kinds
    /// (WebSocket events, ...) go to the prelude's `hostMessage` hook.
    pub fn host_message(&mut self, kind: &str, data: &str) {
        if kind == "cookies" {
            *self.state.cookies.borrow_mut() = data.to_owned();
            return;
        }
        self.call_hook("hostMessage", |s| vec![v8::String::new(s, kind).unwrap().into(), v8::String::new(s, data).unwrap().into()]);
    }

    // ---- networking (performed by the embedder) -------------------------------------------

    /// Requests page script has made since the last call. The embedder performs each one and
    /// answers with [`complete_net`](Self::complete_net) (in any order, possibly much later).
    pub fn take_net_requests(&mut self) -> Vec<NetRequest> {
        let mut out = std::mem::take(&mut self.state.net.borrow_mut().queue);
        for f in &mut self.frames {
            for r in f.host.take_net_requests() {
                self.routes.insert(r.id, f.iframe);
                out.push(r);
            }
        }
        out
    }

    /// Deliver a body-only result for request `id` (loaders without response metadata): success
    /// is a 200; an error carrying "HTTP nnn" is that status with an empty body.
    pub fn complete_net(&mut self, id: u32, result: Result<Vec<u8>, String>) {
        let result = match result {
            Ok(body) => Ok(NetResponse { status: 200, body, ..Default::default() }),
            Err(e) => match net::http_status_of(&e) {
                Some(status) => Ok(NetResponse { status, ..Default::default() }),
                None => Err(e),
            },
        };
        self.complete_net_response(id, result);
    }

    /// Deliver the response (status, headers, body) or the network failure for request `id`.
    pub fn complete_net_response(&mut self, id: u32, result: Result<NetResponse, String>) {
        if let Some(iframe) = self.routes.remove(&id) {
            if let Some(i) = self.frames.iter().position(|f| f.iframe == iframe) {
                self.frames[i].host.complete_net_response(id, result);
                self.after_frame_activity(i);
            }
            return;
        }
        let Some(kind) = self.state.net.borrow_mut().kinds.remove(&id) else { return };
        // Scripts and modules only run from successful responses.
        let as_body = |r: &Result<NetResponse, String>| -> Result<Vec<u8>, String> {
            match r {
                Ok(resp) if (200..300).contains(&resp.status) => Ok(resp.body.clone()),
                Ok(resp) => Err(format!("HTTP {}", resp.status)),
                Err(e) => Err(e.clone()),
            }
        };
        match kind {
            NetKind::Fetch => {
                // An HTTP error status is a response (fetch resolves with !ok); only a network
                // failure (or a CORS refusal, reported by the embedder as one) rejects.
                let (ok, resp, err) = match result {
                    Ok(r) => (true, r, String::new()),
                    Err(e) => (false, NetResponse::default(), e),
                };
                self.call_hook("netDone", |s| {
                    let body: v8::Local<v8::Value> = if ok {
                        let store = v8::ArrayBuffer::new_backing_store_from_vec(resp.body).make_shared();
                        v8::ArrayBuffer::with_backing_store(s, &store).into()
                    } else {
                        v8::null(s).into()
                    };
                    let headers: Vec<v8::Local<v8::Value>> = resp
                        .headers
                        .iter()
                        .flat_map(|(k, v)| [k.as_str(), v.as_str()])
                        .map(|t| v8::String::new(s, t).unwrap().into())
                        .collect();
                    vec![
                        v8::Number::new(s, id as f64).into(),
                        v8::Boolean::new(s, ok).into(),
                        v8::Number::new(s, resp.status as f64).into(),
                        body,
                        v8::String::new(s, &err).unwrap().into(),
                        v8::Array::new_with_elements(s, &headers).into(),
                        v8::String::new(s, &resp.url).unwrap().into(),
                    ]
                });
            }
            NetKind::ClassicScript(node, url) => {
                let ok = match as_body(&result) {
                    Ok(bytes) => {
                        let src = String::from_utf8_lossy(&bytes).into_owned();
                        self.set_current_script(Some(node));
                        let _ = self.eval_external(&src, &url);
                        self.set_current_script(None);
                        true
                    }
                    Err(e) => {
                        self.report("warn", format!("Failed to load script {url}: {e}"));
                        false
                    }
                };
                self.script_done(node, ok);
            }
            NetKind::Frame(iframe, url) => {
                let final_url = match &result { Ok(r) if !r.url.is_empty() => r.url.clone(), _ => url.clone() };
                match as_body(&result) {
                    Ok(bytes) => self.attach_frame(iframe, &String::from_utf8_lossy(&bytes), &final_url, None),
                    Err(e) => {
                        self.report("warn", format!("Failed to load frame {url}: {e}"));
                        let token = self.token.clone();
                        self.attach_frame(iframe, "", "about:blank", Some(token));
                    }
                }
            }
            NetKind::DocScript => {
                let r = as_body(&result).map(|b| String::from_utf8_lossy(&b).into_owned());
                self.state.doc_script_results.borrow_mut().insert(id, r);
                self.pump_pipeline();
            }
            NetKind::Module(url) => {
                match as_body(&result) {
                    Ok(bytes) => {
                        let src = String::from_utf8_lossy(&bytes).into_owned();
                        let state = self.state.clone();
                        self.enter(|scope| compile_module(scope, &state, &url, &src));
                    }
                    Err(e) => {
                        self.state.modules.borrow_mut().map.insert(url.clone(), ModState::Failed(format!("Failed to load module {url}: {e}")));
                    }
                }
                self.settle_modules();
            }
        }
    }

    // ---- ES modules ------------------------------------------------------------------------

    /// Start loading a `<script type=module>` from the document (external `url`, or inline
    /// `source`). Returns a handle for [`document_module_status`](Self::document_module_status) /
    /// [`run_document_module`](Self::run_document_module): the engine runs document modules in
    /// document order, deferred, like the HTML spec.
    pub fn add_document_module(&mut self, url: Option<&str>, source: Option<&str>) -> usize {
        let key = self.module_key(url);
        match source {
            Some(src) => {
                let state = self.state.clone();
                let src = src.to_owned();
                let k = key.clone();
                self.enter(|scope| compile_module(scope, &state, &k, &src));
            }
            None => request_module(&self.state, &key),
        }
        let mut m = self.state.modules.borrow_mut();
        m.roots.push(ModRoot { url: key, kind: RootKind::Document, done: false });
        m.roots.len() - 1
    }

    /// Whether a document module's graph has loaded.
    pub fn document_module_status(&self, handle: usize) -> GraphStatus {
        let m = self.state.modules.borrow();
        match m.roots.get(handle) {
            Some(r) => m.graph_status(&r.url),
            None => GraphStatus::Failed("unknown module".into()),
        }
    }

    /// Instantiate and evaluate a document module whose graph is ready.
    pub fn run_document_module(&mut self, handle: usize) {
        let url = {
            let mut m = self.state.modules.borrow_mut();
            let Some(r) = m.roots.get_mut(handle) else { return };
            if r.done { return; }
            r.done = true;
            r.url.clone()
        };
        let state = self.state.clone();
        let hooks = self.hooks.clone();
        self.enter(|scope| {
            if let Err(e) = run_module(scope, &url, &hooks) {
                state.console.borrow_mut().push(ConsoleMessage { level: "error", text: e });
            }
        });
        self.settle_modules();
    }

    /// Key for a module: its absolute URL, or a unique URL for an inline module.
    fn module_key(&self, url: Option<&str>) -> String {
        match url {
            Some(u) => u.to_owned(),
            None => {
                let mut m = self.state.modules.borrow_mut();
                m.inline_seq += 1;
                let base = self.state.doc.borrow().base_url().to_string();
                format!("{}#tangent-inline-module-{}", base.split('#').next().unwrap_or(""), m.inline_seq)
            }
        }
    }

    /// Run inserted module scripts and settle `import()` promises whose graphs are complete.
    fn settle_modules(&mut self) {
        if self.settling.replace(true) {
            return;
        }
        for _ in 0..64 {
            let next = {
                let m = self.state.modules.borrow();
                m.roots.iter().enumerate().find_map(|(i, r)| {
                    if r.done || matches!(r.kind, RootKind::Document) {
                        return None;
                    }
                    match m.graph_status(&r.url) {
                        GraphStatus::Pending => None,
                        s => Some((i, s)),
                    }
                })
            };
            let Some((i, status)) = next else { break };
            let (url, kind) = {
                let mut m = self.state.modules.borrow_mut();
                let r = &mut m.roots[i];
                r.done = true;
                (r.url.clone(), std::mem::replace(&mut r.kind, RootKind::Document))
            };
            let state = self.state.clone();
            let hooks = self.hooks.clone();
            let ok = self.enter(|scope| {
                let result = match &status {
                    GraphStatus::Failed(e) => Err(e.clone()),
                    _ => run_module(scope, &url, &hooks),
                };
                match (&kind, result) {
                    (RootKind::Dynamic(resolver), Ok((module, evaluation))) => {
                        let resolver = v8::Local::new(scope, resolver);
                        let ns = module.get_module_namespace();
                        // Resolve after evaluation finishes (top-level await): chain on its promise.
                        let value = chain_namespace(scope, &hooks, evaluation, ns);
                        resolver.resolve(scope, value);
                        true
                    }
                    (RootKind::Dynamic(resolver), Err(e)) => {
                        let resolver = v8::Local::new(scope, resolver);
                        let msg = v8::String::new(scope, &e).unwrap();
                        let exc = v8::Exception::type_error(scope, msg);
                        resolver.reject(scope, exc);
                        false
                    }
                    (_, Ok(_)) => true,
                    (_, Err(e)) => {
                        state.console.borrow_mut().push(ConsoleMessage { level: "error", text: e });
                        false
                    }
                }
            });
            if let RootKind::Element(node) = kind {
                self.script_done(node, ok);
            }
        }
        self.settling.set(false);
    }

    /// Fire `load` (or `error`) at a script element inserted by page script.
    fn script_done(&mut self, node: NodeId, ok: bool) {
        self.call_hook("scriptDone", |s| {
            vec![v8::Number::new(s, id_js(node)).into(), v8::Boolean::new(s, ok).into()]
        });
    }

    /// Dispatch a bubbling, cancelable `click` at `node`. Returns true if a listener called
    /// `preventDefault()` (the host must then skip the default action, e.g. link navigation).
    pub fn dispatch_click(&mut self, node: NodeId) -> bool {
        self.call_hook("dispatch", |s| {
            vec![v8::Number::new(s, id_js(node)).into(), v8::String::new(s, "click").unwrap().into()]
        })
        .is_some_and(|v| v)
    }

    /// Milliseconds until the earliest pending timer is due, or `None` when there are no timers.
    pub fn next_timer_ms(&mut self) -> Option<f64> {
        let mut min: Option<f64> = None;
        for f in &mut self.frames {
            if let Some(t) = f.host.next_timer_ms() {
                min = Some(min.map_or(t, |m: f64| m.min(t)));
            }
        }
        let own = self.own_next_timer_ms();
        match (own, min) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn own_next_timer_ms(&mut self) -> Option<f64> {
        let hooks = self.hooks.clone();
        self.enter(|scope| {
            let hooks = v8::Local::new(scope, &hooks);
            let f = get_fn(scope, hooks, "nextTimer")?;
            let recv = v8::undefined(scope).into();
            let v = f.call(scope, recv, &[])?;
            let ms = v.number_value(scope)?;
            (ms >= 0.0).then_some(ms)
        })
    }

    /// Run every timer that is due now.
    pub fn run_timers(&mut self) {
        self.call_hook("runTimers", |_| vec![]);
        for i in 0..self.frames.len() {
            self.frames[i].host.run_timers();
            self.after_frame_activity(i);
        }
    }

    /// True (once) if script changed the DOM (this document or a frame's) since the last call.
    pub fn take_mutated(&self) -> bool {
        let mut any = self.state.mutated.replace(false);
        for f in &self.frames {
            any |= f.host.take_mutated();
        }
        any
    }

    pub fn take_console(&self) -> Vec<ConsoleMessage> {
        let mut out = std::mem::take(&mut *self.state.console.borrow_mut());
        for f in &self.frames {
            out.extend(f.host.take_console());
        }
        out
    }

    // ---- frames ------------------------------------------------------------------------------

    /// Enable `<iframe>` loading: frames' documents are built by `factory` (the engine's net
    /// provider and settings). The document must have been created with
    /// `DocumentConfig::external_iframe_loading`.
    pub fn set_frame_factory(&mut self, factory: FrameFactory) {
        self.frame_factory = Some(factory);
    }

    /// Start loading iframes the document (or script) added since the last call, in this
    /// document and in its frames. Call after script runs and after parsing.
    pub fn pump_frames(&mut self) {
        if self.frame_factory.is_none() {
            return;
        }
        let pending = std::mem::take(&mut self.state.doc.borrow_mut().pending_iframe_loads);
        for iframe in pending {
            self.start_frame_load(iframe);
        }
        for i in 0..self.frames.len() {
            self.frames[i].host.pump_frames();
        }
    }

    fn start_frame_load(&mut self, iframe: NodeId) {
        if self.depth + 1 >= frames::MAX_FRAME_DEPTH {
            self.report("warn", "Not loading iframe: nesting too deep".into());
            return;
        }
        let (srcdoc, src, base) = {
            let doc = self.state.doc.borrow();
            let Some(el) = doc.get_node(iframe).and_then(|n| n.element_data()) else { return };
            (
                el.attr(local_name!("srcdoc")).map(str::to_owned),
                el.attr(local_name!("src")).map(str::to_owned),
                doc.base_url().clone(),
            )
        };
        let parent_token = self.token.clone();
        if let Some(html) = srcdoc {
            return self.attach_frame(iframe, &html, base.as_str(), Some(parent_token));
        }
        match src.filter(|s| !s.trim().is_empty()).and_then(|s| base.join(s.trim()).ok()) {
            Some(url) if url.scheme() == "about" => self.attach_frame(iframe, "", "about:blank", Some(parent_token)),
            Some(url) => {
                let u = url.to_string();
                self.state.net.borrow_mut().request("GET", &u, NetKind::Frame(iframe, u.clone()));
            }
            None => self.attach_frame(iframe, "", "about:blank", Some(parent_token)),
        }
    }

    /// Build a frame document for `iframe`, give it its own script realm and run its scripts.
    /// `inherit_token`: `about:blank`/`srcdoc` frames inherit the parent's origin.
    fn attach_frame(&mut self, iframe: NodeId, html: &str, url: &str, inherit_token: Option<String>) {
        let Some(factory) = self.frame_factory.clone() else { return };
        if let Some(pos) = self.frames.iter().position(|f| f.iframe == iframe) {
            self.frames.remove(pos);
            self.routes.retain(|_, f| *f != iframe);
        }
        let doc = Rc::new(RefCell::new(factory(html, url)));
        self.state.doc.borrow_mut().set_sub_document(iframe, Box::new(frames::SharedFrameDoc(doc.clone())));
        self.state.mutated.set(true);
        let mut child = ScriptHost::new(doc, url);
        child.frame_factory = Some(factory);
        child.depth = self.depth + 1;
        if let Some(t) = inherit_token {
            child.token = t;
        }
        self.link_frame(&child, iframe);
        self.state.frame_contexts.borrow_mut().insert(iframe.as_u64(), child.context.clone());
        self.frames.push(frames::ChildFrame { iframe, host: child, loaded: false });
        let i = self.frames.len() - 1;
        self.frames[i].host.start_pipeline();
        self.after_frame_activity(i);
    }

    /// Give the frame's realm its security token and `parent` / `top` / `frameElement`.
    fn link_frame(&mut self, child: &ScriptHost, iframe: NodeId) {
        let parent_ctx = self.context.clone();
        let child_ctx = child.context.clone();
        let child_token = child.token.clone();
        let hooks = self.hooks.clone();
        with_isolate(|isolate| {
            v8::scope!(let hs, isolate);
            let pc = v8::Local::new(hs, &parent_ctx);
            let cc = v8::Local::new(hs, &child_ctx);
            let tok = v8::String::new_from_utf8(hs, child_token.as_bytes(), v8::NewStringType::Internalized).unwrap();
            cc.set_security_token(tok.into());
            let scope = &mut v8::ContextScope::new(hs, pc);
            let parent_global = pc.global(scope);
            let top_key = v8::String::new(scope, "top").unwrap();
            let top = parent_global.get(scope, top_key.into()).filter(|v| v.is_object()).unwrap_or(parent_global.into());
            let hooks = v8::Local::new(scope, &hooks);
            let frame_element = get_fn(scope, hooks, "wrapNode")
                .and_then(|f| {
                    let recv = v8::undefined(scope).into();
                    let id = v8::Number::new(scope, id_js(iframe)).into();
                    f.call(scope, recv, &[id])
                })
                .unwrap_or_else(|| v8::null(scope).into());
            let child_global = cc.global(scope);
            for (name, value) in [("parent", parent_global.into()), ("top", top), ("frameElement", frame_element)] {
                let key = v8::String::new(scope, name).unwrap();
                child_global.define_own_property(scope, key.into(), value, v8::PropertyAttribute::READ_ONLY);
            }
        });
    }

    /// After a frame ran script or received data: continue its pipeline, load its frames, and
    /// fire `load` at the iframe once its document finished loading.
    fn after_frame_activity(&mut self, i: usize) {
        let finished = {
            let f = &mut self.frames[i];
            f.host.pump_pipeline(); // a module or script may have arrived
            f.host.pump_frames();
            f.host.pipeline.as_ref().is_some_and(|p| p.load_fired) && !f.loaded
        };
        if finished {
            self.frames[i].loaded = true;
            let iframe = self.frames[i].iframe;
            self.call_hook("frameLoaded", |s| vec![v8::Number::new(s, id_js(iframe)).into()]);
        }
    }

    /// Start this (frame) document's script pipeline: classic scripts in order (external ones
    /// fetched first), modules deferred, then `DOMContentLoaded`/`load`.
    fn start_pipeline(&mut self) {
        let mut p = frames::DocPipeline::default();
        for (node, s) in self.document_scripts() {
            let slot = match s {
                DocScript::Inline(t) => frames::Slot::Inline(t),
                DocScript::External(url) => {
                    let id = self.state.net.borrow_mut().request("GET", &url, NetKind::DocScript);
                    frames::Slot::External(url, id)
                }
                DocScript::Module { url, source } => frames::Slot::Module(self.add_document_module(url.as_deref(), source.as_deref())),
                DocScript::Unsupported(why) => frames::Slot::Unsupported(why),
            };
            p.queue.push_back((node, slot));
        }
        self.pipeline = Some(p);
        self.pump_pipeline();
    }

    fn pump_pipeline(&mut self) {
        let Some(mut p) = self.pipeline.take() else { return };
        while let Some((node, slot)) = p.queue.front() {
            let node = *node;
            match slot {
                frames::Slot::Inline(t) => {
                    let t = t.clone();
                    self.set_current_script(Some(node));
                    let _ = self.eval(&t);
                    self.set_current_script(None);
                }
                frames::Slot::External(url, id) => {
                    let Some(r) = self.state.doc_script_results.borrow_mut().remove(id) else { break };
                    let url = url.clone();
                    match r {
                        Ok(src) => {
                            self.set_current_script(Some(node));
                            let _ = self.eval_external(&src, &url);
                            self.set_current_script(None);
                        }
                        Err(e) => self.report("warn", format!("Failed to load script {url}: {e}")),
                    }
                }
                frames::Slot::Module(h) => {
                    let h = *h;
                    match self.document_module_status(h) {
                        GraphStatus::Pending => break,
                        GraphStatus::Ready => self.run_document_module(h),
                        GraphStatus::Failed(e) => self.report("error", e),
                    }
                }
                frames::Slot::Unsupported(why) => {
                    let why = why.clone();
                    self.report("warn", why);
                }
            }
            p.queue.pop_front();
        }
        if p.queue.is_empty() && !p.load_fired {
            p.load_fired = true;
            self.pipeline = Some(p);
            self.fire_load_events();
            return;
        }
        self.pipeline = Some(p);
    }

    fn report(&self, level: &'static str, text: String) {
        self.state.console.borrow_mut().push(ConsoleMessage { level, text });
    }

    /// Call `hooks[name](...args)`; returns its boolean result. Exceptions go to the console.
    fn call_hook(
        &mut self,
        name: &str,
        args: impl for<'s> FnOnce(&mut v8::PinScope<'s, '_>) -> Vec<v8::Local<'s, v8::Value>>,
    ) -> Option<bool> {
        let hooks = self.hooks.clone();
        let state = self.state.clone();
        let r = self.enter(|scope| {
            v8::tc_scope!(let tc, scope);
            let hooks = v8::Local::new(tc, &hooks);
            let f = get_fn(tc, hooks, name)?;
            let argv = args(tc);
            let recv = v8::undefined(tc).into();
            match f.call(tc, recv, &argv) {
                Some(v) => Some(v.boolean_value(tc)),
                None => {
                    let msg = exception_text(tc);
                    state.console.borrow_mut().push(ConsoleMessage { level: "error", text: msg });
                    None
                }
            }
        });
        self.settle_modules();
        r
    }

    /// Enter this page's context on the thread's isolate, with the watchdog armed.
    fn enter<R>(&mut self, f: impl FnOnce(&mut v8::PinScope<'_, '_>) -> R) -> R {
        let context = self.context.clone();
        with_isolate(|isolate| {
            let handle = isolate.thread_safe_handle();
            WATCHDOG.with(|w| w.arm(handle));
            let r = {
                v8::scope!(let hs, isolate);
                let ctx = v8::Local::new(hs, &context);
                let scope = &mut v8::ContextScope::new(hs, ctx);
                let r = f(scope);
                scope.perform_microtask_checkpoint();
                // Unhandled rejections still unhandled after the checkpoint are reported.
                if let Some(st) = scope.get_current_context().get_slot::<State>() {
                    let pending = std::mem::take(&mut *st.rejections.borrow_mut());
                    st.console.borrow_mut().extend(pending.into_iter().map(|(_, text)| ConsoleMessage { level: "error", text }));
                }
                r
            };
            WATCHDOG.with(|w| w.disarm());
            if isolate.is_execution_terminating() {
                isolate.cancel_terminate_execution();
            }
            r
        })
    }
}

// ---- module helpers -----------------------------------------------------------------------

/// Queue a module source fetch unless the URL is already known.
fn request_module(st: &State, url: &str) {
    let mut m = st.modules.borrow_mut();
    if m.map.contains_key(url) {
        return;
    }
    m.map.insert(url.to_owned(), ModState::Fetching);
    drop(m);
    st.net.borrow_mut().request("GET", url, NetKind::Module(url.to_owned()));
}

/// Compile a module's source, record it, and request its static imports.
fn compile_module(scope: &mut v8::PinScope<'_, '_>, st: &State, url: &str, source: &str) {
    let result = (|| {
        v8::tc_scope!(let tc, scope);
        let code = v8::String::new(tc, source).ok_or("module source too large")?;
        let name = v8::String::new(tc, url).ok_or("bad module url")?;
        let origin = v8::ScriptOrigin::new(tc, name.into(), 0, 0, false, 0, None, false, false, true, None);
        let mut src = v8::script_compiler::Source::new(code, Some(&origin));
        let Some(module) = v8::script_compiler::compile_module(tc, &mut src) else {
            return Err(format!("{} [{url}]", exception_text(tc)));
        };
        let requests = module.get_module_requests();
        let mut deps = Vec::new();
        for i in 0..requests.length() {
            let Some(req) = requests.get(tc, i).and_then(|r| v8::Local::<v8::ModuleRequest>::try_from(r).ok()) else { continue };
            let spec = req.get_specifier().to_rust_string_lossy(tc);
            deps.push(net::resolve_specifier(&spec, url).map_err(|e| format!("{e} [{url}]"))?);
        }
        let mut m = st.modules.borrow_mut();
        m.by_hash.insert(module.get_identity_hash().get(), url.to_owned());
        m.map.insert(url.to_owned(), ModState::Ready(v8::Global::new(tc, module), deps.clone()));
        Ok(deps)
    })();
    match result {
        Ok(deps) => {
            for d in deps {
                request_module(st, &d);
            }
        }
        Err(e) => {
            st.modules.borrow_mut().map.insert(url.to_owned(), ModState::Failed(e));
        }
    }
}

/// Instantiate (if needed) and evaluate the module at `url`; returns it and its evaluation promise.
/// A rejected evaluation is reported to the console by the prelude's `watchModule` hook.
fn run_module<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    url: &str,
    hooks: &v8::Global<v8::Object>,
) -> Result<(v8::Local<'s, v8::Module>, v8::Local<'s, v8::Value>), String> {
    let st = state(scope);
    let module = match st.modules.borrow().map.get(url) {
        Some(ModState::Ready(g, _)) => v8::Local::new(scope, g),
        Some(ModState::Failed(e)) => return Err(e.clone()),
        _ => return Err(format!("Module not loaded: {url}")),
    };
    v8::tc_scope!(let tc, scope);
    if module.get_status() == v8::ModuleStatus::Uninstantiated
        && module.instantiate_module(tc, resolve_module_cb).is_none()
    {
        return Err(format!("{} [{url}]", exception_text(tc)));
    }
    let evaluation = match module.get_status() {
        v8::ModuleStatus::Instantiated => match module.evaluate(tc) {
            Some(v) => v,
            None => return Err(format!("{} [{url}]", exception_text(tc))),
        },
        v8::ModuleStatus::Errored => {
            let e = module.get_exception().to_rust_string_lossy(tc);
            return Err(format!("{e} [{url}]"));
        }
        _ => v8::undefined(tc).into(), // already evaluated (shared dependency)
    };
    let hooks = v8::Local::new(tc, hooks);
    if let Some(f) = get_fn(tc, hooks, "watchModule") {
        let recv = v8::undefined(tc).into();
        let u = v8::String::new(tc, url).unwrap();
        f.call(tc, recv, &[evaluation, u.into()]);
    }
    // Locals created inside the TryCatch scope live in the enclosing handle scope.
    Ok((module, evaluation))
}

/// A promise for `namespace` that settles after `evaluation` (top-level await).
fn chain_namespace<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    hooks: &v8::Global<v8::Object>,
    evaluation: v8::Local<'s, v8::Value>,
    namespace: v8::Local<'s, v8::Value>,
) -> v8::Local<'s, v8::Value> {
    let hooks = v8::Local::new(scope, hooks);
    let Some(f) = get_fn(scope, hooks, "afterModule") else { return namespace };
    let recv = v8::undefined(scope).into();
    f.call(scope, recv, &[evaluation, namespace]).unwrap_or(namespace)
}

fn resolve_module_cb<'s>(
    context: v8::Local<'s, v8::Context>,
    specifier: v8::Local<'s, v8::String>,
    _import_attributes: v8::Local<'s, v8::FixedArray>,
    referrer: v8::Local<'s, v8::Module>,
) -> Option<v8::Local<'s, v8::Module>> {
    v8::callback_scope!(unsafe scope, context);
    let st = context.get_slot::<State>()?;
    let spec = specifier.to_rust_string_lossy(scope);
    let m = st.modules.borrow();
    let found = m
        .by_hash
        .get(&referrer.get_identity_hash().get())
        .and_then(|base| net::resolve_specifier(&spec, base).ok())
        .and_then(|url| match m.map.get(&url) {
            Some(ModState::Ready(g, _)) => Some(v8::Local::new(scope, g)),
            _ => None,
        });
    if found.is_none() {
        let msg = v8::String::new(scope, &format!("Cannot resolve module '{spec}'")).unwrap();
        let exc = v8::Exception::type_error(scope, msg);
        scope.throw_exception(exc);
    }
    found
}

fn dynamic_import_cb<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    _host_defined_options: v8::Local<'s, v8::Data>,
    resource_name: v8::Local<'s, v8::Value>,
    specifier: v8::Local<'s, v8::String>,
    _import_attributes: v8::Local<'s, v8::FixedArray>,
) -> Option<v8::Local<'s, v8::Promise>> {
    let st = state(scope);
    let resolver = v8::PromiseResolver::new(scope)?;
    let promise = resolver.get_promise(scope);
    let spec = specifier.to_rust_string_lossy(scope);
    let named = if resource_name.is_string() { resource_name.to_rust_string_lossy(scope) } else { String::new() };
    let base = if named.starts_with("http") || named.starts_with("file:") {
        named
    } else {
        st.doc.borrow().base_url().to_string()
    };
    match net::resolve_specifier(&spec, &base) {
        Ok(url) => {
            request_module(&st, &url);
            let g = v8::Global::new(scope, resolver);
            st.modules.borrow_mut().roots.push(ModRoot { url, kind: RootKind::Dynamic(g), done: false });
        }
        Err(e) => {
            let msg = v8::String::new(scope, &e).unwrap();
            let exc = v8::Exception::type_error(scope, msg);
            resolver.reject(scope, exc);
        }
    }
    Some(promise)
}

extern "C" fn promise_reject_cb(msg: v8::PromiseRejectMessage) {
    v8::callback_scope!(unsafe scope, &msg);
    let Some(st) = scope.get_current_context().get_slot::<State>() else { return };
    let hash = msg.get_promise().get_identity_hash().get();
    match msg.get_event() {
        v8::PromiseRejectEvent::PromiseRejectWithNoHandler => {
            let text = match msg.get_value() {
                Some(v) => {
                    let mut t = v.to_rust_string_lossy(scope);
                    if let Ok(o) = v8::Local::<v8::Object>::try_from(v) {
                        let key = v8::String::new(scope, "stack").unwrap();
                        if let Some(stack) = o.get(scope, key.into()).filter(|s| s.is_string()) {
                            t = stack.to_rust_string_lossy(scope).lines().take(5).collect::<Vec<_>>().join("\n    ");
                        }
                    }
                    t
                }
                None => "undefined".into(),
            };
            st.rejections.borrow_mut().push((hash, format!("Uncaught (in promise) {text}")));
        }
        v8::PromiseRejectEvent::PromiseHandlerAddedAfterReject => st.rejections.borrow_mut().retain(|(h, _)| *h != hash),
        _ => {}
    }
}

extern "C" fn import_meta_cb(context: v8::Local<v8::Context>, module: v8::Local<v8::Module>, meta: v8::Local<v8::Object>) {
    v8::callback_scope!(unsafe scope, context);
    let Some(st) = context.get_slot::<State>() else { return };
    let url = st.modules.borrow().by_hash.get(&module.get_identity_hash().get()).cloned().unwrap_or_default();
    let key = v8::String::new(scope, "url").unwrap();
    let value = v8::String::new(scope, url.split("#tangent-inline-module-").next().unwrap_or("")).unwrap();
    meta.create_data_property(scope, key.into(), value.into());
}

fn get_fn<'s>(
    scope: &mut v8::PinScope<'s, '_>,
    obj: v8::Local<'s, v8::Object>,
    name: &str,
) -> Option<v8::Local<'s, v8::Function>> {
    let key = v8::String::new(scope, name)?;
    v8::Local::<v8::Function>::try_from(obj.get(scope, key.into())?).ok()
}

fn exception_text(tc: &mut v8::PinnedRef<'_, v8::TryCatch<v8::HandleScope>>) -> String {
    if tc.has_terminated() {
        return format!("Script terminated (exceeded {}s)", SCRIPT_TIMEOUT.as_secs());
    }
    let Some(exc) = tc.exception() else { return "Unknown script error".into() };
    let mut text = exc.to_rust_string_lossy(tc);
    if let Some(msg) = tc.message() {
        let line = msg.get_line_number(tc).unwrap_or(0);
        text = format!("{text} (line {line})");
    }
    // Include the first frames of the JS stack: "line 1" of a minified bundle says nothing.
    if let Ok(obj) = v8::Local::<v8::Object>::try_from(exc) {
        let key = v8::String::new(tc, "stack").unwrap();
        if let Some(stack) = obj.get(tc, key.into()).filter(|v| v.is_string()) {
            let frames: Vec<String> = stack.to_rust_string_lossy(tc).lines().skip(1).take(4).map(|l| l.trim().to_owned()).collect();
            if !frames.is_empty() {
                text = format!("{text}\n    {}", frames.join("\n    "));
            }
        }
    }
    text
}

// ---------------------------------------------------------------------------------------------
// Watchdog: one helper thread per engine thread, asleep on a condvar unless a script is running.

struct Watchdog {
    shared: Arc<(Mutex<Option<(Instant, v8::IsolateHandle)>>, Condvar)>,
}

impl Watchdog {
    fn spawn() -> Self {
        let shared: Arc<(Mutex<Option<(Instant, v8::IsolateHandle)>>, Condvar)> =
            Arc::new((Mutex::new(None), Condvar::new()));
        let s = shared.clone();
        std::thread::Builder::new()
            .name("TangentJsWatchdog".into())
            .spawn(move || {
                let (lock, cv) = &*s;
                let mut guard = lock.lock().unwrap();
                loop {
                    let deadline = guard.as_ref().map(|(d, _)| *d);
                    match deadline {
                        None => guard = cv.wait(guard).unwrap(),
                        Some(deadline) => {
                            let now = Instant::now();
                            if now >= deadline {
                                if let Some((_, handle)) = guard.take() {
                                    handle.terminate_execution();
                                }
                            } else {
                                guard = cv.wait_timeout(guard, deadline - now).unwrap().0;
                            }
                        }
                    }
                }
            })
            .expect("spawn watchdog");
        Self { shared }
    }

    fn arm(&self, handle: v8::IsolateHandle) {
        let (lock, cv) = &*self.shared;
        *lock.lock().unwrap() = Some((Instant::now() + SCRIPT_TIMEOUT, handle));
        cv.notify_one();
    }

    fn disarm(&self) {
        let (lock, cv) = &*self.shared;
        *lock.lock().unwrap() = None;
        cv.notify_one();
    }
}

// ---------------------------------------------------------------------------------------------
// Native primitives. All take/return node ids as numbers; -1 / null mean "none".

fn state(scope: &mut v8::PinScope<'_, '_>) -> Rc<State> {
    scope.get_current_context().get_slot::<State>().expect("page state")
}

/// Largest integer a JS number represents exactly (2^53 - 1).
const MAX_SAFE_ID: f64 = 9_007_199_254_740_991.0;

/// Node ids cross into JS as numbers. `NodeId` packs (version << 32 | slot); versions would need
/// to exceed 2^21 reuses of one slot to lose precision, and `arg_id` rejects such values rather
/// than mis-resolving them (a versioned id that fails to resolve is inert, never aliased).
fn id_js(id: NodeId) -> f64 {
    id.as_u64() as f64
}

fn arg_id(scope: &mut v8::PinScope<'_, '_>, args: &v8::FunctionCallbackArguments, i: i32) -> Option<NodeId> {
    let n = args.get(i).number_value(scope)?;
    (n >= 0.0 && n.fract() == 0.0 && n <= MAX_SAFE_ID).then(|| NodeId::from_u64(n as u64))
}

fn arg_str(scope: &mut v8::PinScope<'_, '_>, args: &v8::FunctionCallbackArguments, i: i32) -> String {
    args.get(i).to_rust_string_lossy(scope)
}

fn ret_str(scope: &mut v8::PinScope<'_, '_>, rv: &mut v8::ReturnValue, s: &str) {
    if let Some(v) = v8::String::new(scope, s) {
        rv.set(v.into());
    }
}

fn ret_ids(scope: &mut v8::PinScope<'_, '_>, rv: &mut v8::ReturnValue, ids: &[NodeId]) {
    let elems: Vec<v8::Local<v8::Value>> = ids.iter().map(|&i| v8::Number::new(scope, id_js(i)).into()).collect();
    rv.set(v8::Array::new_with_elements(scope, &elems).into());
}

/// [href, protocol, username, password, host, hostname, port, pathname, search, hash, origin]
fn ret_url_parts(scope: &mut v8::PinScope<'_, '_>, rv: &mut v8::ReturnValue, u: &url::Url) {
    let parts = [
        u.as_str().to_owned(), format!("{}:", u.scheme()), u.username().to_owned(),
        u.password().unwrap_or("").to_owned(),
        match (u.host_str(), u.port()) { (Some(h), Some(p)) => format!("{h}:{p}"), (Some(h), None) => h.to_owned(), _ => String::new() },
        u.host_str().unwrap_or("").to_owned(), u.port().map(|p| p.to_string()).unwrap_or_default(),
        u.path().to_owned(), u.query().filter(|q| !q.is_empty()).map(|q| format!("?{q}")).unwrap_or_default(),
        u.fragment().filter(|f| !f.is_empty()).map(|f| format!("#{f}")).unwrap_or_default(), u.origin().ascii_serialization(),
    ];
    let elems: Vec<v8::Local<v8::Value>> = parts.iter().map(|p| v8::String::new(scope, p).unwrap().into()).collect();
    rv.set(v8::Array::new_with_elements(scope, &elems).into());
}

fn throw(scope: &mut v8::PinScope<'_, '_>, msg: &str) {
    let m = v8::String::new(scope, msg).unwrap();
    let e = v8::Exception::error(scope, m);
    scope.throw_exception(e);
}

fn throw_type(scope: &mut v8::PinScope<'_, '_>, msg: &str) {
    let m = v8::String::new(scope, msg).unwrap();
    let e = v8::Exception::type_error(scope, m);
    scope.throw_exception(e);
}

/// Whether `id` may have children (DOM: Element or Document). Blitz panics if asked to restyle a
/// child-list change under any other node kind (e.g. `comment.textContent = …`, seen on yahoo.com).
fn can_have_children(doc: &HtmlDocument, id: NodeId) -> bool {
    matches!(doc.get_node(id).map(|n| &n.data), Some(NodeData::Element(_) | NodeData::Document(_)))
}

/// DOM "pre-insert validity" for inserting `child` under `parent`: returns the error to throw.
fn insertion_error(doc: &HtmlDocument, parent: NodeId, child: NodeId) -> Option<&'static str> {
    if !can_have_children(doc, parent) {
        return Some("HierarchyRequestError: this node type cannot have children");
    }
    match doc.get_node(child).map(|n| &n.data) {
        None => return Some("NotFoundError: the node no longer exists"),
        Some(NodeData::Document(_) | NodeData::AnonymousBlock(_)) => {
            return Some("HierarchyRequestError: this node cannot be inserted");
        }
        _ => {}
    }
    // The child may not be an inclusive ancestor of the parent (that would make a cycle).
    let mut cur = Some(parent);
    while let Some(id) = cur {
        if id == child {
            return Some("HierarchyRequestError: the new child contains the parent");
        }
        cur = doc.get_node(id).and_then(|n| n.parent);
    }
    None
}

fn html_name(tag: &str) -> QualName {
    QualName::new(None, ns!(html), LocalName::from(tag.to_ascii_lowercase()))
}

macro_rules! natives {
    ($scope:ident, $obj:ident; $($name:literal => $f:expr),* $(,)?) => {
        $(
            let key = v8::String::new($scope, $name).unwrap();
            let func = v8::Function::new($scope, $f).unwrap();
            $obj.set($scope, key.into(), func.into());
        )*
    };
}

fn build_natives<'s>(scope: &mut v8::PinScope<'s, '_>) -> v8::Local<'s, v8::Object> {
    let obj = v8::Object::new(scope);
    natives! { scope, obj;
        "documentId" => |s: &mut v8::PinScope, _a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let id = st.doc.borrow().root_node().id;
            rv.set(v8::Number::new(s, id_js(id)).into());
        },
        "viewport" => |s: &mut v8::PinScope, _a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // [css width, css height, device pixel ratio, dark color scheme (0/1)]
            let st = state(s);
            let v = {
                let doc = st.doc.borrow();
                let vp = doc.viewport();
                let ratio = (vp.hidpi_scale * vp.zoom).max(0.01);
                [
                    vp.window_size.0 as f64 / ratio as f64,
                    vp.window_size.1 as f64 / ratio as f64,
                    ratio as f64,
                    matches!(vp.color_scheme, blitz_traits::shell::ColorScheme::Dark) as u8 as f64,
                ]
            };
            let elems: Vec<v8::Local<v8::Value>> = v.iter().map(|&n| v8::Number::new(s, n).into()).collect();
            rv.set(v8::Array::new_with_elements(s, &elems).into());
        },
        "frameWindow" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // iframe.contentWindow: the frame realm's global (null before it loads).
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return rv.set(v8::null(s).into()) };
            let ctx = st.frame_contexts.borrow().get(&id.as_u64()).cloned();
            match ctx {
                Some(c) => {
                    let c = v8::Local::new(s, &c);
                    rv.set(c.global(s).into());
                }
                None => rv.set(v8::null(s).into()),
            }
        },
        // ---- embedder channel ----
        "hostEvent" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let (kind, data) = (arg_str(s, &a, 0), arg_str(s, &a, 1));
            st.host_events.borrow_mut().push((kind, data));
        },
        "cookieGet" => |s: &mut v8::PinScope, _a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let c = st.cookies.borrow().clone();
            ret_str(s, &mut rv, &c);
        },
        "cookieSetLocal" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            // The prelude's optimistic update of the view; the browser's answer replaces it.
            let st = state(s);
            *st.cookies.borrow_mut() = arg_str(s, &a, 0);
        },
        "initialStorage" => |s: &mut v8::PinScope, _a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let v = st.local_storage.borrow().clone();
            ret_str(s, &mut rv, &v);
        },
        // ---- network (performed by the embedder; see net.rs) ----
        "netRequest" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // (method, url, [name, value, ...], body ArrayBuffer | null)
            let st = state(s);
            let (method, url) = (arg_str(s, &a, 0), arg_str(s, &a, 1));
            let mut headers = Vec::new();
            if let Ok(arr) = v8::Local::<v8::Array>::try_from(a.get(2)) {
                let n = arr.length();
                let mut i = 0;
                while i + 1 < n {
                    let k = arr.get_index(s, i).map(|v| v.to_rust_string_lossy(s)).unwrap_or_default();
                    let v = arr.get_index(s, i + 1).map(|v| v.to_rust_string_lossy(s)).unwrap_or_default();
                    headers.push((k, v));
                    i += 2;
                }
            }
            let body = match v8::Local::<v8::ArrayBuffer>::try_from(a.get(3)) {
                Ok(ab) => {
                    let len = ab.byte_length();
                    let store = ab.get_backing_store();
                    store.iter().take(len).map(|b| b.get()).collect() // safe copy ([Cell<u8>])
                }
                Err(_) => Vec::new(),
            };
            let credentials = if a.get(4).is_string() { Some(arg_str(s, &a, 4)) } else { None };
            let id = st.net.borrow_mut().request_with_credentials(&method, &url, headers, body, NetKind::Fetch, credentials.as_deref());
            rv.set(v8::Number::new(s, id as f64).into());
        },
        "loadScript" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let Some(node) = arg_id(s, &a, 0) else { return };
            let url = arg_str(s, &a, 1);
            st.net.borrow_mut().request("GET", &url, NetKind::ClassicScript(node, url.clone()));
        },
        "loadModule" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            // (node, url | null, inlineSource | null): a module script inserted by page script.
            let st = state(s);
            let Some(node) = arg_id(s, &a, 0) else { return };
            let key = if a.get(1).is_string() {
                arg_str(s, &a, 1)
            } else {
                let mut m = st.modules.borrow_mut();
                m.inline_seq += 1;
                let base = st.doc.borrow().base_url().to_string();
                format!("{}#tangent-inline-module-{}", base.split('#').next().unwrap_or(""), m.inline_seq)
            };
            if a.get(2).is_string() {
                let src = arg_str(s, &a, 2);
                compile_module(s, &st, &key, &src);
            } else {
                request_module(&st, &key);
            }
            st.modules.borrow_mut().roots.push(ModRoot { url: key, kind: RootKind::Element(node), done: false });
        },
        "createNS" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // createElementNS(namespace, qualifiedName): SVG/MathML elements need their namespace.
            let st = state(s);
            let namespace = arg_str(s, &a, 0);
            let qname = arg_str(s, &a, 1);
            let (prefix, local) = match qname.split_once(':') {
                Some((p, l)) => (Some(blitz_dom::Prefix::from(p)), l.to_owned()),
                None => (None, qname.clone()),
            };
            let name = QualName::new(prefix, blitz_dom::Namespace::from(namespace.as_str()), LocalName::from(local.as_str()));
            let id = st.doc.borrow_mut().mutate().create_element(name, vec![]);
            rv.set(v8::Number::new(s, id_js(id)).into());
        },
        "createComment" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let text = arg_str(s, &a, 0);
            let id = st.doc.borrow_mut().mutate().create_comment_node(&text);
            rv.set(v8::Number::new(s, id_js(id)).into());
        },
        "randomBytes" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // crypto.getRandomValues: the OS CSPRNG (readable in the isolated renderer).
            let n = (a.get(0).number_value(s).unwrap_or(0.0) as usize).min(65536);
            let mut buf = vec![0u8; n];
            use std::io::Read;
            if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_err() {
                return throw(s, "QuotaExceededError: no entropy source");
            }
            let store = v8::ArrayBuffer::new_backing_store_from_vec(buf).make_shared();
            rv.set(v8::ArrayBuffer::with_backing_store(s, &store).into());
        },
        // ---- layout queries (resolve style + layout first, like a browser's forced layout) ----
        "rect" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // [x, y, width, height] of the border box, viewport-relative, in CSS px.
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return };
            let r = {
                let mut doc = st.doc.borrow_mut();
                doc.resolve(0.0);
                let scroll = doc.viewport_scroll();
                doc.get_node(id).map(|n| {
                    let p = n.absolute_position(0.0, 0.0);
                    let l = n.final_layout();
                    [p.x as f64 - scroll.x, p.y as f64 - scroll.y, l.size.width as f64, l.size.height as f64]
                })
            };
            let v = r.unwrap_or([0.0; 4]);
            let elems: Vec<v8::Local<v8::Value>> = v.iter().map(|&n| v8::Number::new(s, n).into()).collect();
            rv.set(v8::Array::new_with_elements(s, &elems).into());
        },
        "computedStyle" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return };
            let prop = arg_str(s, &a, 1);
            let v = {
                let mut doc = st.doc.borrow_mut();
                doc.resolve(0.0);
                if doc.get_node(id).is_some_and(|n| n.is_element()) { doc.resolved_style_value(id, &prop) } else { String::new() }
            };
            ret_str(s, &mut rv, &v);
        },
        "clone" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // cloneNode(deep): deep uses Blitz's subtree clone; shallow copies name + attributes.
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return };
            let deep = a.get(1).boolean_value(s);
            let mut doc = st.doc.borrow_mut();
            let clone = match doc.get_node(id).map(|n| n.data.clone()) {
                None => return,
                Some(_) if deep => doc.mutate().deep_clone_node(id),
                Some(NodeData::Element(el)) => {
                    let attrs = el.attrs().to_vec();
                    doc.mutate().create_element(el.name.clone(), attrs)
                }
                Some(NodeData::Text(t)) => doc.mutate().create_text_node(&t.content),
                Some(NodeData::Comment { contents }) => doc.mutate().create_comment_node(&contents),
                Some(_) => return,
            };
            drop(doc);
            rv.set(v8::Number::new(s, id_js(clone)).into());
        },
        "ns" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let ns = arg_id(s, &a, 0).and_then(|id| Some(st.doc.borrow().get_node(id)?.element_data()?.name.ns.to_string()));
            ret_str(s, &mut rv, &ns.unwrap_or_default());
        },
        "cssSupports" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // CSS.supports: a declaration is supported iff Stylo (the engine's CSS parser) keeps it.
            let decl = arg_str(s, &a, 0);
            let url = url::Url::parse("about:blank").unwrap();
            let block = style::properties::parse_style_attribute(
                &decl,
                &style::stylesheets::UrlExtraData::from(url),
                None,
                style::context::QuirksMode::NoQuirks,
                style::stylesheets::CssRuleType::Style,
            );
            rv.set(v8::Boolean::new(s, block.len() > 0).into());
        },
        "hit" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // elementFromPoint: viewport CSS px -> the topmost non-anonymous element, or -1.
            let st = state(s);
            let (x, y) = (a.get(0).number_value(s).unwrap_or(0.0), a.get(1).number_value(s).unwrap_or(0.0));
            let id = {
                let mut doc = st.doc.borrow_mut();
                doc.resolve(0.0);
                let sc = doc.viewport_scroll();
                doc.hit((x + sc.x) as f32, (y + sc.y) as f32)
                    .map(|h| doc.nearest_non_anonymous_ancestor(h.node_id).unwrap_or(h.node_id))
                    .filter(|&id| doc.get_node(id).is_some_and(|n| n.is_element()))
            };
            rv.set(v8::Number::new(s, id.map_or(-1.0, id_js)).into());
        },
        "viewportScroll" => |s: &mut v8::PinScope, _a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let p = st.doc.borrow().viewport_scroll();
            let elems: Vec<v8::Local<v8::Value>> = vec![v8::Number::new(s, p.x).into(), v8::Number::new(s, p.y).into()];
            rv.set(v8::Array::new_with_elements(s, &elems).into());
        },
        "byId" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let key = arg_str(s, &a, 0);
            let id = st.doc.borrow().get_element_by_id(&key);
            rv.set(v8::Number::new(s, id.map_or(-1.0, id_js)).into());
        },
        "query" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let scope_id = arg_id(s, &a, 0);
            let sel = arg_str(s, &a, 1);
            let res = {
                let doc = st.doc.borrow();
                match scope_id {
                    Some(id) if id != doc.root_node().id => doc.query_selector_all_in(id, &sel),
                    _ => doc.query_selector_all(&sel),
                }
            };
            match res {
                Ok(ids) => ret_ids(s, &mut rv, &ids),
                Err(_) => throw(s, &format!("SyntaxError: '{sel}' is not a valid selector")),
            }
        },
        "nodeType" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let t = arg_id(s, &a, 0).and_then(|id| {
                let doc = st.doc.borrow();
                Some(match &doc.get_node(id)?.data {
                    NodeData::Document(_) => 9,
                    NodeData::Element(_) | NodeData::AnonymousBlock(_) => 1,
                    NodeData::Text(_) => 3,
                    NodeData::Comment { .. } => 8,
                })
            });
            rv.set(v8::Number::new(s, t.unwrap_or(0) as f64).into());
        },
        "tag" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let name = arg_id(s, &a, 0).and_then(|id| {
                let doc = st.doc.borrow();
                let name = &doc.get_node(id)?.element_data()?.name;
                // HTML elements report upper case; SVG/MathML keep their case (`svg`, `foreignObject`).
                Some(if name.ns == ns!(html) { name.local.to_ascii_uppercase().to_string() } else { name.local.to_string() })
            });
            ret_str(s, &mut rv, &name.unwrap_or_default());
        },
        "parent" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let p = arg_id(s, &a, 0).and_then(|id| st.doc.borrow().get_node(id)?.parent);
            rv.set(v8::Number::new(s, p.map_or(-1.0, id_js)).into());
        },
        "children" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let ids: Vec<NodeId> = arg_id(s, &a, 0)
                .and_then(|id| Some(st.doc.borrow().get_node(id)?.children.to_vec()))
                .unwrap_or_default();
            // Anonymous boxes are layout artefacts, not DOM nodes.
            let ids: Vec<NodeId> = {
                let doc = st.doc.borrow();
                ids.into_iter().filter(|&i| !matches!(doc.get_node(i).map(|n| &n.data), Some(NodeData::AnonymousBlock(_)))).collect()
            };
            ret_ids(s, &mut rv, &ids);
        },
        "text" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let t = arg_id(s, &a, 0).and_then(|id| Some(st.doc.borrow().get_node(id)?.text_content()));
            ret_str(s, &mut rv, &t.unwrap_or_default());
        },
        "setText" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return };
            let text = arg_str(s, &a, 1);
            let mut doc = st.doc.borrow_mut();
            let is_character_data =
                matches!(doc.get_node(id).map(|n| &n.data), Some(NodeData::Text(_) | NodeData::Comment { .. }));
            if !is_character_data && !can_have_children(&doc, id) {
                return;
            }
            let mut m = doc.mutate();
            if is_character_data {
                m.set_node_text(id, &text);
            } else {
                m.remove_and_drop_all_children(id);
                if !text.is_empty() {
                    let t = m.create_text_node(&text);
                    m.append_children(id, &[t]);
                }
            }
            drop(m);
            st.mutated.set(true);
        },
        "getAttr" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let name = arg_str(s, &a, 1).to_ascii_lowercase();
            let v = arg_id(s, &a, 0).and_then(|id| {
                let doc = st.doc.borrow();
                doc.get_node(id)?.element_data()?.attr(LocalName::from(name.as_str())).map(str::to_owned)
            });
            match v {
                Some(v) => ret_str(s, &mut rv, &v),
                None => rv.set(v8::null(s).into()),
            }
        },
        "attrNames" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let names: Vec<String> = arg_id(s, &a, 0)
                .and_then(|id| {
                    let doc = st.doc.borrow();
                    Some(doc.get_node(id)?.element_data()?.attrs().iter().map(|at| at.name.local.to_string()).collect())
                })
                .unwrap_or_default();
            let elems: Vec<v8::Local<v8::Value>> = names.iter().map(|n| v8::String::new(s, n).unwrap().into()).collect();
            rv.set(v8::Array::new_with_elements(s, &elems).into());
        },
        "setAttr" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return };
            let name = arg_str(s, &a, 1).to_ascii_lowercase();
            let value = arg_str(s, &a, 2);
            st.doc.borrow_mut().mutate().set_attribute(id, QualName::new(None, ns!(), LocalName::from(name.as_str())), &value);
            st.mutated.set(true);
        },
        "removeAttr" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return };
            let name = arg_str(s, &a, 1).to_ascii_lowercase();
            st.doc.borrow_mut().mutate().clear_attribute(id, QualName::new(None, ns!(), LocalName::from(name.as_str())));
            st.mutated.set(true);
        },
        "create" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let tag = arg_str(s, &a, 0);
            let id = st.doc.borrow_mut().mutate().create_element(html_name(&tag), vec![]);
            rv.set(v8::Number::new(s, id_js(id)).into());
        },
        "createText" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let text = arg_str(s, &a, 0);
            let id = st.doc.borrow_mut().mutate().create_text_node(&text);
            rv.set(v8::Number::new(s, id_js(id)).into());
        },
        "append" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let (Some(p), Some(c)) = (arg_id(s, &a, 0), arg_id(s, &a, 1)) else { return };
            let mut doc = st.doc.borrow_mut();
            if let Some(e) = insertion_error(&doc, p, c) {
                drop(doc);
                return throw(s, e);
            }
            let mut m = doc.mutate();
            if m.node_has_parent(c) { m.remove_node(c); }
            m.append_children(p, &[c]);
            drop(m);
            st.mutated.set(true);
        },
        "insertBefore" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let (Some(p), Some(c)) = (arg_id(s, &a, 0), arg_id(s, &a, 1)) else { return };
            let reference = arg_id(s, &a, 2);
            let mut doc = st.doc.borrow_mut();
            if let Some(e) = insertion_error(&doc, p, c) {
                drop(doc);
                return throw(s, e);
            }
            if let Some(r) = reference {
                if doc.get_node(r).and_then(|n| n.parent) != Some(p) {
                    drop(doc);
                    return throw(s, "NotFoundError: the reference node is not a child of this node");
                }
                if r == c { return; } // insertBefore(x, x): already in place
            }
            let mut m = doc.mutate();
            if m.node_has_parent(c) { m.remove_node(c); }
            match reference {
                Some(r) => m.insert_nodes_before(r, &[c]),
                None => m.append_children(p, &[c]),
            }
            drop(m);
            st.mutated.set(true);
        },
        "remove" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let Some(c) = arg_id(s, &a, 0) else { return };
            let mut doc = st.doc.borrow_mut();
            let mut m = doc.mutate();
            if m.node_has_parent(c) {
                m.remove_node(c);
                drop(m);
                st.mutated.set(true);
            }
        },
        "setHTML" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let Some(id) = arg_id(s, &a, 0) else { return };
            let html = arg_str(s, &a, 1);
            if !matches!(st.doc.borrow().get_node(id).map(|n| &n.data), Some(NodeData::Element(_))) {
                return; // innerHTML on non-elements: no effect
            }
            st.doc.borrow_mut().mutate().set_inner_html(id, &html);
            st.mutated.set(true);
        },
        "getHTML" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let outer = a.get(1).boolean_value(s);
            let html = arg_id(s, &a, 0).and_then(|id| {
                let doc = st.doc.borrow();
                let node = doc.get_node(id)?;
                Some(if outer {
                    node.outer_html()
                } else {
                    node.children.iter().filter_map(|&c| doc.get_node(c)).map(|c| c.outer_html()).collect()
                })
            });
            ret_str(s, &mut rv, &html.unwrap_or_default());
        },
        "urlParse" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // WHATWG URL parsing via the `url` crate (same parser Blitz uses for links).
            let input = arg_str(s, &a, 0);
            let base = if a.get(1).is_null_or_undefined() { None } else { Some(arg_str(s, &a, 1)) };
            let parsed = match base {
                Some(b) => url::Url::parse(&b).and_then(|b| b.join(&input)),
                None => url::Url::parse(&input),
            };
            match parsed {
                Ok(u) => ret_url_parts(s, &mut rv, &u),
                Err(e) => throw_type(s, &format!("Failed to construct 'URL': Invalid URL ({e})")),
            }
        },
        "urlSet" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            // (href, field, value) -> parts after a WHATWG URL setter. Invalid values are ignored,
            // as the URL standard specifies for setters (only `href` throws).
            let (href, field, value) = (arg_str(s, &a, 0), arg_str(s, &a, 1), arg_str(s, &a, 2));
            let Ok(mut u) = url::Url::parse(&href) else { return throw_type(s, "Invalid URL") };
            match field.as_str() {
                "href" => match url::Url::parse(&value) {
                    Ok(n) => u = n,
                    Err(e) => return throw_type(s, &format!("Failed to set 'href' on 'URL': Invalid URL ({e})")),
                },
                "protocol" => { let _ = u.set_scheme(value.trim_end_matches(':')); }
                "username" => { let _ = u.set_username(&value); }
                "password" => { let _ = u.set_password(Some(&value).filter(|v| !v.is_empty()).map(|v| v.as_str())); }
                "host" => { let _ = u.set_host(Some(&value)); }
                "hostname" => { let port = u.port(); if u.set_host(Some(&value)).is_ok() { let _ = u.set_port(port); } }
                "port" => { let _ = u.set_port(if value.is_empty() { None } else { value.parse().ok() }); }
                "pathname" => u.set_path(&value),
                "search" => { let q = value.trim_start_matches('?'); u.set_query(if q.is_empty() { None } else { Some(q) }); }
                "hash" => { let f = value.trim_start_matches('#'); u.set_fragment(if f.is_empty() { None } else { Some(f) }); }
                _ => {}
            }
            ret_url_parts(s, &mut rv, &u);
        },
        "log" => |s: &mut v8::PinScope, a: v8::FunctionCallbackArguments, _rv: v8::ReturnValue| {
            let st = state(s);
            let level = match arg_str(s, &a, 0).as_str() { "error" => "error", "warn" => "warn", "info" => "info", _ => "log" };
            let text = arg_str(s, &a, 1);
            st.console.borrow_mut().push(ConsoleMessage { level, text });
        },
        "now" => |s: &mut v8::PinScope, _a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            rv.set(v8::Number::new(s, st.start.elapsed().as_secs_f64() * 1000.0).into());
        },
        "url" => |s: &mut v8::PinScope, _a: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue| {
            let st = state(s);
            let u = st.url.clone();
            ret_str(s, &mut rv, &u);
        },
    }
    obj
}
