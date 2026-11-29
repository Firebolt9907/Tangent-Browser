package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.Context
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.Charset
import java.util.concurrent.Executors

/**
 * The network broker for the Tangent engine, in the browser process. The sandboxed renderer has
 * no network access; every document and subresource it needs is fetched here, after policy checks.
 *
 * Uses the platform HTTP stack (HttpURLConnection → Conscrypt TLS with the system trust store, so
 * certificate errors fail closed). Deliberately **no cookies, no auth, no storage**: requests carry
 * no user credentials. Bodies are written to a private cache file whose fd is handed to the
 * renderer; the file is unlinked immediately, so nothing accumulates on disk.
 */
internal class TangentFetcher(context: Context) {
    private val dir = File(context.cacheDir, "tangent-net").apply { mkdirs() }
    private val pool = Executors.newFixedThreadPool(4) { r -> Thread(r, "TangentFetch").apply { isDaemon = true } }

    class Response(val file: File, val finalUrl: String, val contentType: String?, val charset: Charset)

    /** [onProgress] (fetch thread, throttled) gets bytes received and the declared length or -1. */
    /**
     * [initiatorUrl]: the document requesting a subresource, or null for a top-level navigation
     * (the user's choice). A public document's subresources may not reach private addresses.
     */
    fun fetch(url: String, initiatorUrl: String? = null, cookies: TangentCookieJar? = null, onProgress: ((Long, Long) -> Unit)? = null, onDone: (Result<Response>) -> Unit) {
        pool.execute { onDone(runCatching { fetchBlocking(url, initiatorUrl, cookies, onProgress) }) }
    }

    /** Perform a script request (fetch/XHR/module/inserted script) with its security policy. */
    fun fetchForScript(req: TangentScriptFetch.Request, initiatorUrl: String, jar: TangentCookieJar?, onDone: (Result<TangentScriptFetch.Response>) -> Unit) {
        pool.execute { onDone(runCatching { TangentScriptFetch.perform(req, initiatorUrl, dir, jar) }) }
    }

