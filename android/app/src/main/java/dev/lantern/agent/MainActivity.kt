package dev.lantern.agent

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/**
 * Single-screen Android app: starts the embedded Rust agent and shows its web
 * UI (served on http://127.0.0.1:<port>) in a WebView. Everything stays on the
 * device; no AndroidX or Google Play services are required.
 */
class MainActivity : Activity() {
    private companion object {
        const val REQ_POST_NOTIFICATIONS = 4001
    }

    private lateinit var container: FrameLayout
    private lateinit var webView: WebView
    private lateinit var androidBridge: AndroidBridge
    private var agentPort: Int = -1
    private var webViewAttached = false
    private var starting = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        LanternBackground.activityCreated()
        LanternBackground.onStateChanged = { notifyBackgroundState() }

        container = FrameLayout(this)
        container.setBackgroundColor(getColor(R.color.lantern_bg))
        applySystemBarInsets(container)
        setContentView(container)
        // The window insets controller exists only after setContentView installs the decor view.
        configureSystemBars()

        // Keep WebView DevTools on for debug builds and off for release builds.
        // (Android always allows DevTools for every app on userdebug/eng system images.)
        val debuggable = (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
        WebView.setWebContentsDebuggingEnabled(debuggable)

        androidBridge = AndroidBridge(this)
        webView = buildWebView()
        startAgent()
    }

