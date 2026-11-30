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
    host_fetched: jboolean,
    cookies: JString,
    local_storage: JString,
) -> jlong {
    install_panic_hook();
    let html = opt_string(&mut env, &html).unwrap_or_default();
    let base = opt_string(&mut env, &base_url);
    let cookies = opt_string(&mut env, &cookies).unwrap_or_default();
    let local_storage = opt_string(&mut env, &local_storage).unwrap_or_default();
    let vp = ViewportSize::new(width.max(1) as u32, height.max(1) as u32, scale);
    let page = if host_fetched != JNI_FALSE {
        // Network page: subresources are brokered by the browser process (take/deliver below);
        // the browser's cookie view and localStorage snapshot apply before any script runs.
        Page::load_html_host_fetched_ctx(&html, base.as_deref(), vp, &cookies, &local_storage)
    } else {
        let loader = asset_loader::new(&mut env, &assets);
        Page::load_html_with(&html, base.as_deref(), vp, loader)
    };
    Box::into_raw(Box::new(page)) as jlong
}

/// Queued subresource requests as lines of `id\turl`, or null when none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeTakeResourceRequests(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let reqs = unsafe { page(handle) }.take_resource_requests();
    if reqs.is_empty() {
        return std::ptr::null_mut();
    }
    let lines = reqs.iter().map(|(id, url)| format!("{id}\t{url}")).collect::<Vec<_>>().join("\n");
    new_jstring(&mut env, Some(lines))
}

/// Script requests (fetch/XHR, inserted scripts, modules), one record per request:
/// `id US method US url US mode US destination US headers US base64(body) US credentials` with records separated
/// by RS (0x1E), fields by US (0x1F), and headers as `name GS value` pairs separated by FS (0x1C).
/// The browser-process broker parses this and applies CORS / private-network policy.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeTakeScriptRequests(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let reqs = unsafe { page(handle) }.take_script_requests();
    if reqs.is_empty() {
        return std::ptr::null_mut();
    }
    let records: Vec<String> = reqs
        .iter()
        .map(|r| {
            let headers: Vec<String> = r.headers.iter().map(|(k, v)| format!("{}\u{1d}{}", clean(k), clean(v))).collect();
            [r.id.to_string(), r.method.clone(), clean(&r.url), r.mode.to_owned(), r.destination.to_owned(), headers.join("\u{1c}"), base64(&r.body), r.credentials.clone()]
                .join("\u{1f}")
        })
        .collect();
    new_jstring(&mut env, Some(records.join("\u{1e}")))
}

/// Events from page script for the browser process: records `kind US data`, separated by RS.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeTakeHostEvents(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jstring {
    let events = unsafe { page(handle) }.take_host_events();
    if events.is_empty() {
        return std::ptr::null_mut();
    }
    let s = events.iter().map(|(k, d)| format!("{}\u{1f}{}", clean(k), d.replace(['\u{1e}'], ""))).collect::<Vec<_>>().join("\u{1e}");
    new_jstring(&mut env, Some(s))
}

/// A message from the browser process to page script (cookie view refresh, WebSocket events).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeHostMessage(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    kind: JString,
    data: JString,
) {
    let kind = opt_string(&mut env, &kind).unwrap_or_default();
    let data = opt_string(&mut env, &data).unwrap_or_default();
    unsafe { page(handle) }.host_message(&kind, &data);
}

/// Strip the separator control characters from a field (they cannot occur in valid URLs/headers).
fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '\u{1c}'..='\u{1f}')).collect()
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Answer a script request. `status` 0 with `error` set is a network/security failure (script
/// sees a network error). `headers` uses the encoding above; `fd` (ownership passes to us) is
/// the body, or -1 for none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeDeliverScriptResponse(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    id: jlong,
    status: jint,
    headers: JString,
    fd: jint,
    final_url: JString,
    error: JString,
) {
    let result = match opt_string(&mut env, &error) {
        Some(e) if !e.is_empty() => {
            if fd >= 0 {
                let _ = read_owned_fd(fd); // close it
            }
            Err(e)
        }
        _ => {
            let body = if fd >= 0 { read_owned_fd(fd) } else { Ok(Vec::new()) };
            body.map(|body| tangent_engine::NetResponse {
                status: status.clamp(0, 999) as u16,
                headers: opt_string(&mut env, &headers)
                    .unwrap_or_default()
                    .split('\u{1c}')
                    .filter_map(|p| p.split_once('\u{1d}'))
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()))
                    .collect(),
                body,
                url: opt_string(&mut env, &final_url).unwrap_or_default(),
            })
        }
    };
    unsafe { page(handle) }.deliver_script_response(id as u32, result);
}

