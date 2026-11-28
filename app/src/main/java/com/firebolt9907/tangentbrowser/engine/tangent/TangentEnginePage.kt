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
    override val isPrivate: Boolean,
) : EnginePage {
    override val id: String = UUID.randomUUID().toString()
    val pageId: Int = renderer.newPageId()
    override var navigationState = NavigationState()
        private set
    override var lifecycle = PageLifecycle.FOREGROUND
        private set
    private val observers = LinkedHashSet<EnginePageObserver>()
    private val history = SessionHistory()
    private var closed = false
    /** Document currently in the renderer, re-sent if the renderer process dies. */
    private var current: Pair<String, String?>? = null

    private val client = object : ITangentPageClient.Stub() {
        override fun onDocumentReady(title: String?) = renderer.postMain {
            if (closed) return@postMain
            history.current?.title = title.orEmpty()
            publish(title.orEmpty())
        }
        override fun onLinkActivated(href: String?) = renderer.postMain {
            if (!closed && href != null) navigate(href) { history.push(href) }
        }
        override fun onConsole(level: Int, text: String?) {
            Log.println(when (level) { 2 -> Log.ERROR; 1 -> Log.WARN; else -> Log.INFO }, "TangentJS", text.orEmpty())
        }
    }

    private val onRendererDeath: () -> Unit = {
        if (!closed) {
            observers.forEach { it.onLoadError(navigationState.url, "The page renderer stopped; reloading") }
            // Android rebinds the service; re-create this page there and restore the document.
            renderer.call { it.createPage(pageId, client) }
            current?.let { (html, base) -> renderer.call { it.loadDocument(pageId, html, base) } }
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
        renderer.call { it.destroyPage(pageId) }
        observers.clear()
    }

    fun trimMemory(level: Int) = renderer.call { it.trimMemory(level) }

    /** Load [url]; [commitHistory] runs only if a document will replace the current one. */
    private fun navigate(url: String, commitHistory: () -> Unit) {
        if (closed) return
        when (val d = TangentUrlPolicy.decide(url)) {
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

    private fun send(html: String, baseUrl: String?) {
        current = html to baseUrl
        renderer.call { it.loadDocument(pageId, html, baseUrl) }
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
        observers.forEach { it.onNavigationStateChanged(state) }
    }
}
