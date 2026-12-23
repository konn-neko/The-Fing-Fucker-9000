package dev.lantern.agent

/**
 * Kotlin side of the Rust JNI bridge in `crates/lantern-android`.
 *
 * The native library `liblantern_android.so` is built for each Android ABI by
 * `scripts/build-android.sh` and packaged in `jniLibs`. `startAgent` runs the
 * full Lantern agent (HTTP + WebSocket server, embedded web UI, scanner and
 * relay client) inside this app process on a loopback port.
 */
class NativeBridge {
    companion object {
        private var loaded = false
        private var loadError: String? = null

        init {
            try {
                System.loadLibrary("lantern_android")
                loaded = true
            } catch (e: UnsatisfiedLinkError) {
                loadError = e.message ?: "Could not load liblantern_android.so"
            }
        }

        fun isLoaded(): Boolean = loaded

        fun getLoadError(): String? = loadError

        /**
         * Start the embedded agent on 127.0.0.1 and return its port.
         * Returns a negative number on error; call [lastError] for the reason.
         * Safe to call again: an already running agent returns the same port.
         */
        @JvmStatic
        external fun startAgent(filesDir: String, disableAuth: Boolean): Int

        /** Stop the embedded agent and free its port and runtime. */
        @JvmStatic
        external fun stopAgent()

        /** Last start error, or an empty string. */
        @JvmStatic
        external fun lastError(): String

        /** True while the embedded agent is running. */
        @JvmStatic
        external fun isRunning(): Boolean

        /** True while a scan is queued or running. */
        @JvmStatic
        external fun hasActiveScan(): Boolean

        /** Epoch milliseconds of the next enabled scheduled scan, or 0 when none is pending. */
        @JvmStatic
        external fun nextScheduledRunAt(): Long

        /** Wake the agent's scheduler so a due scheduled scan starts now. */
        @JvmStatic
        external fun wakeScheduler()
    }
}
