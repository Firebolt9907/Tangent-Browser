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
 * App-process view for a Tangent page. It owns only the [SurfaceView] and touch handling: the
 * Surface is handed to the sandboxed renderer process, which draws into it directly (no pixel
 * copies cross the process boundary), and gestures are forwarded as oneway binder calls.
 */
@SuppressLint("ViewConstructor")
internal class TangentPageView(
    context: Context,
    private val renderer: TangentRendererConnection,
) : SurfaceView(context), EnginePageView, SurfaceHolder.Callback {
    override val view get() = this

    private var page: TangentEnginePage? = null
    private var surfaceSize: Pair<Int, Int>? = null

    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private var velocityTracker: VelocityTracker? = null
    private var downY = 0f
    private var lastY = 0f
    private var dragging = false

    init {
        holder.addCallback(this)
    }

    override fun attach(page: EnginePage) {
        require(page is TangentEnginePage) { "Tangent view can only render Tangent pages" }
        this.page = page
        surfaceSize?.let { (w, h) -> sendSurface(page, w, h) }
    }

    override fun detach() {
        page?.let { p -> renderer.callIfConnected { it.detachSurface(p.pageId) } }
        page = null
    }

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, w: Int, h: Int) {
        surfaceSize = w to h
        page?.let { sendSurface(it, w, h) }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        surfaceSize = null
        // Synchronous (bounded) in the renderer: it must stop drawing before this returns.
        page?.let { p -> renderer.callIfConnected { it.detachSurface(p.pageId) } }
    }

    private fun sendSurface(p: TangentEnginePage, w: Int, h: Int) {
        val s = holder.surface
        val density = resources.displayMetrics.density
        renderer.call { it.attachSurface(p.pageId, s, w, h, density) }
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val id = page?.pageId ?: return true
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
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
}