    /**
     * Hand [text] to the renderer as a read-only UTF-8 file descriptor. Binder cannot carry a
     * multi-megabyte String (TransactionTooLargeException, ~1 MB limit), and real pages exceed it.
     * The file is unlinked at once; the fd keeps the bytes alive until the renderer closes it.
     */
    fun spool(text: String): android.os.ParcelFileDescriptor {
        val f = File.createTempFile("doc", ".html", dir)
        try {
            f.writeText(text, Charsets.UTF_8)
            return android.os.ParcelFileDescriptor.open(f, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
        } finally {
            f.delete()
        }
    }

    /**
     * Hosts that answered our own UA with a bot challenge/block; they get [CHROME_USER_AGENT] for
     * the rest of the process. In memory only (no persistence, no per-user data).
     */
    private val chromeUaHosts = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()

    /** A response that looks like a bot challenge or UA-based block rather than real content. */
    private fun isChallenge(conn: HttpURLConnection, code: Int): Boolean =
        code == 403 || code == 429 || code == 503 ||
            code == 202 && conn.contentLengthLong in 0..16_384 || // AWS WAF / Akamai interstitials
            conn.getHeaderField("cf-mitigated").equals("challenge", ignoreCase = true)

    /** Cookies: a navigation ([initiatorUrl] null) is first-party to its own site at every hop;
     *  a subresource is first-party only to its document's site. */
    private fun fetchBlocking(start: String, initiatorUrl: String?, jar: TangentCookieJar?, onProgress: ((Long, Long) -> Unit)?): Response {
        val guardPrivate = initiatorUrl != null && !TangentScriptFetch.hostIsPrivate(initiatorUrl)
        var url = start
        var retriedWithChrome = false
        var hops = 0
        while (hops < MAX_REDIRECTS) {
            hops++
            check(TangentUrlPolicy.isFetchable(url)) { "Blocked URL: $url" }
            if (guardPrivate && TangentScriptFetch.hostIsPrivate(url)) throw IOException("Blocked: a public page may not reach a private network address")
            val host = runCatching { URL(url).host.lowercase() }.getOrDefault("")
            val chrome = host in chromeUaHosts
            val conn = (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = false // followed manually so every hop passes the policy
                connectTimeout = 15_000
                readTimeout = 30_000
                setRequestProperty("User-Agent", if (chrome) CHROME_USER_AGENT else USER_AGENT)
                jar?.header(url, initiatorUrl ?: url)?.let { setRequestProperty("Cookie", it) }
                setRequestProperty("Accept-Language", java.util.Locale.getDefault().toLanguageTag() + ",en;q=0.8")
                setRequestProperty("Accept", "text/html,application/xhtml+xml,image/avif,image/webp,image/png,image/*,text/css,*/*;q=0.8")
                useCaches = false
            }
            try {
                val code = conn.responseCode
                if (jar != null) storeCookies(conn, jar, url, initiatorUrl ?: url)
                if (code in 300..399) {
                    val loc = conn.getHeaderField("Location") ?: throw IOException("HTTP $code without Location")
                    url = URL(URL(url), loc).toString()
                    continue
                }
                if (!chrome && !retriedWithChrome && host.isNotEmpty() && isChallenge(conn, code)) {
                    // Blocked or challenged with our own UA: retry this host as Chrome would appear.
                    chromeUaHosts += host
                    retriedWithChrome = true
                    hops--
                    continue
                }
                if (code !in 200..299) {
                    throw IOException(if (chrome) "HTTP $code (also with a Chrome user agent)" else "HTTP $code")
                }
                val len = conn.contentLengthLong
                if (len > MAX_BYTES) throw IOException("Response too large ($len bytes)")
                val out = File.createTempFile("res", ".bin", dir)
                try {
                    // The platform stack decodes gzip it negotiated itself (and drops the header). Some
                    // CDNs send pre-compressed bodies unasked; if an encoding survives, decode it here
                    // so the renderer never receives compressed bytes as "text".
                    val raw = conn.inputStream
                    val decoded = when (conn.contentEncoding?.lowercase()?.trim()) {
                        "gzip", "x-gzip" -> java.util.zip.GZIPInputStream(raw)
                        "deflate" -> java.util.zip.InflaterInputStream(raw)
                        else -> raw
                    }
                    decoded.use { input ->
                        out.outputStream().use { o ->
                            val buf = ByteArray(64 * 1024)
                            var total = 0L
                            var reported = 0L
                            onProgress?.invoke(0, len)
                            while (true) {
                                val n = input.read(buf)
                                if (n < 0) break
                                total += n
                                if (onProgress != null && total - reported >= PROGRESS_STEP) {
                                    reported = total
                                    onProgress(total, len)
                                }
                                if (total > MAX_BYTES) throw IOException("Response too large")
                                o.write(buf, 0, n)
                            }
                        }
                    }
                } catch (e: Exception) {
                    out.delete(); throw e
                }
                val type = conn.contentType
                return Response(out, url, type?.substringBefore(';')?.trim(), charsetOf(type))
            } finally {
                conn.disconnect()
            }
        }
        throw IOException("Too many redirects")
    }

    private fun charsetOf(contentType: String?): Charset =
        contentType?.split(';')?.map { it.trim() }?.firstOrNull { it.startsWith("charset=", ignoreCase = true) }
            ?.substringAfter('=')?.trim('"', ' ')
            ?.let { runCatching { Charset.forName(it) }.getOrNull() } ?: Charsets.UTF_8

    companion object {
        /** Store every Set-Cookie of a response in [jar] (the jar applies first-party/SameSite rules). */
        fun storeCookies(conn: HttpURLConnection, jar: TangentCookieJar, url: String, topLevelUrl: String): Boolean {
            var any = false
            for ((k, values) in conn.headerFields) {
                if (k != null && k.equals("set-cookie", ignoreCase = true)) {
                    for (v in values) { jar.set(url, v, topLevelUrl); any = true }
                }
            }
            return any
        }

        const val MAX_BYTES = 32L * 1024 * 1024 // matches the renderer's cap
        const val MAX_REDIRECTS = 10
        const val PROGRESS_STEP = 128L * 1024
        const val USER_AGENT = "Mozilla/5.0 (Linux; Android) TangentEngine/0.1 (experimental)"
        /** Chrome for Android's reduced UA string (the form Chrome itself sends since UA reduction). */
        const val CHROME_USER_AGENT =
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Mobile Safari/537.36"
    }
}
