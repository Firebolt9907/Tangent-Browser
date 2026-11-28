package com.firebolt9907.tangentbrowser.engine.tangent.renderer

import android.app.Service
import android.content.Intent
import android.os.IBinder
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import com.firebolt9907.tangentbrowser.engine.tangent.ITangentPageClient
import com.firebolt9907.tangentbrowser.engine.tangent.ITangentRenderer
import com.firebolt9907.tangentbrowser.engine.tangent.TangentEngineThread
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * The website sandbox: hosts the Tangent engine (HTML/CSS/layout/paint and V8) in its own
 * `android:isolatedProcess`. That process has no permissions, no network and no access to the
 * app's data; a crash or exploit in parsing, script or rendering is confined to it, and the
 * browser process survives (it sees the binder die and can reload the page).
 *
 * All page work is posted to the renderer's single engine thread; binder threads only enqueue.
 */
class TangentRendererService : Service() {
    private val pages = HashMap<Int, RendererPage>() // engine thread only

    override fun onCreate() {
        super.onCreate()
        // Forward any uncaught exception (on any renderer thread) to the browser before dying.
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            runCatching { crashSink?.onRendererCrash(thread.name, android.util.Log.getStackTraceString(error)) }
            previous?.uncaughtException(thread, error)
        }
    }

    @Volatile private var crashSink: com.firebolt9907.tangentbrowser.engine.tangent.ITangentCrashSink? = null

    private val binder = object : ITangentRenderer.Stub() {
        override fun setCrashSink(sink: com.firebolt9907.tangentbrowser.engine.tangent.ITangentCrashSink?) {
            crashSink = sink
        }
        override fun createPage(pageId: Int, client: ITangentPageClient?) = post {
            if (client != null) pages.put(pageId, RendererPage(assets, client))?.destroy()
        }
        override fun destroyPage(pageId: Int) = post { pages.remove(pageId)?.destroy() }
        override fun loadDocument(pageId: Int, html: String?, baseUrl: String?, hostFetched: Boolean) = post {
            pages[pageId]?.load(html.orEmpty(), baseUrl, hostFetched)
        }
        override fun deliverResource(pageId: Int, requestId: Long, data: android.os.ParcelFileDescriptor?, error: String?) = post {
            val page = pages[pageId]
            if (page != null) page.deliver(requestId, data, error) else data?.close()
        }
        override fun attachFrameBuffer(pageId: Int, frame: android.os.SharedMemory?, width: Int, height: Int, density: Float) = post {
            val page = pages[pageId]
            if (frame != null && page != null) page.attachFrameBuffer(frame, width, height, density) else frame?.close()
        }
        override fun detachFrameBuffer(pageId: Int) {
            // Synchronous: the browser is about to release this memory. Bounded so a wedged renderer
            // cannot hang the browser's UI thread.
            val latch = CountDownLatch(1)
            TangentEngineThread.post { pages[pageId]?.detachFrameBuffer(); latch.countDown() }
            latch.await(500, TimeUnit.MILLISECONDS)
        }
        override fun frame(pageId: Int, frameTimeNanos: Long) = post { pages[pageId]?.doFrame(frameTimeNanos) }
        override fun scrollBy(pageId: Int, dy: Float) = post { pages[pageId]?.scrollBy(dy) }
        override fun fling(pageId: Int, velocityY: Float) = post { pages[pageId]?.fling(velocityY) }
        override fun stopFling(pageId: Int) = post { pages[pageId]?.stopFling() }
        override fun tap(pageId: Int, x: Float, y: Float) = post { pages[pageId]?.tap(x, y) }
        override fun setLifecycle(pageId: Int, lifecycle: Int) = post {
            PageLifecycle.entries.getOrNull(lifecycle)?.let { pages[pageId]?.setLifecycle(it) }
        }
        override fun trimMemory(level: Int) = post { pages.values.forEach { it.trimMemory() } }
    }

    private fun post(block: () -> Unit) = TangentEngineThread.post(block)

    override fun onBind(intent: Intent): IBinder = binder

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        post { pages.values.forEach { it.trimMemory() } }
    }

    override fun onDestroy() {
        post { pages.values.forEach { it.destroy() }; pages.clear() }
        super.onDestroy()
    }
}
