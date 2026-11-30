package com.firebolt9907.tangentbrowser.engine.tangent

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.VelocityTracker
import android.view.ViewConfiguration
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageView
import kotlin.math.abs

/**
 * App-process view for a Tangent page. It owns the [SurfaceView], vsync and touch handling. The
 * sandboxed renderer draws into a shared-memory frame (an isolated process may not use Surface
 * buffers); this view copies each finished frame to the Surface with [TangentBlit]. One frame is
 * in flight at most, so the renderer never overwrites a frame before it reaches the screen.
 */
@SuppressLint("ViewConstructor")
internal class TangentPageView(
    context: Context,
    private val renderer: TangentRendererConnection,
) : SurfaceView(context), EnginePageView, SurfaceHolder.Callback {
    override val view get() = this

    private var page: TangentEnginePage? = null
    private var surfaceSize: Pair<Int, Int>? = null

    // Frame hand-over (main thread): the renderer draws into [frame]; we copy it to the Surface.
    private var frame: android.os.SharedMemory? = null
    private var frameView: java.nio.ByteBuffer? = null
    private var frameW = 0
    private var frameH = 0
    /** A frame() was sent and its frameDone has not arrived: never let the renderer overwrite a
     *  buffer we have not copied yet. */
    private var inFlight = false
    private var vsyncPosted = false
    private var wantFrame = false
    private val vsync = android.view.Choreographer.FrameCallback { t -> onVsync(t) }

    // Refresh-rate voting (energy-aware): ask for the display's top rate only while frames are
    // actually being produced (touch, scroll, fling, script animation), and withdraw the request
    // shortly after the last frame so a static page lets the panel drop back down. Without a vote
    // the system keeps the panel at its default (60 Hz on a Pixel 8).
    private var highRateVoted = false
    private val dropRateVote = Runnable { voteFrameRate(high = false) }

    private fun maxRefreshRate(): Float =
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            context.display?.supportedModes?.maxOfOrNull { it.refreshRate } ?: 60f
        } else {
            60f
        }

    private fun voteFrameRate(high: Boolean) {
        if (high) {
            removeCallbacks(dropRateVote)
            postDelayed(dropRateVote, RATE_IDLE_MS) // one pending message, re-armed per frame
        }
        if (android.os.Build.VERSION.SDK_INT < 30 || high == highRateVoted) return
        val surface = holder.surface
        if (!surface.isValid) return
        highRateVoted = high
        runCatching {
            surface.setFrameRate(
                if (high) maxRefreshRate() else 0f, // 0 = no preference
                android.view.Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
            )
        }
    }

    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private var velocityTracker: VelocityTracker? = null
    private var downY = 0f
    private var lastY = 0f
    private var dragging = false

    private val sink = object : TangentEnginePage.FrameSink {
        override fun onFrameRequested() {
            wantFrame = true
            voteFrameRate(high = true)
            postVsync()
        }

        override fun onFrameDone(drawn: Boolean) {
            inFlight = false
            val buf = frameView
            if (drawn && buf != null && holder.surface.isValid) {
                val r = TangentBlit.nativeBlit(holder.surface, buf, frameW, frameH)
                if (r != 0) android.util.Log.w("TangentPageView", "blit failed: $r")
            }
            if (wantFrame) postVsync()
        }
    }

    init {
        holder.addCallback(this)
    }

    override fun attach(page: EnginePage) {
        require(page is TangentEnginePage) { "Tangent view can only render Tangent pages" }
        this.page = page
        page.frameSink = sink
        surfaceSize?.let { (w, h) -> sendFrameBuffer(page, w, h) }
    }

    override fun detach() {
        page?.let { releaseFrameBuffer(it) }
        page?.frameSink = null
        page = null
    }

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, w: Int, h: Int) {
        surfaceSize = w to h
        highRateVoted = false // a new Surface has no vote yet
        page?.let { sendFrameBuffer(it, w, h) }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        surfaceSize = null
        page?.let { releaseFrameBuffer(it) }
    }

    private fun sendFrameBuffer(p: TangentEnginePage, w: Int, h: Int) {
        releaseFrameBuffer(p)
        val shm = android.os.SharedMemory.create("tangent-frame", w * h * 4)
        frame = shm
        frameView = shm.mapReadOnly()
        frameW = w; frameH = h
        val density = resources.displayMetrics.density
        // Binder dups the fd for the renderer; we keep ours for reading.
        // The call may be queued until the renderer connects; by then a resize can have replaced
        // (and closed) this buffer, and parcelling a closed SharedMemory throws. Send only the
        // buffer that is still current.
        renderer.call { if (frame === shm) it.attachFrameBuffer(p.pageId, shm, w, h, density) }
    }

    private fun releaseFrameBuffer(p: TangentEnginePage) {
        if (frame == null) return
        // Synchronous (bounded) in the renderer: it must stop writing before we unmap.
        renderer.callIfConnected { it.detachFrameBuffer(p.pageId) }
        frameView?.let { android.os.SharedMemory.unmap(it) }
        frameView = null
        frame?.close()
        frame = null
        inFlight = false
    }

    private fun postVsync() {
        if (vsyncPosted) return
        vsyncPosted = true
        android.view.Choreographer.getInstance().postFrameCallback(vsync)
    }

    private fun onVsync(frameTimeNanos: Long) {
        vsyncPosted = false
        val p = page ?: return
        if (frame == null || !wantFrame) return
        if (inFlight) { postVsync(); return } // previous frame not copied yet
        wantFrame = false
        inFlight = true
        renderer.call { it.frame(p.pageId, frameTimeNanos) }
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val id = page?.pageId ?: return true
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                voteFrameRate(high = true) // be at full rate before the first scroll frame
                velocityTracker?.recycle()
                velocityTracker = VelocityTracker.obtain().apply { addMovement(event) }
                downY = event.y; lastY = event.y; dragging = false
                renderer.call { it.stopFling(id) }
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
                    renderer.call { it.scrollBy(id, dy) }
                }
            }
            MotionEvent.ACTION_UP -> {
                val vt = velocityTracker
                if (dragging && vt != null) {
                    vt.addMovement(event)
                    vt.computeCurrentVelocity(1000)
                    val vy = -vt.yVelocity
                    renderer.call { it.fling(id, vy) }
                } else if (!dragging) {
                    val x = event.x; val y = event.y
                    renderer.call { it.tap(id, x, y) }
                    performClick()
                }
                velocityTracker?.recycle(); velocityTracker = null
            }
            MotionEvent.ACTION_CANCEL -> { velocityTracker?.recycle(); velocityTracker = null }
        }
        return true
    }

    override fun performClick(): Boolean = super.performClick()

    private companion object {
        /** How long after the last frame the high refresh-rate vote is withdrawn. */
        const val RATE_IDLE_MS = 500L
    }
}
