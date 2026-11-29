package com.firebolt9907.tangentbrowser

import android.graphics.Color
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.updatePadding
import com.firebolt9907.tangentbrowser.engine.api.EngineBackendKind
import com.firebolt9907.tangentbrowser.engine.api.EngineChoice
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageObserver
import com.firebolt9907.tangentbrowser.engine.api.EnginePageView
import com.firebolt9907.tangentbrowser.engine.api.NavigationState
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import com.firebolt9907.tangentbrowser.engine.tangent.TangentBrowserEngine
import com.firebolt9907.tangentbrowser.engine.tangent.TangentUrlPolicy

/**
 * The independent Tangent engine's browser surface. Opened either as a one-off preview
 * (Settings → Advanced → Experimental) or as THE browser when the user picked Tangent in
 * Settings → Rendering engine (MainActivity redirects here; see EngineChoice).
 *
 * Deliberately isolated from the production browser: it never touches GeckoView, BrowserStore or
 * the user's tabs, and uses plain Android views until the engine is hosted inside the Compose
 * browser (ROADMAP M3). Loads only packaged pages (TangentUrlPolicy).
 */
class EnginePreviewActivity : ComponentActivity() {
    private lateinit var engine: TangentBrowserEngine
    private var page: EnginePage? = null
    private var pageView: EnginePageView? = null
    private lateinit var titleView: TextView
    private lateinit var progressBar: android.widget.ProgressBar
    private lateinit var progressText: TextView
    private var addressView: android.widget.EditText? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        engine = TangentBrowserEngine(this)

