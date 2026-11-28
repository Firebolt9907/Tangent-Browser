package com.firebolt9907.tangentbrowser.engine

import com.firebolt9907.tangentbrowser.engine.api.SessionHistory
import com.firebolt9907.tangentbrowser.engine.tangent.FlingAnimator
import com.firebolt9907.tangentbrowser.engine.tangent.TangentUrlPolicy
import com.firebolt9907.tangentbrowser.engine.tangent.TangentUrlPolicy.Decision
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle as L

class SessionHistoryTest {
    @Test fun pushBackForwardAndTruncate() {
        val h = SessionHistory()
        assertFalse(h.canGoBack)
        h.push("a"); h.push("b"); h.push("c")
        assertEquals("b", h.back()?.url)
        assertEquals("a", h.back()?.url)
        assertNull(h.back())
        assertTrue(h.canGoForward)
        assertEquals("b", h.forward()?.url)
        h.push("d") // new navigation drops forward entry "c"
        assertEquals(listOf("a", "b", "d"), h.urls())
        assertFalse(h.canGoForward)
    }

    @Test fun boundedSize() {
        val h = SessionHistory(maxEntries = 3)
        listOf("1", "2", "3", "4").forEach(h::push)
        assertEquals(listOf("2", "3", "4"), h.urls())
        assertEquals(2, h.index)
    }

    @Test fun replaceDoesNotGrowHistory() {
        val h = SessionHistory()
        h.push("a"); h.replace("a2")
        assertEquals(listOf("a2"), h.urls())
    }

    @Test fun peekDoesNotMove() {
        val h = SessionHistory()
        assertNull(h.peek(-1))
        h.push("a"); h.push("b")
        assertEquals("a", h.peek(-1)?.url)
        assertNull(h.peek(+1))
        assertEquals(1, h.index)
    }
}

class TangentUrlPolicyTest {
    private val p = TangentUrlPolicy.ASSET_PREFIX

    @Test fun packagedAssetsLoad() {
        assertEquals(Decision.Asset("engine-preview/index.html"), TangentUrlPolicy.decide("${p}engine-preview/index.html"))
        assertEquals(
            Decision.Asset("engine-preview/c.html"),
            TangentUrlPolicy.decide("${p}engine-preview/./b/../c.html#frag"),
        )
        assertEquals(Decision.Blank, TangentUrlPolicy.decide("about:blank"))
    }

    @Test fun traversalAndEmptyPathsRefused() {
        assertTrue(TangentUrlPolicy.decide("${p}../../data/secret") is Decision.Refused)
        assertTrue(TangentUrlPolicy.decide("${p}a/../../x") is Decision.Refused)
        assertTrue(TangentUrlPolicy.decide(p) is Decision.Refused)
        // Other packaged assets (extensions, rules) are not documents for this engine.
        assertTrue(TangentUrlPolicy.decide("${p}extensions/reader/manifest.json") is Decision.Refused)
        assertTrue(TangentUrlPolicy.decide("${p}engine-preview/../reader_rules.json") is Decision.Refused)
        // Encoded dots and backslashes are not decoded: they become literal (non-existent) names
        // inside the allowed directory, never an escape from it.
        assertEquals(
            Decision.Asset("engine-preview/%2e%2e/x"),
            TangentUrlPolicy.decide("${p}engine-preview/%2e%2e/x"),
        )
        assertTrue(TangentUrlPolicy.decide("${p}..\\engine-preview/x") is Decision.Refused)
    }

    @Test fun unsupportedSchemesAreRefusedNotFaked() {
        for (u in listOf("javascript:alert(1)", "file:///data/data/x", "content://a/b", "ftp://x/y", "https://user:pw@x.test/")) {
            assertTrue(u, TangentUrlPolicy.decide(u) is Decision.Refused)
        }
    }

    @Test fun httpGoesThroughTheBroker() {
        assertEquals(Decision.Network("https://example.com/"), TangentUrlPolicy.decide("https://example.com/"))
        assertEquals(Decision.Network("http://x.test/a?b"), TangentUrlPolicy.decide("http://x.test/a?b"))
        assertTrue(TangentUrlPolicy.isFetchable("https://a.test/img.png"))
        assertFalse("no host", TangentUrlPolicy.isFetchable("https:///nohost"))
        assertFalse("credentials in URL", TangentUrlPolicy.isFetchable("https://u:p@a.test/"))
        assertFalse(TangentUrlPolicy.isFetchable("file:///etc/passwd"))
        assertFalse(TangentUrlPolicy.isFetchable("not a url"))
    }
}

class FlingAnimatorTest {
    @Test fun distanceIsFrameRateIndependentAndTerminates() {
        fun run(dt: Float): Pair<Float, Int> {
            val f = FlingAnimator(); f.start(3000f)
            var total = 0f; var frames = 0
            while (f.isActive && frames < 10_000) { total += f.step(dt); frames++ }
            return total to frames
        }
        val (d60, n60) = run(1f / 60f)
        val (d120, n120) = run(1f / 120f)
        assertEquals(d60, d120, 2f)
        // Analytical limit v0/k minus the stopped tail (v_stop/k).
        assertEquals((3000f - 40f) / 4.5f, d60, 10f)
        assertTrue("fling must stop in bounded frames", n60 < 120 && n120 < 240)
    }

    @Test fun inactiveProducesNoWork() {
        val f = FlingAnimator()
        assertFalse(f.isActive)
        assertEquals(0f, f.step(0.016f))
        f.start(10f) // below stop velocity
        assertFalse(f.isActive)
    }
}

class EngineChoiceTest {
    @Test fun defaultsAndUnknownValuesFallBackToGecko() {
        val gecko = com.firebolt9907.tangentbrowser.engine.api.EngineBackendKind.GECKO
        assertEquals(gecko, com.firebolt9907.tangentbrowser.engine.api.EngineChoice.parse(null))
        assertEquals(gecko, com.firebolt9907.tangentbrowser.engine.api.EngineChoice.parse("SERVO"))
        assertEquals(gecko, com.firebolt9907.tangentbrowser.engine.api.EngineChoice.parse("tangent"))
        assertEquals(
            com.firebolt9907.tangentbrowser.engine.api.EngineBackendKind.TANGENT,
            com.firebolt9907.tangentbrowser.engine.api.EngineChoice.parse("TANGENT"),
        )
    }
}

class ScriptTimerPolicyTest {
    private val p = com.firebolt9907.tangentbrowser.engine.tangent.ScriptTimerPolicy

    @Test fun noTimerSchedulesNothing() {
        for (l in L.entries) assertNull(p.delayFor(l, -1.0))
        assertNull(p.delayFor(L.FOREGROUND, Double.NaN))
    }

    @Test fun lowerTiersNeverDoMoreWork() {
        assertEquals(5L, p.delayFor(L.FOREGROUND, 4.2))
        assertEquals(0L, p.delayFor(L.FOREGROUND, 0.0))
        assertEquals(1000L, p.delayFor(L.BACKGROUND, 4.2), "background timers coalesce to >= 1 s")
        assertEquals(5000L, p.delayFor(L.BACKGROUND, 5000.0))
        assertNull(p.delayFor(L.FROZEN, 4.2))
        assertNull(p.delayFor(L.DISCARDED, 4.2))
    }

    private fun assertEquals(expected: Long?, actual: Long?, msg: String) = org.junit.Assert.assertEquals(msg, expected, actual)
}
