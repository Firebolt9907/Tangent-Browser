package com.firebolt9907.tangentbrowser.engine.tangent

import kotlin.math.abs
import kotlin.math.exp

/**
 * Frame-rate-independent exponential-decay fling. Pure Kotlin (JVM-tested). Ends as soon as the
 * velocity is imperceptible so the engine stops requesting vsync promptly — a fling that decays
 * "forever" at sub-pixel speed is a classic source of wasted frames.
 */
class FlingAnimator(
    /** Velocity decay rate in 1/s; ~4.5 approximates Android's default scroller feel. */
    private val friction: Float = 4.5f,
    /** Below this speed (px/s) the fling stops. */
    private val stopVelocity: Float = 40f,
) {
    var velocity: Float = 0f
        private set
    val isActive: Boolean get() = abs(velocity) >= stopVelocity

    fun start(velocityPxPerSec: Float) { velocity = velocityPxPerSec }
    fun cancel() { velocity = 0f }

    /** Advance by [dtSec]; returns the scroll delta in px for this step (0 when inactive). */
    fun step(dtSec: Float): Float {
        if (!isActive || dtSec <= 0f) return 0f
        val decay = exp(-friction * dtSec)
        // Exact integral of v·e^(−kt) over the step, so distance is independent of frame rate.
        val delta = velocity * (1f - decay) / friction
        velocity *= decay
        if (!isActive) velocity = 0f
        return delta
    }
}
