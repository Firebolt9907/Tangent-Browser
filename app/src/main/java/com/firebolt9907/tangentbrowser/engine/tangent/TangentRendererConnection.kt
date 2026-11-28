package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.RemoteException
import android.util.Log
import com.firebolt9907.tangentbrowser.engine.tangent.renderer.TangentRendererService

/**
 * App-process side of the renderer sandbox. Binds [TangentRendererService] lazily (first page),
 * queues calls until connected, and reports renderer death to every live page so it can say so
 * and reload — the browser process itself is unaffected by a renderer crash.
 *
 * Main thread only.
 */
internal class TangentRendererConnection(context: Context) {
    private val appContext = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private var renderer: ITangentRenderer? = null
    private var binding = false
    private val pending = ArrayDeque<(ITangentRenderer) -> Unit>()
    private val deathListeners = LinkedHashSet<() -> Unit>()
    private var nextPageId = 1

    private val crashSink = object : ITangentCrashSink.Stub() {
        override fun onRendererCrash(threadName: String?, stackTrace: String?) {
            Log.e(TAG, "renderer crashed on thread $threadName:\n$stackTrace")
            RendererCrashReports.recordJavaCrash(appContext, threadName.orEmpty(), stackTrace.orEmpty())
        }
    }

    private val connection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            val r = ITangentRenderer.Stub.asInterface(service)
            renderer = r
            runCatching { r.setCrashSink(crashSink) }
            binding = false
            while (pending.isNotEmpty()) dispatch(r, pending.removeFirst())
        }

        override fun onServiceDisconnected(name: ComponentName) {
            // Renderer process died (crash, OOM kill). Android rebinds automatically.
            Log.w(TAG, "renderer process died")
            renderer = null
            deathListeners.toList().forEach { it() }
        }
    }

    fun newPageId(): Int = nextPageId++

    fun addDeathListener(l: () -> Unit) { deathListeners += l }
    fun removeDeathListener(l: () -> Unit) { deathListeners -= l }

    /** Run [call] against the renderer now, or once connected. */
    fun call(call: (ITangentRenderer) -> Unit) {
        check(Looper.myLooper() == Looper.getMainLooper())
        val r = renderer
        if (r != null) dispatch(r, call) else {
            pending.addLast(call)
            bind()
        }
    }

    /** Synchronous calls (detachSurface) only make sense when connected; skipped otherwise. */
    fun callIfConnected(call: (ITangentRenderer) -> Unit) {
        renderer?.let { dispatch(it, call) }
    }

    private fun bind() {
        if (binding) return
        binding = true
        val ok = appContext.bindService(
            Intent(appContext, TangentRendererService::class.java),
            connection,
            Context.BIND_AUTO_CREATE or Context.BIND_IMPORTANT,
        )
        if (!ok) {
            binding = false
            Log.e(TAG, "could not bind the renderer service")
        }
    }

    private fun dispatch(r: ITangentRenderer, call: (ITangentRenderer) -> Unit) {
        try {
            call(r)
        } catch (e: RemoteException) {
            Log.w(TAG, "renderer call failed", e) // death is reported via onServiceDisconnected
        }
    }

    fun postMain(block: () -> Unit) { main.post(block) }

    companion object {
        private const val TAG = "TangentRenderer"
        @Volatile private var instance: TangentRendererConnection? = null
        fun get(context: Context): TangentRendererConnection =
            instance ?: synchronized(this) { instance ?: TangentRendererConnection(context).also { instance = it } }
    }
}
