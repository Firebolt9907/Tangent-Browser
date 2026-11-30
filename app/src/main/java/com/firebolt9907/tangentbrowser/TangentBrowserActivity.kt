package com.firebolt9907.tangentbrowser

import android.app.Activity
import android.app.HandoffActivityData
import android.app.HandoffActivityDataRequestInfo
import android.app.PictureInPictureParams
import android.app.assist.AssistContent
import android.content.Intent
import android.content.IntentSender
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.os.Build
import android.util.Rational
import android.util.Log
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.fragment.app.FragmentActivity
import androidx.annotation.RequiresApi
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import mozilla.components.browser.state.selector.selectedTab
import mozilla.components.browser.state.state.BrowserState
import mozilla.components.browser.state.state.SessionState
import mozilla.components.concept.engine.activity.ActivityDelegate
import mozilla.components.feature.downloads.DownloadsFeature
import mozilla.components.feature.downloads.manager.FetchDownloadManager

/**
 * The engine-hosting plumbing shared by both browser activities ([MainActivity] and
 * [CustomTabActivity]) — everything an activity must wire up for a Gecko page to work, independent
 * of which surface it shows:
 *
 *  - the engine [ActivityDelegate] (WebAuthn/passkeys — GeckoView hands us a PendingIntent for the
 *    system passkey sheet), registered in [onStart]/[onStop] per AGENTS.md invariant #12;
 *  - [DownloadsFeature] routing page downloads to the resumable download service;
 *  - the Gecko app-permission bridge (camera/mic/location runtime dialogs);
 *  - edge-to-edge + transparent system bars + splash screen;
 *  - picture-in-picture entry and state, and fullscreen-video volume keys.
 */
abstract class TangentBrowserActivity : FragmentActivity(), ActivityDelegate {

    protected val app get() = application as TangentApplication

    var isInPipMode by mutableStateOf(false)
        private set
    var isVideoFullscreen by mutableStateOf(false)
        private set

    // The security-key client registers an Activity Result launcher when it is constructed, so it
    // must be initialized before onStart. It remains activity-owned even though ceremonies enter
    // through the engine-owned WebAuthn provider.
    private val hardwareSecurityKeyClient by lazy(LazyThreadSafetyMode.NONE) {
        com.yubico.yubikit.fido.android.ui.FidoClient(this)
    }

    protected open val downloadSessionId: String? get() = null
    private var downloadsFeature: DownloadsFeature? = null
    private var handoffObservation: Job? = null

    protected fun restartDownloadsFeature() {
        downloadsFeature?.stop()
        downloadsFeature = DownloadsFeature(
            applicationContext = applicationContext,
            store = app.components.store,
            useCases = app.components.downloadsUseCases,
            tabId = downloadSessionId,
            downloadFileUtils = app.components.downloadFileUtils,
            downloadManager = FetchDownloadManager(
                applicationContext,
                app.components.store,
                com.firebolt9907.tangentbrowser.service.TangentDownloadService::class,
                notificationsDelegate = app.components.downloadNotifications,
            ),
            onNeedToRequestPermissions = { permissions ->
                requestPermissions(permissions, REQUEST_CODE_DOWNLOAD_PERMISSIONS)
            },
        ).also { it.start() }
    }

    private var pendingIntentSenderResult: ((Intent?) -> Unit)? = null
    private val intentSenderLauncher = registerForActivityResult(
        ActivityResultContracts.StartIntentSenderForResult(),
    ) { result ->
        val callback = pendingIntentSenderResult
        pendingIntentSenderResult = null
        Log.i("TangentPasskeys", "Provider activity returned resultCode=${result.resultCode}")
        callback?.invoke(result.data.takeIf { result.resultCode == Activity.RESULT_OK })
    }

    // Bridges Gecko app-permission requests (camera/mic/location) to the OS runtime dialog.
    private var pendingPermissionResult: ((granted: Boolean) -> Unit)? = null
    private val permissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { results ->
        val granted = results.isNotEmpty() && results.values.all { it }
        pendingPermissionResult?.invoke(granted)
        pendingPermissionResult = null
    }

