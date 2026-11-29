package com.firebolt9907.tangentbrowser.engine.tangent

import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.URL

/**
 * Network requests made by page script in the Tangent engine (fetch/XHR, inserted scripts, ES
 * modules), performed in the browser process — the trusted side — with the web's fetch security
 * rules applied *before* any response bytes reach the sandboxed renderer:
 *
 * - **Private network protection.** A page served from a public address may not reach loopback,
 *   private (RFC 1918 / ULA) or link-local addresses — a website must not be able to read your
 *   router or local services through the browser. Checked for the target and every redirect hop.
 * - **CORS** for `mode == "cors"` (fetch/XHR and module scripts): cross-origin requests that are not
 *   "simple" are preflighted (OPTIONS); responses are readable only with a matching
 *   `Access-Control-Allow-Origin`, and only CORS-exposed response headers are passed on.
 * - **No credentials.** No cookies, no auth headers (the renderer already strips forbidden headers;
 *   they are stripped again here, as the renderer is untrusted).
 */
internal object TangentScriptFetch {
    class Request(
        val id: Long,
        val method: String,
        val url: String,
        val mode: String,
        val destination: String,
        val headers: List<Pair<String, String>>,
        val body: ByteArray,
        /** Fetch credentials mode: omit | same-origin | include. */
        val credentials: String = "same-origin",
    )

    class Response(val status: Int, val headers: List<Pair<String, String>>, val body: File?, val finalUrl: String, val cookiesChanged: Boolean = false)

    /** Parse one record from TangentNative.nativeTakeScriptRequests (fields US, headers FS/GS). */
    fun parse(record: String, requestId: Long): Request? {
        val f = record.split('\u001f')
        if (f.size < 7) return null
        val headers = f[5].split('\u001c').mapNotNull { p ->
            val i = p.indexOf('\u001d')
            if (i <= 0) null else p.substring(0, i) to p.substring(i + 1)
        }
        val body = runCatching { java.util.Base64.getDecoder().decode(f[6]) }.getOrNull() ?: return null
        return Request(requestId, f[1].uppercase(), f[2], f[3], f[4], headers, body, f.getOrNull(7)?.takeIf { it in setOf("omit", "same-origin", "include") } ?: "same-origin")
    }

    private val SAFE_METHODS = setOf("GET", "HEAD", "POST")
    private val SAFELISTED_CONTENT_TYPES = setOf("application/x-www-form-urlencoded", "multipart/form-data", "text/plain")
    private val SAFELISTED_REQUEST_HEADERS = setOf("accept", "accept-language", "content-language", "content-type")
    private val SAFELISTED_RESPONSE_HEADERS = setOf("cache-control", "content-language", "content-length", "content-type", "expires", "last-modified", "pragma")
    private val SUPPORTED_METHODS = setOf("GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS", "PATCH")

    fun isForbiddenHeader(name: String): Boolean {
        val n = name.lowercase()
        return n in setOf(
            "accept-charset", "accept-encoding", "access-control-request-headers", "access-control-request-method",
            "connection", "content-length", "cookie", "cookie2", "date", "dnt", "expect", "host", "keep-alive",
            "origin", "referer", "set-cookie", "te", "trailer", "transfer-encoding", "upgrade", "via",
            "authorization", "proxy-authorization",
        ) || n.startsWith("proxy-") || n.startsWith("sec-")
    }

    private fun origin(url: String): String? = runCatching {
        val u = URL(url)
        val port = if (u.port == -1 || u.port == u.defaultPort) "" else ":${u.port}"
        "${u.protocol}://${u.host.lowercase()}$port"
    }.getOrNull()

    /** True for loopback, RFC 1918, link-local, CGNAT, ULA and unspecified addresses. */
    fun isPrivateAddress(a: InetAddress): Boolean {
        if (a.isLoopbackAddress || a.isSiteLocalAddress || a.isLinkLocalAddress || a.isAnyLocalAddress) return true
        val b = a.address
        if (b.size == 4 && (b[0].toInt() and 0xff) == 100 && (b[1].toInt() and 0xc0) == 64) return true // 100.64/10
        if (b.size == 16 && (b[0].toInt() and 0xfe) == 0xfc) return true // fc00::/7
        return false
    }

