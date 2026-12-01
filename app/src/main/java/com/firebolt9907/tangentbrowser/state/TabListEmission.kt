package com.firebolt9907.tangentbrowser.state

import mozilla.components.browser.state.state.TabSessionState

/**
 * Decides whether the store's tab list changed in a way the UI can see, so `Components.tabsList`
 * only re-emits (and `TangentRoot` — a ~4700-line composable — only recomposes) when it matters.
 *
 * Comparing the raw `List<TabSessionState>` emitted on EVERY content change of EVERY tab: each
 * progress tick, each blocked tracker (`trackingProtection`), security-info update, etc. Profiling a
 * page load showed TangentRoot recomposition as the largest single cost on the UI thread.
 *
 * Fields compared are exactly the ones the UI reads off these objects (TangentRoot, BottomBarLayer,
 * TangentOverlaySheets, the grid captions). If UI code starts reading another tab field from
 * `tabsList`, add it here or it will go stale:
 * - every tab: id/order, url, title, icon, loading, private, contextId, parentId, engine session,
 *   crashed.
 * - the selected tab additionally: progress, canGoBack/Forward, history, hitResult.
 *
 * A selection change always emits, so the newly-selected tab never carries fields that were
 * skipped while it was in the background.
 */
internal fun tabListChanged(
    old: List<TabSessionState>,
    new: List<TabSessionState>,
    selectedId: String?,
    previousSelectedId: String?,
): Boolean {
    if (old === new) return false
    if (selectedId != previousSelectedId) return true
    if (old.size != new.size) return true
    for (i in new.indices) {
        val a = old[i]
        val b = new[i]
        if (a === b) continue
        if (a.id != b.id) return true
        if (visibleFieldsDiffer(a, b)) return true
        if (b.id == selectedId && selectedFieldsDiffer(a, b)) return true
    }
    return false
}

private fun visibleFieldsDiffer(a: TabSessionState, b: TabSessionState): Boolean {
    val ac = a.content
    val bc = b.content
    return ac.url != bc.url ||
        ac.title != bc.title ||
        ac.icon !== bc.icon ||
        ac.loading != bc.loading ||
        ac.private != bc.private ||
        a.contextId != b.contextId ||
        a.parentId != b.parentId ||
        a.engineState.engineSession !== b.engineState.engineSession ||
        a.engineState.crashed != b.engineState.crashed
}

private fun selectedFieldsDiffer(a: TabSessionState, b: TabSessionState): Boolean {
    val ac = a.content
    val bc = b.content
    return ac.progress != bc.progress ||
        ac.canGoBack != bc.canGoBack ||
        ac.canGoForward != bc.canGoForward ||
        ac.history != bc.history ||
        ac.hitResult !== bc.hitResult
}