/// Deliver a brokered resource. `fd` is a readable file descriptor whose ownership passes to us
/// (closed after reading), or -1 together with `error`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeDeliverResource(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    id: jlong,
    fd: jint,
    error: JString,
) {
    let result = if fd >= 0 {
        read_owned_fd(fd)
    } else {
        Err(opt_string(&mut env, &error).unwrap_or_else(|| "failed".into()))
    };
    unsafe { page(handle) }.deliver_resource(id as u64, result);
}

/// Hard cap on a single brokered resource (the broker enforces it too).
pub const MAX_RESOURCE_BYTES: u64 = 32 * 1024 * 1024;

#[cfg(unix)]
fn read_owned_fd(fd: jint) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    // SAFETY: the caller transferred ownership of `fd` (ParcelFileDescriptor.detachFd()); it is
    // closed when `file` drops and never used again on the Kotlin side.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut buf = Vec::new();
    file.take(MAX_RESOURCE_BYTES + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_RESOURCE_BYTES {
        return Err("resource too large".into());
    }
    Ok(buf)
}

#[cfg(not(unix))]
fn read_owned_fd(_fd: jint) -> Result<Vec<u8>, String> {
    Err("unsupported".into())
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
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeInvalidate(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    unsafe { page(handle) }.invalidate();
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

/// Render into a direct ByteBuffer (shared memory mapped from the browser process) if the page has
/// damage: tightly packed RGBA rows of `stride` bytes. Returns engine microseconds, or -1 when
/// nothing needed drawing (buffer untouched), or -2 on a bad buffer. This is the sandboxed path:
/// an isolated process cannot use Surface buffers (SELinux), so the browser blits the result.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentNative_nativeRenderToBuffer(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    buffer: jni::objects::JByteBuffer,
) -> jlong {
    let p = unsafe { page(handle) };
    if !p.needs_frame() {
        return -1;
    }
    let vp = p.viewport();
    let need = vp.width as usize * vp.height as usize * 4;
    let (Ok(ptr), Ok(cap)) = (env.get_direct_buffer_address(&buffer), env.get_direct_buffer_capacity(&buffer)) else {
        return -2;
    };
    if ptr.is_null() || cap < need {
        return -2;
    }
    // SAFETY: a live direct ByteBuffer of `cap >= need` bytes over shared memory we own a mapping
    // of. Shared memory is initialised (zero-filled at creation), so viewing it as &mut [u8] is
    // sound; the browser does not read it until we report frameDone.
    let out = unsafe { std::slice::from_raw_parts_mut(ptr, need) };
    p.render(out, vp.width as usize * 4).map_or(-1, |s| (s.resolve_us + s.paint_us) as jlong)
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

/// Panics abort the renderer (`panic = "abort"`). Before that happens, write the panic message to
/// logcat and register it as the process abort message, so it appears in the crash tombstone that
/// the browser's crash report (RendererCrashReports) captures — diagnosable without adb.
fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let msg = format!("tangent-engine panic: {info}");
            platform_log::abort_message(&msg);
            default(info);
        }));
    });
}

#[cfg(target_os = "android")]
mod platform_log {
    use std::ffi::{c_char, c_int, CString};
    unsafe extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
        fn android_set_abort_message(msg: *const c_char);
    }
    pub fn abort_message(msg: &str) {
        let Ok(c) = CString::new(msg.replace('\0', " ")) else { return };
        // SAFETY: valid NUL-terminated strings; liblog copies them. ANDROID_LOG_FATAL = 7.
        unsafe {
            __android_log_write(7, c"TangentEngine".as_ptr(), c.as_ptr());
            android_set_abort_message(c.as_ptr());
        }
    }
}

#[cfg(not(target_os = "android"))]
mod platform_log {
    pub fn abort_message(msg: &str) {
        eprintln!("{msg}");
    }
}
