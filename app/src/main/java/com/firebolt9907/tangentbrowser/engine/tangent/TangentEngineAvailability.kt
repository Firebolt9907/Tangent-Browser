package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.Context
import android.os.Build
import android.util.Log

/**
 * Whether the Tangent engine can run on this build/device — checked WITHOUT loading it.
 *
 * Must stay separate from [TangentNative]: touching that object runs its `init`, which loads
 * libtangent_engine.so (the engine + V8). That library belongs only in the sandboxed renderer
 * process; loading it into the browser process (next to GeckoView) crashed the Settings sheet.
 */
object TangentEngineAvailability {
    /**
     * API 28: the engine links getrandom/aligned_alloc (API 28 in bionic), and the renderer sandbox
     * hands frames over in SharedMemory (27). Enforced at build time by check-android-symbols.sh.
     */
    const val MIN_SDK = 28

    fun isAvailable(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < MIN_SDK) return false
        val loader = context.classLoader as? dalvik.system.BaseDexClassLoader ?: return false
        val found = loader.findLibrary("tangent_engine") != null && loader.findLibrary("tangent_blit") != null
        if (!found) Log.w("TangentEngine", "Tangent engine libraries not packaged in this build")
        return found
    }
}
