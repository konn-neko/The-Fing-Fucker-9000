package dev.lantern.agent

import android.annotation.SuppressLint
import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log

/**
 * Owns the optional background-running state shared by [MainActivity] and
 * [LanternService]. The embedded Rust agent runs while either the UI is open
 * or the foreground service is active. State changes happen on the main thread.
 */
object LanternBackground {
    const val ACTION_STOP = "dev.lantern.agent.action.STOP_BACKGROUND"
    const val ACTION_WAKE = "dev.lantern.agent.action.WAKE_FOR_SCHEDULE"
    const val NOTIFICATION_ID = 4201
    internal const val CHANNEL_ID = "lantern_background"

    private const val PREFS = "lantern_prefs"
    private const val KEY_BACKGROUND = "background_enabled"
    private const val ALARM_REQUEST_CODE = 4202
    private const val WAKE_LOCK_TAG = "Lantern:scan"
    private const val STARTUP_RECHECK_MS = 1_000L
    private const val STARTUP_GRACE_MS = 15_000L
    private const val DUE_RECHECK_MS = 2_500L
    private const val RETRY_WAKE_MS = 5_000L

    @Volatile private var activityAlive = false
    @Volatile private var serviceRunning = false

    /** Called on the main thread when the service starts or stops. */
    @Volatile var onStateChanged: (() -> Unit)? = null

    // Wake lock and alarm state. Only touched on the main thread.
    private val mainHandler = Handler(Looper.getMainLooper())
    private var appContext: Context? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var startedAtMs = 0L
    private var waitingForScanStart = false
    private val startupCheck = Runnable { refreshWakeState() }
    private val dueCheck = Runnable { onDueRecheck() }

    val isRunning: Boolean get() = serviceRunning

    fun isEnabled(context: Context): Boolean =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(KEY_BACKGROUND, false)

