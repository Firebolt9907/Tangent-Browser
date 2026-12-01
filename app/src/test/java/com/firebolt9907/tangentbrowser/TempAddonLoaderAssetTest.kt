package com.firebolt9907.tangentbrowser

import com.firebolt9907.tangentbrowser.addons.TempAddonLoader
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Guards the contract between [TempAddonLoader] (Kotlin host) and the built-in
 * `assets/extensions/tempaddon/` experiment extension.
 */
class TempAddonLoaderAssetTest {

    private fun assetFile(name: String): File {
        for (p in listOf(
            "src/main/assets/extensions/tempaddon/$name",
            "app/src/main/assets/extensions/tempaddon/$name",
        )) {
            val f = File(p)
            if (f.isFile) return f
        }
        throw AssertionError("tempaddon/$name not found from working dir ${File(".").absolutePath}")
    }

    private val manifestText by lazy { assetFile("manifest.json").readText() }
    private val schemaText by lazy { assetFile("schema.json").readText() }
    private val apiText by lazy { assetFile("api.js").readText() }
    private val backgroundText by lazy { assetFile("background.js").readText() }

    @Test
    fun `manifest declares id, hidden flag, experiment api, and permissions`() {
        val manifest = JSONObject(manifestText)
        val geckoId = manifest
            .getJSONObject("browser_specific_settings")
            .getJSONObject("gecko")
            .getString("id")
        assertEquals(TempAddonLoader.ID, geckoId)
        assertTrue(manifest.getBoolean("hidden"))
        assertTrue(manifest.getJSONObject("background").getBoolean("persistent"))

        val apiEntry = manifest
            .getJSONObject("experiment_apis")
            .getJSONObject("tempAddonLoader")
        assertEquals("schema.json", apiEntry.getString("schema"))
        assertEquals("api.js", apiEntry.getJSONObject("parent").getString("script"))

        val permissions = manifest.getJSONArray("permissions")
        val permSet = (0 until permissions.length()).map { permissions.getString(it) }.toSet()
        assertTrue("nativeMessaging" in permSet)
        assertTrue("geckoViewAddons" in permSet)
    }

    @Test
    fun `schema declares tempAddonLoader namespace and async installTemporaryAddon`() {
        val root = JSONArray(schemaText)
        assertEquals(1, root.length())
        val ns = root.getJSONObject(0)
        assertEquals("tempAddonLoader", ns.getString("namespace"))
        val fn = ns.getJSONArray("functions").getJSONObject(0)
        assertEquals("installTemporaryAddon", fn.getString("name"))
        assertTrue(fn.getBoolean("async"))
        val param = fn.getJSONArray("parameters").getJSONObject(0)
        assertEquals("path", param.getString("name"))
        assertEquals("string", param.getString("type"))
    }

    @Test
    fun `background script matches host port name and message protocol`() {
        assertTrue(backgroundText.contains("'${TempAddonLoader.PORT_NAME}'"))
        for (key in listOf("installTemporary", "installTemporaryResult", "requestId", "path", "ok", "id", "name", "version", "error")) {
            assertTrue("background.js missing '$key'", backgroundText.contains(key))
        }
        assertTrue(backgroundText.contains("browser.tempAddonLoader.installTemporaryAddon"))
    }

    @Test
    fun `api script exposes tempAddonLoader and calls installTemporaryAddon`() {
        assertTrue(apiText.contains("this.tempAddonLoader"))
        assertTrue(apiText.contains("AddonManager.installTemporaryAddon"))
    }
}
