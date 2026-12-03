package sh.amux.core.runtime

/**
 * Low-level JNI declarations backed by `crates/app-jni` (`libamux_app`).
 *
 * Host JVM tests may pass `-Damux.jni.lib=path/to/libamux_app.so` (or `.dylib`)
 * so the real Rust library loads without Android packaging; on Android,
 * `System.loadLibrary("amux_app")` loads the bundled ABI library. The path may
 * be relative to the working directory, as the build gives it.
 */
object NativeBridge {
    init {
        val explicit = System.getProperty("amux.jni.lib")?.takeIf { it.isNotBlank() }
        if (explicit != null) {
            System.load(java.io.File(explicit).absolutePath)
        } else {
            System.loadLibrary("amux_app")
        }
    }

    // --- the library and requests that need no handle ----------------------

    @JvmStatic external fun version(): String

    /**
     * Asks something that needs no handle: a `StatelessRequest` as JSON,
     * answered at once as `{"Ok": answer}` or `{"Err": reason}`.
     */
    @JvmStatic external fun request(requestJson: String): String?

    // --- runtime lifecycle & stepping --------------------------------------

    @JvmStatic external fun runtimeStart(configJson: String): Long

    @JvmStatic external fun runtimeStop(handle: Long)

    /**
     * Waits on the runtime's wake descriptor via POSIX `poll`.
     * Returns `1` when readable, `0` on timeout/EINTR, or `-1` once the
     * runtime is stopping ([runtimeInterruptWake]) or stopped.
     */
    @JvmStatic external fun runtimeWaitWake(handle: Long, timeoutMs: Int): Int

    /**
     * Marks the runtime as stopping: a thread in [runtimeWaitWake] returns
     * `-1`, and so does every wait after, whatever a step reads meanwhile.
     */
    @JvmStatic external fun runtimeInterruptWake(handle: Long)

    @JvmStatic external fun runtimeStep(handle: Long): String?

    @JvmStatic external fun runtimeFeed(handle: Long, lifecycleJson: String)

    // --- requests on the runtime ------------------------------------------

    /**
     * A `RuntimeRequest` as JSON, answered at once as `{"Ok": answer}` or
     * `{"Err": reason}`.
     */
    @JvmStatic external fun runtimeRequest(handle: Long, requestJson: String): String?

    /**
     * Starts a `RuntimeAct` given as JSON; its answer arrives in a later step
     * under the ticket returned. Ticket `0` means the runtime has stopped.
     */
    @JvmStatic external fun runtimeAct(handle: Long, actJson: String): Long

    // --- profiles & fleet --------------------------------------------------

    @JvmStatic external fun profileOpen(runtimeHandle: Long, profileId: String): Long

    @JvmStatic external fun profileClose(handle: Long)

    @JvmStatic external fun profileFleetId(handle: Long): Long

    /**
     * A `ProfileRequest` as JSON, answered at once as `{"Ok": answer}` or
     * `{"Err": reason}`.
     */
    @JvmStatic external fun profileRequest(handle: Long, requestJson: String): String?

    /**
     * Starts a `ProfileAct` given as JSON; its answer arrives in a later step
     * under the ticket returned. Ticket `0` means the profile has closed.
     */
    @JvmStatic external fun profileAct(handle: Long, actJson: String): Long

    /** Writes and sends a person's report; the frame crosses as bytes, so it is not a `ProfileAct`. */
    @JvmStatic external fun profileSubmitReport(
        handle: Long,
        dumpPath: String,
        header: ByteArray,
        frame: ByteArray,
    ): Long

    // --- sessions / chats --------------------------------------------------

    @JvmStatic external fun sessionOpen(profileHandle: Long, agentJson: String): Long

    @JvmStatic external fun sessionId(handle: Long): Long

    @JvmStatic external fun sessionClose(handle: Long)

    /**
     * A `ChatRequest` as JSON, answered at once as `{"Ok": answer}` or
     * `{"Err": reason}`.
     */
    @JvmStatic external fun sessionRequest(handle: Long, requestJson: String): String?

    /**
     * Starts a `ChatAct` given as JSON; its answer arrives in a later step
     * under the ticket returned. Ticket `0` means the chat has closed.
     */
    @JvmStatic external fun sessionAct(handle: Long, actJson: String): Long

    /** Stores an attachment's bytes; they cross as bytes, so it is not a `ChatAct`. */
    @JvmStatic external fun sessionPutBlob(
        handle: Long,
        bytes: ByteArray,
        name: String,
        mime: String,
    ): Long

    /** An attachment's bytes once fetched; they cross as bytes, so it is not a `ChatRequest`. */
    @JvmStatic external fun sessionBlob(handle: Long, hashJson: String): ByteArray?
}
