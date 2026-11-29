package com.firebolt9907.tangentbrowser.engine.tangent

import java.util.concurrent.TimeUnit
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import org.json.JSONObject

/**
 * WebSockets for one Tangent page, owned by the browser process (the renderer has no network).
 * Page script asks to open/send/close through page events; socket events go back as `ws` host
 * messages. Policy: ws/wss only, a public page may not reach private-network addresses, the
 * page's Origin is sent, cookies are first-party only (the jar's rules), limits per page.
 */
internal class TangentWebSockets(
    private val jar: () -> TangentCookieJar,
    private val deliver: (String) -> Unit, // JSON event to the page (called on any thread)
) {
    private val sockets = HashMap<Int, WebSocket>()

    /** Handle a `ws-open` / `ws-send` / `ws-close` request from page script at [docUrl]. */
    @Synchronized
    fun handle(kind: String, json: String, docUrl: String) {
        val o = runCatching { JSONObject(json) }.getOrNull() ?: return
        val id = o.optInt("id", -1)
        if (id < 0) return
        when (kind) {
            "ws-open" -> open(id, o.optString("url"), o.optJSONArray("protocols")?.let { a -> (0 until a.length()).map { a.getString(it) } }.orEmpty(), docUrl)
            "ws-send" -> {
                val ws = sockets[id] ?: return
                if (o.has("b64")) ws.send(java.util.Base64.getDecoder().decode(o.getString("b64")).toByteString()) else ws.send(o.optString("text"))
            }
            "ws-close" -> sockets.remove(id)?.close(o.optInt("code", 1000).takeIf { it == 1000 || it in 3000..4999 } ?: 1000, o.optString("reason").take(123))
        }
    }

    private fun open(id: Int, url: String, protocols: List<String>, docUrl: String) {
        fun fail(msg: String) = deliver(JSONObject().put("id", id).put("ev", "error").put("reason", msg).toString())
        if (sockets.size >= MAX_SOCKETS) return fail("Too many WebSockets")
        val u = runCatching { java.net.URI(url) }.getOrNull()
        val scheme = u?.scheme?.lowercase()
        if (u == null || (scheme != "ws" && scheme != "wss") || u.host.isNullOrEmpty() || u.rawUserInfo != null) return fail("Invalid WebSocket URL")
        val httpUrl = (if (scheme == "wss") "https" else "http") + url.substring(scheme.length)
        Thread {
            if (!TangentScriptFetch.hostIsPrivate(docUrl) && TangentScriptFetch.hostIsPrivate(httpUrl)) {
                fail("Blocked: a public page may not reach a private network address")
                return@Thread
            }
            val origin = TangentWebData.originOf(docUrl) ?: "null"
            val req = Request.Builder().url(httpUrl).header("Origin", origin).header("User-Agent", TangentFetcher.USER_AGENT).apply {
                if (protocols.isNotEmpty()) header("Sec-WebSocket-Protocol", protocols.joinToString(", "))
                jar().header(httpUrl, docUrl)?.let { header("Cookie", it) }
            }.build()
            val ws = client.newWebSocket(req, object : WebSocketListener() {
                override fun onOpen(webSocket: WebSocket, response: Response) =
                    deliver(JSONObject().put("id", id).put("ev", "open").put("protocol", response.header("Sec-WebSocket-Protocol").orEmpty()).toString())
                override fun onMessage(webSocket: WebSocket, text: String) {
                    if (text.length > MAX_MESSAGE) return webSocket.close(1009, "Message too big").let {}
                    deliver(JSONObject().put("id", id).put("ev", "message").put("text", text).toString())
                }
                override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                    if (bytes.size > MAX_MESSAGE) return webSocket.close(1009, "Message too big").let {}
                    deliver(JSONObject().put("id", id).put("ev", "message").put("b64", bytes.base64()).toString())
                }
                override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(code, reason) }
                override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                    synchronized(this@TangentWebSockets) { sockets.remove(id) }
                    deliver(JSONObject().put("id", id).put("ev", "close").put("code", code).put("reason", reason).put("clean", true).toString())
                }
                override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                    synchronized(this@TangentWebSockets) { sockets.remove(id) }
                    deliver(JSONObject().put("id", id).put("ev", "error").put("reason", t.message ?: "WebSocket error").toString())
                }
            })
            synchronized(this) { sockets[id] = ws }
        }.start()
    }

    /** Page closed or navigated: drop every socket. */
    @Synchronized
    fun closeAll() {
        for (ws in sockets.values) ws.cancel()
        sockets.clear()
    }

    private companion object {
        const val MAX_SOCKETS = 32
        const val MAX_MESSAGE = 256 * 1024 // stays far below Binder's transaction limit
        val client: OkHttpClient by lazy {
            OkHttpClient.Builder().cookieJar(okhttp3.CookieJar.NO_COOKIES).pingInterval(30, TimeUnit.SECONDS)
                .readTimeout(0, TimeUnit.MILLISECONDS).build()
        }
    }
}
