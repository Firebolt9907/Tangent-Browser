package com.firebolt9907.tangentbrowser.state

import mozilla.components.browser.state.state.createTab
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TabListEmissionTest {
    private val a = createTab("https://a.example/", id = "a")
    private val b = createTab("https://b.example/", id = "b")

    private fun List<mozilla.components.browser.state.state.TabSessionState>.withB(
        f: (mozilla.components.browser.state.state.TabSessionState) -> mozilla.components.browser.state.state.TabSessionState,
    ) = map { if (it.id == "b") f(it) else it }

    @Test
    fun `background tab churn the UI never reads does not emit`() {
        val old = listOf(a, b)
        val new = old.withB { it.copy(content = it.content.copy(progress = 40, canGoBack = true)) }
        assertFalse(tabListChanged(old, new, selectedId = "a", previousSelectedId = "a"))
    }

    @Test
    fun `selected tab progress emits`() {
        val old = listOf(a, b)
        val new = old.withB { it.copy(content = it.content.copy(progress = 40)) }
        assertTrue(tabListChanged(old, new, selectedId = "b", previousSelectedId = "b"))
    }

    @Test
    fun `visible background fields emit`() {
        val old = listOf(a, b)
        assertTrue(tabListChanged(old, old.withB { it.copy(content = it.content.copy(title = "T")) }, "a", "a"))
        assertTrue(tabListChanged(old, old.withB { it.copy(content = it.content.copy(url = "https://c/")) }, "a", "a"))
        assertTrue(tabListChanged(old, old.withB { it.copy(content = it.content.copy(loading = true)) }, "a", "a"))
    }

    @Test
    fun `structure and selection changes emit`() {
        val old = listOf(a, b)
        assertTrue(tabListChanged(old, listOf(b, a), "a", "a"))
        assertTrue(tabListChanged(old, listOf(a), "a", "a"))
        // Same list but selection moved: the newly selected tab may carry skipped fields.
        assertTrue(tabListChanged(old, old.toList(), "b", "a"))
        assertFalse(tabListChanged(old, old, "a", "a"))
    }
}