    /**
     * Called after `super.onCreate` and BEFORE anything touches `app.components` (which creates the
     * GeckoView runtime). Return true after starting another activity and calling `finish()` to hand
     * off without initialising Gecko; the rest of this activity's setup is then skipped. Used by
     * MainActivity when the user chose the Tangent engine (EngineChoice).
     */
    protected open fun redirectBeforeEngineInit(): Boolean = false

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        super.onCreate(savedInstanceState)
        if (redirectBeforeEngineInit()) return
        if (app.components.globalPreferencesStore.passkeyMode ==
            com.firebolt9907.tangentbrowser.state.PasskeyMode.SecurityKey
        ) {
            hardwareSecurityKeyClient
        }
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT),
        )
        // Pre-Android-11 has no animated IME inset, and the manifest's `adjustNothing` makes the
        // window entirely blind to the keyboard (verified on the S8: no visible-frame change, no
        // insets). Switch older devices to `adjustResize` so the keyboard surfaces in the window
        // insets and the address bar can clear it. API 30+ keeps `adjustNothing` + WindowInsets.ime.
        if (android.os.Build.VERSION.SDK_INT < 30) {
            window.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        }
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.Q) {
            window.isNavigationBarContrastEnforced = false
        }
        bindPermissionRequests()
    }

    private fun bindPermissionRequests() {
        app.components.sitePermissionController.requestAppPermissions = { permissions, onResult ->
            val toRequest = permissions.filter {
                checkSelfPermission(it) != android.content.pm.PackageManager.PERMISSION_GRANTED
            }
            if (toRequest.isEmpty()) {
                onResult(true)
            } else if (pendingPermissionResult != null) {
                // Another request is already in flight; don't clobber it.
                onResult(false)
            } else {
                pendingPermissionResult = onResult
                runCatching { permissionLauncher.launch(toRequest.toTypedArray()) }
                    .onFailure {
                        pendingPermissionResult = null
                        onResult(false)
                    }
            }
        }
    }

    /**
     * Hands the foreground page's URL to the system via the Assist framework. This is what surfaces
     * the current web address to Android's contextual features reachable from the app switcher /
     * overview — the "share this page" / screenshot-edit sheet and Google Assistant — without
     * touching the recents card's app name (the same mechanism Chrome uses).
     *
     * [currentUrlForAssist] selects the right session per activity (the selected normal tab for
     * [MainActivity], the custom-tab session for [CustomTabActivity]).
     */
    override fun onProvideAssistContent(outContent: AssistContent) {
        super.onProvideAssistContent(outContent)
        val url = currentUrlForAssist(app.components.store.state)
            ?.takeIf { it.startsWith("http://") || it.startsWith("https://") }
            ?: return
        runCatching { outContent.webUri = Uri.parse(url) }
    }

    /**
     * The URL of the page this activity is showing, for the Assist framework. Defaults to the
     * selected normal tab; [CustomTabActivity] overrides to point at its custom-tab session.
     */
    protected open fun currentUrlForAssist(state: BrowserState): String? =
        state.selectedTab?.content?.url

    /** Custom Tabs must hand off their own session, never the selected normal tab. */
    protected open fun currentSessionForHandoff(state: BrowserState): SessionState? = state.selectedTab

    private fun currentHandoffUrl(state: BrowserState): String? {
        val content = currentSessionForHandoff(state)?.content ?: return null
        return ContinueOn.webUrl(content.url, content.private)
    }

    @RequiresApi(37)
    private fun updateHandoffEligibility() {
        val enabled = currentHandoffUrl(app.components.store.state) != null
        if (isHandoffEnabled != enabled) setHandoffEnabled(enabled, null)
    }

    @RequiresApi(37)
    override fun onHandoffActivityDataRequested(
        requestInfo: HandoffActivityDataRequestInfo,
    ): HandoffActivityData? {
        // Re-read the actual session: never return an older public URL after a private/local tab
        // switch. Direct-to-web intentionally supplies no Tangent component or session extras.
        val url = currentHandoffUrl(app.components.store.state) ?: return null
        return HandoffActivityData.createWebHandoff(Uri.parse(url))
    }

    // SMS one-time-code (2FA) autofill via Play Services SMS User Consent. Registered as a field so
    // its consent ActivityResultLauncher is set up before the activity starts. Armed only while
    // foreground (onResume/onPause) so a backgrounded browser never starts watching for SMS.
    private val otpSmsController = OtpSmsController(this)

    override fun onResume() {
        super.onResume()
        // Returning from a Custom Tab must restore this activity's runtime-permission launcher.
        bindPermissionRequests()
        // The page (OtpAutofill, via the JS detector + prompt bridge) calls this when it sees an OTP
        // field; arm SMS User Consent then.
        com.firebolt9907.tangentbrowser.ui.content.OtpAutofill.smsListenStarter = { deliver ->
            otpSmsController.startListening(deliver)
        }
    }

    override fun onPause() {
        com.firebolt9907.tangentbrowser.ui.content.OtpAutofill.smsListenStarter = null
        super.onPause()
    }

    override fun onDestroy() {
        otpSmsController.dispose()
        super.onDestroy()
    }

    override fun onStart() {
        super.onStart()
        if (Build.VERSION.SDK_INT >= 37) {
            updateHandoffEligibility()
            handoffObservation = lifecycleScope.launch {
                app.components.browserState
                    .map { currentHandoffUrl(it) != null }
                    .distinctUntilChanged()
                    .collect { updateHandoffEligibility() }
            }
        }
        com.firebolt9907.tangentbrowser.sync.webauthn.SystemPasskeyActivityRegistry.attach(this)
        if (app.components.globalPreferencesStore.passkeyMode ==
            com.firebolt9907.tangentbrowser.state.PasskeyMode.SecurityKey
        ) {
            com.firebolt9907.tangentbrowser.sync.webauthn.HardwareSecurityKeyClientRegistry.attach(
                this,
                hardwareSecurityKeyClient,
            )
        }
        app.components.engine.registerActivityDelegate(this)
        Log.i("TangentPasskeys", "Registered activity delegate: ${javaClass.simpleName}")
        restartDownloadsFeature()
    }

    override fun onStop() {
        // The framework can request a final handoff snapshot during super.onStop(). Keep handoff
        // enabled for that cache, but stop observing other activities' browsing once stopped.
        handoffObservation?.cancel()
        handoffObservation = null
        if (Build.VERSION.SDK_INT >= 37) updateHandoffEligibility()
        super.onStop()
        com.firebolt9907.tangentbrowser.sync.webauthn.SystemPasskeyActivityRegistry.detach(this)
        com.firebolt9907.tangentbrowser.sync.webauthn.HardwareSecurityKeyClientRegistry.detach(this)
        app.components.engine.unregisterActivityDelegate()
        downloadsFeature?.stop()
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQUEST_CODE_DOWNLOAD_PERMISSIONS) {
            downloadsFeature?.onPermissionsResult(permissions, grantResults)
        }
    }

    override fun startIntentSenderForResult(intent: IntentSender, onResult: (Intent?) -> Unit) {
        if (pendingIntentSenderResult != null) {
            Log.w("TangentPasskeys", "Rejected overlapping provider activity")
            onResult(null)
            return
        }
        Log.i("TangentPasskeys", "Launching provider activity")
        pendingIntentSenderResult = onResult
        runCatching {
            intentSenderLauncher.launch(IntentSenderRequest.Builder(intent).build())
        }.onFailure {
            pendingIntentSenderResult = null
            Log.w("TangentPasskeys", "Failed to launch provider activity", it)
            onResult(null)
        }
    }

    // ComponentActivity.dispatchKeyEvent carries a @RestrictTo(LIBRARY_GROUP_PREFIX); lint flags the
    // super call, but overriding it (and delegating to super) is the supported way to intercept key
    // events on an Activity. Suppressed with justification rather than worked around.
    @Suppress("RestrictedApi")
    override fun dispatchKeyEvent(event: android.view.KeyEvent): Boolean {
        // While a video is fullscreen, hardware volume keys adjust the media stream silently (no
        // system panel) and move the overlay's volume slider instead.
        if (com.firebolt9907.tangentbrowser.ui.video.handleVolumeKeyForVideo(this, event)) return true
        return super.dispatchKeyEvent(event)
    }

    override fun onPictureInPictureModeChanged(
        isInPictureInPictureMode: Boolean,
        newConfig: Configuration,
    ) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        isInPipMode = isInPictureInPictureMode
    }

    /**
     * Called when web video enters/exits fullscreen. Besides tracking the flag for the UI, this arms
     * **auto-enter PiP** (API 31+): the system then plays its high-quality seamless transition into
     * Picture-in-Picture on a home-swipe, instead of us reacting late in [onUserLeaveHint] (which
     * yields a visibly worse animation — the reason lint flags manual PiP). On API < 31 there is no
     * auto-enter, so [onUserLeaveHint] remains the entry path there.
     */
    fun onVideoFullscreenChanged(enabled: Boolean) {
        isVideoFullscreen = enabled
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.S) {
            runCatching {
                setPictureInPictureParams(
                    PictureInPictureParams.Builder()
                        .setAspectRatio(Rational(16, 9))
                        .setAutoEnterEnabled(enabled)
                        // The fullscreen video fills the content view, so its on-screen bounds are the
                        // correct starting rectangle for the system's shrink-to-PiP animation.
                        .setSourceRectHint(if (enabled) contentViewBounds() else null)
                        .build(),
                )
            }
        }
    }

    /** Global on-screen rectangle of the activity's content view, or null if not laid out yet. */
    private fun contentViewBounds(): android.graphics.Rect? {
        val content = findViewById<android.view.View>(android.R.id.content) ?: return null
        if (content.width == 0 || content.height == 0) return null
        val loc = IntArray(2)
        content.getLocationOnScreen(loc)
        return android.graphics.Rect(loc[0], loc[1], loc[0] + content.width, loc[1] + content.height)
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        // API 31+ enters via auto-enter (armed in setVideoFullscreen) for the seamless transition;
        // only drive PiP manually here on older versions that lack it.
        if (isVideoFullscreen && android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.S) {
            enterPipIfSupported()
        }
    }

    fun requestPipMode() {
        enterPipIfSupported()
    }

    private fun enterPipIfSupported() {
        // PiP (enterPictureInPictureMode) is available from API 26, which is our minSdk.
        try {
            val params = PictureInPictureParams.Builder()
                .setAspectRatio(Rational(16, 9))
                .build()
            enterPictureInPictureMode(params)
        } catch (_: Exception) { }
    }

    private companion object {
        const val REQUEST_CODE_DOWNLOAD_PERMISSIONS = 1
    }
}