    /** Save the switch choice. The service also calls this when its Turn off action is tapped. */
    fun setEnabled(context: Context, enabled: Boolean) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_BACKGROUND, enabled)
            .apply()
    }

    /**
     * Apply the switch choice from the UI (main thread): save it, ask for
     * notification permission, start or stop the service, and refresh the UI.
     * If Android refuses the start, the switch goes back to off.
     */
    fun applyChoice(activity: MainActivity, enabled: Boolean) {
        if (activity.isFinishing || activity.isDestroyed) return
        setEnabled(activity, enabled)
        if (enabled) {
            activity.requestNotificationPermissionIfNeeded()
            if (!start(activity)) setEnabled(activity, false)
        } else {
            stop(activity)
        }
        activity.notifyBackgroundState()
    }

    /** Start (or keep) the foreground service. Returns false if Android refuses the start. */
    fun start(context: Context): Boolean {
        return try {
            context.startForegroundService(Intent(context, LanternService::class.java))
            true
        } catch (_: Exception) {
            // Android 12+ can refuse a foreground service start while the app is hidden.
            false
        }
    }

    /** Stop the foreground service. The agent keeps running while the UI is open. */
    fun stop(context: Context) {
        context.stopService(Intent(context, LanternService::class.java))
    }

    /**
     * Call when the UI resumes. Starts the service after a cold start, or posts
     * its notification again when notifications are allowed but it is not showing
     * (for example right after the permission grant or a dismissal).
     */
    fun sync(context: Context) {
        if (!isEnabled(context)) return
        if (serviceRunning && (!notificationsAllowed(context) || notificationVisible(context))) return
        start(context)
    }

    fun activityCreated() {
        activityAlive = true
    }

    fun activityDestroyed() {
        activityAlive = false
        releaseAgentIfUnused()
    }

    /**
     * Call when the foreground service starts, including when an alarm wakes it.
     * Holds the CPU briefly so the agent can report its state; [refreshWakeState]
     * releases the lock again when no scan is running.
     */
    fun serviceStarted(context: Context) {
        appContext = context.applicationContext
        val changed = !serviceRunning
        serviceRunning = true
        startedAtMs = SystemClock.elapsedRealtime()
        AgentEvents.listener = { mainHandler.post { refreshWakeState() } }
        acquireWakeLock()
        if (changed) onStateChanged?.invoke()
    }

    fun serviceStopped() {
        val wasRunning = serviceRunning
        serviceRunning = false
        mainHandler.removeCallbacks(startupCheck)
        mainHandler.removeCallbacks(dueCheck)
        waitingForScanStart = false
        AgentEvents.listener = null
        releaseWakeLock()
        appContext?.let { cancelAlarm(it) }
        releaseAgentIfUnused()
        if (wasRunning) onStateChanged?.invoke()
    }

    /** Re-check the agent's scan and schedule state on the main thread. */
    fun postRefresh() {
        mainHandler.post { refreshWakeState() }
    }

    /**
     * Call on the main thread when the scheduled-scan alarm fires. Holds the CPU
     * awake and wakes the agent's scheduler so the due scan can start.
     */
    fun onScheduledWake() {
        acquireWakeLock()
        waitingForScanStart = false
        refreshWakeState()
    }

    /**
     * Hold the partial wake lock only while a scan is queued or running. When
     * idle, release it and set one alarm for the next scheduled scan so the
     * phone can sleep between scans.
     */
    private fun refreshWakeState() {
        mainHandler.removeCallbacks(startupCheck)
        val context = appContext ?: return
        if (!serviceRunning) {
            waitingForScanStart = false
            releaseWakeLock()
            cancelAlarm(context)
            return
        }
        if (!NativeBridge.isLoaded() || !NativeBridge.isRunning()) {
            // The agent is still starting. Keep the CPU awake briefly, then give
            // up instead of holding the lock forever if it never starts.
            if (SystemClock.elapsedRealtime() - startedAtMs < STARTUP_GRACE_MS) {
                acquireWakeLock()
                mainHandler.postDelayed(startupCheck, STARTUP_RECHECK_MS)
            } else {
                mainHandler.removeCallbacks(dueCheck)
                waitingForScanStart = false
                releaseWakeLock()
            }
            return
        }
        val active = NativeBridge.hasActiveScan()
        val next = NativeBridge.nextScheduledRunAt()
        val now = System.currentTimeMillis()
        if (active) {
            waitingForScanStart = false
            mainHandler.removeCallbacks(dueCheck)
            acquireWakeLock()
            if (next > now) scheduleAlarm(context, next) else cancelAlarm(context)
            return
        }
        if (next > 0 && next <= now) {
            // A scheduled scan is due: hold the CPU awake, wake the scheduler and
            // give it a moment to queue the scan. A scan that starts, or a schedule
            // change, sends its own refresh; dueCheck handles a silent failure.
            acquireWakeLock()
            if (!waitingForScanStart) {
                waitingForScanStart = true
                mainHandler.removeCallbacks(dueCheck)
                NativeBridge.wakeScheduler()
                mainHandler.postDelayed(dueCheck, DUE_RECHECK_MS)
            }
            return
        }
        waitingForScanStart = false
        mainHandler.removeCallbacks(dueCheck)
        releaseWakeLock()
        if (next > now) scheduleAlarm(context, next) else cancelAlarm(context)
    }

    /** Runs when a due scan did not start after the scheduler was woken. */
    private fun onDueRecheck() {
        val context = appContext ?: return
        if (!serviceRunning || !NativeBridge.isLoaded() || !NativeBridge.isRunning()) return
        val active = NativeBridge.hasActiveScan()
        val next = NativeBridge.nextScheduledRunAt()
        val now = System.currentTimeMillis()
        waitingForScanStart = false
        if (!active && next > 0 && next <= now) {
            // Still due: release the lock and try again from a short alarm so the
            // CPU is not kept awake while idle.
            scheduleAlarm(context, now + RETRY_WAKE_MS)
            releaseWakeLock()
            return
        }
        refreshWakeState()
    }

    @SuppressLint("WakelockTimeout")
    private fun acquireWakeLock() {
        // No timeout: the lock is held only while a scan runs (or for a short
        // startup/recheck window) and is released by [refreshWakeState].
        val context = appContext ?: return
        val lock = wakeLock ?: context.getSystemService(PowerManager::class.java)
            ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, WAKE_LOCK_TAG)
            ?.apply { setReferenceCounted(false) }
            ?.also { wakeLock = it }
            ?: return
        if (!lock.isHeld) lock.acquire()
    }

    private fun releaseWakeLock() {
        wakeLock?.let { if (it.isHeld) it.release() }
    }

    private fun alarmIntent(context: Context): PendingIntent {
        val intent = Intent(context, LanternService::class.java).setAction(ACTION_WAKE)
        return PendingIntent.getService(
            context,
            ALARM_REQUEST_CODE,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
    }

    /** True when Android lets Lantern set exact wake-up alarms. Always true before Android 12. */
    fun canScheduleExactAlarms(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        val manager = context.getSystemService(AlarmManager::class.java) ?: return false
        return manager.canScheduleExactAlarms()
    }

    /** Set one wake-up alarm for [atMs]; exact when Android allows it. */
    private fun scheduleAlarm(context: Context, atMs: Long) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val pending = alarmIntent(context)
        val exact = canScheduleExactAlarms(context)
        try {
            if (exact) {
                manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pending)
            } else {
                manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pending)
            }
        } catch (_: SecurityException) {
            // Exact-alarm access can be revoked at any time; fall back safely.
            manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pending)
        }
    }

    /** Cancel the scheduled-scan alarm, if one is set. */
    fun cancelWakeAlarm(context: Context) {
        cancelAlarm(context.applicationContext)
    }

    private fun cancelAlarm(context: Context) {
        context.getSystemService(AlarmManager::class.java)?.cancel(alarmIntent(context))
    }

    /** Stop the embedded agent when neither the UI nor the background service needs it. */
    fun releaseAgentIfUnused() {
        if (activityAlive || serviceRunning) return
        try {
            if (NativeBridge.isLoaded()) NativeBridge.stopAgent()
        } catch (_: Throwable) {
            // Best effort: the process may be going away anyway.
        }
    }

    /** True when Android lets Lantern run without battery optimisation (Doze). */
    fun isBatteryOptimizationExempt(context: Context): Boolean =
        context.getSystemService(PowerManager::class.java)
            ?.isIgnoringBatteryOptimizations(context.packageName) == true

    /** True when the app may show notifications and the background channel is not blocked. */
    internal fun notificationsAllowed(context: Context): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return true
        if (!manager.areNotificationsEnabled()) return false
        val channel = manager.getNotificationChannel(CHANNEL_ID) ?: return true
        return channel.importance != NotificationManager.IMPORTANCE_NONE
    }

    private fun notificationVisible(context: Context): Boolean =
        context.getSystemService(NotificationManager::class.java)
            ?.activeNotifications
            ?.any { it.id == NOTIFICATION_ID } == true
}

