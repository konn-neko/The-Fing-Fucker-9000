package dev.lantern.agent

import android.annotation.SuppressLint
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.webkit.JavascriptInterface

/**
 * Small bridge exposed to the local web UI as `window.LanternAndroid`.
 * It reads and changes the optional background-running state and opens the
 * matching Android settings screens.
 * Methods run on a WebView bridge thread unless they post to the UI thread.
 */
internal class AndroidBridge(private val activity: MainActivity) {
    // True while a system prompt or settings screen opened from the card is in
    // front, so repeat taps cannot stack a second one. Main-thread only.
    private var systemScreenOpen = false

    /** Called when Lantern returns to the foreground; the system screen has closed. */
    fun onResume() {
        systemScreenOpen = false
    }

    @JavascriptInterface
    fun isBackgroundEnabled(): Boolean = LanternBackground.isEnabled(activity)

    @JavascriptInterface
    fun isBackgroundRunning(): Boolean = LanternBackground.isRunning

    @JavascriptInterface
    fun notificationsAllowed(): Boolean = LanternBackground.notificationsAllowed(activity)

    @JavascriptInterface
    fun isBatteryOptimizationExempt(): Boolean = LanternBackground.isBatteryOptimizationExempt(activity)

    /** True when Android allows exact scheduled wake-ups ("Alarms & reminders" access). */
    @JavascriptInterface
    fun isExactAlarmAllowed(): Boolean = LanternBackground.canScheduleExactAlarms(activity)

    @JavascriptInterface
    fun setBackgroundEnabled(enabled: Boolean) {
        activity.runOnUiThread { LanternBackground.applyChoice(activity, enabled) }
    }

    @JavascriptInterface
    fun openNotificationSettings() {
        activity.runOnUiThread {
            try {
                activity.startActivity(
                    Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                        .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
                )
            } catch (_: Exception) {
                // Some devices do not expose notification settings for an app.
            }
        }
    }

    // The user taps Allow in the background card, so the direct request is
    // intentional. Google Play restricts this permission; see android/README.md.
    /**
     * Ask Android to let Lantern run without battery optimisation. Uses the
     * direct system prompt when available, then the battery-optimisation list,
     * then the app's info page.
     */
    @SuppressLint("BatteryLife")
    @JavascriptInterface
    fun openBatteryOptimizationSettings() {
        activity.runOnUiThread {
            if (systemScreenOpen || activity.isFinishing || activity.isDestroyed) return@runOnUiThread
            if (LanternBackground.isBatteryOptimizationExempt(activity)) return@runOnUiThread
            val pkg = Uri.parse("package:${activity.packageName}")
            val opened = startSettings(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, pkg)) ||
                startSettings(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) ||
                startSettings(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).setData(pkg))
            if (opened) systemScreenOpen = true
        }
    }

    /**
     * Open the system "Alarms & reminders" screen for Lantern so scheduled
     * wake-ups can be exact. Falls back to the app's info page when the
     * direct screen is not available.
     */
    @JavascriptInterface
    fun openExactAlarmSettings() {
        activity.runOnUiThread {
            if (systemScreenOpen || activity.isFinishing || activity.isDestroyed) return@runOnUiThread
            if (LanternBackground.canScheduleExactAlarms(activity)) return@runOnUiThread
            val pkg = Uri.parse("package:${activity.packageName}")
            val opened = (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                startSettings(Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, pkg))) ||
                startSettings(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).setData(pkg))
            if (opened) systemScreenOpen = true
        }
    }

    private fun startSettings(intent: Intent): Boolean = try {
        activity.startActivity(intent)
        true
    } catch (_: Exception) {
        // Try the next, more widely available screen.
        false
    }
}
