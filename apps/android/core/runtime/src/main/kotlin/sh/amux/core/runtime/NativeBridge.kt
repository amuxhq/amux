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

    @JvmStatic external fun sessionOpening(handle: Long): String?

    @JvmStatic external fun sessionFollow(handle: Long, following: Boolean)

    @JvmStatic external fun sessionKeptDraft(handle: Long): String?

    @JvmStatic external fun sessionAttachmentRefusal(handle: Long, name: String, mime: String, size: Long): String?

    @JvmStatic external fun sessionKeepDraft(handle: Long, draftJson: String)

    @JvmStatic external fun sessionRowsFor(handle: Long, keysJson: String): String?

    @JvmStatic external fun sessionToggleRun(handle: Long, member: String)

    @JvmStatic external fun sessionToggleGroup(handle: Long, member: String)

    @JvmStatic external fun sessionToggleTurn(handle: Long, turn: Long)

    @JvmStatic external fun sessionAct(handle: Long, actJson: String): Long

    @JvmStatic external fun sessionDraftOf(handle: Long, inputIdJson: String): String?

    @JvmStatic external fun sessionDiscard(handle: Long, inputIdJson: String)

    @JvmStatic external fun sessionOpenOverview(handle: Long, comparisonJson: String): Long

    // --- the review page open on a chat -------------------------------------

    /** Opens the agent's review page on the chat; the ticket answers a `ReviewOutcome`. */
    @JvmStatic external fun reviewOpen(handle: Long, baseBranch: String?, refresh: Boolean): Long

    /** Opens a sent review's round by its `SentReviewRef`; the ticket answers a `ReviewPage` or null. */
    @JvmStatic external fun reviewRound(handle: Long, sentJson: String): Long

    /** Fetches file bodies (`[String]` as JSON, or null for every file in `to_fetch`). */
    @JvmStatic external fun reviewFiles(handle: Long, pathsJson: String?): Long

    /** Loads more context for a gap's `ReviewContextAsk`. */
    @JvmStatic external fun reviewContext(handle: Long, askJson: String): Long

    /** Changes the review at the agent's host: `[ReviewChange]`, all or none. */
    @JvmStatic external fun reviewEdit(handle: Long, changesJson: String): Long

    /** Takes a `ReviewChoice`; the next step hands over the page drawn so. */
    @JvmStatic external fun reviewChoose(handle: Long, choiceJson: String)

    /** The open review page as a `ReviewPage`, or JSON null with none open. */
    @JvmStatic external fun reviewPage(handle: Long): String?

    /** The `ReviewAnchor` a selection of the last page's rows comments on, or JSON null. */
    @JvmStatic external fun reviewAnchor(handle: Long, from: Int, to: Int): String?

    /** Closes the review page open on the chat. */
    @JvmStatic external fun reviewClose(handle: Long)

    @JvmStatic external fun sessionPutBlob(
        handle: Long,
        bytes: ByteArray,
        name: String,
        mime: String,
    ): Long

    @JvmStatic external fun sessionBlob(handle: Long, hashJson: String): ByteArray?

    @JvmStatic external fun sessionBlobFailed(handle: Long, hashJson: String): Boolean

    @JvmStatic external fun sessionFetchBlob(handle: Long, hashJson: String)
}