    private fun configureSystemBars() {
        @Suppress("DEPRECATION")
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            window.decorView.systemUiVisibility = (
                View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            )
        } else {
            val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            window.insetsController?.setSystemBarsAppearance(light, light)
        }
    }

    /** Keep the web UI clear of status/navigation bars and the keyboard on every Android version. */
    private fun applySystemBarInsets(root: View) {
        root.setOnApplyWindowInsetsListener { view, insets ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val bars = insets.getInsets(WindowInsets.Type.systemBars())
                val ime = insets.getInsets(WindowInsets.Type.ime())
                view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime.bottom))
            } else {
                @Suppress("DEPRECATION")
                view.setPadding(
                    insets.systemWindowInsetLeft,
                    insets.systemWindowInsetTop,
                    insets.systemWindowInsetRight,
                    insets.systemWindowInsetBottom
                )
            }
            insets
        }
        root.requestApplyInsets()
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun buildWebView(): WebView {
        return WebView(this).apply {
            setBackgroundColor(getColor(R.color.lantern_bg))
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            settings.setSupportMultipleWindows(false)
            settings.loadWithOverviewMode = true
            settings.useWideViewPort = true
            settings.builtInZoomControls = false
            settings.displayZoomControls = false
            settings.mediaPlaybackRequiresUserGesture = true
            settings.userAgentString = settings.userAgentString + " LanternAndroid/0.1.0"

            // Only the local UI is loaded here. The bridge exposes the
            // optional background-running switch to Settings.
            addJavascriptInterface(androidBridge, "LanternAndroid")

            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                    val uri = request?.url ?: return false
                    val host = uri.host ?: return true
                    if (uri.scheme == "http" || uri.scheme == "https") {
                        // The embedded agent is the only page allowed inside the WebView.
                        if (host == "127.0.0.1" || host == "localhost") return false
                        openExternally(uri)
                        return true
                    }
                    return true
                }

                override fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {
                    super.onReceivedError(view, request, error)
                    if (request?.isForMainFrame == true && !starting) {
                        val detail = error?.description?.toString().orEmpty()
                        showError(("The local Lantern interface did not load. $detail").trim())
                    }
                }
            }
        }
    }

    private fun openExternally(uri: Uri) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, uri))
        } catch (_: ActivityNotFoundException) {
            // No browser installed; ignore.
        }
    }

    internal fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_POST_NOTIFICATIONS)
        }
    }

    /** Tell the web UI to re-read the background state from [AndroidBridge]. */
    internal fun notifyBackgroundState() {
        if (!webViewAttached || !::webView.isInitialized) return
        webView.evaluateJavascript("window.dispatchEvent(new Event('lantern:background'))", null)
    }

    private fun startAgent() {
        if (starting) return
        starting = true
        showLoading()

        Thread({
            var port = -1
            var message = ""
            try {
                if (!NativeBridge.isLoaded()) {
                    message = NativeBridge.getLoadError()
                        ?: "The native Lantern library (liblantern_android.so) is missing from this APK."
                } else {
                    // Keep normal login enabled: the first run creates an admin account in the UI.
                    port = NativeBridge.startAgent(filesDir.absolutePath, false)
                    if (port <= 0) {
                        message = NativeBridge.lastError().ifBlank { "The embedded agent could not start." }
                    }
                }
            } catch (t: Throwable) {
                message = t.message ?: t.javaClass.simpleName
            }

            runOnUiThread {
                if (isFinishing || isDestroyed) {
                    starting = false
                    LanternBackground.releaseAgentIfUnused()
                    return@runOnUiThread
                }
                starting = false
                if (port > 0) {
                    agentPort = port
                    showWebView(port)
                    notifyBackgroundState()
                    // If the background service is already running (for example when
                    // its own agent start failed earlier), re-check scans and alarms.
                    LanternBackground.postRefresh()
                } else {
                    showError(message.ifBlank { "The embedded agent could not start." })
                }
            }
        }, "lantern-start").start()
    }

    private fun showWebView(port: Int) {
        container.removeAllViews()
        (webView.parent as? ViewGroup)?.removeView(webView)
        container.addView(
            webView,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )
        webViewAttached = true
        webView.loadUrl("http://127.0.0.1:$port/")
    }

    private fun showLoading() {
        container.removeAllViews()
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(28), dp(28), dp(28), dp(28))
        }
        val title = TextView(this).apply {
            text = getString(R.string.app_name)
            textSize = 28f
            setTextColor(getColor(R.color.lantern_ink))
            typeface = Typeface.create("sans-serif", Typeface.BOLD)
        }
        val subtitle = TextView(this).apply {
            text = "Starting the local agent…"
            textSize = 15f
            setTextColor(getColor(R.color.lantern_muted))
            gravity = Gravity.CENTER
        }
        box.addView(title)
        box.addView(
            subtitle,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = dp(8) }
        )
        container.addView(
            box,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )
    }

    private fun showError(message: String) {
        container.removeAllViews()
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(28), dp(28), dp(28), dp(28))
        }
        val title = TextView(this).apply {
            text = "Lantern could not start"
            textSize = 21f
            setTextColor(getColor(R.color.lantern_ink))
            typeface = Typeface.create("sans-serif", Typeface.BOLD)
            gravity = Gravity.CENTER
        }
        val detail = TextView(this).apply {
            text = message
            textSize = 13f
            setTextColor(getColor(R.color.lantern_muted))
            gravity = Gravity.CENTER
            typeface = Typeface.MONOSPACE
            setPadding(dp(4), dp(12), dp(4), dp(20))
        }
        val retry = Button(this).apply {
            text = "Try again"
            setOnClickListener { startAgent() }
        }
        box.addView(title)
        box.addView(
            detail,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        )
        box.addView(retry)
        container.addView(
            box,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        if (webViewAttached && webView.canGoBack()) {
            webView.goBack()
            return
        }
        super.onBackPressed()
    }

    override fun onPause() {
        super.onPause()
        if (webViewAttached) webView.onPause()
    }

    override fun onResume() {
        super.onResume()
        // The battery-optimisation prompt or settings screen has closed, if one was open.
        androidBridge.onResume()
        if (webViewAttached) webView.onResume()
        // Re-arm the optional background service after a cold start, or re-post
        // its notification after the user allowed notifications in the permission
        // dialog or in settings. Running this in onResume keeps the start inside
        // Android's foreground window, and it also refreshes the switch after the
        // user comes back from a system dialog or screen.
        LanternBackground.sync(this)
        // "Alarms & reminders" access can change in system settings; re-arm the
        // next alarm with the new exact or inexact timing.
        if (LanternBackground.isRunning) LanternBackground.postRefresh()
        notifyBackgroundState()
    }

    override fun onDestroy() {
        LanternBackground.onStateChanged = null
        // Keep the agent alive if the optional background service is running.
        LanternBackground.activityDestroyed()
        if (::webView.isInitialized) {
            webView.stopLoading()
            webView.destroy()
        }
        super.onDestroy()
    }
}
