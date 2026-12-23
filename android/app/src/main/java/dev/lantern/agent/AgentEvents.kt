package dev.lantern.agent

/**
 * Receives activity callbacks from the embedded Rust agent (JNI).
 *
 * The Rust side calls [onAgentActivityChanged] from its own threads whenever a
 * scan or a schedule changes. The background service uses this to hold the
 * CPU-awake lock only while a scan runs and to set an alarm for the next
 * scheduled scan.
 */
object AgentEvents {
    /** Set by [LanternBackground] while the foreground service is running. */
    @Volatile var listener: (() -> Unit)? = null

    /** Called from Rust on any thread. Keep it non-blocking. */
    @JvmStatic
    fun onAgentActivityChanged() {
        listener?.invoke()
    }
}
