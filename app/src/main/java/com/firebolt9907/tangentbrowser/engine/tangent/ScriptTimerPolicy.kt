package com.firebolt9907.tangentbrowser.engine.tangent

import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import kotlin.math.ceil
import kotlin.math.max

/**
 * When to wake the engine thread for a page's next script timer. Pure (JVM-tested).
 *
 * There is exactly one pending wakeup per page, scheduled from the engine's own "next due"
 * answer — never a periodic poll. Lower lifecycle tiers do strictly less work:
 * FOREGROUND runs timers when due, BACKGROUND coalesces them to at most once per second
 * (Chrome's background-tab policy), FROZEN and DISCARDED never wake.
 */
object ScriptTimerPolicy {
    const val BACKGROUND_MIN_DELAY_MS = 1000L

    /** Delay in ms for [nextDueMs] (`< 0` = no timer), or null to schedule nothing. */
    fun delayFor(lifecycle: PageLifecycle, nextDueMs: Double): Long? {
        if (nextDueMs < 0 || nextDueMs.isNaN()) return null
        val due = ceil(nextDueMs).toLong()
        return when (lifecycle) {
            PageLifecycle.FOREGROUND -> due
            PageLifecycle.BACKGROUND -> max(due, BACKGROUND_MIN_DELAY_MS)
            PageLifecycle.FROZEN, PageLifecycle.DISCARDED -> null
        }
    }
}
