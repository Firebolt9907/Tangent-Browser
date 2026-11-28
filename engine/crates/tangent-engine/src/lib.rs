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

use std::time::Instant;

use anyrender::{ImageRenderer, PaintScene};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, DocumentConfig, LocalName};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};

pub mod damage;
pub use damage::Damage;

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
}

/// One document. Not `Send`-shared: a page is driven from a single engine thread.
pub struct Page {
    doc: HtmlDocument,
    renderer: VelloCpuImageRenderer,
    viewport: ViewportSize,
    damage: Damage,
    /// Scratch buffer reused across frames to avoid a per-frame allocation.
    scratch: Vec<u8>,
}

impl Page {
    /// Parse `html` and prepare it for rendering at `viewport`. `base_url` resolves relative links.
    ///
    /// No network: external resources are not fetched yet (no net provider is installed), so
    /// `<link rel=stylesheet>` and `<img>` with remote URLs are skipped. This is reported as
    /// unsupported in COMPATIBILITY.md rather than silently faked.
    pub fn load_html(html: &str, base_url: Option<&str>, viewport: ViewportSize) -> Self {
        let config = DocumentConfig {
            viewport: Some(blitz_viewport(viewport)),
            base_url: base_url.map(str::to_owned),
            ..Default::default()
        };
        let doc = HtmlDocument::from_html(html, config);
        Self {
            doc,
            renderer: VelloCpuImageRenderer::new(viewport.width, viewport.height),
            viewport,
            damage: Damage::ALL,
            scratch: Vec::new(),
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
        self.doc.set_viewport(blitz_viewport(viewport));
        self.renderer.resize(viewport.width, viewport.height);
        self.damage |= Damage::ALL;
    }

    /// Scroll the root viewport offset by a delta in **physical pixels** (positive `dy` scrolls
    /// down, like `View.scrollBy`; a finger dragging up by N px is `dy = N`). Returns
    /// true when the scroll position actually changed (false at the document edges), so the
    /// host can stop flinging and avoid scheduling a pointless frame.
    pub fn scroll_by(&mut self, dx_px: f32, dy_px: f32) -> bool {
        self.ensure_resolved();
        let s = self.viewport.scale as f64;
        let changed = self.doc.scroll_viewport_by_has_changed(-dx_px as f64 / s, -dy_px as f64 / s);
        if changed {
            self.damage |= Damage::PAINT;
        }
        changed
    }

    /// Current viewport scroll offset in CSS pixels.
    pub fn scroll_offset(&self) -> (f64, f64) {
        let p = self.doc.viewport_scroll();
        (p.x, p.y)
    }

    /// Total document height in CSS pixels (after layout).
    pub fn content_height(&mut self) -> f32 {
        self.ensure_resolved();
        let l = self.doc.root_element().final_layout();
        l.size.height
    }

    /// Resolve a tap at physical-pixel coordinates.
    pub fn tap(&mut self, x_px: f32, y_px: f32) -> TapResult {
        self.ensure_resolved();
        let s = self.viewport.scale;
        // `hit` takes document (layout) coordinates, so add the viewport scroll. (Blitz's
        // `element_from_point` does not account for scroll — taps landed on the wrong element.)
        let (sx, sy) = self.scroll_offset();
        let Some(hit) = self.doc.hit(x_px / s + sx as f32, y_px / s + sy as f32) else {
            return TapResult::None;
        };
        let mut id = hit.node_id;
        let href_attr = LocalName::from("href");
        loop {
            let Some(node) = self.doc.get_node(id) else { return TapResult::None };
            if let Some(el) = node.element_data()
                && &*el.name.local == "a"
                && let Some(href) = el.attr(href_attr.clone())
            {
                let resolved = self
                    .doc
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

    /// Document `<title>` text, if any.
    pub fn title(&self) -> Option<String> {
        let doc: &BaseDocument = &self.doc;
        let title_id = doc.query_selector("title").ok().flatten()?;
        let text = doc.get_node(title_id)?.text_content();
        let t = text.trim();
        (!t.is_empty()).then(|| t.to_owned())
    }

    /// Rasterise into `out` (RGBA8, premultiplied, tightly packed rows of `stride` bytes) if
    /// anything changed since the last frame. Returns `None` — doing no work — otherwise.
    ///
    /// `stride` may exceed `width * 4` (Android `ANativeWindow_Buffer.stride` padding).
    pub fn render(&mut self, out: &mut [u8], stride: usize) -> Option<FrameStats> {
        if self.damage.is_empty() {
            return None;
        }
        let ViewportSize { width, height, scale } = self.viewport;
        let row = width as usize * 4;
        assert!(stride >= row, "stride {stride} < row bytes {row}");
        assert!(out.len() >= stride * (height as usize - 1) + row, "output buffer too small");

        let t0 = Instant::now();
        let resolved = self.ensure_resolved();
        let t1 = Instant::now();

        let doc: &mut BaseDocument = &mut self.doc;
        // The CSS canvas defaults to white when the root sets no background. Painting it here also
        // keeps every output pixel opaque, which the opaque SurfaceView layer requires (otherwise
        // a background-less page shows as black).
        let paint = |scene: &mut <VelloCpuImageRenderer as ImageRenderer>::ScenePainter<'_>| {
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
        };
        if stride == row {
            self.renderer.render(
                paint,
                &mut out[..row * height as usize],
            );
        } else {
            self.scratch.resize(row * height as usize, 0);
            self.renderer.render(paint, &mut self.scratch,
            );
            for (y, src) in self.scratch.chunks_exact(row).enumerate() {
                out[y * stride..y * stride + row].copy_from_slice(src);
            }
        }
        let t2 = Instant::now();
        self.damage = Damage::empty();
        Some(FrameStats {
            resolve_us: if resolved { (t1 - t0).as_micros() as u64 } else { 0 },
            paint_us: (t2 - t1).as_micros() as u64,
        })
    }

    /// Like [`render`](Self::render) but rasterises into the page's reusable scratch buffer and
    /// hands each tightly-packed RGBA row to `sink(y, row)`. Used by platform bindings whose
    /// destination memory cannot soundly be viewed as `&mut [u8]` (e.g. a locked
    /// `ANativeWindow` buffer, which Rust must treat as possibly uninitialised).
    pub fn render_rows(&mut self, mut sink: impl FnMut(usize, &[u8])) -> Option<FrameStats> {
        if self.damage.is_empty() {
            return None;
        }
        let row = self.viewport.width as usize * 4;
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.resize(row * self.viewport.height as usize, 0);
        let stats = self.render(&mut scratch, row);
        for (y, r) in scratch.chunks_exact(row).enumerate() {
            sink(y, r);
        }
        self.scratch = scratch;
        stats
    }

    /// Release rasteriser caches and the scratch frame buffer (Android `onTrimMemory`). The DOM,
    /// styles and layout are kept. The next frame is a full repaint.
    pub fn trim_memory(&mut self) {
        self.scratch = Vec::new();
        self.renderer.reset();
        self.damage |= Damage::PAINT;
    }

    /// Convenience for tests/benchmarks: render the current state into a fresh tightly-packed
    /// buffer regardless of damage.
    pub fn render_to_vec(&mut self) -> Vec<u8> {
        self.damage |= Damage::PAINT;
        let mut buf = vec![0u8; self.viewport.width as usize * self.viewport.height as usize * 4];
        let stride = self.viewport.width as usize * 4;
        self.render(&mut buf, stride);
        buf
    }

    /// Run style + layout if damage requires it. Returns true if it ran.
    fn ensure_resolved(&mut self) -> bool {
        if self.damage.intersects(Damage::STYLE | Damage::LAYOUT) {
            self.doc.resolve(0.0);
            self.damage.remove(Damage::STYLE | Damage::LAYOUT);
            self.damage |= Damage::PAINT;
            true
        } else {
            false
        }
    }
}

fn blitz_viewport(v: ViewportSize) -> Viewport {
    Viewport::new(v.width, v.height, v.scale, ColorScheme::Light)
}
