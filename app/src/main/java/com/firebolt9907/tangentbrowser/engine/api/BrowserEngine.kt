package com.firebolt9907.tangentbrowser.engine.api

import android.content.Context
import android.view.View

/**
 * Engine-neutral browser-engine interface (Phase 2 of the engine migration, see ROADMAP.md).
 *
 * Rules for this package:
 * - No GeckoView or mozilla-components types may appear in any signature here. Backends adapt
 *   their native types in their own package (`engine/gecko`, `engine/tangent`).
 * - The existing browser UI still talks to mozilla-components directly; screens migrate onto this
 *   interface incrementally. Until a screen has migrated it keeps working exactly as before.
 * - Rendering surface, touch, scroll, zoom and IME are owned by the backend's [EnginePageView]
 *   (an Android [View]), which is how both GeckoView and the Tangent engine actually work: input
 *   must reach the compositor/scroller without a round-trip through app logic.
 */
interface BrowserEngine {
    val kind: EngineBackendKind
    val capabilities: EngineCapabilities

    /** Create a page (one browsing context). [private] pages must not persist any state. */
    fun createPage(private: Boolean = false): EnginePage

    /** Create the view that displays and receives input for whichever page is attached to it. */
    fun createView(context: Context): EnginePageView

    /** Forward of `ComponentCallbacks2.onTrimMemory`. */
    fun onTrimMemory(level: Int)
}

enum class EngineBackendKind { GECKO, TANGENT }

/**
 * What a backend really implements. UI must consult this instead of assuming parity; the Tangent
 * engine reports `false` for everything it does not do rather than pretending (COMPATIBILITY.md).
 */
data class EngineCapabilities(
    val javascript: Boolean,
    val network: Boolean,
    val webExtensions: Boolean,
    val sandboxedRenderer: Boolean,
    /** False until SECURITY.md's validation gates are met. Gate any real-world browsing on it. */
    val safeForSensitiveBrowsing: Boolean,
)

/**
 * Tiered tab lifecycle (ROADMAP.md → Tab lifecycle). Backends may treat adjacent tiers alike, but
 * must never do *more* work in a lower tier than in a higher one.
 */
enum class PageLifecycle {
    /** Visible; renders at display rate while content changes. */
    FOREGROUND,
    /** Hidden; no frames are produced, timers throttled. */
    BACKGROUND,
    /** No script/task execution; caches released. State fully retained. */
    FROZEN,
    /** Engine state released; only [NavigationState]/history kept for restoration. */
    DISCARDED,
}

enum class SecurityLevel { SECURE, INSECURE, LOCAL, UNKNOWN }

data class NavigationState(
    val url: String = "about:blank",
    val title: String = "",
    val canGoBack: Boolean = false,
    val canGoForward: Boolean = false,
    val loading: Boolean = false,
    val progress: Int = 0,
    /** Human-readable load stage behind [progress] (e.g. "Downloading 1.2 / 6.7 MB"); optional. */
    val progressDetail: String = "",
    val security: SecurityLevel = SecurityLevel.UNKNOWN,
)

/** Callbacks are always delivered on the main thread. */
interface EnginePageObserver {
    fun onNavigationStateChanged(state: NavigationState) {}

    /** A load failed or was refused. Engines must report, never silently drop, a failure. */
    fun onLoadError(url: String, message: String) {}

    /**
     * The page's (sandboxed) renderer process died. [willReload] is false once it keeps crashing:
     * the engine stops reloading to avoid a crash loop and the UI should offer a way out.
     * Backends whose renderer crashes are handled elsewhere (Gecko) never call this.
     */
    fun onRendererCrashed(willReload: Boolean) {}
}

interface EnginePage {
    val id: String
    val isPrivate: Boolean
    val navigationState: NavigationState
    val lifecycle: PageLifecycle

    fun addObserver(observer: EnginePageObserver)
    fun removeObserver(observer: EnginePageObserver)

    fun load(url: String)
    fun loadData(html: String, baseUrl: String? = null)
    fun goBack()
    fun goForward()
    fun reload()
    fun stopLoading()

    fun setLifecycle(state: PageLifecycle)

    /** Release everything. The page must not be used afterwards. */
    fun close()
}

/** A backend-provided Android view that renders one attached [EnginePage] and handles its input. */
interface EnginePageView {
    val view: View
    fun attach(page: EnginePage)
    fun detach()
}
