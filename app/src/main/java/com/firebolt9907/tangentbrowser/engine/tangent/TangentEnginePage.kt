package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.res.AssetManager
import android.util.Log
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageObserver
import com.firebolt9907.tangentbrowser.engine.api.NavigationState
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import com.firebolt9907.tangentbrowser.engine.api.SecurityLevel
import com.firebolt9907.tangentbrowser.engine.api.SessionHistory
import java.util.UUID

/**
 * App-process half of a Tangent page. It owns what must stay trusted — URL policy, history and
 * reading documents — and drives the engine in the sandboxed renderer process
 * ([TangentRendererConnection] → `TangentRendererService`). Main thread only.
 */
internal class TangentEnginePage(
    private val assets: AssetManager,
    private val renderer: TangentRendererConnection,
    private val fetcher: TangentFetcher,
    override val isPrivate: Boolean,
) : EnginePage {
    override val id: String = UUID.randomUUID().toString()
    val pageId: Int = renderer.newPageId()
    override var navigationState = NavigationState()
        private set
    override var lifecycle = PageLifecycle.FOREGROUND
        private set
    private val observers = LinkedHashSet<EnginePageObserver>()
    /** The attached [TangentPageView]: owns vsync, the shared frame buffer and the screen copy. */
    var frameSink: FrameSink? = null

    interface FrameSink {
        fun onFrameRequested()
        fun onFrameDone(drawn: Boolean)
    }
    private val history = SessionHistory()
    private var closed = false
    /** Document currently in the renderer, re-sent if the renderer process dies. */
    private var current: Triple<String, String?, Boolean>? = null
    /** Increments per navigation so a slow fetch cannot overwrite a newer one. */
    private var navigationSeq = 0

    private val client = object : ITangentPageClient.Stub() {
        override fun onDocumentReady(title: String?) = renderer.postMain {
            if (closed) return@postMain
            history.current?.title = title.orEmpty()
            publish(title.orEmpty())
        }
        override fun requestFrame() = renderer.postMain { if (!closed) frameSink?.onFrameRequested() }
        override fun frameDone(drawn: Boolean) = renderer.postMain { if (!closed) frameSink?.onFrameDone(drawn) }
        override fun onLinkActivated(href: String?) = renderer.postMain {
            if (!closed && href != null) navigate(href) { history.push(href) }
        }
        override fun requestResource(requestId: Long, url: String?) {
            // Broker: the renderer asks, the browser process decides and fetches.
            val target = url.orEmpty()
            if (!TangentUrlPolicy.isFetchable(target)) {
                renderer.postMain { deliver(requestId, null, "Blocked by policy") }
                return
            }
            fetcher.fetch(target) { result ->
                val pfd = result.getOrNull()?.let { r ->
                    try {
                        android.os.ParcelFileDescriptor.open(r.file, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
                    } finally {
                        r.file.delete() // the open fd keeps the data alive; nothing lingers on disk
                    }
                }
                renderer.postMain { deliver(requestId, pfd, result.exceptionOrNull()?.message) }
            }
        }
        override fun onConsole(level: Int, text: String?) {
            Log.println(when (level) { 2 -> Log.ERROR; 1 -> Log.WARN; else -> Log.INFO }, "TangentJS", text.orEmpty())
        }
    }

    /** Renderer deaths in the last [CRASH_WINDOW_MS]; two in a row stops automatic reloading. */
    private val recentDeaths = ArrayDeque<Long>()

    private val onRendererDeath: () -> Unit = {
        if (!closed) {
            val now = android.os.SystemClock.elapsedRealtime()
            recentDeaths.addLast(now)
            while (recentDeaths.isNotEmpty() && now - recentDeaths.first() > CRASH_WINDOW_MS) recentDeaths.removeFirst()
            val reload = recentDeaths.size < MAX_CRASHES_IN_WINDOW
            observers.forEach { it.onRendererCrashed(willReload = reload) }
            if (reload) {
                // Android rebinds the service; re-create this page there and restore the document.
                renderer.call { it.createPage(pageId, client) }
                current?.let { (html, base, net) -> renderer.call { it.loadDocument(pageId, html, base, net) } }
            }
        }
    }

    init {
        renderer.addDeathListener(onRendererDeath)
        renderer.call { it.createPage(pageId, client) }
    }

    override fun addObserver(observer: EnginePageObserver) { observers += observer }
    override fun removeObserver(observer: EnginePageObserver) { observers -= observer }

    override fun load(url: String) = navigate(url) { history.push(url) }

    override fun loadData(html: String, baseUrl: String?) {
        if (closed) return
        history.push(baseUrl ?: "about:blank")
        send(html, baseUrl)
    }

    // History moves only once the target document has actually loaded, so a refused/missing
    // target leaves both the visible document and the history index where they were.
    override fun goBack() { history.peek(-1)?.let { navigate(it.url) { history.back() } } }
    override fun goForward() { history.peek(+1)?.let { navigate(it.url) { history.forward() } } }
    override fun reload() { history.current?.let { navigate(it.url) {} } }
    override fun stopLoading() = Unit // Loads are synchronous local reads; nothing to cancel yet.

    override fun setLifecycle(state: PageLifecycle) {
        lifecycle = state
        if (!closed) renderer.call { it.setLifecycle(pageId, state.ordinal) }
    }

    override fun close() {
        if (closed) return
        closed = true
        renderer.removeDeathListener(onRendererDeath)
        frameSink = null
        renderer.call { it.destroyPage(pageId) }
        observers.clear()
    }

    fun trimMemory(level: Int) = renderer.call { it.trimMemory(level) }

    private fun deliver(requestId: Long, pfd: android.os.ParcelFileDescriptor?, error: String?) {
        if (closed) { pfd?.close(); return }
        renderer.call { r ->
            try { r.deliverResource(pageId, requestId, pfd, error) } finally { pfd?.close() }
        }
    }

    /** Load [url]; [commitHistory] runs only if a document will replace the current one. */
    private fun navigate(url: String, commitHistory: () -> Unit) {
        if (closed) return
        val seq = ++navigationSeq
        when (val d = TangentUrlPolicy.decide(url)) {
            is TangentUrlPolicy.Decision.Network -> {
                setLoading(url)
                fetcher.fetch(d.url) { result ->
                    val doc = result.mapCatching { r ->
                        try { r.file.readText(r.charset) to r.finalUrl } finally { r.file.delete() }
                    }
                    renderer.postMain {
                        if (closed || seq != navigationSeq) return@postMain // superseded
                        doc.fold(
                            onSuccess = { (html, finalUrl) ->
                                commitHistory()
                                if (finalUrl != url) history.replace(finalUrl)
                                send(html, finalUrl, hostFetched = true)
                            },
                            onFailure = { e ->
                                navigationState = navigationState.copy(loading = false)
                                observers.forEach { it.onLoadError(url, e.message ?: "Network error") }
                                observers.forEach { it.onNavigationStateChanged(navigationState) }
                            },
                        )
                    }
                }
            }
            // Leave the current document in place and say why — never a silent blank page.
            is TangentUrlPolicy.Decision.Refused -> observers.forEach { it.onLoadError(url, d.reason) }
            TangentUrlPolicy.Decision.Blank -> {
                commitHistory()
                send("<html></html>", null)
            }
            is TangentUrlPolicy.Decision.Asset -> {
                val html = try {
                    assets.open(d.assetPath).bufferedReader().use { it.readText() }
                } catch (e: java.io.IOException) {
                    observers.forEach { it.onLoadError(url, "Not found: ${d.assetPath}") }
                    return
                }
                commitHistory()
                send(html, url)
            }
        }
    }

    private fun send(html: String, baseUrl: String?, hostFetched: Boolean = false) {
        current = Triple(html, baseUrl, hostFetched)
        renderer.call { it.loadDocument(pageId, html, baseUrl, hostFetched) }
    }

    private fun setLoading(url: String) {
        navigationState = navigationState.copy(loading = true, progress = 10)
        observers.forEach { it.onNavigationStateChanged(navigationState) }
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
            security = when {
                url.startsWith(TangentUrlPolicy.ASSET_PREFIX) -> SecurityLevel.LOCAL
                url.startsWith("https://") -> SecurityLevel.SECURE // platform TLS, fails closed
                url.startsWith("http://") -> SecurityLevel.INSECURE
                else -> SecurityLevel.UNKNOWN
            },
        )
        navigationState = state
        observers.forEach { it.onNavigationStateChanged(state) }
    }

    private companion object {
        const val CRASH_WINDOW_MS = 60_000L
        const val MAX_CRASHES_IN_WINDOW = 2
    }
}