        val root = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setBackgroundColor(Color.WHITE) }
        titleView = TextView(this).apply {
            textSize = 15f
            setTextColor(Color.BLACK)
            gravity = Gravity.CENTER_VERTICAL
            setPadding(40, 24, 40, 24)
            text = "Tangent engine (experimental)"
        }
        val bar = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        bar.addView(titleView, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        if (EngineChoice.stored(this) == EngineBackendKind.TANGENT) {
            // This activity IS the browser when the user picked Tangent: always offer the way back.
            bar.addView(TextView(this).apply {
                text = "Switch to Gecko"
                textSize = 14f
                setTextColor(Color.rgb(0x5b, 0x4b, 0xdb))
                setPadding(32, 24, 40, 24)
                isClickable = true
                contentDescription = "Switch the rendering engine back to Gecko"
                setOnClickListener { switchToGecko() }
            }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        }
        root.addView(bar, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        root.addView(TextView(this).apply {
            text = "Experimental engine: sandboxed renderer, first-party cookies only. Not for sensitive browsing."
            textSize = 12f
            setTextColor(Color.DKGRAY)
            setBackgroundColor(Color.rgb(0xff, 0xf4, 0xd6))
            setPadding(40, 16, 40, 16)
        }, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
            v.updatePadding(top = bars.top, bottom = bars.bottom)
            insets
        }

        if (!engine.isAvailable) {
            root.addView(TextView(this).apply {
                text = "libtangent_engine.so is not in this build. Build with a Rust toolchain " +
                    "and cargo-ndk installed (see engine/README.md)."
                setPadding(40, 40, 40, 40)
            })
            setContentView(root)
            return
        }

        val p = engine.createPage(private = false) // cookies + localStorage persist (Tangent's own store)
        val v = engine.createView(this)
        val address = android.widget.EditText(this).apply {
            hint = "Search or enter address"
            textSize = 15f
            setSingleLine()
            imeOptions = android.view.inputmethod.EditorInfo.IME_ACTION_GO
            inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_URI
            setPadding(40, 20, 40, 20)
            setOnEditorActionListener { tv, _, _ ->
                // Single normalisation path (AGENTS.md invariant #9).
                p.load(com.firebolt9907.tangentbrowser.state.normalizeUrl(tv.text.toString()))
                clearFocus()
                (getSystemService(INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager)
                    .hideSoftInputFromWindow(windowToken, 0)
                true
            }
        }
        addressView = address
        root.addView(address, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        // Load progress (debugging aid): percentage from real stages plus what the engine is doing.
        progressBar = android.widget.ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            isIndeterminate = false
        }
        root.addView(progressBar, LinearLayout.LayoutParams(MATCH_PARENT, (4 * resources.displayMetrics.density).toInt()))
        progressText = TextView(this).apply {
            textSize = 12f
            setTextColor(Color.DKGRAY)
            setPadding(40, 6, 40, 6)
            contentDescription = "Page load progress"
        }
        root.addView(progressText, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        root.addView(v.view, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        setContentView(root)
        v.attach(p)
        p.addObserver(object : EnginePageObserver {
            override fun onNavigationStateChanged(state: NavigationState) {
                titleView.text = if (state.loading) "Loading ${state.progress}%…" else state.title.ifEmpty { state.url }
                progressBar.progress = state.progress
                progressBar.visibility = if (state.loading) android.view.View.VISIBLE else android.view.View.INVISIBLE
                progressText.text = buildString {
                    append(state.progress).append('%')
                    if (state.progressDetail.isNotEmpty()) append(" · ").append(state.progressDetail)
                }
                addressView?.takeUnless { it.hasFocus() }?.setText(state.url)
            }
            override fun onLoadError(url: String, message: String) {
                Toast.makeText(this@EnginePreviewActivity, message, Toast.LENGTH_LONG).show()
            }
            override fun onRendererCrashed(willReload: Boolean) {
                if (willReload) {
                    Toast.makeText(this@EnginePreviewActivity, "The page renderer stopped; reloading", Toast.LENGTH_SHORT).show()
                } else {
                    showRendererCrashDialog()
                }
            }
        })
        page = p
        pageView = v
        // Asset test pages, or a web URL forwarded by MainActivity; anything else gets the start page.
        p.load(intent?.dataString?.takeIf { it.startsWith(TangentUrlPolicy.ASSET_PREFIX) || TangentUrlPolicy.isFetchable(it) } ?: START_URL)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (page?.navigationState?.canGoBack == true) page?.goBack() else finish()
            }
        })
    }

    /** The renderer keeps crashing: stop retrying, and offer the crash report and a way out. */
    private fun showRendererCrashDialog() {
        if (isFinishing) return
        val report = com.firebolt9907.tangentbrowser.engine.tangent.RendererCrashReports.latest(this)
        val message = buildString {
            append("The Tangent engine's renderer keeps crashing on this device, so it was not restarted again.")
            append("\n\n").append(report.summary)
            append("\n\nSharing the crash report helps fix it. It contains only engine diagnostics, no page content.")
        }
        android.app.AlertDialog.Builder(this)
            .setTitle("Renderer crashed")
            .setMessage(message)
            .setPositiveButton("Copy report") { _, _ ->
                val clipboard = getSystemService(android.content.ClipboardManager::class.java)
                clipboard?.setPrimaryClip(android.content.ClipData.newPlainText(
                    "Tangent renderer crash report",
                    com.firebolt9907.tangentbrowser.engine.tangent.RendererCrashReports.text(report),
                ))
                Toast.makeText(this, "Crash report copied", Toast.LENGTH_SHORT).show()
            }
            .setNeutralButton("Share") { _, _ ->
                startActivity(android.content.Intent.createChooser(
                    com.firebolt9907.tangentbrowser.engine.tangent.RendererCrashReports.shareIntent(this@EnginePreviewActivity, report),
                    "Share crash report",
                ))
            }
            .setNegativeButton("Switch to Gecko") { _, _ -> switchToGecko() }
            .show()
    }

    private fun switchToGecko() {
        EngineChoice.set(this, EngineBackendKind.GECKO)
        startActivity(
            android.content.Intent(this, MainActivity::class.java)
                .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK or android.content.Intent.FLAG_ACTIVITY_CLEAR_TASK),
        )
        finish()
    }

    override fun onStart() {
        super.onStart()
        page?.setLifecycle(PageLifecycle.FOREGROUND)
    }

    override fun onStop() {
        page?.setLifecycle(PageLifecycle.BACKGROUND)
        super.onStop()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (::engine.isInitialized) engine.onTrimMemory(level)
    }

    override fun onDestroy() {
        pageView?.detach()
        page?.close()
        super.onDestroy()
    }

    companion object {
        const val START_URL = TangentUrlPolicy.ASSET_PREFIX + "engine-preview/index.html"
    }
}
