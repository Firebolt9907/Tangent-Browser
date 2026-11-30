package com.firebolt9907.tangentbrowser.engine.tangent

import java.net.InetAddress
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TangentScriptFetchTest {
    private fun ip(s: String) = InetAddress.getByName(s)

    @Test
    fun privateAddressesAreRecognised() {
        for (a in listOf("127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.0.5", "100.64.1.1", "::1", "fd00::1", "fe80::1", "0.0.0.0")) {
            assertTrue(a, TangentScriptFetch.isPrivateAddress(ip(a)))
        }
        for (a in listOf("8.8.8.8", "151.101.1.67", "2606:4700::1111")) {
            assertFalse(a, TangentScriptFetch.isPrivateAddress(ip(a)))
        }
    }

    @Test
    fun forbiddenHeadersCannotBeSetByScript() {
        for (h in listOf("Cookie", "cookie", "Host", "Origin", "Referer", "Authorization", "Proxy-Foo", "Sec-Fetch-Mode", "Content-Length")) {
            assertTrue(h, TangentScriptFetch.isForbiddenHeader(h))
        }
        for (h in listOf("Content-Type", "Accept", "X-Requested-With", "apollographql-client-name")) {
            assertFalse(h, TangentScriptFetch.isForbiddenHeader(h))
        }
    }

    @Test
    fun parsesRendererRecords() {
        val body = java.util.Base64.getEncoder().encodeToString("{\"q\":1}".toByteArray())
        val rec = listOf("7", "POST", "https://api.test/graphql", "cors", "fetch", "content-type\u001dapplication/json\u001cx-a\u001d1", body).joinToString("\u001f")
        val r = TangentScriptFetch.parse(rec, 42L)
        assertNotNull(r)
        r!!
        assertEquals(42L, r.id)
        assertEquals("POST", r.method)
        assertEquals("https://api.test/graphql", r.url)
        assertEquals(listOf("content-type" to "application/json", "x-a" to "1"), r.headers)
        assertEquals("{\"q\":1}", String(r.body))
        assertNull(TangentScriptFetch.parse("garbage", 1L))
    }
}
