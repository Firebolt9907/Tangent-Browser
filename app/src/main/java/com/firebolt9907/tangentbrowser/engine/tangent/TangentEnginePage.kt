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
    private val webData: TangentWebData,
) : EnginePage {
    /** Cookies and localStorage live in the browser process; private pages use in-memory ones. */
    private val jar get() = webData.cookies(isPrivate)
    private val storage get() = webData.storage(isPrivate)
    private val webSockets = TangentWebSockets({ jar }) { json ->
        renderer.postMain { if (!closed) renderer.call { it.hostMessage(pageId, "ws", json) } }
    }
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

    // Load progress, from real stages only (main thread): document download (0-60%), hand-off and
    // parse (60-70%), then subresources completed / requested (70-100%).
    private var loadStartMs = 0L
    private var documentReady = false
    private val pendingResources = HashSet<Long>()
    private var resourcesRequested = 0
    private var resourcesFailed = 0

    private val client = object : ITangentPageClient.Stub() {
        override fun onDocumentReady(title: String?) = renderer.postMain {
            if (closed) return@postMain
            history.current?.title = title.orEmpty()
            documentReady = true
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
            renderer.postMain {
                if (closed) return@postMain
                if (pendingResources.add(requestId)) resourcesRequested++
                publishProgress()
            }
            if (!TangentUrlPolicy.isFetchable(target)) {
                renderer.postMain { deliver(requestId, null, "Blocked by policy") }
                return
            }
            fetcher.fetch(target, initiatorUrl = history.current?.url, cookies = jar) { result ->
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
        override fun requestFetch(requestId: Long, record: String?) {
            val req = record?.let { TangentScriptFetch.parse(it, requestId) }
            renderer.postMain {
                if (closed) return@postMain
                if (req == null) {
                    deliverFetch(requestId, null, null, "Malformed request")
                    return@postMain
                }
                if (pendingResources.add(requestId)) resourcesRequested++
                publishProgress()
                val initiator = history.current?.url ?: "about:blank"
                fetcher.fetchForScript(req, initiator, jar) { result ->
                    val r = result.getOrNull()
                    val pfd = r?.body?.let { f ->
                        try {
                            android.os.ParcelFileDescriptor.open(f, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
                        } finally {
                            f.delete() // the open fd keeps the bytes; nothing lingers on disk
                        }
                    }
                    renderer.postMain {
                        // Cookies set by the response are visible to script before it sees the response
                        // (oneway calls on one binder are delivered in order).
                        if (r?.cookiesChanged == true && !closed) pushCookieView()
                        deliverFetch(requestId, r, pfd, result.exceptionOrNull()?.let { it.message ?: it.javaClass.simpleName })
                    }
                }
            }
        }
        override fun onPageEvents(records: String?) = renderer.postMain {
            if (closed || records == null) return@postMain
            val docUrl = history.current?.url ?: return@postMain
            for (rec in records.split('\u001e')) {
                val kind = rec.substringBefore('\u001f')
                val data = rec.substringAfter('\u001f', "")
                when (kind) {
                    // history.pushState/replaceState: the address bar follows the app's route
                    // (same-origin, enforced again here since the renderer is untrusted).
                    "url" -> if (TangentWebData.originOf(data) == TangentWebData.originOf(docUrl)) {
                        history.replace(data)
                        publish(navigationState.title)
                    }
                    // location.href / assign / replace / reload: a navigation request from script;
                    // the same URL policy as link activations applies.
                    "navigate" -> navigate(data) { history.push(data) }
                    "navigate-replace" -> navigate(data) { history.replace(data) }
                    "cookie" -> jar.set(docUrl, data, docUrl, fromScript = true)
                    "ws-open", "ws-send", "ws-close" -> webSockets.handle(kind, data, docUrl)
                    "storage" -> TangentWebData.originOf(docUrl)?.let { storage.apply(it, data) }
                }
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
                current?.let { (html, base, net) -> sendDocument(html, base, net) }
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
        loadStartMs = android.os.SystemClock.elapsedRealtime()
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
        webSockets.closeAll()
        renderer.removeDeathListener(onRendererDeath)
        frameSink = null
        renderer.call { it.destroyPage(pageId) }
        observers.clear()
    }

    fun trimMemory(level: Int) = renderer.call { it.trimMemory(level) }

    private fun pushCookieView() {
        val url = history.current?.url ?: return
        val view = jar.scriptView(url)
        renderer.call { it.hostMessage(pageId, "cookies", view) }
    }

    private fun deliverFetch(requestId: Long, r: TangentScriptFetch.Response?, pfd: android.os.ParcelFileDescriptor?, error: String?) {
        if (closed) { pfd?.close(); return }
        if (pendingResources.remove(requestId)) {
            if (r == null) resourcesFailed++
            publishProgress()
        }
        val headers = r?.headers?.joinToString("\u001c") { (k, v) -> "$k\u001d$v" }
        renderer.call { rr ->
            try {
                rr.deliverFetch(pageId, requestId, r?.status ?: 0, headers, pfd, r?.finalUrl, if (r == null) (error ?: "Network error") else null)
            } finally {
                pfd?.close()
            }
        }
    }

    private fun deliver(requestId: Long, pfd: android.os.ParcelFileDescriptor?, error: String?) {
        if (closed) { pfd?.close(); return }
        if (pendingResources.remove(requestId)) {
            if (pfd == null) resourcesFailed++
            publishProgress()
        }
        renderer.call { r ->
            try { r.deliverResource(pageId, requestId, pfd, error) } finally { pfd?.close() }
        }
    }

    /** Load [url]; [commitHistory] runs only if a document will replace the current one. */
    private fun navigate(url: String, commitHistory: () -> Unit) {
        if (closed) return
        val seq = ++navigationSeq
        loadStartMs = android.os.SystemClock.elapsedRealtime()
        when (val d = TangentUrlPolicy.decide(url)) {
            is TangentUrlPolicy.Decision.Network -> {
                setLoading(url)
                fetcher.fetch(d.url, cookies = jar, onProgress = { got, total ->
                    renderer.postMain { if (!closed && seq == navigationSeq) downloadProgress(got, total) }
                }) { result ->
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
                                navigationState = navigationState.copy(
                                    loading = false,
                                    progress = 0,
                                    progressDetail = "Failed: ${e.message ?: "network error"}",
                                )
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
        webSockets.closeAll() // a new document: the old one's sockets end
        documentReady = false
        pendingResources.clear()
        resourcesRequested = 0
        resourcesFailed = 0
        navigationState = navigationState.copy(
            loading = true,
            progress = 62,
            progressDetail = "Parsing ${formatBytes(html.length.toLong())} of HTML…",
        )
        observers.forEach { it.onNavigationStateChanged(navigationState) }
        current = Triple(html, baseUrl, hostFetched)
        sendDocument(html, baseUrl, hostFetched)
    }

    private fun sendDocument(html: String, baseUrl: String?, hostFetched: Boolean) {
        val pfd = try {
            fetcher.spool(html)
        } catch (e: java.io.IOException) {
            observers.forEach { it.onLoadError(baseUrl ?: "about:blank", "Could not hand the page to the renderer: ${e.message}") }
            return
        }
        // The browser-owned page context: document.cookie view and this origin's localStorage.
        val cookies = if (hostFetched && baseUrl != null) jar.scriptView(baseUrl) else ""
        val local = if (hostFetched && baseUrl != null) TangentWebData.originOf(baseUrl)?.let { storage.snapshot(it) } ?: "{}" else "{}"
        renderer.call { r ->
            try { r.loadDocument(pageId, pfd, baseUrl, hostFetched, cookies, local) } finally { pfd.close() }
        }
    }

    private fun setLoading(url: String) {
        navigationState = navigationState.copy(url = url, loading = true, progress = 2, progressDetail = "Connecting…")
        observers.forEach { it.onNavigationStateChanged(navigationState) }
    }

    private fun downloadProgress(got: Long, total: Long) {
        val fraction = if (total > 0) (got.toDouble() / total).coerceIn(0.0, 1.0)
        else 1 - kotlin.math.exp(-got / (2.0 * 1024 * 1024)) // unknown length: honest-ish curve
        val detail = if (total > 0) "Downloading ${formatBytes(got)} / ${formatBytes(total)}"
        else "Downloading ${formatBytes(got)}"
        navigationState = navigationState.copy(loading = true, progress = 5 + (55 * fraction).toInt(), progressDetail = detail)
        observers.forEach { it.onNavigationStateChanged(navigationState) }
    }

    /** Re-publish after a subresource was requested or finished (only once the document exists). */
    private fun publishProgress() {
        if (documentReady) publish(navigationState.title)
    }

    private fun formatBytes(n: Long): String = when {
        n >= 1024 * 1024 -> String.format(java.util.Locale.US, "%.1f MB", n / (1024.0 * 1024))
        n >= 1024 -> "${n / 1024} KB"
        else -> "$n B"
    }

    private fun publish(title: String) {
        val url = history.current?.url ?: "about:blank"
        val done = resourcesRequested - pendingResources.size
        val loading = pendingResources.isNotEmpty()
        val progress = if (resourcesRequested == 0) 100 else 70 + 30 * done / resourcesRequested
        val failed = if (resourcesFailed > 0) ", $resourcesFailed failed" else ""
        val detail = if (loading) {
            "Resources $done / $resourcesRequested$failed"
        } else {
            val secs = (android.os.SystemClock.elapsedRealtime() - loadStartMs) / 1000.0
            String.format(java.util.Locale.US, "Done in %.1f s · %d resources%s", secs, resourcesRequested, failed)
        }
        val state = NavigationState(
            url = url,
            title = title,
            canGoBack = history.canGoBack,
            canGoForward = history.canGoForward,
            loading = loading,
            progress = progress,
            progressDetail = detail,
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
