package sh.amux.core.runtime

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CancellationException
import sh.amux.bridge.AmuxRuntime
import sh.amux.appvalues.ActResult
import sh.amux.appvalues.AskAnswer
import sh.amux.appvalues.Bearer
import sh.amux.wire.ByteKey
import sh.amux.appvalues.Found
import sh.amux.appvalues.MachineSettings
import sh.amux.appvalues.ProfileView
import sh.amux.appvalues.SettingsChange
import sh.amux.appvalues.StartConfig
import sh.amux.appvalues.UsageEvent
import sh.amux.uiview.PairEnd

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
    private val handle: Any,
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

    private inline fun <T> withLive(stopped: T, body: (AmuxRuntime) -> T): T = lock.withLock {
        val live = handle as? AmuxRuntime
        if (running && live != null) body(live) else stopped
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

    // --- Synchronous requests ----------------------------------------------

    fun listSources(profile: String?) {
        withLive(Unit) { it.listSources(profile = profile) }
    }

    fun sourcePolicyListed(profile: String): Boolean =
        withLive(false) { it.sourcePolicyListed(profile = profile) }

    fun discovered(found: List<Found>) {
        withLive(Unit) { it.discovered(found = found) }
    }

    fun setTelemetry(on: Boolean) {
        withLive(Unit) { it.setTelemetry(on = on) }
    }

    fun setAutoReports(on: Boolean) {
        withLive(Unit) { it.setAutoReports(on = on) }
    }

    fun record(event: UsageEvent, profile: String?) {
        withLive(Unit) { it.record(profile = profile, event = event) }
    }

    fun cancelSignIn() {
        withLive(Unit) { it.cancelSignIn() }
    }

    // --- Asynchronous acts -------------------------------------------------

    suspend fun createProfile(): Result<ProfileView> =
        Bridge.expectProfile(awaitAct { it.createProfile() })

    suspend fun deleteProfile(profile: String): Result<Unit> =
        Bridge.expectUnit(awaitAct { it.deleteProfile(profile = profile) })

    suspend fun bind(
        profile: String?,
        cloudUrl: String,
        sessionToken: String,
    ): Result<ProfileView> =
        Bridge.expectProfile(
            awaitAct { it.bind(profile = profile, cloudUrl = cloudUrl, sessionToken = sessionToken) },
        )

    suspend fun signOut(profile: String): Result<ProfileView> =
        Bridge.expectProfile(awaitAct { it.signOut(profile = profile) })

    suspend fun trustingProfiles(hostId: ByteKey): Result<List<String>> =
        Bridge.expectStrings(awaitAct { it.trustingProfiles(hostId = hostId) })

    /**
     * Answers the pairing [token] names. A yes returns once the two are
     * paired, with null, or with why they are not going to be.
     */
    suspend fun answerAsk(profile: String, token: ByteKey, answer: AskAnswer): PairEnd? =
        when (val result = awaitAct { it.answerAsk(profile = profile, token = token, answer = answer) }) {
            is ActResult.PairEnded -> result.v1
            is ActResult.Err -> PairEnd.Failed(result.v1)
            else -> null
        }

    suspend fun accessToken(profile: String): Result<Bearer> =
        Bridge.expectBearer(awaitAct { it.accessToken(profile = profile) })

    suspend fun hostId(profile: String): Result<ByteKey> =
        Bridge.expectBytes(awaitAct { it.hostId(profile = profile) })

    suspend fun wantNotifications(profile: String, key: ByteKey?): Result<Unit> =
        Bridge.expectUnit(awaitAct { it.wantNotifications(profile = profile, key = key) })

    suspend fun refreshEntitlement(profile: String): Result<Unit> =
        Bridge.expectUnit(awaitAct { it.refreshEntitlement(profile = profile) })

    suspend fun settings(): Result<MachineSettings> =
        Bridge.expectSettings(awaitAct { it.settings() })

    suspend fun updateSettings(change: SettingsChange): Result<MachineSettings> =
        Bridge.expectSettings(awaitAct { it.updateSettings(change = change) })

    private suspend fun awaitAct(start: (AmuxRuntime) -> ULong): ActResult = try {
        loop.awaitAct { live ->
            val rt = live as? AmuxRuntime ?: return@awaitAct 0UL
            withLive(0UL) { start(rt) }
        }
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        ActResult.Err(t.failureDescription)
    }

    // --- App lifecycle -----------------------------------------------------

    /**
     * Feeds a lifecycle input on the core thread and suspends until the runtime
     * finishes carrying it out (including SQLite WAL checkpoints on [Lifecycle.SUSPENDING]).
     */
    suspend fun feed(input: Lifecycle): Result<Unit> {
        return try {
            loop.runOnCore {
                val live = lock.withLock { if (running) handle as? AmuxRuntime else null }
                if (live == null) {
                    Result.failure(RuntimeFailure(Bridge.STOPPED_REASON))
                } else {
                    try {
                        live.feed(input = input)
                        Result.success(Unit)
                    } catch (e: BridgeException) {
                        Result.failure(RuntimeFailure(e.detail))
                    }
                }
            }
        } catch (c: CancellationException) {
            throw c
        } catch (f: RuntimeFailure) {
            Result.failure(f)
        } catch (t: Throwable) {
            Result.failure(RuntimeFailure(t.failureDescription))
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
                val live = lock.withLock { if (running) handle as? AmuxRuntime else null }
                    ?: throw RuntimeFailure(Bridge.STOPPED_REASON)
                val profileHandle = try {
                    live.openProfile(profile = profileId)
                } catch (e: BridgeException) {
                    throw RuntimeFailure(e.detail)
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
            throw RuntimeFailure(t.failureDescription)
        }
    }

    companion object {
        /**
         * Starts the embedded runtime on [CoreLoop]'s core thread. Blocks until
         * every profile's store is open and the initial step has run.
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
                Runtime(handle = handle, loop = loop)
            } catch (f: RuntimeFailure) {
                loop.stop()
                throw f
            } catch (e: BridgeException) {
                loop.stop()
                throw RuntimeFailure(e.detail)
            } catch (t: Throwable) {
                loop.stop()
                throw RuntimeFailure(t.failureDescription)
            }
        }
    }
}