/**
 * Optional foreground service that keeps the app process (and with it the
 * embedded agent, long scans and scheduled monitoring) alive while the user is
 * in another app or the UI task has been swiped away. It shows an ongoing
 * notification with a "Turn off" action.
 */
class LanternService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == LanternBackground.ACTION_STOP) {
            LanternBackground.setEnabled(this, false)
            LanternBackground.cancelWakeAlarm(this)
            stopSelf()
            return START_NOT_STICKY
        }
        if (!LanternBackground.isEnabled(this)) {
            // A stale alarm or a sticky restart must not revive background mode
            // after the user turned the switch off.
            LanternBackground.cancelWakeAlarm(this)
            stopSelf()
            return START_NOT_STICKY
        }

        // Call startForeground first so the system never waits on agent startup.
        val notification = buildNotification()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(
                LanternBackground.NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            )
        } else {
            startForeground(LanternBackground.NOTIFICATION_ID, notification)
        }
        LanternBackground.serviceStarted(this)
        if (intent?.action == LanternBackground.ACTION_WAKE) {
            LanternBackground.onScheduledWake()
        } else {
            LanternBackground.postRefresh()
        }
        startAgentIfNeeded()
        // Restart if Android stops the service to reclaim memory.
        return START_STICKY
    }

    override fun onDestroy() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        LanternBackground.serviceStopped()
        super.onDestroy()
    }

    private fun startAgentIfNeeded() {
        if (!NativeBridge.isLoaded()) return
        val dir = filesDir.absolutePath
        // Starting the runtime can take a moment, so keep it off the main thread.
        Thread({
            try {
                // Idempotent: returns the existing port when the UI already started the agent.
                NativeBridge.startAgent(dir, false)
            } catch (t: Throwable) {
                Log.e(TAG, "Could not start the embedded agent from the background service", t)
            } finally {
                // The agent reports scan and schedule state now; let the wake logic decide.
                LanternBackground.postRefresh()
            }
        }, "lantern-service-start").start()
    }

    private fun createChannel() {
        val channel = NotificationChannel(
            LanternBackground.CHANNEL_ID,
            getString(R.string.background_channel_name),
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            description = getString(R.string.background_channel_description)
            setShowBadge(false)
        }
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val turnOff = PendingIntent.getService(
            this,
            1,
            Intent(this, LanternService::class.java).setAction(LanternBackground.ACTION_STOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        return Notification.Builder(this, LanternBackground.CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_lantern)
            .setContentTitle(getString(R.string.background_notification_title))
            .setContentText(getString(R.string.background_notification_text))
            .setContentIntent(openApp)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(this, android.R.drawable.ic_menu_close_clear_cancel),
                    getString(R.string.background_notification_stop),
                    turnOff
                ).build()
            )
            .build()
    }

    private companion object {
        const val TAG = "LanternService"
    }
}
