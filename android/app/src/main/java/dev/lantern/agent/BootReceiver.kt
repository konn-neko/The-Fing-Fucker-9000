package dev.lantern.agent

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log

/**
 * Starts the optional background service after the phone finishes booting when
 * "Keep running in the background" is on. Android does not deliver this
 * broadcast to an app that the user force-stopped until Lantern is opened again.
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED) return
        if (!LanternBackground.isEnabled(context)) return
        if (!LanternBackground.start(context)) {
            Log.w(TAG, "Could not start the background service after boot")
        }
    }

    private companion object {
        const val TAG = "BootReceiver"
    }
}
