package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.ComponentCallbacks2
import android.content.Context
import com.firebolt9907.tangentbrowser.engine.api.BrowserEngine
import com.firebolt9907.tangentbrowser.engine.api.EngineBackendKind
import com.firebolt9907.tangentbrowser.engine.api.EngineCapabilities
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageView
import java.util.Collections
import java.util.WeakHashMap

/**
 * The experimental independent engine (Rust: html5ever + Stylo + Taffy + Parley + vello_cpu, via
 * `libtangent_engine.so`), with V8 JavaScript. Packaged documents only: no network, no sandbox. See
 * COMPATIBILITY.md / SECURITY.md before widening what it may load.
 */
class TangentBrowserEngine(context: Context) : BrowserEngine {
    private val appContext = context.applicationContext
    private val pages: MutableSet<TangentEnginePage> = Collections.newSetFromMap(WeakHashMap())

    override val kind = EngineBackendKind.TANGENT
    override val capabilities = EngineCapabilities(
        javascript = true, // V8; DOM subset per COMPATIBILITY.md
        network = false,
        webExtensions = false,
        sandboxedRenderer = false,
        safeForSensitiveBrowsing = false,
    )

    val isAvailable: Boolean get() = TangentNative.isAvailable

    override fun createPage(private: Boolean): EnginePage =
        TangentEnginePage(appContext.assets, private).also { pages += it }

    override fun createView(context: Context): EnginePageView = TangentPageView(context)

    override fun onTrimMemory(level: Int) {
        @Suppress("DEPRECATION") // Levels are deprecated on API 34+ but still delivered below it.
        val trim = level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND ||
            level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL
        if (trim) pages.toList().forEach { it.trimMemory() }
    }
}