    fun hostIsPrivate(url: String): Boolean = runCatching {
        InetAddress.getAllByName(URL(url).host).any { isPrivateAddress(it) }
    }.getOrDefault(true) // unresolvable: treat as private (fail closed)

    /**
     * Perform [req] for a document at [initiatorUrl]. Throws [IOException] with a message the page
     * sees as a network error (never the response body) when policy refuses it.
     */
    fun perform(req: Request, initiatorUrl: String, dir: File, jar: TangentCookieJar? = null): Response {
        var cookiesChanged = false
        check(req.method in SUPPORTED_METHODS) { "Unsupported method ${req.method}" }
        val pageOrigin = origin(initiatorUrl) ?: throw IOException("Request from an opaque origin")
        val initiatorPrivate = hostIsPrivate(initiatorUrl)
        val headers = req.headers.filterNot { isForbiddenHeader(it.first) }
        var method = req.method
        var body: ByteArray? = req.body.takeIf { it.isNotEmpty() && method != "GET" && method != "HEAD" }
        var url = req.url
        var crossOrigin = origin(url) != pageOrigin
        if (req.mode == "cors" && crossOrigin && !isSimple(method, headers)) preflight(url, method, headers, pageOrigin, initiatorPrivate)
        repeat(MAX_REDIRECTS) {
            if (!TangentUrlPolicy.isFetchable(url)) throw IOException("Blocked URL")
            if (!initiatorPrivate && hostIsPrivate(url)) throw IOException("Blocked: a public page may not reach a private network address")
            val conn = (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = false
                connectTimeout = 15_000
                readTimeout = 30_000
                useCaches = false
                requestMethod = method
                setRequestProperty("User-Agent", TangentFetcher.USER_AGENT)
                if (crossOrigin || method != "GET") setRequestProperty("Origin", pageOrigin)
                for ((k, v) in headers) addRequestProperty(k, v)
                if (jar != null && sendsCredentials(req.credentials, crossOrigin)) {
                    jar.header(url, initiatorUrl)?.let { setRequestProperty("Cookie", it) }
                }
                if (body != null) {
                    doOutput = true
                    setFixedLengthStreamingMode(body!!.size)
                }
            }
            try {
                body?.let { b -> conn.outputStream.use { it.write(b) } }
                val code = conn.responseCode
                if (jar != null && sendsCredentials(req.credentials, crossOrigin)) {
                    cookiesChanged = TangentFetcher.storeCookies(conn, jar, url, initiatorUrl) || cookiesChanged
                }
                if (code in 300..399 && conn.getHeaderField("Location") != null) {
                    url = URL(URL(url), conn.getHeaderField("Location")).toString()
                    if (code == 303 || ((code == 301 || code == 302) && method == "POST")) { method = "GET"; body = null }
                    crossOrigin = crossOrigin || origin(url) != pageOrigin
                    return@repeat
                }
                val all = conn.headerFields.filterKeys { it != null }.flatMap { (k, vs) -> vs.map { k!!.lowercase() to it } }
                if (req.mode == "cors" && crossOrigin) {
                    val allow = conn.getHeaderField("Access-Control-Allow-Origin")?.trim()
                    if (req.credentials == "include") {
                        // Credentialed CORS: exact origin and an explicit opt-in (no wildcard).
                        if (allow != pageOrigin) throw IOException("Blocked by CORS policy: credentialed request needs Access-Control-Allow-Origin: $pageOrigin")
                        if (conn.getHeaderField("Access-Control-Allow-Credentials")?.trim() != "true") throw IOException("Blocked by CORS policy: Access-Control-Allow-Credentials is not 'true'")
                    } else if (allow != "*" && allow != pageOrigin) {
                        throw IOException("Blocked by CORS policy: no matching Access-Control-Allow-Origin")
                    }
                }
                val exposed = if (req.mode == "cors" && crossOrigin) {
                    val extra = conn.getHeaderField("Access-Control-Expose-Headers").orEmpty().split(',').map { it.trim().lowercase() }.toSet()
                    all.filter { it.first in SAFELISTED_RESPONSE_HEADERS || it.first in extra || "*" in extra }
                } else {
                    all
                }.filterNot { it.first == "set-cookie" || it.first == "set-cookie2" || it.first == "content-encoding" }
                val stream = (if (code >= 400) conn.errorStream else conn.inputStream)
                val out = File.createTempFile("fetch", ".bin", dir)
                if (stream != null && method != "HEAD") {
                    try {
                        val decoded = when (conn.contentEncoding?.lowercase()?.trim()) {
                            "gzip", "x-gzip" -> java.util.zip.GZIPInputStream(stream)
                            "deflate" -> java.util.zip.InflaterInputStream(stream)
                            else -> stream
                        }
                        decoded.use { input ->
                            out.outputStream().use { o ->
                                val buf = ByteArray(64 * 1024)
                                var total = 0L
                                while (true) {
                                    val n = input.read(buf)
                                    if (n < 0) break
                                    total += n
                                    if (total > TangentFetcher.MAX_BYTES) throw IOException("Response too large")
                                    o.write(buf, 0, n)
                                }
                            }
                        }
                    } catch (e: Exception) {
                        out.delete(); throw e
                    }
                }
                return Response(code, exposed, out, url, cookiesChanged)
            } finally {
                conn.disconnect()
            }
        }
        throw IOException("Too many redirects")
    }

