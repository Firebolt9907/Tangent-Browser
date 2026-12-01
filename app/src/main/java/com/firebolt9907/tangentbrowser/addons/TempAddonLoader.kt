package com.firebolt9907.tangentbrowser.addons

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeout
import mozilla.components.concept.engine.Engine
import mozilla.components.concept.engine.webextension.MessageHandler
import mozilla.components.concept.engine.webextension.Port
import mozilla.components.concept.engine.webextension.WebExtension
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicLong

/**
 * Owns the built-in temporary add-on loader bridge (`assets/extensions/tempaddon/`).
 *
 * GeckoView's public `WebExtensionRuntime.installWebExtension` API only installs signed `.xpi`
 * packages permanently into the profile; it does not expose `AddonManager.installTemporaryAddon`.
 * Because built-in (`resource://`) extensions are privileged, `tempaddon` can declare a small
 * `experiment_apis` module (`api.js`) that invokes `AddonManager.installTemporaryAddon(nsIFile)` on
 * an unpacked directory staged by [UnpackedAddonStager]. Extensions installed this way live only in
 * Gecko's `TemporaryInstallLocation` and vanish automatically on restart.
 */
internal class TempAddonLoader {
    companion object {
        const val ID = "tempaddon@tangent.firebolt9907"
        private const val URL = "resource://android/assets/extensions/tempaddon/"

        /** Must match `PORT_NAME` in `assets/extensions/tempaddon/background.js`. */
        internal const val PORT_NAME = "TangentTempAddonLoader"

        private const val PORT_CONNECT_TIMEOUT_MS = 10_000L
        private const val INSTALL_TIMEOUT_MS = 15_000L
    }

    data class LoadedTempAddon(
        val id: String,
        val name: String,
        val version: String,
    )

    private val lock = Any()
    private val nextRequestId = AtomicLong(1L)

    private var extension: WebExtension? = null
    private var installing = false
    private var port: Port? = null
    private var portWaiter: CompletableDeferred<Port>? = null
    private val pendingRequests = mutableMapOf<Long, CompletableDeferred<LoadedTempAddon>>()

    fun install(engine: Engine) {
        synchronized(lock) {
            if (extension != null || installing) return
            installing = true
        }
        engine.installBuiltInWebExtension(
            id = ID,
            url = URL,
            onSuccess = { ext ->
                synchronized(lock) {
                    extension = ext
                    installing = false
                }
                ext.registerBackgroundMessageHandler(PORT_NAME, handler)
            },
            onError = { error ->
                val waiterToFail: CompletableDeferred<Port>?
                synchronized(lock) {
                    installing = false
                    waiterToFail = portWaiter
                    portWaiter = null
                }
                waiterToFail?.completeExceptionally(
                    IllegalStateException("Built-in temporary add-on bridge failed: ${error.message ?: error.javaClass.simpleName}"),
                )
            },
        )
    }

    suspend fun installTemporary(engine: Engine, directoryPath: String): Result<LoadedTempAddon> {
        install(engine)
        val activePort = try {
            awaitPort()
        } catch (t: Throwable) {
            return Result.failure(t)
        }

        val requestId = nextRequestId.getAndIncrement()
        val response = CompletableDeferred<LoadedTempAddon>()
        synchronized(lock) {
            pendingRequests[requestId] = response
        }

        return try {
            val payload = JSONObject().apply {
                put("type", "installTemporary")
                put("requestId", requestId)
                put("path", directoryPath)
            }
            activePort.postMessage(payload)
            Result.success(withTimeout(INSTALL_TIMEOUT_MS) { response.await() })
        } catch (t: Throwable) {
            Result.failure(t)
        } finally {
            synchronized(lock) {
                pendingRequests.remove(requestId)
            }
        }
    }

    private suspend fun awaitPort(): Port {
        val (existingPort, waiter) = synchronized(lock) {
            val current = port
            if (current != null) {
                current to null
            } else {
                val deferred = portWaiter ?: CompletableDeferred<Port>().also { portWaiter = it }
                null to deferred
            }
        }
        if (existingPort != null) return existingPort
        return withTimeout(PORT_CONNECT_TIMEOUT_MS) { waiter!!.await() }
    }

    private val handler = object : MessageHandler {
        override fun onPortConnected(port: Port) {
            val waiterToComplete: CompletableDeferred<Port>?
            synchronized(lock) {
                this@TempAddonLoader.port = port
                waiterToComplete = portWaiter
                portWaiter = null
            }
            waiterToComplete?.complete(port)
        }

        override fun onPortDisconnected(port: Port) {
            val inFlight: List<CompletableDeferred<LoadedTempAddon>>
            synchronized(lock) {
                if (this@TempAddonLoader.port !== port) return
                this@TempAddonLoader.port = null
                inFlight = pendingRequests.values.toList()
                pendingRequests.clear()
            }
            val disconnectError = IllegalStateException("Temporary add-on loader disconnected")
            inFlight.forEach { it.completeExceptionally(disconnectError) }
        }

        override fun onPortMessage(message: Any, port: Port) {
            val json = message as? JSONObject ?: return
            if (json.optString("type") != "installTemporaryResult") return
            val requestId = json.optLong("requestId", -1L)
            val deferred = synchronized(lock) { pendingRequests.remove(requestId) } ?: return
            if (json.optBoolean("ok", false)) {
                val id = json.optString("id")
                val name = json.optString("name").ifBlank { id }
                val version = json.optString("version")
                deferred.complete(LoadedTempAddon(id = id, name = name, version = version))
            } else {
                val error = json.optString("error").ifBlank { "Could not load unpacked extension" }
                deferred.completeExceptionally(IllegalStateException(error))
            }
        }
    }
}
