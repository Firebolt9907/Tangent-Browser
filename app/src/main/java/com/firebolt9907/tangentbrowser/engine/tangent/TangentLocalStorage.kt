package com.firebolt9907.tangentbrowser.engine.tangent

import java.io.File
import java.security.MessageDigest
import org.json.JSONObject

/**
 * `localStorage` for the Tangent engine, owned by the browser process: one JSON file per origin
 * in [dir] (null = in memory only, for private browsing). The renderer receives a snapshot with
 * each document and reports writes; it never touches storage itself. 5 MB per origin, like
 * browsers (the page enforces it too; this is the trusted check).
 */
internal class TangentLocalStorage(private val dir: File?) {
    private val cache = HashMap<String, LinkedHashMap<String, String>>()

    @Synchronized
    fun snapshot(origin: String): String = JSONObject(map(origin) as Map<*, *>).toString()

    /** Apply one op from page script: `{"op":"set|remove|clear","k":..,"v":..}`. */
    @Synchronized
    fun apply(origin: String, opJson: String) {
        val op = runCatching { JSONObject(opJson) }.getOrNull() ?: return
        val m = map(origin)
        when (op.optString("op")) {
            "set" -> {
                val k = op.optString("k")
                val v = op.optString("v")
                val size = m.entries.sumOf { it.key.length + it.value.length } - (m[k]?.let { k.length + it.length } ?: 0) + k.length + v.length
                if (size > QUOTA_CHARS) return
                m[k] = v
            }
            "remove" -> m.remove(op.optString("k"))
            "clear" -> m.clear()
            else -> return
        }
        save(origin, m)
    }

    @Synchronized
    fun clearAll() {
        cache.clear()
        dir?.listFiles()?.forEach { it.delete() }
    }

    private fun map(origin: String): LinkedHashMap<String, String> = cache.getOrPut(origin) {
        val m = LinkedHashMap<String, String>()
        file(origin)?.takeIf { it.isFile }?.let { f ->
            runCatching {
                val o = JSONObject(f.readText())
                for (k in o.keys()) m[k] = o.getString(k)
            }
        }
        m
    }

    private fun save(origin: String, m: Map<String, String>) {
        val f = file(origin) ?: return
        runCatching {
            f.parentFile?.mkdirs()
            val tmp = File(f.parentFile, f.name + ".tmp")
            tmp.writeText(JSONObject(m as Map<*, *>).toString())
            tmp.renameTo(f)
        }
    }

    private fun file(origin: String): File? {
        val d = dir ?: return null
        val hash = MessageDigest.getInstance("SHA-256").digest(origin.toByteArray()).joinToString("") { "%02x".format(it) }
        return File(d, "$hash.json")
    }

    private companion object {
        const val QUOTA_CHARS = 5 * 1024 * 1024
    }
}
