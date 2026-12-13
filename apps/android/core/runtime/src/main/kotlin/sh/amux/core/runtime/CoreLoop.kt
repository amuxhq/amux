package sh.amux.core.runtime

import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.logging.Level
import java.util.logging.Logger
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.channels.SendChannel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.suspendCancellableCoroutine
import sh.amux.bridge.AmuxRuntime
import sh.amux.bridge.runtimeStart as uniffiRuntimeStart
import sh.amux.appvalues.ActResult
import sh.amux.appvalues.ChatDelta
import sh.amux.appvalues.FleetDelta
import sh.amux.appvalues.OnboardingState
import sh.amux.appvalues.PairProgress
import sh.amux.appvalues.ProfileView
import sh.amux.appvalues.SignInOfferView
import sh.amux.appvalues.StartConfig
import sh.amux.appvalues.Stepped
import sh.amux.uiview.FilesDelta
import sh.amux.uiview.PairEnd

/** What moved in an open profile during a runtime step. */
sealed interface FleetEvent {
    data class Fleet(val delta: FleetDelta) : FleetEvent
    data class Chat(val delta: ChatDelta) : FleetEvent
    data class SignInOffers(val offers: List<SignInOfferView>) : FleetEvent
    data class Onboarding(val state: OnboardingState) : FleetEvent
}

/** Internal bridge seam allowing unit tests to exercise watcher failures deterministically. */
internal interface CoreLoopBridge {
    fun runtimeStart(config: StartConfig): Any
    fun runtimeStop(handle: Any)
    fun runtimeWaitWake(handle: Any, timeoutMs: Int): Int
    fun runtimeInterruptWake(handle: Any)
    fun runtimeStep(handle: Any): Stepped?
}

private object NativeCoreLoopBridge : CoreLoopBridge {
    override fun runtimeStart(config: StartConfig): Any = uniffiRuntimeStart(config = config)
    override fun runtimeStop(handle: Any) {
        (handle as AmuxRuntime).stop()
    }
    override fun runtimeWaitWake(handle: Any, timeoutMs: Int): Int =
        (handle as AmuxRuntime).waitWake(timeoutMs = timeoutMs)
    override fun runtimeInterruptWake(handle: Any) {
        (handle as AmuxRuntime).interruptWake()
    }
    override fun runtimeStep(handle: Any): Stepped? =
        (handle as AmuxRuntime).step()
}

/**
 * Owns the dedicated core executor and wake-fd watcher thread for one
 * UniFFI [AmuxRuntime] instance.
 *
 * Every blocking or stepping bridge call (`runtimeStart`, `runtimeStop`,
 * `openProfile`, `openChat`, `feed`, `step`) runs on the single core thread.
 * A dedicated wake thread blocks in `waitWake` and submits `step()` onto the
 * core executor whenever the wake descriptor becomes readable, waiting for
 * each step to drain the descriptor before polling again. Stepped UI deltas
 * and typed [ActResult] answers are delivered together in one ordered
 * [dispatch] call so continuations awaiting an act always observe the
 * post-delta UI state.
 */
