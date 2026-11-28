package com.firebolt9907.tangentbrowser.engine.gecko

import android.content.Context
import com.firebolt9907.tangentbrowser.engine.api.BrowserEngine
import com.firebolt9907.tangentbrowser.engine.api.EngineBackendKind
import com.firebolt9907.tangentbrowser.engine.api.EngineCapabilities
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageObserver
import com.firebolt9907.tangentbrowser.engine.api.EnginePageView
import com.firebolt9907.tangentbrowser.engine.api.NavigationState
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import com.firebolt9907.tangentbrowser.engine.api.SecurityLevel
import java.security.cert.X509Certificate
import java.util.UUID
import mozilla.components.concept.engine.Engine
import mozilla.components.concept.engine.EngineSession
import mozilla.components.concept.engine.EngineView

/**
 * Adapts the existing mozilla-components [Engine] (GeckoView) to the engine-neutral API. This is
 * the compatibility backend and the reference behaviour the Tangent engine is measured against.
 *
 * It wraps — never replaces — the app's existing engine instance, so the production browser path
 * (`TangentRoot` → `BrowserStore`) is untouched by its existence.
 */
class GeckoBrowserEngine(private val engine: Engine) : BrowserEngine {
    override val kind = EngineBackendKind.GECKO
    override val capabilities = EngineCapabilities(
        javascript = true,
        network = true,
        webExtensions = true,
        sandboxedRenderer = true,
        safeForSensitiveBrowsing = true,
    )

    override fun createPage(private: Boolean): EnginePage =
        GeckoEnginePage(engine.createSession(private = private), private)

    /**
     * AGENTS.md invariant #1: never call this inside an activity that already hosts `ContentHost`
     * (MainActivity / CustomTabActivity) — that would create a second live EngineView there.
     */
    override fun createView(context: Context): EnginePageView = GeckoEnginePageView(engine.createView(context))

    /**
     * Memory pressure for Gecko is already routed through BrowserStore (`SystemAction.LowMemoryAction`
     * from the activities), which also drops tab content state. Not duplicated here.
     */
    override fun onTrimMemory(level: Int) = Unit
}

internal class GeckoEnginePage(
    internal val session: EngineSession,
    override val isPrivate: Boolean,
) : EnginePage {
    override val id: String = UUID.randomUUID().toString()
    override var navigationState = NavigationState()
        private set
    override var lifecycle = PageLifecycle.FOREGROUND
        private set
    private val observers = LinkedHashSet<EnginePageObserver>()

    private val sessionObserver = object : EngineSession.Observer {
        override fun onLocationChange(url: String, hasUserGesture: Boolean) = update { copy(url = url) }
        override fun onTitleChange(title: String) = update { copy(title = title) }
        override fun onProgress(progress: Int) = update { copy(progress = progress) }
        override fun onLoadingStateChange(loading: Boolean) = update { copy(loading = loading) }
        override fun onNavigationStateChange(canGoBack: Boolean?, canGoForward: Boolean?) = update {
            copy(canGoBack = canGoBack ?: this.canGoBack, canGoForward = canGoForward ?: this.canGoForward)
        }
        override fun onSecurityChange(secure: Boolean, host: String?, issuer: String?, certificate: X509Certificate?) =
            update { copy(security = if (secure) SecurityLevel.SECURE else SecurityLevel.INSECURE) }
    }

    init {
        session.register(sessionObserver)
    }

    private inline fun update(f: NavigationState.() -> NavigationState) {
        navigationState = navigationState.f()
        observers.forEach { it.onNavigationStateChanged(navigationState) }
    }

    override fun addObserver(observer: EnginePageObserver) { observers += observer }
    override fun removeObserver(observer: EnginePageObserver) { observers -= observer }
    override fun load(url: String) = session.loadUrl(url)
    /** concept-engine's loadData has no base-URL parameter, so [baseUrl] is not applied (relative URLs won't resolve). */
    override fun loadData(html: String, baseUrl: String?) = session.loadData(html, "text/html", "UTF-8")
    override fun goBack() = session.goBack()
    override fun goForward() = session.goForward()
    override fun reload() = session.reload()
    override fun stopLoading() = session.stopLoading()

    override fun setLifecycle(state: PageLifecycle) {
        lifecycle = state
        // Gecko throttles hidden content itself; priority tells it which content process matters.
        // Discarding is handled by the existing BackgroundTabSuspender against BrowserStore.
        session.updateSessionPriority(
            if (state == PageLifecycle.FOREGROUND) EngineSession.SessionPriority.HIGH else EngineSession.SessionPriority.DEFAULT,
        )
    }

    override fun close() {
        session.unregister(sessionObserver)
        observers.clear()
        session.close()
    }
}

private class GeckoEnginePageView(private val engineView: EngineView) : EnginePageView {
    override val view get() = engineView.asView()

    override fun attach(page: EnginePage) {
        require(page is GeckoEnginePage) { "Gecko view can only render Gecko pages" }
        engineView.render(page.session)
    }

    override fun detach() = engineView.release()
}
