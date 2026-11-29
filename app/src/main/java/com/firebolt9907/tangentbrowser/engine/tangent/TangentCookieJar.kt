package com.firebolt9907.tangentbrowser.engine.tangent

import java.io.File
import java.net.URL
import java.text.SimpleDateFormat
import java.util.Locale
import java.util.TimeZone
import org.json.JSONArray
import org.json.JSONObject

/**
 * Cookie jar for the Tangent engine, in the browser process (the renderer never holds cookies:
 * it gets a read-only `document.cookie` view without HttpOnly cookies, and asks this jar to write).
 * Separate from Gecko's cookies.
 *
 * Policy (privacy-first, documented in SECURITY.md):
 * - **First-party only.** Cookies are stored and sent only when the request's site (registrable
 *   domain, via [siteOf]; null for a public suffix) equals the top-level document's site. Third-party cookies are blocked.
 * - RFC 6265bis rules: Domain / host-only, Path, Secure, HttpOnly, SameSite (Strict cookies are not
 *   sent on navigations that arrive from another site), Max-Age/Expires, `__Secure-`/`__Host-`
 *   prefixes, and a Domain attribute that is a public suffix is rejected.
 * - Persisted to [file] (JSON); a null file is an in-memory jar (private browsing).
 */
internal class TangentCookieJar(private val file: File?, private val siteOf: (String) -> String?) {
    data class Cookie(
        val name: String,
        val value: String,
        val domain: String,
        val hostOnly: Boolean,
        val path: String,
        val expiresAt: Long, // epoch ms; Long.MAX_VALUE = session
        val secure: Boolean,
        val httpOnly: Boolean,
        val sameSite: String, // "strict" | "lax" | "none"
        val created: Long,
    )

    private val cookies = ArrayList<Cookie>()

    init {
        load()
    }

    @Synchronized
    fun all(): List<Cookie> = cookies.toList()

    /**
     * Apply a `Set-Cookie` header (or a `document.cookie` write when [fromScript]) received for
     * [url] in a document whose top-level URL is [topLevelUrl].
     */
    @Synchronized
    fun set(url: String, header: String, topLevelUrl: String, fromScript: Boolean = false, now: Long = System.currentTimeMillis()) {
        val u = runCatching { URL(url) }.getOrNull() ?: return
        val host = u.host.lowercase()
        if (host.isEmpty() || !isFirstParty(host, topLevelUrl)) return
        val parts = header.split(';')
        val pair = parts[0]
        val eq = pair.indexOf('=')
        val name = (if (eq < 0) "" else pair.substring(0, eq)).trim()
        val value = (if (eq < 0) pair else pair.substring(eq + 1)).trim()
        if (name.isEmpty() && value.isEmpty()) return
        if (name.length + value.length > 4096) return
        var domain: String? = null
        var path: String? = null
        var maxAge: Long? = null
        var expires: Long? = null
        var secure = false
        var httpOnly = false
        var sameSite = "lax"
        for (attr in parts.drop(1)) {
            val i = attr.indexOf('=')
            val k = (if (i < 0) attr else attr.substring(0, i)).trim().lowercase()
            val v = if (i < 0) "" else attr.substring(i + 1).trim()
            when (k) {
                "domain" -> domain = v.trimStart('.').lowercase().takeIf { it.isNotEmpty() }
                "path" -> path = v.takeIf { it.startsWith("/") }
                "max-age" -> maxAge = v.toLongOrNull()
                "expires" -> expires = parseDate(v)
                "secure" -> secure = true
                "httponly" -> httpOnly = true
                "samesite" -> sameSite = when (v.lowercase()) { "strict" -> "strict"; "none" -> "none"; else -> "lax" }
            }
        }
        if (fromScript && httpOnly) return // script may not create HttpOnly cookies
        val https = u.protocol == "https"
        if (secure && !https) return
        if (sameSite == "none" && !secure) return // SameSite=None requires Secure
        if (name.startsWith("__Secure-") && !secure) return
        if (name.startsWith("__Host-") && (!secure || domain != null || path != "/")) return
        val hostOnly: Boolean
        val cookieDomain: String
        if (domain != null) {
            if (!domainMatch(host, domain)) return
            if (siteOf(domain) == null) return // Domain=<public suffix> (e.g. co.uk) is rejected
            hostOnly = false
            cookieDomain = domain
        } else {
            hostOnly = true
            cookieDomain = host
        }
        val cookiePath = path ?: defaultPath(u.path)
        val expiresAt = when {
            maxAge != null -> if (maxAge!! <= 0) Long.MIN_VALUE else now + maxAge!! * 1000
            expires != null -> expires!!
            else -> Long.MAX_VALUE
        }
        // Script may not overwrite an HttpOnly cookie.
        val existing = cookies.indexOfFirst { it.name == name && it.domain == cookieDomain && it.path == cookiePath }
        if (existing >= 0 && fromScript && cookies[existing].httpOnly) return
        if (existing >= 0) cookies.removeAt(existing)
        if (expiresAt > now) {
            cookies += Cookie(name, value, cookieDomain, hostOnly, cookiePath, expiresAt, secure, httpOnly, sameSite, now)
            enforceLimits(cookieDomain)
        }
        save()
    }

