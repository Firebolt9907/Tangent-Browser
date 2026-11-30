package com.firebolt9907.tangentbrowser.engine.tangent

/**
 * Which URLs the experimental Tangent engine will load: packaged test pages, and http(s) fetched
 * by the browser-process broker ([TangentFetcher]) — the sandboxed renderer itself has no network.
 * Everything else is refused with a reason shown to the user. Everything
 * else is refused with a reason that is shown to the user — never silently rendered blank.
 * Pure Kotlin for JVM tests.
 */
object TangentUrlPolicy {
    const val ASSET_PREFIX = "file:///android_asset/"
    const val ALLOWED_ASSET_DIR = "engine-preview"

    sealed interface Decision {
        /** Load the packaged asset at [assetPath] (relative to `assets/`). */
        data class Asset(val assetPath: String) : Decision
        data object Blank : Decision
        /** Fetch through the browser-process broker ([TangentFetcher]). */
        data class Network(val url: String) : Decision
        data class Refused(val reason: String) : Decision
    }

    fun decide(url: String): Decision {
        val u = url.trim()
        return when {
            u == "about:blank" -> Decision.Blank
            u.startsWith(ASSET_PREFIX) -> {
                val path = u.removePrefix(ASSET_PREFIX).substringBefore('#').substringBefore('?')
                // Normalise and reject traversal out of the asset root.
                val parts = ArrayDeque<String>()
                for (seg in path.split('/')) when (seg) {
                    "", "." -> Unit
                    ".." -> if (parts.isEmpty()) return Decision.Refused("Path escapes the asset root") else parts.removeLast()
                    else -> parts.addLast(seg)
                }
                when {
                    parts.isEmpty() -> Decision.Refused("No asset path")
                    // Only the engine's own test pages — not the app's other packaged assets
                    // (extensions, rule files), which are not meant to be rendered as documents.
                    parts.first() != ALLOWED_ASSET_DIR -> Decision.Refused("Only the built-in test pages can be opened")
                    else -> Decision.Asset(parts.joinToString("/"))
                }
            }
            isFetchable(u) -> Decision.Network(u)
            u.startsWith("javascript:") -> Decision.Refused("JavaScript is not implemented in the experimental engine")
            else -> Decision.Refused("Unsupported URL scheme")
        }
    }

    /**
     * Whether the broker may fetch [url] for the renderer: http(s) with a host and no embedded
     * credentials. Every redirect hop is re-checked.
     */
    fun isFetchable(url: String): Boolean {
        val u = runCatching { java.net.URI(url.trim()) }.getOrNull() ?: return false
        val scheme = u.scheme?.lowercase() ?: return false
        return (scheme == "https" || scheme == "http") && !u.host.isNullOrEmpty() && u.rawUserInfo == null
    }
}
