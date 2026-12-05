package sh.amux.core.runtime

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.encodeToString
import sh.amux.values.AgentKey
import sh.amux.values.ProfileAct
import sh.amux.values.ProfileRequest
import sh.amux.values.ReportSent

/**
 * One open profile's fleet and chats on [Runtime].
 *
 * Close all chats opened from this profile before closing it, and close this
 * profile before stopping [runtime].
 */
class Profile internal constructor(
    val id: String,
    private val handle: Long,
    val runtime: Runtime,
    private val loop: CoreLoop,
) : ReportSubmitting, AutoCloseable {
    val fleetId: Long = NativeBridge.profileFleetId(handle)

    private val lock = ReentrantLock()
    private var open = true

    override fun close() {
        val wasOpen = lock.withLock {
            if (!open) return
            open = false
            NativeBridge.profileClose(handle)
            true
        }
        if (wasOpen) {
            loop.unwatchFleet(fleetId)
            runtime.unregisterProfile(this)
        }
    }

    private inline fun <T> withOpen(closed: T, body: (Long) -> T): T = lock.withLock {
        if (open) body(handle) else closed
    }

    // --- Requests ----------------------------------------------------------

    /**
     * Asks the profile or its fleet something it answers at once: the
     * case's answer (`ProfileRequest` says each, `Unit` for most), or why
     * there is none, as once the profile has closed.
     */
    inline fun <reified T> request(request: ProfileRequest): Result<T> =
        Bridge.reply(AmuxJson.json.encodeToString(request), ::requestRaw)

    /**
     * Starts an act on the core thread and suspends until a later step hands
     * over its answer, after what it moved in the fleet: the case's answer
     * (`ProfileAct` says each), or why there is none.
     */
    suspend inline fun <reified T> act(act: ProfileAct): Result<T> =
        actRaw(AmuxJson.json.encodeToString(act)).fold({ Bridge.decodeAnswer(it) }, { Result.failure(it) })

    @PublishedApi
    internal fun requestRaw(json: String): String? =
        withOpen(CoreLoop.STOPPED_ANSWER) { live -> NativeBridge.profileRequest(live, json) }

    @PublishedApi
    internal suspend fun actRaw(json: String): Result<String> = ticketed { live -> NativeBridge.profileAct(live, json) }

    /**
     * Writes a person's report around the dump [upload] names and sends it
     * to the profile's account. A call of its own, not a `ProfileAct`: the
     * frame crosses as bytes, as an attachment's do.
     */
    override suspend fun submitReport(upload: ReportUpload): Result<ReportSent> =
        ticketed { live ->
            NativeBridge.profileSubmitReport(live, upload.path, upload.header, upload.frame)
        }.fold({ Bridge.decodeAnswer(it) }, { Result.failure(it) })

    // --- Chats -------------------------------------------------------------

    /**
     * Opens [agent]'s chat on the core thread without holding the caller's
     * thread. A caller cancelled meanwhile has the chat closed.
     */
    @Throws(RuntimeFailure::class)
    suspend fun openChat(agent: AgentKey): Chat {
        val agentJson = AmuxJson.json.encodeToString(agent)
        return try {
            loop.runOnCore(dispose = Chat::close) {
                // Opening a chat can take a while, and the main thread takes
                // this lock on every fleet delta, so the open runs outside it.
                // A profile closed meanwhile is safe to call: the native side
                // refuses a closed handle, and closes a chat that opened as
                // its profile closed.
                val live = lock.withLock { if (open) handle else 0L }
                if (live == 0L) {
                    throw RuntimeFailure("the chat did not open")
                }
                val chatHandle = NativeBridge.sessionOpen(live, agentJson)
                if (chatHandle == 0L) {
                    throw RuntimeFailure("the chat did not open")
                }
                val chat = Chat(handle = chatHandle, loop = loop)
                chat.prefetchOpening()
                chat
            }
        } catch (c: CancellationException) {
            throw c
        } catch (f: RuntimeFailure) {
            throw f
        } catch (t: Throwable) {
            throw RuntimeFailure(t.message ?: "the chat did not open")
        }
    }

    // --- Internal act helpers ----------------------------------------------

    private suspend fun ticketed(start: (Long) -> Long): Result<String> = try {
        Result.success(loop.awaitAct { withOpen(0L, start) })
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        Result.failure(RuntimeFailure(t.failureDescription))
    }
}
