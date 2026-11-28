package com.firebolt9907.tangentbrowser.engine.tangent

import android.annotation.SuppressLint
import android.content.Context
import android.util.Log
import android.view.Choreographer
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.VelocityTracker
import android.view.ViewConfiguration
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageView
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.abs

/**
 * Displays a [TangentEnginePage] in its own [SurfaceView] layer (composited by SurfaceFlinger, so
 * no copy through the app's RenderThread) and turns touches into scroll/fling/tap.
 *
 * Energy contract: a vsync callback is registered only when the page reports damage or a fling
 * is in progress. A static page registers no callbacks at all, so the engine thread stays asleep.
 */
@SuppressLint("ViewConstructor")
internal class TangentPageView(context: Context) : SurfaceView(context), EnginePageView, SurfaceHolder.Callback {
    override val view get() = this

    // ---- engine thread ----
    private var page: TangentEnginePage? = null
    private var surface: Surface? = null
    private var frameScheduled = false
    private val fling = FlingAnimator()
    private var lastFrameNanos = 0L
    /** Rolling frame stats for the benchmark overlay / logcat (engine thread). */
    var framesRendered = 0L
        private set
    var lastFrameMicros = 0L
        private set

    // ---- main thread (touch) ----
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private var velocityTracker: VelocityTracker? = null
    private var downX = 0f
    private var downY = 0f
    private var lastY = 0f
    private var dragging = false

    private val frameCallback = Choreographer.FrameCallback { now -> doFrame(now) }

    init {
        holder.addCallback(this)
    }

    override fun attach(page: EnginePage) {
        require(page is TangentEnginePage) { "Tangent view can only render Tangent pages" }
        val w = width; val h = height; val density = resources.displayMetrics.density
        TangentEngineThread.post {
            this.page?.frameRequester = null
            this.page = page
            page.frameRequester = ::scheduleFrame
            if (w > 0 && h > 0) page.setViewport(w, h, density)
            scheduleFrame()
        }
    }

    override fun detach() = TangentEngineThread.post {
        page?.frameRequester = null
        page = null
        fling.cancel()
    }

    // ---- SurfaceHolder.Callback (main thread) ----

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, w: Int, h: Int) {
        val s = holder.surface
        val density = resources.displayMetrics.density
        TangentEngineThread.post {
            surface = s
            page?.setViewport(w, h, density)
            scheduleFrame()
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        // The Surface must not be touched after this returns: synchronously detach it from the
        // engine thread. Bounded wait so a wedged engine cannot ANR the UI thread forever.
        val latch = CountDownLatch(1)
        TangentEngineThread.post { surface = null; fling.cancel(); latch.countDown() }
        if (!latch.await(500, TimeUnit.MILLISECONDS)) Log.w(TAG, "engine thread slow to release surface")
    }

    // ---- frames (engine thread) ----

    private fun scheduleFrame() {
        if (frameScheduled || surface == null || page == null) return
        frameScheduled = true
        Choreographer.getInstance().postFrameCallback(frameCallback)
    }

    private fun doFrame(frameTimeNanos: Long) {
        frameScheduled = false
        val p = page ?: return
        val s = surface ?: return
        val handle = p.nativeHandle
        if (handle == 0L) return

        if (fling.isActive) {
            val dt = if (lastFrameNanos == 0L) 1f / 60f else ((frameTimeNanos - lastFrameNanos) / 1e9f).coerceIn(0f, 0.05f)
            val delta = fling.step(dt)
            // Stop at document edges instead of spinning vsync against a clamped scroll.
            if (delta != 0f && !TangentNative.nativeScrollBy(handle, 0f, delta)) fling.cancel()
        }
        lastFrameNanos = if (fling.isActive) frameTimeNanos else 0L

        val us = TangentNative.nativeRenderToSurface(handle, s)
        if (us >= 0) {
            framesRendered++
            lastFrameMicros = us
        } else if (us == -2L) {
            // Do NOT reschedule: the damage is still pending, so re-checking needsFrame here would
            // spin every vsync. The next surfaceChanged or new damage (scroll, load) retries.
            Log.w(TAG, "surface render failed; retrying on next surface change or damage")
            fling.cancel()
            return
        }
        if (fling.isActive || TangentNative.nativeNeedsFrame(handle)) scheduleFrame()
    }

    // ---- input (main thread) ----

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                velocityTracker?.recycle()
                velocityTracker = VelocityTracker.obtain().apply { addMovement(event) }
                downX = event.x; downY = event.y; lastY = event.y; dragging = false
                TangentEngineThread.post { fling.cancel() }
            }
            MotionEvent.ACTION_MOVE -> {
                velocityTracker?.addMovement(event)
                if (!dragging && abs(event.y - downY) > touchSlop) {
                    dragging = true
                    lastY = event.y
                }
                if (dragging) {
                    val dy = lastY - event.y
                    lastY = event.y
                    TangentEngineThread.post { scrollBy(dy) }
                }
            }
            MotionEvent.ACTION_UP -> {
                val vt = velocityTracker
                if (dragging && vt != null) {
                    vt.addMovement(event)
                    vt.computeCurrentVelocity(1000)
                    val vy = -vt.yVelocity
                    TangentEngineThread.post { fling.start(vy); scheduleFrame() }
                } else if (!dragging) {
                    val x = event.x; val y = event.y
                    TangentEngineThread.post { page?.tap(x, y) }
                    performClick()
                }
                velocityTracker?.recycle(); velocityTracker = null
            }
            MotionEvent.ACTION_CANCEL -> { velocityTracker?.recycle(); velocityTracker = null }
        }
        return true
    }

    override fun performClick(): Boolean = super.performClick()

    private fun scrollBy(dy: Float) {
        val handle = page?.nativeHandle ?: return
        if (handle != 0L && TangentNative.nativeScrollBy(handle, 0f, dy)) scheduleFrame()
    }

    private companion object {
        const val TAG = "TangentPageView"
    }
}
