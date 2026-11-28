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