    /**
     * The `Cookie` header for a request to [url] made by a document whose top-level URL is
     * [topLevelUrl]; [crossSiteNavigation] for a top-level navigation arriving from another site.
     */
    @Synchronized
    fun header(url: String, topLevelUrl: String, crossSiteNavigation: Boolean = false, includeHttpOnly: Boolean = true, now: Long = System.currentTimeMillis()): String? {
        val u = runCatching { URL(url) }.getOrNull() ?: return null
        val host = u.host.lowercase()
        if (host.isEmpty() || !isFirstParty(host, topLevelUrl)) return null
        val https = u.protocol == "https"
        val path = u.path.ifEmpty { "/" }
        if (cookies.removeAll { it.expiresAt <= now }) save()
        val matched = cookies.filter { c ->
            (if (c.hostOnly) host == c.domain else domainMatch(host, c.domain)) &&
                pathMatch(path, c.path) &&
                (!c.secure || https) &&
                (includeHttpOnly || !c.httpOnly) &&
                !(crossSiteNavigation && c.sameSite == "strict")
        }.sortedWith(compareByDescending<Cookie> { it.path.length }.thenBy { it.created })
        if (matched.isEmpty()) return null
        return matched.joinToString("; ") { if (it.name.isEmpty()) it.value else "${it.name}=${it.value}" }
    }

    /** `document.cookie` for a document at [url]: first-party, no HttpOnly. */
    fun scriptView(url: String): String = header(url, url, includeHttpOnly = false).orEmpty()

    @Synchronized
    fun clear() {
        cookies.clear()
        save()
    }

    private fun isFirstParty(host: String, topLevelUrl: String): Boolean {
        val top = runCatching { URL(topLevelUrl).host.lowercase() }.getOrNull() ?: return false
        if (top.isEmpty()) return false
        // Hosts that are themselves public suffixes (or IPs/single labels) are their own site.
        return (siteOf(host) ?: host) == (siteOf(top) ?: top)
    }

    private fun enforceLimits(domain: String) {
        val perDomain = cookies.filter { it.domain == domain }
        if (perDomain.size > MAX_PER_DOMAIN) cookies.removeAll(perDomain.sortedBy { it.created }.take(perDomain.size - MAX_PER_DOMAIN).toSet())
        if (cookies.size > MAX_TOTAL) {
            val drop = cookies.sortedBy { it.created }.take(cookies.size - MAX_TOTAL).toSet()
            cookies.removeAll(drop)
        }
    }

    private fun load() {
        val f = file ?: return
        if (!f.isFile) return
        runCatching {
            val arr = JSONArray(f.readText())
            val now = System.currentTimeMillis()
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                val c = Cookie(o.getString("n"), o.getString("v"), o.getString("d"), o.getBoolean("h"), o.getString("p"),
                    o.getLong("e"), o.getBoolean("s"), o.getBoolean("ho"), o.getString("ss"), o.getLong("c"))
                if (c.expiresAt > now && c.expiresAt != Long.MAX_VALUE) cookies += c // session cookies end with the process
            }
        }
    }

    private fun save() {
        val f = file ?: return
        val arr = JSONArray()
        for (c in cookies) {
            if (c.expiresAt == Long.MAX_VALUE) continue // session cookies are not persisted
            arr.put(JSONObject().put("n", c.name).put("v", c.value).put("d", c.domain).put("h", c.hostOnly).put("p", c.path)
                .put("e", c.expiresAt).put("s", c.secure).put("ho", c.httpOnly).put("ss", c.sameSite).put("c", c.created))
        }
        runCatching {
            val tmp = File(f.parentFile, f.name + ".tmp")
            tmp.writeText(arr.toString())
            tmp.renameTo(f)
        }
    }

    companion object {
        const val MAX_PER_DOMAIN = 180
        const val MAX_TOTAL = 3000

        fun domainMatch(host: String, domain: String): Boolean =
            host == domain || (host.endsWith(".$domain") && !host.matches(Regex("[0-9.]+")))

        fun pathMatch(requestPath: String, cookiePath: String): Boolean =
            requestPath == cookiePath ||
                (requestPath.startsWith(cookiePath) && (cookiePath.endsWith("/") || requestPath.getOrNull(cookiePath.length) == '/'))

        fun defaultPath(path: String): String {
            if (!path.startsWith("/")) return "/"
            val i = path.lastIndexOf('/')
            return if (i <= 0) "/" else path.substring(0, i)
        }

        private val DATE_FORMATS = listOf("EEE, dd MMM yyyy HH:mm:ss zzz", "EEE, dd-MMM-yyyy HH:mm:ss zzz", "EEE, dd-MMM-yy HH:mm:ss zzz", "EEE MMM d HH:mm:ss yyyy")

        fun parseDate(v: String): Long? {
            for (f in DATE_FORMATS) {
                val fmt = SimpleDateFormat(f, Locale.US).apply { timeZone = TimeZone.getTimeZone("GMT") }
                runCatching { return fmt.parse(v.trim())?.time }
            }
            return null
        }
    }
}
