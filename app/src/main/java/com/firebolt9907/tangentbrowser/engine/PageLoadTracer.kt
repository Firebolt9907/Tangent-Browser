package com.firebolt9907.tangentbrowser.engine

import android.os.SystemClock
import android.os.Trace
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import mozilla.components.browser.state.state.ContentState
import mozilla.components.browser.state.store.BrowserStore
import mozilla.components.lib.state.ext.flow

/**
 * Profiling-only page-load instrumentation. Watches every tab's [loading]/[firstContentfulPaint]
 * transitions in the store and emits:
 *  - an async atrace section per load (`PageLoad`, plus `PageLoad.toFCP`) visible in Perfetto, and
 *  - one `TangentPerf` logcat line per load: `load tab=… url=… fcpMs=… loadMs=…`.
 *
 * Started only when [com.firebolt9907.tangentbrowser.BuildConfig.PAGE_LOAD_TRACING] is true (the
 * `profiling` build type), so normal debug/release builds pay nothing.
 */
class PageLoadTracer(private val store: BrowserStore, private val scope: CoroutineScope) {
    private class Pending(val cookie: Int, val startMs: Long, var fcpMs: Long? = null)

    private val pending = HashMap<String, Pending>()
    private var nextCookie = 1

    fun start() {
        scope.launch {
            store.flow().collect { state ->
                val now = SystemClock.elapsedRealtime()
                val tabs: List<Pair<String, ContentState>> = state.tabs.map { it.id to it.content } +
                    state.customTabs.map { it.id to it.content }
                val live = HashSet<String>()
                for ((id, content) in tabs) {
                    live += id
                    val p = pending[id]
                    if (content.loading && p == null) {
                        val cookie = nextCookie++
                        pending[id] = Pending(cookie, now)
                        Trace.beginAsyncSection("PageLoad", cookie)
                        Trace.beginAsyncSection("PageLoad.toFCP", cookie)
                    } else if (p != null) {
                        if (p.fcpMs == null && content.firstContentfulPaint) {
                            p.fcpMs = now - p.startMs
                            Trace.endAsyncSection("PageLoad.toFCP", p.cookie)
                        }
                        if (!content.loading) {
                            if (p.fcpMs == null) Trace.endAsyncSection("PageLoad.toFCP", p.cookie)
                            Trace.endAsyncSection("PageLoad", p.cookie)
                            Log.i(
                                TAG,
                                "load tab=$id url=${content.url.take(120)} " +
                                    "fcpMs=${p.fcpMs ?: -1} loadMs=${now - p.startMs}",
                            )
                            pending.remove(id)
                        }
                    }
                }
                pending.keys.retainAll(live)
            }
        }
    }

    companion object {
        const val TAG = "TangentPerf"
    }
}
