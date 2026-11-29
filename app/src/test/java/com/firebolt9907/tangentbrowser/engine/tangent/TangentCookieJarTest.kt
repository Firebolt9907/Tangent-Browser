package com.firebolt9907.tangentbrowser.engine.tangent

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TangentCookieJarTest {
    // Minimal PSL stand-in: co.uk and com are suffixes.
    private val site: (String) -> String? = { h ->
        val l = h.split('.')
        when {
            h == "co.uk" || h == "com" -> null
            h.endsWith(".co.uk") -> l.takeLast(3).joinToString(".")
            else -> l.takeLast(2).joinToString(".")
        }
    }
    private fun jar() = TangentCookieJar(null, site)
    private val top = "https://www.shop.com/"

    @Test
    fun firstPartyCookiesRoundTrip() {
        val j = jar()
        j.set("https://www.shop.com/a/b", "sid=1; Path=/; HttpOnly", top)
        j.set("https://www.shop.com/a/b", "theme=dark", top) // default path /a
        assertEquals("sid=1", j.header("https://www.shop.com/", top))
        assertEquals("theme=dark; sid=1", j.header("https://www.shop.com/a/x", top))
        assertEquals("theme=dark", j.scriptView("https://www.shop.com/a/x")) // HttpOnly hidden
    }

    @Test
    fun thirdPartyCookiesAreBlocked() {
        val j = jar()
        j.set("https://tracker.net/p", "t=1; SameSite=None; Secure", top)
        assertNull(j.header("https://tracker.net/p", top))
        assertNull(j.header("https://tracker.net/p", "https://tracker.net/"))
    }

    @Test
    fun domainSecureAndPublicSuffixRules() {
        val j = jar()
        j.set("https://a.shop.com/", "d=1; Domain=shop.com", top)
        j.set("https://a.shop.com/", "x=1; Domain=com", top) // public suffix: rejected
        j.set("https://a.shop.com/", "y=1; Domain=other.com", top) // not a domain-match: rejected
        j.set("http://www.shop.com/", "s=1; Secure", "http://www.shop.com/") // Secure over http: rejected
        assertEquals("d=1", j.header("https://b.shop.com/", top))
        assertNull(j.header("http://www.shop.com/", "http://www.shop.com/")?.takeIf { it.contains("s=1") })
    }

    @Test
    fun expiryAndScriptRestrictions() {
        val j = jar()
        j.set("https://www.shop.com/", "a=1; Max-Age=60", top, now = 0)
        assertEquals("a=1", j.header("https://www.shop.com/", top, now = 1_000))
        assertNull(j.header("https://www.shop.com/", top, now = 61_000))
        j.set("https://www.shop.com/", "h=1; HttpOnly", top)
        j.set("https://www.shop.com/", "h=2", top, fromScript = true) // script cannot overwrite HttpOnly
        j.set("https://www.shop.com/", "k=1; HttpOnly", top, fromScript = true) // nor create one
        assertEquals("h=1", j.header("https://www.shop.com/", top))
        j.set("https://www.shop.com/", "h=1; Max-Age=0", top) // deletion
        assertNull(j.header("https://www.shop.com/", top))
    }

    @Test
    fun strictCookiesSkipCrossSiteNavigations() {
        val j = jar()
        j.set("https://www.shop.com/", "s=1; SameSite=Strict", top)
        j.set("https://www.shop.com/", "l=1", top)
        assertEquals("l=1", j.header("https://www.shop.com/", top, crossSiteNavigation = true))
        assertEquals("s=1; l=1", j.header("https://www.shop.com/", top))
    }

    @Test
    fun hostPrefixRules() {
        val j = jar()
        j.set("https://www.shop.com/", "__Host-a=1; Secure; Path=/", top)
        j.set("https://www.shop.com/", "__Host-b=1; Secure; Path=/; Domain=shop.com", top) // rejected
        assertEquals("__Host-a=1", j.header("https://www.shop.com/", top))
    }
}
