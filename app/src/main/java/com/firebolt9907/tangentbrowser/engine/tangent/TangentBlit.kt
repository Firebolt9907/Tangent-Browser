package com.firebolt9907.tangentbrowser.engine.tangent

import android.view.Surface
import java.nio.ByteBuffer

/**
 * Browser-process frame copy (`libtangent_blit.so`, a few hundred KB: no engine, no V8). The
 * sandboxed renderer cannot use Surface buffers, so it draws into shared memory and this copies a
 * finished frame into the page's Surface.
 */
internal object TangentBlit {
    init {
        System.loadLibrary("tangent_blit")
    }

    /** 0 on success, negative on failure. [frame] is a direct buffer of width*height*4 RGBA bytes. */
    @JvmStatic external fun nativeBlit(surface: Surface, frame: ByteBuffer, width: Int, height: Int): Int
}
