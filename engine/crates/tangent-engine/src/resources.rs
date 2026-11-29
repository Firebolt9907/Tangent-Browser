//! Subresource loading (images, stylesheets, fonts) through a host-supplied [`ResourceLoader`].
//!
//! The engine never touches the filesystem or network itself: the host decides what a URL may
//! resolve to (on Android: packaged assets only, via `TangentUrlPolicy`'s rules mirrored in the
//! JNI loader). Loads are currently synchronous, which is only acceptable for local resources;
//! network loading must become asynchronous (ROADMAP M4).

use std::sync::Arc;

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};

/// Resolves a subresource URL to bytes, or an error message (reported, never silently dropped).
pub trait ResourceLoader: Send + Sync + 'static {
    fn load(&self, url: &str) -> Result<Vec<u8>, String>;
}

impl<F> ResourceLoader for F
where
    F: Fn(&str) -> Result<Vec<u8>, String> + Send + Sync + 'static,
{
    fn load(&self, url: &str) -> Result<Vec<u8>, String> {
        self(url)
    }
}

/// Shared between the provider (inside the document) and the page.
#[derive(Default)]
pub(crate) struct LoadStats {
    pub errors: std::sync::Mutex<Vec<String>>,
    /// Completed fetches; a change during `resolve` means newly delivered resources (e.g. an
    /// image referenced by a just-loaded stylesheet) need another style/layout pass.
    pub completed: std::sync::atomic::AtomicUsize,
}

pub(crate) struct LoaderNetProvider {
    loader: Arc<dyn ResourceLoader>,
    stats: Arc<LoadStats>,
}

impl LoaderNetProvider {
    pub(crate) fn new(loader: Arc<dyn ResourceLoader>) -> (Self, Arc<LoadStats>) {
        let stats = Arc::new(LoadStats::default());
        (Self { loader, stats: stats.clone() }, stats)
    }
}

impl NetProvider for LoaderNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        match self.loader.load(&url) {
            Ok(bytes) => handler.bytes(url, Bytes::from(bytes)),
            Err(e) => {
                self.stats.errors.lock().unwrap().push(format!("Failed to load {url}: {e}"));
                handler.error(url, e);
            }
        }
        self.stats.completed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Asynchronous subresource loading driven by the host, for network pages.
///
/// Requests made by the document (during parsing or style resolution) are queued here instead of
/// being fetched; the host drains them with [`crate::Page::take_resource_requests`], fetches them
/// however it likes (on Android: in the browser process, never in the sandboxed renderer) and hands
/// results back with [`crate::Page::deliver_resource`]. No thread, timer or poll lives in the engine.
#[derive(Default)]
pub(crate) struct HostNetState {
    next_id: std::sync::atomic::AtomicU64,
    pending: std::sync::Mutex<std::collections::HashMap<u64, (String, Box<dyn NetHandler>)>>,
    queued: std::sync::Mutex<Vec<(u64, String)>>,
}

pub(crate) struct HostNetProvider(pub(crate) Arc<HostNetState>);

impl NetProvider for HostNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        // data: URLs carry their bytes inline: never sent to the broker (which refuses them).
        if url.starts_with("data:") {
            match decode_data_url(&url) {
                Some(bytes) => handler.bytes(url, Bytes::from(bytes)),
                None => handler.error(url, "Malformed data: URL".into()),
            }
            return;
        }
        let id = self.0.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        self.0.pending.lock().unwrap().insert(id, (url.clone(), handler));
        self.0.queued.lock().unwrap().push((id, url));
    }
}

impl HostNetState {
    pub(crate) fn take_requests(&self) -> Vec<(u64, String)> {
        std::mem::take(&mut *self.queued.lock().unwrap())
    }

    /// Returns false for an unknown/duplicate id (ignored: a renderer must not trust the host
    /// blindly either, and a late delivery after navigation is normal).
    pub(crate) fn deliver(&self, id: u64, result: Result<Vec<u8>, String>) -> Result<bool, String> {
        let Some((url, handler)) = self.pending.lock().unwrap().remove(&id) else { return Ok(false) };
        match result {
            Ok(bytes) => {
                handler.bytes(url, Bytes::from(bytes));
                Ok(true)
            }
            Err(e) => {
                handler.error(url.clone(), e.clone());
                Err(format!("Failed to load {url}: {e}"))
            }
        }
    }
}

/// Completed script-initiated requests (fetch/XHR, inserted scripts, module sources), by the
/// script host's request id; drained by `Page` into `ScriptHost::complete_net`.
pub(crate) type ScriptNetDone = Arc<std::sync::Mutex<Vec<(u32, Result<Vec<u8>, String>)>>>;

pub(crate) struct ScriptNetFetch {
    pub id: u32,
    pub done: ScriptNetDone,
}

impl NetHandler for ScriptNetFetch {
    fn bytes(self: Box<Self>, _url: String, bytes: Bytes) {
        self.done.lock().unwrap().push((self.id, Ok(bytes.to_vec())));
    }
    fn error(self: Box<Self>, _url: String, error: String) {
        self.done.lock().unwrap().push((self.id, Err(error)));
    }
}

/// One document script, in document order.
pub(crate) enum ScriptSlot {
    /// A `<script type=module>`: a handle into the script host's module roots.
    Module(usize),
    /// Source (or a reason it cannot run), plus the URL for external scripts.
    Ready(Result<String, String>, Option<String>),
    /// External script still being fetched.
    Pending(String, Arc<std::sync::Mutex<Option<Result<String, String>>>>),
}

impl ScriptSlot {
    /// `(source-or-error, external url)` if this script can run now.
    pub(crate) fn take_ready(&self) -> Option<(Result<String, String>, Option<String>)> {
        match self {
            ScriptSlot::Ready(r, url) => Some((r.clone(), url.clone())),
            ScriptSlot::Module(_) => None, // handled by Page::pump_scripts
            ScriptSlot::Pending(url, cell) => {
                let r = cell.lock().unwrap().clone()?;
                Some((r.map_err(|e| format!("Failed to load script {url}: {e}")), Some(url.clone())))
            }
        }
    }
}

pub(crate) struct ScriptFetch(pub(crate) Arc<std::sync::Mutex<Option<Result<String, String>>>>);

impl NetHandler for ScriptFetch {
    fn bytes(self: Box<Self>, _url: String, bytes: Bytes) {
        *self.0.lock().unwrap() = Some(Ok(String::from_utf8_lossy(&bytes).into_owned()));
    }
    fn error(self: Box<Self>, _url: String, error: String) {
        *self.0.lock().unwrap() = Some(Err(error));
    }
}

/// Decode a `data:` URL's payload (RFC 2397: optional `;base64`, otherwise percent-encoded).
pub(crate) fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let bytes = percent_decode(data);
    if meta.trim_end().to_ascii_lowercase().ends_with(";base64") {
        base64_decode(&bytes)
    } else {
        Some(bytes)
    }
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16)) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0u32);
    for &c in input {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn data_urls() {
        assert_eq!(super::decode_data_url("data:text/javascript;base64,d2luZG93Lng9MQ==").unwrap(), b"window.x=1");
        assert_eq!(super::decode_data_url("data:,a%20b").unwrap(), b"a b");
        assert_eq!(super::decode_data_url("data:application/x-javascript; charset=utf-8;base64,YQ==").unwrap(), b"a");
        assert!(super::decode_data_url("nope").is_none());
    }
}
