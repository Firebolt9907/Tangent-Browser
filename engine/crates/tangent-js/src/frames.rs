//! `<iframe>` documents with script.
//!
//! Blitz renders a sub-document attached to an iframe element; Tangent creates that document
//! itself (as a shared `Rc<RefCell<HtmlDocument>>`) so the frame also gets its own V8 context
//! (a separate realm with its own globals and DOM bindings) that operates on the same document.
//! Same-origin frames share the parent's security token, so `iframe.contentWindow` /
//! `contentDocument` are directly scriptable (Speedometer and many apps depend on it); cross-origin
//! frames get a different token and V8 refuses access.
//!
//! A frame runs its own document-script pipeline (classic scripts in order, modules deferred,
//! then `DOMContentLoaded`/`load`), after which the parent fires `load` on the `<iframe>`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use blitz_dom::{BaseDocument, DocGuard, DocGuardMut, NodeId};
use blitz_html::HtmlDocument;

use crate::ScriptHost;

/// Builds a frame's document from (html, url); supplied by the engine so frames share its net
/// provider and settings.
pub type FrameFactory = Rc<dyn Fn(&str, &str) -> HtmlDocument>;

/// Maximum frame nesting (also guards self-embedding pages).
pub(crate) const MAX_FRAME_DEPTH: usize = 6;

/// The frame document as Blitz sees it: a view of the document shared with the frame's script.
pub(crate) struct SharedFrameDoc(pub Rc<RefCell<HtmlDocument>>);

impl blitz_dom::Document for SharedFrameDoc {
    fn inner(&self) -> DocGuard<'_> {
        DocGuard::RefCell(std::cell::Ref::map(self.0.borrow(), |d| {
            let base: &BaseDocument = d;
            base
        }))
    }
    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        DocGuardMut::RefCell(std::cell::RefMut::map(self.0.borrow_mut(), |d| {
            let base: &mut BaseDocument = d;
            base
        }))
    }
}

pub(crate) struct ChildFrame {
    /// The `<iframe>` element in the parent document.
    pub iframe: NodeId,
    pub host: ScriptHost,
    /// `load` has been fired at the iframe.
    pub loaded: bool,
}

/// One script of a frame document's pipeline.
pub(crate) enum Slot {
    Inline(String),
    /// External classic script: (url, request id); the body arrives in `doc_script_results`.
    External(String, u32),
    Module(usize),
    Unsupported(String),
}

#[derive(Default)]
pub(crate) struct DocPipeline {
    pub queue: VecDeque<(NodeId, Slot)>,
    pub load_fired: bool,
}

/// Origin of a URL for the V8 security token (`about:` URLs inherit the parent's).
pub(crate) fn origin_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    match u.scheme() {
        "http" | "https" | "file" => Some(u.origin().ascii_serialization()),
        _ => None,
    }
}
