package com.firebolt9907.tangentbrowser.engine.api

import android.content.Context
import androidx.core.content.edit

/**
 * The user's chosen rendering engine (Settings → Advanced → Experimental → Rendering engine).
 *
 * Read straight from SharedPreferences — deliberately NOT via `TangentApplication.components` — so
 * `MainActivity` can decide which browser to open before the GeckoView runtime is created. Shares
 * the `tangent_global_prefs` file with `GlobalPreferencesStore`.
 *
 * GECKO is the default and the fallback: an unknown stored value, or TANGENT on a build without
 * `libtangent_engine.so`, resolves to GECKO so the user can never be stranded without a browser.
 */
object EngineChoice {
    private const val PREFS = "tangent_global_prefs"
    private const val KEY = "engineBackend"

    fun stored(context: Context): EngineBackendKind =
        parse(context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY, null))

    fun set(context: Context, kind: EngineBackendKind) =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit { putString(KEY, kind.name) }

    /** Pure parsing, JVM-tested. */
    fun parse(name: String?): EngineBackendKind =
        EngineBackendKind.entries.firstOrNull { it.name == name } ?: EngineBackendKind.GECKO
}
