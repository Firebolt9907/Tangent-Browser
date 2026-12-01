package com.firebolt9907.tangentbrowser.profiling

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import org.mozilla.geckoview.ProfilerController
import java.io.File

/**
 * Profiling build only. Drives Gecko's built-in profiler (the one behind about:profiling) from adb:
 *
 *   adb shell am broadcast -a com.firebolt9907.tangentbrowser.PROFILER_START -p <pkg>
 *   adb shell am broadcast -a com.firebolt9907.tangentbrowser.PROFILER_STOP  -p <pkg>
 *   adb pull /sdcard/Android/data/<pkg>/files/gecko-profile.json.gz
 *
 * The result opens in https://profiler.firefox.com. Guarded by android.permission.DUMP in the
 * manifest so only the shell can trigger it.
 */
class GeckoProfilerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_START -> {
                val threads = intent.getStringExtra("threads")?.split(',')
                    ?: listOf("GeckoMain", "Compositor", "Renderer", "Socket Thread", "DOM Worker", "StreamTrans")
                val features = intent.getStringExtra("features")?.split(',')
                    ?: listOf("js", "stackwalk", "cpu", "ipcmessages")
                ProfilerController.startProfiler(threads.toTypedArray(), features.toTypedArray())
                Log.i(TAG, "profiler started threads=$threads features=$features")
            }
            ACTION_STOP -> {
                val pending = goAsync()
                ProfilerController.stopProfiler().then<Void>({ bytes ->
                    val out = File(context.getExternalFilesDir(null), "gecko-profile.json.gz")
                    out.writeBytes(bytes ?: ByteArray(0))
                    Log.i(TAG, "profile written ${out.absolutePath} bytes=${bytes?.size}")
                    pending.finish()
                    null
                }, { e: Throwable ->
                    Log.w(TAG, "stopProfiler failed", e)
                    pending.finish()
                    null
                })
            }
        }
    }

    companion object {
        private const val TAG = "TangentProfiler"
        const val ACTION_START = "com.firebolt9907.tangentbrowser.PROFILER_START"
        const val ACTION_STOP = "com.firebolt9907.tangentbrowser.PROFILER_STOP"
    }
}