    private fun sendsCredentials(mode: String, crossOrigin: Boolean) = mode == "include" || (mode == "same-origin" && !crossOrigin)

    private fun isSimple(method: String, headers: List<Pair<String, String>>): Boolean =
        method in SAFE_METHODS && headers.all { (k, v) ->
            val n = k.lowercase()
            n in SAFELISTED_REQUEST_HEADERS && (n != "content-type" || v.substringBefore(';').trim().lowercase() in SAFELISTED_CONTENT_TYPES)
        }

    private fun preflight(url: String, method: String, headers: List<Pair<String, String>>, pageOrigin: String, initiatorPrivate: Boolean) {
        if (!TangentUrlPolicy.isFetchable(url)) throw IOException("Blocked URL")
        if (!initiatorPrivate && hostIsPrivate(url)) throw IOException("Blocked: a public page may not reach a private network address")
        val names = headers.map { it.first.lowercase() }.filterNot { it in SAFELISTED_REQUEST_HEADERS && it != "content-type" }.distinct().sorted()
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = false
            connectTimeout = 15_000
            readTimeout = 30_000
            requestMethod = "OPTIONS"
            setRequestProperty("User-Agent", TangentFetcher.USER_AGENT)
            setRequestProperty("Origin", pageOrigin)
            setRequestProperty("Access-Control-Request-Method", method)
            if (names.isNotEmpty()) setRequestProperty("Access-Control-Request-Headers", names.joinToString(","))
        }
        try {
            if (conn.responseCode !in 200..299) throw IOException("Blocked by CORS policy: preflight returned HTTP ${conn.responseCode}")
            val allowOrigin = conn.getHeaderField("Access-Control-Allow-Origin")?.trim()
            if (allowOrigin != "*" && allowOrigin != pageOrigin) throw IOException("Blocked by CORS policy: preflight has no matching Access-Control-Allow-Origin")
            val methods = conn.getHeaderField("Access-Control-Allow-Methods").orEmpty().split(',').map { it.trim().uppercase() }
            if (method !in SAFE_METHODS && method !in methods && "*" !in methods) throw IOException("Blocked by CORS policy: method $method not allowed")
            val allowed = conn.getHeaderField("Access-Control-Allow-Headers").orEmpty().split(',').map { it.trim().lowercase() }
            val missing = names.filter { it !in allowed && "*" !in allowed }
            if (missing.isNotEmpty()) throw IOException("Blocked by CORS policy: headers not allowed: ${missing.joinToString()}")
        } finally {
            conn.disconnect()
        }
    }

    private const val MAX_REDIRECTS = 10
}
