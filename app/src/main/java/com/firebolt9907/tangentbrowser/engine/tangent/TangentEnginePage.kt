package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.res.AssetManager
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageObserver
import com.firebolt9907.tangentbrowser.engine.api.NavigationState
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import com.firebolt9907.tangentbrowser.engine.api.SecurityLevel
import com.firebolt9907.tangentbrowser.engine.api.SessionHistory
import java.util.UUID
import java.util.concurrent.CopyOnWriteArraySet

/**
 * A Tangent engine page. Public methods may be called from the main thread; all native state is
 * touched only on [TangentEngineThread] (fields marked "engine thread").
 */
internal class TangentEnginePage(
    private val assets: AssetManager,
    override val isPrivate: Boolean,
) : EnginePage {
    override val id: String = UUID.randomUUID().toString()
    @Volatile override var navigationState = NavigationState()
        private set
    @Volatile override var lifecycle = PageLifecycle.FOREGROUND
        private set
    private val observers = CopyOnWriteArraySet<EnginePageObserver>()

    // ---- engine thread ----
    private var handle = 0L
    private val history = SessionHistory()
    private var width = 1
    private var height = 1
    private var scale = 1f
    /** Last loaded document, kept so a DISCARDED page can be restored without re-reading. */
    private var lastHtml: String? = null
    private var lastBase: String? = null
    private var closed = false
    /** Set by the attached [TangentPageView] (engine thread) to schedule a vsync frame. */
    var frameRequester: (() -> Unit)? = null

    val nativeHandle: Long get() { TangentEngineThread.assertOnThread(); return handle }

    override fun addObserver(observer: EnginePageObserver) { observers += observer }
    override fun removeObserver(observer: EnginePageObserver) { observers -= observer }

    override fun load(url: String) = TangentEngineThread.post { navigate(url) { history.push(url) } }

    override fun loadData(html: String, baseUrl: String?) = TangentEngineThread.post {
        if (closed) return@post
        val url = baseUrl ?: "about:blank"
        history.push(url)
        setDocument(html, baseUrl)
    }

    // History moves only once the target document has actually loaded, so a refused/missing
    // target leaves both the visible document and the history index where they were.
    override fun goBack() = TangentEngineThread.post {
        history.peek(-1)?.let { navigate(it.url) { history.back() } }
    }
    override fun goForward() = TangentEngineThread.post {
        history.peek(+1)?.let { navigate(it.url) { history.forward() } }
    }
    override fun reload() = TangentEngineThread.post { history.current?.let { navigate(it.url) {} } }
    override fun stopLoading() = Unit // Loads are synchronous local reads; nothing to cancel yet.

    override fun setLifecycle(state: PageLifecycle) {
        lifecycle = state
        TangentEngineThread.post {
            if (closed) return@post
            when (state) {
                PageLifecycle.FOREGROUND -> {
                    if (handle == 0L) lastHtml?.let { setDocument(it, lastBase, notify = false) }
                    requestFrame()
                    scheduleTimers()
                }
                PageLifecycle.BACKGROUND -> scheduleTimers() // re-arm at the throttled rate
                PageLifecycle.FROZEN -> {
                    TangentEngineThread.handler.removeCallbacks(timerRunnable)
                    if (handle != 0L) TangentNative.nativeTrimMemory(handle)
                }
                PageLifecycle.DISCARDED -> destroyNative()
            }
        }
    }

    override fun close() = TangentEngineThread.post {
        closed = true
        destroyNative()
        frameRequester = null
        observers.clear()
    }

    fun trimMemory() = TangentEngineThread.post { if (handle != 0L) TangentNative.nativeTrimMemory(handle) }

    // ---- engine-thread internals ----

    fun setViewport(w: Int, h: Int, s: Float) {
        TangentEngineThread.assertOnThread()
        width = w.coerceAtLeast(1); height = h.coerceAtLeast(1); scale = s
        if (handle != 0L) TangentNative.nativeResize(handle, width, height, scale)
        requestFrame()
    }

    /** Called by the view on tap; returns true if it triggered a navigation. */
    fun tap(x: Float, y: Float): Boolean {
        if (handle == 0L) return false
        // Dispatches a click to page script first; a handler may mutate the DOM or preventDefault.
        val href = TangentNative.nativeTap(handle, x, y)
        afterScript()
        if (href == null) return false
        navigate(href) { history.push(href) }
        return true
    }

    private val timerRunnable = Runnable {
        if (handle == 0L || closed) return@Runnable
        TangentNative.nativeRunTimers(handle)
        afterScript()
    }

    /** After any script entry: surface console output, repaint if the DOM changed, re-arm timers. */
    private fun afterScript() {
        if (handle == 0L) return
        TangentNative.nativeTakeConsole(handle)?.lineSequence()?.forEach { line ->
            val level = line.substringBefore('\t')
            val text = line.substringAfter('\t')
            val priority = when (level) {
                "error" -> android.util.Log.ERROR
                "warn" -> android.util.Log.WARN
                else -> android.util.Log.INFO
            }
            android.util.Log.println(priority, "TangentJS", text)
        }
        if (TangentNative.nativeNeedsFrame(handle)) requestFrame()
        scheduleTimers()
    }

    private fun scheduleTimers() {
        TangentEngineThread.handler.removeCallbacks(timerRunnable)
        if (handle == 0L || closed) return
        val delay = ScriptTimerPolicy.delayFor(lifecycle, TangentNative.nativeNextTimerMs(handle)) ?: return
        TangentEngineThread.handler.postDelayed(timerRunnable, delay)
    }

    fun requestFrame() {
        if (lifecycle == PageLifecycle.FOREGROUND) frameRequester?.invoke()
    }

    /** Load [url]; [commitHistory] runs only if a document will replace the current one. */
    private fun navigate(url: String, commitHistory: () -> Unit) {
        if (closed) return
        when (val d = TangentUrlPolicy.decide(url)) {
            is TangentUrlPolicy.Decision.Refused -> {
                // Leave the current document in place and say why — never a silent blank page.
                TangentEngineThread.postMain { observers.forEach { it.onLoadError(url, d.reason) } }
            }
            TangentUrlPolicy.Decision.Blank -> {
                commitHistory()
                setDocument("<html></html>", null)
            }
            is TangentUrlPolicy.Decision.Asset -> {
                val html = try {
                    assets.open(d.assetPath).bufferedReader().use { it.readText() }
                } catch (e: java.io.IOException) {
                    TangentEngineThread.postMain { observers.forEach { it.onLoadError(url, "Not found: ${d.assetPath}") } }
                    return
                }
                commitHistory()
                setDocument(html, url)
            }
        }
    }

    private fun setDocument(html: String, baseUrl: String?, notify: Boolean = true) {
        destroyNative()
        lastHtml = html; lastBase = baseUrl
        handle = TangentNative.nativeCreate(html, baseUrl, width, height, scale)
        val title = TangentNative.nativeTitle(handle).orEmpty()
        history.current?.title = title
        if (notify) publish(title)
        requestFrame()
        afterScript() // inline scripts ran during nativeCreate
    }

    private fun publish(title: String) {
        val url = history.current?.url ?: "about:blank"
        val state = NavigationState(
            url = url,
            title = title,
            canGoBack = history.canGoBack,
            canGoForward = history.canGoForward,
            loading = false,
            progress = 100,
            security = if (url.startsWith(TangentUrlPolicy.ASSET_PREFIX)) SecurityLevel.LOCAL else SecurityLevel.UNKNOWN,
        )
        navigationState = state
        TangentEngineThread.postMain { observers.forEach { it.onNavigationStateChanged(state) } }
    }

    private fun destroyNative() {
        TangentEngineThread.handler.removeCallbacks(timerRunnable)
        if (handle != 0L) {
            TangentNative.nativeDestroy(handle)
            handle = 0L
        }
    }
}
