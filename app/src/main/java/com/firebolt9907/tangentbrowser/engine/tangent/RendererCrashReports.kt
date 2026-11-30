package com.firebolt9907.tangentbrowser.engine.tangent

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.content.FileProvider
import java.io.File

/**
 * Collects why the sandboxed renderer process died, using Android's own process-exit records
 * (ApplicationExitInfo, API 30+; native tombstones on API 31+), so a crash on a user's phone can be
 * diagnosed without adb. Reports are written to `cache/shared/` (already exposed by the app's
 * FileProvider for sharing) and contain only engine/process diagnostics — no page content.
 */
object RendererCrashReports {
    /** Isolated service processes are named "<package>:tangent_renderer:<service class>". */
    private const val PROCESS_MARKER = ":tangent_renderer"

    data class Report(val summary: String, val files: List<File>)

    private const val STACK_FILE = "tangent-renderer-stack.txt"

    /** Called (on a binder thread) with the stack the dying renderer sent us. */
    fun recordJavaCrash(context: Context, threadName: String, stack: String) {
        runCatching {
            val dir = File(context.cacheDir, "shared").apply { mkdirs() }
            File(dir, STACK_FILE).writeText("thread=$threadName time=${System.currentTimeMillis()}\n$stack")
        }
    }

    /** First line of the forwarded Java stack (the exception), if one was received. */
    private fun stackFile(context: Context): File? =
        File(File(context.cacheDir, "shared"), STACK_FILE).takeIf { it.isFile && it.length() > 0 }

    /** Build a report for the most recent renderer death, or null if the platform has none. */
    fun latest(context: Context): Report {
        val dir = File(context.cacheDir, "shared").apply { mkdirs() }
        val info = if (Build.VERSION.SDK_INT >= 30) {
            runCatching {
                context.getSystemService(ActivityManager::class.java)
                    ?.getHistoricalProcessExitReasons(context.packageName, 0, 32)
                    ?.firstOrNull { it.processName.contains(PROCESS_MARKER) }
            }.getOrNull()
        } else {
            null
        }
        if (info == null) {
            val text = File(dir, "tangent-renderer-crash.txt")
            text.writeText(
                "Tangent renderer crash report\n" +
                    "No exit record available from Android (sdk=${Build.VERSION.SDK_INT}).\n" +
                    deviceLines(context),
            )
            val stack = stackFile(context)
            return Report(
                "no exit record from Android" + (stack?.let { "\n" + exceptionLine(it) } ?: ""),
                listOfNotNull(text, stack),
            )
        }
        val summary = buildString {
            append("reason=").append(reasonName(info.reason))
            append(" status=").append(info.status)
            info.description?.takeIf { it.isNotBlank() }?.let { append(" description=").append(it) }
        }
        val text = File(dir, "tangent-renderer-crash.txt")
        text.writeText(
            buildString {
                appendLine("Tangent renderer crash report")
                appendLine("time=${info.timestamp} process=${info.processName} pid=${info.pid}")
                appendLine(summary)
                appendLine("importance=${info.importance} pss=${info.pss}KB rss=${info.rss}KB")
                append(deviceLines(context))
            },
        )
        val files = mutableListOf(text)
        stackFile(context)?.let { files += it }
        // Native crashes carry a tombstone (protobuf) on API 31+: the signal, fault address and
        // backtrace. Capped so a huge dump cannot fill the cache.
        if (Build.VERSION.SDK_INT >= 31) {
            runCatching {
                info.traceInputStream?.use { input ->
                    val out = File(dir, "tangent-renderer-trace.bin")
                    out.outputStream().use { o -> copyCapped(input, o, 4 * 1024 * 1024) }
                    files += out
                }
            }
        }
        val exception = stackFile(context)?.let { exceptionLine(it) }
        return Report(if (exception != null) "$summary\n$exception" else summary, files)
    }

    private fun deviceLines(context: Context): String =
        "device=${Build.MANUFACTURER} ${Build.MODEL} sdk=${Build.VERSION.SDK_INT} abi=${Build.SUPPORTED_ABIS.joinToString()}\n" +
            "build=${Build.FINGERPRINT}\napp=${context.packageName}\n"

    /** The report's text files (not the binary tombstone) as one string, e.g. for the clipboard. */
    fun text(report: Report): String = report.files
        .filter { it.name.endsWith(".txt") }
        .joinToString("\n\n") { f -> runCatching { f.readText() }.getOrDefault("") }
        .take(200_000) // clipboard-safe size

    /** Share sheet for a report (e.g. to send it to the developer). */
    fun shareIntent(context: Context, report: Report): Intent {
        val uris = ArrayList(report.files.map {
            FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", it)
        })
        return Intent(Intent.ACTION_SEND_MULTIPLE).apply {
            type = "application/octet-stream"
            putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
            putExtra(Intent.EXTRA_SUBJECT, "Tangent engine renderer crash")
            putExtra(Intent.EXTRA_TEXT, report.summary)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }

    private fun exceptionLine(f: File): String =
        runCatching { f.useLines { lines -> lines.drop(1).firstOrNull().orEmpty() } }.getOrDefault("")

    private fun copyCapped(input: java.io.InputStream, out: java.io.OutputStream, max: Int) {
        val buf = ByteArray(64 * 1024)
        var total = 0
        while (total < max) {
            val n = input.read(buf, 0, minOf(buf.size, max - total))
            if (n < 0) break
            out.write(buf, 0, n)
            total += n
        }
    }

    private fun reasonName(reason: Int): String = when (reason) {
        ApplicationExitInfo.REASON_CRASH -> "CRASH (Java)"
        ApplicationExitInfo.REASON_CRASH_NATIVE -> "CRASH_NATIVE"
        ApplicationExitInfo.REASON_ANR -> "ANR"
        ApplicationExitInfo.REASON_LOW_MEMORY -> "LOW_MEMORY"
        ApplicationExitInfo.REASON_SIGNALED -> "SIGNALED"
        ApplicationExitInfo.REASON_EXIT_SELF -> "EXIT_SELF"
        ApplicationExitInfo.REASON_INITIALIZATION_FAILURE -> "INITIALIZATION_FAILURE"
        ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "EXCESSIVE_RESOURCE_USAGE"
        ApplicationExitInfo.REASON_DEPENDENCY_DIED -> "DEPENDENCY_DIED"
        ApplicationExitInfo.REASON_PERMISSION_CHANGE -> "PERMISSION_CHANGE"
        else -> "OTHER($reason)"
    }
}
