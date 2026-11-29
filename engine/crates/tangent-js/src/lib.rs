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

/// Maximum time a single script task may run before it is terminated.
pub const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);

const PRELUDE: &str = include_str!("prelude.js");

/// A `<script>` element, classified.
#[derive(Debug, Clone, PartialEq)]
pub enum DocScript {
    Inline(String),
    /// Absolute URL of a classic external script.
    External(String),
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
        let iso = slot.get_or_insert_with(|| v8::Isolate::new(v8::CreateParams::default()));
        f(iso)
    })
}

/// JavaScript runtime for one page.
pub struct ScriptHost {
    context: v8::Global<v8::Context>,
    /// Object returned by the prelude: host entry points (dispatch, timers, lifecycle).
    hooks: v8::Global<v8::Object>,
    state: Rc<State>,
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
        });
        with_isolate(|isolate| {
            v8::scope!(let hs, isolate);
            let context = v8::Context::new(hs, Default::default());
            context.set_slot(state.clone());
            let scope = &mut v8::ContextScope::new(hs, context);
            let natives = build_natives(scope);
            let src = v8::String::new(scope, PRELUDE).unwrap();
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
                    return Some((id, DocScript::Unsupported(format!(
                        "Module scripts are not supported yet{}",
                        src.as_deref().map(|s| format!(": {s}")).unwrap_or_default()
                    ))));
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
        self.eval(source).map_err(|e| {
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

    /// Fire `DOMContentLoaded` then `load` (after all scripts have run).
    pub fn fire_load_events(&mut self) {
        self.call_hook("lifecycle", |s| vec![v8::String::new(s, "DOMContentLoaded").unwrap().into()]);
        self.call_hook("lifecycle", |s| vec![v8::String::new(s, "load").unwrap().into()]);
    }

    /// Evaluate `source` as a classic script. Returns the completion value as a string, or the
    /// exception message (which is also logged to the console).
    pub fn eval(&mut self, source: &str) -> Result<String, String> {
        let state = self.state.clone();
        self.enter(|scope| {
            v8::tc_scope!(let tc, scope);
            let Some(code) = v8::String::new(tc, source) else { return Err("source too large".into()) };
            let result = v8::Script::compile(tc, code, None).and_then(|s| s.run(tc));
            match result {
                Some(v) => Ok(v.to_rust_string_lossy(tc)),
                None => {
                    let msg = exception_text(tc);
                    state.console.borrow_mut().push(ConsoleMessage { level: "error", text: msg.clone() });
                    Err(msg)
                }
            }
        })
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
    }

    /// True (once) if script changed the DOM since the last call.
    pub fn take_mutated(&self) -> bool {
        self.state.mutated.replace(false)
    }

    pub fn take_console(&self) -> Vec<ConsoleMessage> {
        std::mem::take(&mut *self.state.console.borrow_mut())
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
        self.enter(|scope| {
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
        })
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
                f(scope)
            };
            WATCHDOG.with(|w| w.disarm());
            if isolate.is_execution_terminating() {
                isolate.cancel_terminate_execution();
            }
            r
        })
    }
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
                Some(doc.get_node(id)?.element_data()?.name.local.to_ascii_uppercase())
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
                Ok(u) => {
                    let parts = [
                        u.as_str().to_owned(), format!("{}:", u.scheme()), u.username().to_owned(),
                        u.password().unwrap_or("").to_owned(),
                        match (u.host_str(), u.port()) { (Some(h), Some(p)) => format!("{h}:{p}"), (Some(h), None) => h.to_owned(), _ => String::new() },
                        u.host_str().unwrap_or("").to_owned(), u.port().map(|p| p.to_string()).unwrap_or_default(),
                        u.path().to_owned(), u.query().map(|q| format!("?{q}")).unwrap_or_default(),
                        u.fragment().map(|f| format!("#{f}")).unwrap_or_default(), u.origin().ascii_serialization(),
                    ];
                    let elems: Vec<v8::Local<v8::Value>> = parts.iter().map(|p| v8::String::new(s, p).unwrap().into()).collect();
                    rv.set(v8::Array::new_with_elements(s, &elems).into());
                }
                Err(e) => throw_type(s, &format!("Failed to construct 'URL': Invalid URL ({e})")),
            }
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
