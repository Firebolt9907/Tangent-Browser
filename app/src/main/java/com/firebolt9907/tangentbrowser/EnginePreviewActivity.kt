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
import com.firebolt9907.tangentbrowser.engine.api.EnginePage
import com.firebolt9907.tangentbrowser.engine.api.EnginePageObserver
import com.firebolt9907.tangentbrowser.engine.api.EnginePageView
import com.firebolt9907.tangentbrowser.engine.api.NavigationState
import com.firebolt9907.tangentbrowser.engine.api.PageLifecycle
import com.firebolt9907.tangentbrowser.engine.tangent.TangentBrowserEngine
import com.firebolt9907.tangentbrowser.engine.tangent.TangentUrlPolicy

/**
 * Developer preview of the independent Tangent engine, reached from Settings → Advanced →
 * Experimental. Deliberately isolated from the production browser: it never touches GeckoView,
 * BrowserStore or the user's tabs, and it uses plain Android views (the GPUI chrome is not yet
 * integrated — see ROADMAP.md). Loads only packaged pages (TangentUrlPolicy).
 */
class EnginePreviewActivity : ComponentActivity() {
    private lateinit var engine: TangentBrowserEngine
    private var page: EnginePage? = null
    private var pageView: EnginePageView? = null
    private lateinit var titleView: TextView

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
        root.addView(titleView, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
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

        val p = engine.createPage(private = true)
        val v = engine.createView(this)
        root.addView(v.view, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        setContentView(root)
        v.attach(p)
        p.addObserver(object : EnginePageObserver {
            override fun onNavigationStateChanged(state: NavigationState) {
                titleView.text = state.title.ifEmpty { state.url }
            }
            override fun onLoadError(url: String, message: String) {
                Toast.makeText(this@EnginePreviewActivity, message, Toast.LENGTH_LONG).show()
            }
        })
        page = p
        pageView = v
        p.load(intent?.dataString?.takeIf { it.startsWith(TangentUrlPolicy.ASSET_PREFIX) } ?: START_URL)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (page?.navigationState?.canGoBack == true) page?.goBack() else finish()
            }
        })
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
