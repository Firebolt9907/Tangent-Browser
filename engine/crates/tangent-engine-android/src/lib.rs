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
) -> jlong {
    let html = opt_string(&mut env, &html).unwrap_or_default();
    let base = opt_string(&mut env, &base_url);
    let vp = ViewportSize::new(width.max(1) as u32, height.max(1) as u32, scale);
    Box::into_raw(Box::new(Page::load_html(&html, base.as_deref(), vp))) as jlong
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
