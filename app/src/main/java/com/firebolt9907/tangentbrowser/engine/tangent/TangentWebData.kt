package com.firebolt9907.tangentbrowser.engine.tangent

import android.content.Context
import java.io.File

/**
 * Web data of the Tangent engine (cookies, localStorage), held by the browser process and kept
 * apart from Gecko's. Private pages use in-memory instances that vanish with the process.
 */
internal class TangentWebData private constructor(context: Context) {
    private val base = File(context.filesDir, "tangent-web").apply { mkdirs() }
    val site = TangentSite(context)
    val cookies by lazy { TangentCookieJar(File(base, "cookies.json"), site::of) }
    val privateCookies by lazy { TangentCookieJar(null, site::of) }
    val storage by lazy { TangentLocalStorage(File(base, "localstorage")) }
    val privateStorage by lazy { TangentLocalStorage(null) }

    fun cookies(private: Boolean) = if (private) privateCookies else cookies
    fun storage(private: Boolean) = if (private) privateStorage else storage

    companion object {
        @Volatile private var instance: TangentWebData? = null
        fun get(context: Context): TangentWebData =
            instance ?: synchronized(this) { instance ?: TangentWebData(context.applicationContext).also { instance = it } }

        /** Origin (scheme://host[:port]) of a URL, or null. */
        fun originOf(url: String): String? = runCatching {
            val u = java.net.URL(url)
            if (u.host.isNullOrEmpty()) return null
            val port = if (u.port == -1 || u.port == u.defaultPort) "" else ":${u.port}"
            "${u.protocol}://${u.host.lowercase()}$port"
        }.getOrNull()
    }
}
