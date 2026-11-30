package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.Context
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.runBlocking
import mozilla.components.lib.publicsuffixlist.PublicSuffixList

/**
 * Registrable domain ("site", eTLD+1) of a host, from Mozilla's public suffix list (the same
 * list Gecko uses). Null when the host is itself a public suffix. Cached; blocking on first use
 * (call from worker threads).
 */
internal class TangentSite(context: Context) {
    private val psl = PublicSuffixList(context.applicationContext)
    private val cache = ConcurrentHashMap<String, String>()
    private val none = "\u0000"

    fun of(host: String): String? {
        val h = host.lowercase().trimEnd('.')
        if (h.isEmpty()) return null
        // IP literals and single-label hosts (localhost) are their own site.
        if (h.matches(Regex("[0-9.]+")) || h.contains(':') || !h.contains('.')) return h
        val v = cache.getOrPut(h) { runCatching { runBlocking { psl.getPublicSuffixPlusOne(h).await() } }.getOrNull() ?: none }
        return v.takeIf { it != none }
    }
}
