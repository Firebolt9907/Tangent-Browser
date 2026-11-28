package com.firebolt9907.tangentbrowser.engine.tangent

import android.util.Log
import android.view.Surface

/**
 * JNI surface of `libtangent_engine.so` (Rust crate `engine/crates/tangent-engine-android`).
 *
 * Contract (mirrors the crate's module docs): a handle is used only on [TangentEngineThread],
 * destroyed exactly once, and `0` is never passed as a live handle. [TangentEnginePage] is the
 * only caller and enforces this.
 */
internal object TangentNative {
    // Loaded only where natives are called: the sandboxed renderer process. The browser process
    // never maps the engine (or V8) into its address space.
    init {
        System.loadLibrary("tangent_engine")
    }

    /**
     * Whether this APK contains the engine (false when built without a Rust toolchain). Checks the
     * packaged library without loading it, so it is safe to call from the browser process.
     */
    fun isPackaged(context: android.content.Context): Boolean {
        val found = (context.classLoader as? dalvik.system.BaseDexClassLoader)?.findLibrary("tangent_engine") != null
        if (!found) Log.w("TangentEngine", "libtangent_engine.so not packaged")
        return found
    }

    /** [assets] resolves subresources (images, stylesheets) within the packaged test pages. */
    @JvmStatic external fun nativeCreate(
        html: String, baseUrl: String?, width: Int, height: Int, scale: Float, assets: android.content.res.AssetManager?,
        hostFetched: Boolean,
    ): Long
    /** Queued subresource requests: lines of "id\turl", or null. */
    @JvmStatic external fun nativeTakeResourceRequests(handle: Long): String?
    /** Deliver a brokered body: [fd] ownership passes to native (or -1 with [error]). */
    @JvmStatic external fun nativeDeliverResource(handle: Long, id: Long, fd: Int, error: String?)
    @JvmStatic external fun nativeDestroy(handle: Long)
    @JvmStatic external fun nativeResize(handle: Long, width: Int, height: Int, scale: Float)
    @JvmStatic external fun nativeScrollBy(handle: Long, dx: Float, dy: Float): Boolean
    @JvmStatic external fun nativeScrollY(handle: Long): Float
    @JvmStatic external fun nativeTap(handle: Long, x: Float, y: Float): String?
    @JvmStatic external fun nativeTitle(handle: Long): String?
    @JvmStatic external fun nativeNeedsFrame(handle: Long): Boolean
    @JvmStatic external fun nativeTrimMemory(handle: Long)

    /** Ms until the next script timer is due, or -1 when none is pending. */
    @JvmStatic external fun nativeNextTimerMs(handle: Long): Double
    @JvmStatic external fun nativeRunTimers(handle: Long)
    /** Console output since last call: lines of "level\ttext", or null. */
    @JvmStatic external fun nativeTakeConsole(handle: Long): String?

    /** Microseconds of engine work, `-1` if nothing needed drawing, `-2` on a surface error. */
    @JvmStatic external fun nativeRenderToSurface(handle: Long, surface: Surface): Long
}
