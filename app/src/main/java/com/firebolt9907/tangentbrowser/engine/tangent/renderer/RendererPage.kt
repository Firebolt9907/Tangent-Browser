package com.firebolt9907.tangentbrowser.engine.tangent.renderer

import android.content.res.AssetManager
import android.util.Log
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import com.firebolt9907.tangentbrowser.engine.tangent.FlingAnimator
import com.firebolt9907.tangentbrowser.engine.tangent.ITangentPageClient
import com.firebolt9907.tangentbrowser.engine.tangent.ScriptTimerPolicy
import com.firebolt9907.tangentbrowser.engine.tangent.TangentEngineThread
import com.firebolt9907.tangentbrowser.engine.tangent.TangentNative

/**
 * One page inside the sandboxed renderer process. Everything here runs on [TangentEngineThread]
 * (the renderer's only engine thread); the native handle never leaves it.
 *
 * Energy contract: a frame is requested from the browser process (which owns vsync — isolated
 * processes cannot open a display event connection) only while the page has damage or a fling is
 * running, and exactly one timer wakeup is pending at a
 * time, scheduled by [ScriptTimerPolicy].
 */
internal class RendererPage(
    private val assets: AssetManager,
    private val client: ITangentPageClient,
) {
    private var handle = 0L
    private var frame: android.os.SharedMemory? = null
    private var frameBuffer: java.nio.ByteBuffer? = null
    private var width = 1
    private var height = 1
    private var scale = 1f
    private var lifecycle = PageLifecycle.FOREGROUND
    private var lastHtml: String? = null
    private var lastBase: String? = null
    private var hostFetched = false
    /**
     * Bumped per native document. Request ids sent to the app carry it in their high 32 bits, so a
     * late response for a previous document can never be delivered into the current one.
     */
    private var generation = 0L
    private var frameScheduled = false
    private var surfaceBroken = false
    private val fling = FlingAnimator()
    private var lastFrameNanos = 0L
    private val timerRunnable = Runnable { runTimers() }

    private var cookies = ""
    private var localStorage = ""

    fun load(html: String, baseUrl: String?, hostFetched: Boolean, cookies: String = "", localStorage: String = "") {
        destroyNative()
        lastHtml = html; lastBase = baseUrl; this.hostFetched = hostFetched
        this.cookies = cookies; this.localStorage = localStorage
        createNative()
        client.safely { onDocumentReady(TangentNative.nativeTitle(handle).orEmpty()) }
        afterScript() // inline scripts ran during nativeCreate
        scheduleFrame()
    }

    fun attachFrameBuffer(shm: android.os.SharedMemory, w: Int, h: Int, density: Float) {
        detachFrameBuffer()
        frame = shm
        frameBuffer = shm.mapReadWrite()
        // A request made before the buffer existed may have been dropped by the browser; ask again.
        frameScheduled = false
        surfaceBroken = false
        width = w.coerceAtLeast(1); height = h.coerceAtLeast(1); scale = density
        if (handle != 0L) {
            TangentNative.nativeResize(handle, width, height, scale)
            TangentNative.nativeInvalidate(handle) // the new buffer is empty: repaint all of it
        }
        scheduleFrame()
    }

    fun detachFrameBuffer() {
        fling.cancel()
        frameBuffer?.let { android.os.SharedMemory.unmap(it) }
        frameBuffer = null
        frame?.close()
        frame = null
    }

    fun scrollBy(dy: Float) {
        if (handle != 0L && TangentNative.nativeScrollBy(handle, 0f, dy)) scheduleFrame()
    }

    fun fling(velocityY: Float) {
        fling.start(velocityY)
        scheduleFrame()
    }

    fun stopFling() = fling.cancel()

    fun tap(x: Float, y: Float) {
        if (handle == 0L) return
        val href = TangentNative.nativeTap(handle, x, y) // dispatches click to page script first
        afterScript()
        if (href != null) client.safely { onLinkActivated(href) }
    }

    fun setLifecycle(state: PageLifecycle) {
        lifecycle = state
        when (state) {
            PageLifecycle.FOREGROUND -> {
                if (handle == 0L && lastHtml != null) createNative()
                scheduleFrame()
                scheduleTimers()
            }
            PageLifecycle.BACKGROUND -> scheduleTimers()
            PageLifecycle.FROZEN -> {
                TangentEngineThread.handler.removeCallbacks(timerRunnable)
                if (handle != 0L) TangentNative.nativeTrimMemory(handle)
            }
            PageLifecycle.DISCARDED -> destroyNative()
        }
    }

    fun trimMemory() {
        if (handle != 0L) TangentNative.nativeTrimMemory(handle)
    }

    fun destroy() {
        destroyNative()
        detachFrameBuffer()
    }

    // ---- internals ----

    private fun createNative() {
        generation++
        handle = TangentNative.nativeCreate(lastHtml.orEmpty(), lastBase, width, height, scale, assets, hostFetched, cookies, localStorage)
        drainRequests()
    }

    /** Forward queued subresource requests to the app's network broker. Event-driven: called after
     *  load, frames, script and deliveries — the only points at which new requests can appear. */
    private fun drainRequests() {
        if (handle == 0L || !hostFetched) return
        TangentNative.nativeTakeResourceRequests(handle)?.let { lines ->
            for (line in lines.lineSequence()) {
                val id = line.substringBefore('\t').toLongOrNull() ?: continue
                val url = line.substringAfter('\t')
                client.safely { requestResource((generation shl 32) or id, url) }
            }
        }
        // Events for the browser process (pushState URL, cookie and storage writes, WebSocket ops).
        TangentNative.nativeTakeHostEvents(handle)?.let { ev -> client.safely { onPageEvents(ev) } }
        // Script requests: one record each (RS-separated); the id is the first field.
        TangentNative.nativeTakeScriptRequests(handle)?.let { records ->
            for (record in records.split('\u001e')) {
                val id = record.substringBefore('\u001f').toLongOrNull() ?: continue
                if (record.length > MAX_FETCH_RECORD_CHARS) {
                    // Would exceed Binder's transaction limit: refuse explicitly, never drop.
                    TangentNative.nativeDeliverScriptResponse(handle, id, 0, null, -1, null, "Request body too large for the Tangent engine yet")
                    continue
                }
                client.safely { requestFetch((generation shl 32) or id, record) }
            }
        }
    }

    fun hostMessage(kind: String, data: String) {
        if (handle == 0L) return
        TangentNative.nativeHostMessage(handle, kind, data)
        afterScript()
    }

    /** Answer to a script request (see [drainRequests]); same generation rule as [deliver]. */
    fun deliverFetch(requestId: Long, status: Int, headers: String?, body: android.os.ParcelFileDescriptor?, finalUrl: String?, error: String?) {
        if (handle == 0L || (requestId ushr 32) != generation) {
            body?.close()
            return
        }
        val fd = body?.detachFd() ?: -1
        TangentNative.nativeDeliverScriptResponse(handle, requestId and 0xffffffffL, status, headers, fd, finalUrl, error)
        afterScript()
    }

    fun deliver(requestId: Long, data: android.os.ParcelFileDescriptor?, error: String?) {
        if (handle == 0L || (requestId ushr 32) != generation) {
            data?.close() // a response for a document that is gone
            return
        }
        val fd = data?.detachFd() ?: -1 // ownership passes to native, which closes it
        TangentNative.nativeDeliverResource(handle, requestId and 0xffffffffL, fd, error ?: "failed")
        afterScript()
    }

    private fun destroyNative() {
        TangentEngineThread.handler.removeCallbacks(timerRunnable)
        fling.cancel()
        if (handle != 0L) {
            TangentNative.nativeDestroy(handle)
            handle = 0L
        }
    }

    private fun scheduleFrame() {
        if (frameScheduled || frameBuffer == null || handle == 0L || surfaceBroken) return
        if (lifecycle != PageLifecycle.FOREGROUND) return
        frameScheduled = true
        // Vsync comes from the browser process (isolated processes cannot use Choreographer).
        client.safely { requestFrame() }
    }

    fun doFrame(frameTimeNanos: Long) {
        frameScheduled = false
        val buf = frameBuffer
        if (buf == null || handle == 0L) {
            client.safely { frameDone(false) }
            return
        }
        if (fling.isActive) {
            val dt = if (lastFrameNanos == 0L) 1f / 60f else ((frameTimeNanos - lastFrameNanos) / 1e9f).coerceIn(0f, 0.05f)
            val delta = fling.step(dt)
            // Stop at document edges instead of spinning vsync against a clamped scroll.
            if (delta != 0f && !TangentNative.nativeScrollBy(handle, 0f, delta)) fling.cancel()
        }
        lastFrameNanos = if (fling.isActive) frameTimeNanos else 0L
        val us = TangentNative.nativeRenderToBuffer(handle, buf)
        client.safely { frameDone(us >= 0) } // the browser copies it to the screen
        if (us == -2L) {
            // Do not reschedule: damage is still pending, so re-checking would spin every vsync.
            // The next attachFrameBuffer (size change) or new damage retries.
            Log.w(TAG, "frame buffer render failed; retrying on next buffer or damage")
            surfaceBroken = true
            fling.cancel()
            return
        }
        drainRequests() // style resolution in this frame may have discovered new resources
        if (fling.isActive || TangentNative.nativeNeedsFrame(handle)) scheduleFrame()
    }

    private fun runTimers() {
        if (handle == 0L) return
        TangentNative.nativeRunTimers(handle)
        afterScript()
    }

    /** After any script entry: forward console output, repaint if the DOM changed, re-arm timers. */
    private fun afterScript() {
        if (handle == 0L) return
        TangentNative.nativeTakeConsole(handle)?.lineSequence()?.forEach { line ->
            val level = when (line.substringBefore('\t')) { "error" -> 2; "warn" -> 1; else -> 0 }
            client.safely { onConsole(level, line.substringAfter('\t').take(4000)) } // keep Binder parcels small
        }
        drainRequests()
        if (TangentNative.nativeNeedsFrame(handle)) {
            surfaceBroken = false
            scheduleFrame()
        }
        TangentEngineThread.handler.removeCallbacks(timerRunnable)
        val delay = ScriptTimerPolicy.delayFor(lifecycle, TangentNative.nativeNextTimerMs(handle)) ?: return
        TangentEngineThread.handler.postDelayed(timerRunnable, delay)
    }

    private fun scheduleTimers() = afterScript()

    private inline fun ITangentPageClient.safely(block: ITangentPageClient.() -> Unit) {
        try {
            block()
        } catch (e: android.os.RemoteException) {
            Log.w(TAG, "app side went away", e)
        }
    }

    private companion object {
        const val TAG = "TangentRenderer"
        /** Keeps one requestFetch transaction well under Binder's ~1 MB limit (UTF-16 chars). */
        const val MAX_FETCH_RECORD_CHARS = 300_000
    }
}
