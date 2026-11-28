//! JNI binding for `tangent-engine`, loaded by
//! `com.firebolt9907.tangentbrowser.engine.tangent.TangentNative` as `libtangent_engine.so`.
//!
//! # Threading and handle invariants (the only `unsafe` contract in this crate)
//!
//! A page handle is a `Box<Page>` leaked into a `jlong`. The Kotlin side
//! (`TangentEngineThread`) guarantees:
//! 1. every call for a handle happens on the single engine thread, never concurrently;
//! 2. a handle is passed to `nativeDestroy` exactly once and never used afterwards;
//! 3. `0` is never passed as a live handle.
//!
//! Rust panics abort the process (`panic = "abort"` in release), so no unwinding crosses JNI.

use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use tangent_engine::{Page, TapResult, ViewportSize};

/// # Safety
/// `handle` must satisfy the module-level invariants.
unsafe fn page<'a>(handle: jlong) -> &'a mut Page {
    debug_assert!(handle != 0);
    unsafe { &mut *(handle as *mut Page) }
}

fn opt_string(env: &mut JNIEnv, s: &JString) -> Option<String> {
    if s.is_null() {
        return None;
    }
    env.get_string(s).ok().map(Into::into)
}

fn new_jstring(env: &mut JNIEnv, s: Option<String>) -> jstring {
    match s {
        Some(s) => env.new_string(s).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeCreate(
    mut env: JNIEnv,
    _class: JClass,
    html: JString,
    base_url: JString,
    width: jint,
    height: jint,
    scale: jfloat,
    assets: JObject,
) -> jlong {
    let html = opt_string(&mut env, &html).unwrap_or_default();
    let base = opt_string(&mut env, &base_url);
    let vp = ViewportSize::new(width.max(1) as u32, height.max(1) as u32, scale);
    let loader = asset_loader::new(&mut env, &assets);
    Box::into_raw(Box::new(Page::load_html_with(&html, base.as_deref(), vp, loader))) as jlong
}

/// Packaged-asset loader for subresources. Mirrors `TangentUrlPolicy`: only
/// `file:///android_asset/engine-preview/…` (the URL is already normalised by the URL parser, so
/// `..` cannot escape the prefix).
pub const ASSET_SCOPE: &str = "file:///android_asset/engine-preview/";

pub fn asset_path(url: &str) -> Result<&str, String> {
    let rest = url.strip_prefix(ASSET_SCOPE).ok_or("outside the built-in test pages")?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    if rest.is_empty() || rest.contains('\\') || rest.split('/').any(|seg| seg == ".." || seg == ".") {
        return Err("invalid asset path".into());
    }
    Ok(&url["file:///android_asset/".len()..url.len() - (url.len() - ASSET_SCOPE.len() - rest.len())])
}

#[cfg(target_os = "android")]
mod asset_loader {
    use super::*;
    use std::{ffi::CString, io::Read, ptr::NonNull, sync::Arc};
    use tangent_engine::ResourceLoader;

    struct AssetLoader {
        mgr: NonNull<ndk_sys::AAssetManager>,
        /// Keeps the Java AssetManager (and so the native one) alive while pages use it.
        _java: jni::objects::GlobalRef,
    }
    // SAFETY: AAssetManager is documented thread-safe; the global ref pins its owner.
    unsafe impl Send for AssetLoader {}
    unsafe impl Sync for AssetLoader {}

    impl ResourceLoader for AssetLoader {
        fn load(&self, url: &str) -> Result<Vec<u8>, String> {
            let path = asset_path(url)?;
            let c = CString::new(path).map_err(|_| "invalid asset path")?;
            // SAFETY: `mgr` is valid for as long as `_java` is held (see struct docs).
            let mgr = unsafe { ndk::asset::AssetManager::from_ptr(self.mgr) };
            let mut asset = mgr.open(&c).ok_or_else(|| format!("not packaged: {path}"))?;
            let mut bytes = Vec::with_capacity(asset.length());
            asset.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            Ok(bytes)
        }
    }

    pub fn new(env: &mut JNIEnv, assets: &JObject) -> Option<Arc<dyn ResourceLoader>> {
        if assets.is_null() {
            return None;
        }
        let global = env.new_global_ref(assets).ok()?;
        // SAFETY: `env` is this thread's live JNIEnv and `assets` a live android.content.res.AssetManager.
        let mgr = unsafe { ndk_sys::AAssetManager_fromJava(env.get_raw().cast(), assets.as_raw().cast()) };
        Some(Arc::new(AssetLoader { mgr: NonNull::new(mgr)?, _java: global }))
    }
}

#[cfg(not(target_os = "android"))]
mod asset_loader {
    use super::*;
    pub fn new(_env: &mut JNIEnv, _assets: &JObject) -> Option<std::sync::Arc<dyn tangent_engine::ResourceLoader>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::asset_path;

    #[test]
    fn asset_scope_is_enforced() {
        assert_eq!(asset_path("file:///android_asset/engine-preview/img/a.png"), Ok("engine-preview/img/a.png"));
        assert_eq!(asset_path("file:///android_asset/engine-preview/a.css?v=1#x"), Ok("engine-preview/a.css"));
        assert!(asset_path("file:///android_asset/extensions/reader/manifest.json").is_err());
        assert!(asset_path("https://example.com/a.png").is_err());
        assert!(asset_path("file:///android_asset/engine-preview/../reader_rules.json").is_err());
        assert!(asset_path("file:///android_asset/engine-preview/").is_err());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeDestroy(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        // SAFETY: invariant 2 — the handle came from `nativeCreate` and is destroyed once.
        drop(unsafe { Box::from_raw(handle as *mut Page) });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeResize(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    width: jint,
    height: jint,
    scale: jfloat,
) {
    let p = unsafe { page(handle) };
    p.resize(ViewportSize::new(width.max(1) as u32, height.max(1) as u32, scale));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeScrollBy(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    dx: jfloat,
    dy: jfloat,
) -> jboolean {
    if unsafe { page(handle) }.scroll_by(dx, dy) { JNI_TRUE } else { JNI_FALSE }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeScrollY(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jfloat {
    unsafe { page(handle) }.scroll_offset().1 as jfloat
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeTap(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) -> jstring {
    let href = match unsafe { page(handle) }.tap(x, y) {
        TapResult::Link { href } => Some(href),
        TapResult::None => None,
    };
    new_jstring(&mut env, href)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeTitle(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let t = unsafe { page(handle) }.title();
    new_jstring(&mut env, t)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeNeedsFrame(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jboolean {
    if unsafe { page(handle) }.needs_frame() { JNI_TRUE } else { JNI_FALSE }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeTrimMemory(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    unsafe { page(handle) }.trim_memory();
}

/// Milliseconds until the next script timer is due, or `-1` when none is pending (schedule nothing).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeNextTimerMs(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jni::sys::jdouble {
    unsafe { page(handle) }.next_timer_ms().unwrap_or(-1.0)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeRunTimers(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    unsafe { page(handle) }.run_timers();
}

/// Page console output since the last call, one `level\ttext` entry per line, or null if none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeTakeConsole(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let msgs = unsafe { page(handle) }.take_console();
    if msgs.is_empty() {
        return std::ptr::null_mut();
    }
    let joined = msgs.iter().map(|(l, t)| format!("{l}\t{}", t.replace('\n', " "))).collect::<Vec<_>>().join("\n");
    new_jstring(&mut env, Some(joined))
}

/// Render into an `android.view.Surface` if the page has damage. Returns the frame's total
/// engine time in microseconds, `-1` when there was nothing to draw (no buffer was dequeued,
/// so the compositor does no work either), or `-2` on a surface error.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeRenderToSurface(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    surface: JObject,
) -> jlong {
    let p = unsafe { page(handle) };
    if !p.needs_frame() {
        return -1;
    }
    surface::render(env, p, surface)
}

#[cfg(target_os = "android")]
mod surface {
    use super::*;
    use ndk::hardware_buffer_format::HardwareBufferFormat;
    use ndk::native_window::NativeWindow;

    pub fn render(env: JNIEnv, p: &mut Page, surface: JObject) -> jlong {
        // SAFETY: `env` is the live JNIEnv for this thread and `surface` a valid local ref to an
        // android.view.Surface for the duration of this call (guaranteed by the JNI caller).
        let Some(window) =
            (unsafe { NativeWindow::from_surface(env.get_raw().cast(), surface.as_raw().cast()) })
        else {
            return -2;
        };
        let vp = p.viewport();
        if window
            .set_buffers_geometry(vp.width as i32, vp.height as i32, Some(HardwareBufferFormat::R8G8B8A8_UNORM))
            .is_err()
        {
            return -2;
        }
        let Ok(mut guard) = window.lock(None) else { return -2 };
        // We asked for RGBA_8888; refuse anything else rather than mis-index the buffer.
        if guard.format() != HardwareBufferFormat::R8G8B8A8_UNORM {
            return -2;
        }
        // `lines()` yields exactly the visible width of each row (stride padding excluded).
        let Some(mut lines) = guard.lines() else { return -2 };
        let stats = p.render_rows(|_y, row| {
            let Some(dst) = lines.next() else { return };
            let n = row.len().min(dst.len());
            for (d, s) in dst[..n].iter_mut().zip(&row[..n]) {
                d.write(*s);
            }
            // If a racing resize made the buffer wider than the frame, never post uninitialised
            // memory: fill the remainder with opaque white (the canvas colour).
            for d in &mut dst[n..] {
                d.write(0xff);
            }
        });
        // Rows the frame did not cover (buffer taller than the viewport): same rule.
        for dst in lines {
            for d in dst.iter_mut() {
                d.write(0xff);
            }
        }
        drop(guard); // unlock + post
        stats.map_or(-1, |s| (s.resolve_us + s.paint_us) as jlong)
    }
}

#[cfg(not(target_os = "android"))]
mod surface {
    use super::*;
    pub fn render(_env: JNIEnv, _p: &mut Page, _surface: JObject) -> jlong {
        -2
    }
}