class CoreLoop internal constructor(
    private val dispatch: (() -> Unit) -> Unit = { it() },
    private val onProfilesMoved: (List<ProfileView>) -> Unit = {},
    private val onError: (Throwable) -> Unit = ::logWatcherError,
    private val onStopped: (String) -> Unit = {},
    private val bridge: CoreLoopBridge,
) : AutoCloseable {
    /**
     * [onStopped] hears, through [dispatch], that the runtime stopped by
     * itself (the bridge failed or the runtime went away), never a [stop]
     * asked for here.
     */
    constructor(
        dispatch: (() -> Unit) -> Unit = { it() },
        onProfilesMoved: (List<ProfileView>) -> Unit = {},
        onError: (Throwable) -> Unit = ::logWatcherError,
        onStopped: (String) -> Unit = {},
    ) : this(
        dispatch = dispatch,
        onProfilesMoved = onProfilesMoved,
        onError = onError,
        onStopped = onStopped,
        bridge = NativeCoreLoopBridge,
    )

    private val coreThreadRef = ThreadLocal.withInitial { false }
    private val executor = Executors.newSingleThreadExecutor { runnable ->
        Thread(
            {
                coreThreadRef.set(true)
                runnable.run()
            },
            "amux-core",
        ).apply { isDaemon = true }
    }

    private val stopping = AtomicBoolean(false)
    private val released = AtomicBoolean(false)
    private val fleetListeners = ConcurrentHashMap<ULong, (FleetEvent) -> Unit>()
    private val filesListeners = ConcurrentHashMap<ULong, (FilesDelta) -> Unit>()
    private val waitingTickets = ConcurrentHashMap<ULong, CompletableFuture<ActResult>>()
    private val pairings = ConcurrentHashMap<ULong, SendChannel<PairProgress>>()

    @Volatile
    private var runtimeHandle: Any? = null

    @Volatile
    private var watcherThread: Thread? = null

    internal val handle: Any?
        get() = runtimeHandle

    internal val liveRuntime: AmuxRuntime?
        get() = runtimeHandle as? AmuxRuntime

    internal val isExecutorShutdown: Boolean
        get() = executor.isShutdown

    internal fun awaitWatcherExit(timeoutMs: Long = WATCHER_JOIN_MS) {
        watcherThread?.join(timeoutMs)
    }

    /**
     * Starts the embedded runtime on the core thread, launches the wake-fd
     * watcher, and performs the initial step so the initial profile list is
     * delivered immediately.
     */
    fun start(config: StartConfig): Any {
        return blocking {
            check(runtimeHandle == null) { "CoreLoop has already been started" }
            val started = bridge.runtimeStart(config)
            runtimeHandle = started
            startWatcher(started)
            stepOnCore()
            started
        }
    }

    /**
     * Runs [block] on the single core thread and waits for its result.
     * Re-entrant when already executing on the core thread.
     */
    fun <T> blocking(block: () -> T): T {
        if (coreThreadRef.get() == true) {
            return block()
        }
        return try {
            executor.submit(block).get()
        } catch (e: ExecutionException) {
            throw e.cause ?: e
        }
    }

    /**
     * Runs [block] on the single core thread without blocking the caller's thread.
     *
     * A caller cancelled while [block] runs never sees its value, so a value
     * that owns a native handle passes [dispose] to close it then.
     */
    suspend fun <T> runOnCore(dispose: ((T) -> Unit)? = null, block: () -> T): T {
        if (coreThreadRef.get() == true) {
            return block()
        }
        return suspendCancellableCoroutine { cont ->
            try {
                executor.execute {
                    val value = try {
                        block()
                    } catch (t: Throwable) {
                        if (cont.isActive) cont.resumeWithException(t)
                        return@execute
                    }
                    if (dispose == null) {
                        if (cont.isActive) cont.resume(value)
                    } else {
                        cont.resume(value) { _, dropped, _ -> dispose(dropped) }
                    }
                }
            } catch (e: RejectedExecutionException) {
                if (cont.isActive) cont.resumeWithException(RuntimeFailure(Bridge.STOPPED_REASON))
            }
        }
    }

    /**
     * Starts an asynchronous bridge act on the core thread and suspends until
     * its typed [ActResult] is delivered after the step's deltas.
     */
    suspend fun awaitAct(start: (Any) -> ULong): ActResult {
        val future = submitAct(start)
        return suspendCancellableCoroutine { cont ->
            future.whenComplete { value, error ->
                if (!cont.isActive) return@whenComplete
                if (error != null) {
                    val cause = (error as? java.util.concurrent.CompletionException)?.cause ?: error
                    cont.resumeWithException(cause)
                } else {
                    cont.resume(value ?: STOPPED_RESULT)
                }
            }
        }
    }

    fun isRunning(): Boolean = runtimeHandle != null && !stopping.get()

    /**
     * Starts an asynchronous bridge act on the core thread and returns a
     * future that resolves to the [ActResult] once delivered by a step.
     */
    fun submitAct(start: (Any) -> ULong): CompletableFuture<ActResult> {
        val future = CompletableFuture<ActResult>()
        if (stopping.get()) {
            future.complete(STOPPED_RESULT)
            return future
        }
        try {
            executor.execute {
                val live = runtimeHandle
                if (live == null || stopping.get()) {
                    future.complete(STOPPED_RESULT)
                    return@execute
                }
                val ticket = try {
                    start(live)
                } catch (t: Throwable) {
                    future.completeExceptionally(t)
                    return@execute
                }
                if (ticket == 0UL) {
                    future.complete(STOPPED_RESULT)
                    return@execute
                }
                waitingTickets[ticket] = future
                if (stopping.get()) {
                    waitingTickets.remove(ticket)?.complete(STOPPED_RESULT)
                }
            }
        } catch (_: RejectedExecutionException) {
            future.complete(STOPPED_RESULT)
        }
        return future
    }

    /**
     * Starts a pairing on the core thread and hears where it stands until it
     * is over. Leaving the flow early withdraws it through [stop].
     */
    fun followPairing(start: () -> ULong, stop: (ULong) -> Unit): Flow<PairProgress> = callbackFlow {
        val ticket = try {
            runOnCore(dispose = { begun -> if (begun != 0UL) stop(begun) }) {
                if (runtimeHandle == null || stopping.get()) {
                    0UL
                } else {
                    start().also { if (it != 0UL) pairings[it] = channel }
                }
            }
        } catch (_: RuntimeFailure) {
            0UL
        }
        if (ticket == 0UL) {
            send(PairProgress.Ended(PairEnd.Failed(Bridge.STOPPED_REASON)))
            return@callbackFlow
        }
        awaitClose {
            pairings.remove(ticket)
            stop(ticket)
        }
    }

    fun watchFleet(fleetId: ULong, listener: (FleetEvent) -> Unit) {
        fleetListeners[fleetId] = listener
    }

    fun unwatchFleet(fleetId: ULong) {
        fleetListeners.remove(fleetId)
    }

    /** Has [listener] hear what moves in the look through files numbered [id]. */
    fun watchFiles(id: ULong, listener: (FilesDelta) -> Unit) {
        filesListeners[id] = listener
    }

    fun unwatchFiles(id: ULong) {
        filesListeners.remove(id)
    }

    /**
     * Stops the wake watcher, stops the native runtime on the core thread,
     * resolves any pending act tickets as stopped, and shuts down the core
     * executor. Safe to call more than once and safe to invoke from a core
     * callback without self-deadlocking on the watcher thread.
     */
    fun stop() {
        val firstStopper = stopping.compareAndSet(false, true)
        val live = runtimeHandle
        if (firstStopper && live != null) {
            runCatching { bridge.runtimeInterruptWake(live) }
        }
        val watcher = watcherThread
        val onCoreThread = coreThreadRef.get() == true
        if (!onCoreThread && watcher != null && watcher !== Thread.currentThread()) {
            try {
                watcher.join(WATCHER_JOIN_MS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        watcherThread = null
        releaseResources()
    }

    override fun close() {
        stop()
    }

    private fun releaseResources() {
        if (!released.compareAndSet(false, true)) {
            return
        }
        try {
            blocking {
                val handleToStop = runtimeHandle
                runtimeHandle = null
                if (handleToStop != null) {
                    bridge.runtimeStop(handleToStop)
                }
                failPendingTickets()
            }
        } catch (t: Throwable) {
            if (t !is RejectedExecutionException) {
                reportError(t)
            }
            val handleToStop = runtimeHandle
            runtimeHandle = null
            if (handleToStop != null) {
                runCatching { bridge.runtimeStop(handleToStop) }
            }
        } finally {
            fleetListeners.clear()
            filesListeners.clear()
            failPendingTickets()
            executor.shutdown()
        }
    }

    private fun startWatcher(handle: Any) {
        val thread = Thread(
            {
                var cause: Throwable? = null
                try {
                    while (!stopping.get()) {
                        val ready = bridge.runtimeWaitWake(handle, -1)
                        if (ready < 0 || stopping.get()) {
                            break
                        }
                        if (ready > 0) {
                            try {
                                executor.submit { stepOnCore() }.get()
                            } catch (e: ExecutionException) {
                                throw e.cause ?: e
                            }
                        }
                    }
                } catch (t: Throwable) {
                    if (t is InterruptedException) {
                        Thread.currentThread().interrupt()
                    }
                    if (!stopping.get()) {
                        cause = t
                        reportError(t)
                    }
                } finally {
                    if (stopping.compareAndSet(false, true)) {
                        releaseResources()
                        val reason = cause?.failureDescription ?: Bridge.STOPPED_REASON
                        dispatch { onStopped(reason) }
                    }
                    watcherThread = null
                }
            },
            "amux-wake",
        ).apply { isDaemon = true }
        watcherThread = thread
        thread.start()
    }

    private fun reportError(error: Throwable) {
        try {
            onError(error)
        } catch (_: Throwable) {
            // Never allow an error observer to break watcher cleanup.
        }
    }

    /** Steps the runtime once and hands what moved to [dispatch]. */
    private fun stepOnCore() {
        val live = runtimeHandle ?: return
        val stepped = bridge.runtimeStep(live) ?: return

        val hasWork = stepped.answers.isNotEmpty() ||
            stepped.profiles != null ||
            stepped.fleets.isNotEmpty() ||
            stepped.chats.isNotEmpty() ||
            stepped.files.isNotEmpty() ||
            stepped.signInOffers.isNotEmpty() ||
            stepped.onboarding.isNotEmpty() ||
            stepped.pairing.isNotEmpty()

        if (hasWork) {
            dispatch {
                try {
                    for (moved in stepped.fleets) {
                        fleetListeners[moved.fleet]?.invoke(FleetEvent.Fleet(moved.delta))
                    }
                    for (moved in stepped.chats) {
                        fleetListeners[moved.fleet]?.invoke(FleetEvent.Chat(moved.delta))
                    }
                    for (moved in stepped.files) {
                        filesListeners[moved.files]?.invoke(moved.delta)
                    }
                    for (moved in stepped.signInOffers) {
                        fleetListeners[moved.fleet]?.invoke(FleetEvent.SignInOffers(moved.offers))
                    }
                    for (moved in stepped.onboarding) {
                        fleetListeners[moved.fleet]?.invoke(FleetEvent.Onboarding(moved.onboarding))
                    }
                    for (moved in stepped.pairing) {
                        val following = pairings[moved.ticket] ?: continue
                        following.trySend(moved.progress)
                        if (moved.progress is PairProgress.Paired || moved.progress is PairProgress.Ended) {
                            following.close()
                        }
                    }
                    stepped.profiles?.let(onProfilesMoved)
                } catch (t: Throwable) {
                    reportError(t)
                }
                for (answer in stepped.answers) {
                    waitingTickets.remove(answer.ticket)?.complete(answer.result)
                }
            }
        }
    }

    private fun failPendingTickets() {
        val iterator = waitingTickets.entries.iterator()
        while (iterator.hasNext()) {
            val entry = iterator.next()
            iterator.remove()
            entry.value.complete(STOPPED_RESULT)
        }
        for (ticket in pairings.keys) {
            pairings.remove(ticket)?.close()
        }
    }

    companion object {
        val STOPPED_RESULT: ActResult = ActResult.Err(Bridge.STOPPED_REASON)
        private const val WATCHER_JOIN_MS: Long = 5_000L
    }
}

internal val runtimeLog: Logger = Logger.getLogger("sh.amux.core.runtime")

/** Where the bridge's own failures go: logcat on Android, standard error on the JVM. */
internal fun logWatcherError(error: Throwable) {
    runtimeLog.log(Level.WARNING, "core loop: ${error.message ?: error}", error)
}
