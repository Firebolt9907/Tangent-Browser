//! `libtangent_blit.so` — the only native code the **browser** process loads for the Tangent
//! engine. The sandboxed renderer (an `isolatedProcess`) may not touch graphics buffers (SELinux
//! denies `isolated_app` the gralloc allocator), so it draws into shared memory and this copies the
//! finished frame into the page's `Surface`. No engine, no V8, no page data parsing here.

use jni::JNIEnv;
use jni::objects::{JByteBuffer, JClass, JObject};
use jni::sys::jint;

/// Copy a tightly packed RGBA frame (`width * height * 4` bytes in a direct ByteBuffer) into
/// `surface`. Returns 0 on success, negative on failure.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_firebolt9907_tangentbrowser_engine_tangent_TangentBlit_nativeBlit(
    env: JNIEnv,
    _class: JClass,
    surface: JObject,
    frame: JByteBuffer,
    width: jint,
    height: jint,
) -> jint {
    if width <= 0 || height <= 0 {
        return -1;
    }
    let (w, h) = (width as usize, height as usize);
    let (Ok(ptr), Ok(cap)) = (env.get_direct_buffer_address(&frame), env.get_direct_buffer_capacity(&frame)) else {
        return -1;
    };
    if cap < w * h * 4 || ptr.is_null() {
        return -1;
    }
    // SAFETY: the ByteBuffer is a live direct buffer of at least `cap` bytes (checked above); it is
    // only read, and the renderer does not write it while a blit is in flight (frames are
    // handed over one at a time: frameDone -> blit -> next vsync).
    let src = unsafe { std::slice::from_raw_parts(ptr as *const u8, w * h * 4) };
    imp::blit(&env, &surface, src, w, h)
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;
    use ndk::hardware_buffer_format::HardwareBufferFormat;
    use ndk::native_window::NativeWindow;

    pub fn blit(env: &JNIEnv, surface: &JObject, src: &[u8], w: usize, h: usize) -> jint {
        // SAFETY: live JNIEnv for this thread and a valid android.view.Surface local ref.
        let Some(window) = (unsafe { NativeWindow::from_surface(env.get_raw().cast(), surface.as_raw().cast()) }) else {
            return -2;
        };
        if window.set_buffers_geometry(w as i32, h as i32, Some(HardwareBufferFormat::R8G8B8A8_UNORM)).is_err() {
            return -2;
        }
        let Ok(mut guard) = window.lock(None) else { return -2 };
        if guard.format() != HardwareBufferFormat::R8G8B8A8_UNORM {
            return -2;
        }
        let Some(lines) = guard.lines() else { return -2 };
        for (y, dst) in lines.enumerate() {
            if y >= h {
                // Never post uninitialised rows: opaque white (the canvas colour).
                dst.iter_mut().for_each(|d| { d.write(0xff); });
                continue;
            }
            let row = &src[y * w * 4..(y + 1) * w * 4];
            let n = row.len().min(dst.len());
            for (d, s) in dst[..n].iter_mut().zip(&row[..n]) {
                d.write(*s);
            }
            dst[n..].iter_mut().for_each(|d| { d.write(0xff); });
        }
        0
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::*;
    pub fn blit(_env: &JNIEnv, _surface: &JObject, _src: &[u8], _w: usize, _h: usize) -> jint {
        -2
    }
}
