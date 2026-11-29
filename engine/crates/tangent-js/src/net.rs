//! Script-initiated networking and ES modules.
//!
//! Page script never touches the network itself. Every request it makes — `fetch`/XHR, a
//! dynamically inserted `<script src>`, an ES module source — is queued here as a [`NetRequest`]
//! and performed by the embedder (the engine's net provider; on Android the browser-process broker
//! with its URL policy). Results come back through [`crate::ScriptHost::complete_net`].
//!
//! Module graphs load asynchronously: each module's source is compiled as it arrives, its static
//! imports are requested, and a root (a `<script type=module>`, an inserted module script, or a
//! dynamic `import()`) is instantiated and evaluated once its whole graph is compiled.

use std::collections::{HashMap, HashSet};

use blitz_dom::NodeId;
use blitz_traits::net::Url;

/// A network request made by page script, performed by the embedder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetRequest {
    pub id: u32,
    /// HTTP method in upper case (`GET`, `POST`, ...).
    pub method: String,
    pub url: String,
}

pub(crate) enum NetKind {
    /// `fetch()` / `XMLHttpRequest`: answered through the prelude's `netDone` hook.
    Fetch,
    /// A classic `<script src>` inserted by script: run when it arrives, then `load`/`error`.
    ClassicScript(NodeId, String),
    /// The source of an ES module (keyed by absolute URL).
    Module(String),
}

#[derive(Default)]
pub(crate) struct Net {
    pub queue: Vec<NetRequest>,
    next_id: u32,
    pub kinds: HashMap<u32, NetKind>,
}

impl Net {
    pub fn request(&mut self, method: &str, url: &str, kind: NetKind) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.queue.push(NetRequest { id, method: method.to_ascii_uppercase(), url: url.to_owned() });
        self.kinds.insert(id, kind);
        id
    }
}

pub(crate) enum ModState {
    Fetching,
    /// Compiled; with the absolute URLs of its static imports.
    Ready(v8::Global<v8::Module>, Vec<String>),
    Failed(String),
}

pub(crate) enum RootKind {
    /// A `<script type=module>` from the document; run by the engine in document order.
    Document,
    /// A module script inserted by page script: run as soon as ready, then `load`/`error`.
    Element(NodeId),
    /// `import()`: settle this promise with the module namespace.
    Dynamic(v8::Global<v8::PromiseResolver>),
}

pub(crate) struct ModRoot {
    pub url: String,
    pub kind: RootKind,
    pub done: bool,
}

#[derive(Default)]
pub(crate) struct Modules {
    pub map: HashMap<String, ModState>,
    /// Module identity hash -> URL (the resolve callback only gets the referrer module).
    pub by_hash: HashMap<i32, String>,
    pub roots: Vec<ModRoot>,
    pub inline_seq: u32,
}

/// Status of a module graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphStatus {
    Pending,
    Ready,
    Failed(String),
}

impl Modules {
    pub fn graph_status(&self, root: &str) -> GraphStatus {
        let mut seen = HashSet::new();
        let mut stack = vec![root.to_owned()];
        let mut pending = false;
        while let Some(url) = stack.pop() {
            if !seen.insert(url.clone()) {
                continue;
            }
            match self.map.get(&url) {
                None | Some(ModState::Fetching) => pending = true,
                Some(ModState::Failed(e)) => return GraphStatus::Failed(e.clone()),
                Some(ModState::Ready(_, deps)) => stack.extend(deps.iter().cloned()),
            }
        }
        if pending { GraphStatus::Pending } else { GraphStatus::Ready }
    }
}

/// Resolve a module specifier against the referrer's URL. Relative (`./`, `../`, `/`) and absolute
/// URLs are supported; bare specifiers need an import map, which is not implemented yet.
pub(crate) fn resolve_specifier(spec: &str, base: &str) -> Result<String, String> {
    if let Ok(abs) = Url::parse(spec) {
        return Ok(abs.to_string());
    }
    if spec.starts_with('/') || spec.starts_with("./") || spec.starts_with("../") {
        let base = Url::parse(base).map_err(|e| format!("Bad module base URL {base}: {e}"))?;
        return base.join(spec).map(|u| u.to_string()).map_err(|e| format!("Bad module specifier '{spec}': {e}"));
    }
    Err(format!("Failed to resolve module specifier '{spec}': bare specifiers need an import map (not supported yet)"))
}

/// HTTP status code carried in a broker error such as "HTTP 404", so `fetch` can resolve with a
/// non-OK `Response` instead of rejecting (only network failures reject).
pub(crate) fn http_status_of(error: &str) -> Option<u16> {
    let i = error.find("HTTP ")?;
    error[i + 5..].get(..3)?.parse().ok().filter(|c| (100..600).contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specifiers() {
        let base = "https://a.test/app/main.js";
        assert_eq!(resolve_specifier("./x.js", base).unwrap(), "https://a.test/app/x.js");
        assert_eq!(resolve_specifier("../x.js", base).unwrap(), "https://a.test/x.js");
        assert_eq!(resolve_specifier("/x.js", base).unwrap(), "https://a.test/x.js");
        assert_eq!(resolve_specifier("https://cdn.test/y.js", base).unwrap(), "https://cdn.test/y.js");
        assert!(resolve_specifier("react", base).is_err());
        assert_eq!(http_status_of("HTTP 404"), Some(404));
        assert_eq!(http_status_of("java.io.IOException: HTTP 503 (also with a Chrome user agent)"), Some(503));
        assert_eq!(http_status_of("Unable to resolve host"), None);
    }
}
