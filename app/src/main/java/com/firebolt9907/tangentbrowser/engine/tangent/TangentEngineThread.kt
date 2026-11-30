package com.firebolt9907.tangentbrowser.engine.tangent

import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.Process

/**
 * The one thread that touches native Tangent pages. It has a Looper, so [android.view.Choreographer]
 * frame callbacks are delivered straight onto it: vsync → render happens without hopping through
 * the UI thread, and the thread sleeps in the Looper (no polling) whenever no page has damage.
 *
 * Priority is DISPLAY (like RenderThread) because it produces frames; it does no work when idle.
 */
internal object TangentEngineThread {
    private val thread = HandlerThread("TangentEngine", Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    val handler = Handler(thread.looper)
    val main = Handler(Looper.getMainLooper())

    fun post(block: () -> Unit) { handler.post(block) }
    fun postMain(block: () -> Unit) { main.post(block) }
    fun assertOnThread() = check(Looper.myLooper() == thread.looper) { "not on TangentEngine thread" }
}
