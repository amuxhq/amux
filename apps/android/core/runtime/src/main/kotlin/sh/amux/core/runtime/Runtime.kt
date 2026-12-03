package sh.amux.core.runtime

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.encodeToString
import sh.amux.values.ProfileView
import sh.amux.values.RuntimeAct
import sh.amux.values.RuntimeRequest
import sh.amux.values.StartConfig

/**
 * The shared embedded Rust runtime hosted in this app's process: one
 * installation with one profile per account.
 *
 * Every blocking or stepping call runs on [CoreLoop]'s dedicated core thread;
 * reads are synchronized against [stop] so no read executes after the native
 * handle is torn down; acts suspend until their ticket answer arrives after
 * the step's deltas.
 */
class Runtime private constructor(
    private val handle: Long,
    internal val loop: CoreLoop,
) : AutoCloseable {
    private val lock = ReentrantLock()
    private var running = true

    // Held strongly: a profile nobody references still owns a native handle,
    // and only closing it here, before the runtime stops, releases it.
    private val openedProfiles = LinkedHashSet<Profile>()

    /**
     * Stops the runtime and flushes every profile's store, closing every
     * profile opened from it first. Safe to call more than once.
     */
    fun stop() {
        val toClose: List<Profile> = lock.withLock {
            if (!running) return
            running = false
            val snapshot = openedProfiles.toList()
            openedProfiles.clear()
            snapshot
        }
        for (profile in toClose) {
            profile.close()
        }
        loop.stop()
    }

    override fun close() {
        stop()
    }

    private inline fun <T> withLive(stopped: T, body: (Long) -> T): T = lock.withLock {
        if (running) body(handle) else stopped
    }

    internal fun registerProfile(profile: Profile) {
        lock.withLock {
            if (running) {
                openedProfiles.add(profile)
            }
        }
    }

    internal fun unregisterProfile(profile: Profile) {
        lock.withLock {
            openedProfiles.remove(profile)
        }
    }

    // --- Requests --------------------------------------------------------

    /**
     * Asks the runtime something it answers at once: the case's answer
     * (`RuntimeRequest` says each, `Unit` for most), or why there is none,
     * as once it has stopped.
     */
    inline fun <reified T> request(request: RuntimeRequest): Result<T> =
        Bridge.reply(AmuxJson.json.encodeToString(request), ::requestRaw)

    /**
     * Starts an act on the core thread and suspends until a later step hands
     * over its answer, after what it moved: the case's answer (`RuntimeAct`
     * says each), or why there is none.
     */
    suspend inline fun <reified T> act(act: RuntimeAct): Result<T> =
        actRaw(AmuxJson.json.encodeToString(act)).fold({ Bridge.decodeAnswer(it) }, { Result.failure(it) })

    @PublishedApi
    internal fun requestRaw(json: String): String? =
        withLive(CoreLoop.STOPPED_ANSWER) { live -> NativeBridge.runtimeRequest(live, json) }

    @PublishedApi
    internal suspend fun actRaw(json: String): Result<String> = try {
        Result.success(loop.awaitAct { live -> NativeBridge.runtimeAct(live, json) })
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        Result.failure(RuntimeFailure(t.failureDescription))
    }

    // --- App lifecycle -----------------------------------------------------

    /**
     * Feeds a lifecycle input on the core thread and suspends until the runtime
     * finishes carrying it out (including SQLite WAL checkpoints on [Lifecycle.Suspending]).
     */
    suspend fun feed(input: Lifecycle): Result<Unit> {
        val lifecycleJson = AmuxJson.json.encodeToString(input.wireValue)
        return try {
            loop.runOnCore {
                val live = withLive(0L) { it }
                if (live == 0L) {
                    Result.failure(RuntimeFailure(Bridge.STOPPED_REASON))
                } else {
                    try {
                        NativeBridge.runtimeFeed(live, lifecycleJson)
                        Result.success(Unit)
                    } catch (e: BridgeException) {
                        Result.failure(RuntimeFailure(e.message ?: Bridge.STOPPED_REASON))
                    }
                }
            }
        } catch (c: CancellationException) {
            throw c
        } catch (f: RuntimeFailure) {
            Result.failure(f)
        } catch (t: Throwable) {
            Result.failure(RuntimeFailure(t.message ?: Bridge.STOPPED_REASON))
        }
    }

    // --- Profiles ----------------------------------------------------------

    /**
     * Opens [profileId]'s fleet on the core thread without holding the
     * caller's thread, registering [onEvent] before any later step so no
     * delta is missed. A caller cancelled meanwhile has the profile closed.
     */
    @Throws(RuntimeFailure::class)
    suspend fun openProfile(profileId: String, onEvent: (FleetEvent) -> Unit): Profile {
        return try {
            loop.runOnCore(dispose = Profile::close) {
                val live = withLive(0L) { it }
                if (live == 0L) {
                    throw RuntimeFailure(Bridge.STOPPED_REASON)
                }
                val profileHandle = try {
                    NativeBridge.profileOpen(live, profileId)
                } catch (e: BridgeException) {
                    throw RuntimeFailure(e.message ?: "the profile did not open")
                }
                if (profileHandle == 0L) {
                    throw RuntimeFailure("the profile did not open")
                }
                val opened = Profile(
                    id = profileId,
                    handle = profileHandle,
                    runtime = this,
                    loop = loop,
                )
                registerProfile(opened)
                loop.watchFleet(opened.fleetId, onEvent)
                opened
            }
        } catch (c: CancellationException) {
            throw c
        } catch (f: RuntimeFailure) {
            throw f
        } catch (t: Throwable) {
            throw RuntimeFailure(t.message ?: "the profile did not open")
        }
    }

    companion object {
        /**
         * Starts the embedded runtime on [CoreLoop]'s core thread. Blocks until
         * every profile's store is open and the initial step has run.
         *
         * [onStopped] hears, on [dispatch], why the runtime stopped when it
         * stops by itself rather than through [stop].
         */
        @Throws(RuntimeFailure::class)
        fun start(
            config: StartConfig,
            dispatch: (() -> Unit) -> Unit = { it() },
            onProfilesMoved: (List<ProfileView>) -> Unit = {},
            onStopped: (String) -> Unit = {},
        ): Runtime = start(
            config = config,
            loop = CoreLoop(
                dispatch = dispatch,
                onProfilesMoved = onProfilesMoved,
                onStopped = onStopped,
            ),
        )

        /** Starts a runtime on [loop], which tests build over a scripted bridge. */
        @Throws(RuntimeFailure::class)
        internal fun start(config: StartConfig, loop: CoreLoop): Runtime {
            return try {
                val handle = loop.start(config)
                if (handle == 0L) {
                    loop.stop()
                    throw RuntimeFailure("the runtime did not start")
                }
                Runtime(handle = handle, loop = loop)
            } catch (f: RuntimeFailure) {
                loop.stop()
                throw f
            } catch (e: BridgeException) {
                loop.stop()
                throw RuntimeFailure(e.message ?: "the runtime did not start")
            } catch (t: Throwable) {
                loop.stop()
                throw RuntimeFailure(t.message ?: "the runtime did not start")
            }
        }
    }
}
