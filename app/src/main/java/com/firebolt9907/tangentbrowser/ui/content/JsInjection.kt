package com.firebolt9907.tangentbrowser.ui.content

import mozilla.components.concept.engine.EngineSession
import java.net.URLEncoder

/** javascript: URLs are percent-decoded by Gecko before evaluation. Keep source operators and
 * literal escapes (for example `%360` and `%20`) intact across that decoding step. */
internal fun encodeJavascriptUrl(script: String): String {
    // Multiline builders can retain leading whitespace after interpolating shared JS.
    // Accept the same URL spelling Gecko accepted before encoding was introduced.
    val normalized = script.trimStart()
    if (!normalized.startsWith("javascript:", ignoreCase = true)) return script
    return "javascript:" + URLEncoder.encode(normalized.substring("javascript:".length), "UTF-8")
        .replace("+", "%20")
}

/**
 * Runs an injection script in the page via a `javascript:` URL load — the single flag combination
 * every injector uses (viewport spacers, page zoom, reader extraction, video control, AMO installer,
 * YouTube clean player). `REPLACE_HISTORY` keeps the `javascript:` URL out of session history so
 * Back never lands on it.
 *
 * A script missing the `javascript:` prefix is prefixed here rather than passed through: handed to
 * `loadUrl` bare, Gecko treats the source text as a URL, fails with ERROR_MALFORMED_URI and replaces
 * the page with an error/about:blank document — the tab goes blank after loading.
 *
 * AGENTS.md invariant #11 still applies at the CALL SITE: injections triggered from load callbacks
 * must check/set `suppressJavascriptLoadCallback` before calling this — the helper only wraps the
 * load flags, not the re-entry guard.
 */
internal fun EngineSession.loadJavascriptUrl(script: String) {
    loadUrl(
        url = encodeJavascriptUrl(asJavascriptUrl(script)),
        flags = EngineSession.LoadUrlFlags.select(
            EngineSession.LoadUrlFlags.ALLOW_JAVASCRIPT_URL,
            EngineSession.LoadUrlFlags.LOAD_FLAGS_REPLACE_HISTORY,
        ),
    )
}

/** [script] as a `javascript:` URL, adding the scheme when the caller's builder omitted it. */
internal fun asJavascriptUrl(script: String): String {
    val normalized = script.trimStart()
    return if (normalized.startsWith("javascript:", ignoreCase = true)) script else "javascript:$normalized"
}
