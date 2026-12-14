package sh.amux.core.runtime

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import sh.amux.bridge.AmuxProfile
import sh.amux.appvalues.ActResult
import sh.amux.appvalues.AgentAct
import sh.amux.uistate.AgentKey
import sh.amux.wire.ByteKey
import sh.amux.wire.Catalogue
import sh.amux.uistate.DeleteWarning
import sh.amux.appvalues.Directories
import sh.amux.uiview.ActivityRange
import sh.amux.uiview.ActivityView
import sh.amux.uiview.FamilyHeader
import sh.amux.uiview.FleetCard
import sh.amux.uiview.PreviewTarget
import sh.amux.appvalues.FleetDelta
import sh.amux.uiview.FleetFilter
import sh.amux.appvalues.NewAgent
import sh.amux.appvalues.OnboardingAnswer
import sh.amux.appvalues.OnboardingState
import sh.amux.appvalues.PairProgress
import sh.amux.appvalues.PairTarget
import sh.amux.appvalues.PreviewProblem
import sh.amux.appvalues.PreviewProxy
import sh.amux.appvalues.ReportSent
import sh.amux.appvalues.Roster
import sh.amux.uiview.ResetRedeemed
import sh.amux.uiview.SettleWarning
import sh.amux.uiview.UsageView
import sh.amux.appvalues.SignInAnswer
import sh.amux.appvalues.SignInOfferOutcome
import sh.amux.appvalues.StartOutcome

/**
 * One open profile's fleet and chats on [Runtime].
 *
 * Close all chats opened from this profile before closing it, and close this
 * profile before stopping [runtime].
 */
class Profile internal constructor(
    val id: String,
    private val handle: AmuxProfile,
    val runtime: Runtime,
    private val loop: CoreLoop,
) : ReportSubmitting, UsageSource, AutoCloseable {
    val fleetId: ULong = handle.fleetId()

    private val lock = ReentrantLock()
    private var open = true

    override fun close() {
        val wasOpen = lock.withLock {
            if (!open) return
            open = false
            handle.shutdown()
            handle.close()
            true
        }
        if (wasOpen) {
            loop.unwatchFleet(fleetId)
            runtime.unregisterProfile(this)
        }
    }

    private inline fun <T> withOpen(closed: T, body: (AmuxProfile) -> T): T = lock.withLock {
        if (open) body(handle) else closed
    }

    // --- Synchronous requests ----------------------------------------------

    fun fleetOpening(): Result<FleetDelta> = asked { it.fleetOpening() }

    /**
     * Starts an agent. Its chat opens on the key this returns at once, its
     * first message drawn as sent, while its host makes it; [startAnswer]
     * hears how that went.
     */
    fun startAgent(agent: NewAgent): Result<AgentKey> = asked { it.startAgent(agent = agent) }

    private inline fun <T> asked(ask: (AmuxProfile) -> T): Result<T> =
        withOpen(Result.failure(RuntimeFailure(Bridge.STOPPED_REASON))) { live ->
            try {
                Result.success(ask(live))
            } catch (e: BridgeException) {
                Result.failure(RuntimeFailure(e.detail))
            } catch (t: Throwable) {
                Result.failure(RuntimeFailure(t.failureDescription))
            }
        }

    fun card(agent: AgentKey): FleetCard? =
        withOpen(null) { it.card(agent = agent) }

    fun family(agent: AgentKey): FamilyHeader? =
        withOpen(null) { it.family(agent = agent) }

    fun settleWarning(agent: AgentKey): SettleWarning? =
        withOpen(null) { it.settleWarning(agent = agent) }

    /** Every provider account the fleet knows, with what is left of it now. */
    override fun usage(): UsageView? =
        withOpen(null) { it.usage() }

    fun filter(filter: FleetFilter) {
        withOpen(Unit) { it.filter(filter = filter) }
    }

    fun setForeground(foreground: Boolean) {
        withOpen(Unit) { it.setForeground(foreground = foreground) }
    }

    /**
     * The chat the person has in front of them, or none: what its agent
     * finishes there is seen, on every device.
     */
    fun setFront(agent: AgentKey?) {
        withOpen(Unit) { it.setFront(agent = agent) }
    }

    fun dialling(hosts: List<ByteKey>) {
        withOpen(Unit) { it.dialling(hosts = hosts) }
    }

    fun watchOnboarding() {
        withOpen(Unit) { it.watchOnboarding() }
    }

    /** Where [agent]'s pages are previewed, when its workspace's device answers tunnels. */
    fun previewTarget(agent: AgentKey): PreviewTarget? =
        withOpen(null) { it.previewTarget(agent = agent) }

    /** Every workspace id the fleet's rows carry; null while the fleet is not known. */
    fun previewWorkspaces(): List<String>? =
        withOpen(null) { it.previewWorkspaces() }

    /** Closes a preview's proxy; the connections it carries end. */
    fun closePreview(preview: ULong) {
        withOpen(Unit) { it.closePreview(preview = preview) }
    }

    /**
     * Whether a suspension cut the preview's open connections since this
     * was last asked; asking clears it.
     */
    fun previewCut(preview: ULong): Boolean =
        withOpen(false) { it.previewCut(preview = preview) }

    /** Why the preview's last connection failed, in words for its page; null once one opened. */
    fun previewProblem(preview: ULong): PreviewProblem? =
        withOpen(null) { it.previewProblem(preview = preview) }

    // --- Asynchronous acts -------------------------------------------------

    suspend fun dump(reason: String): Result<String> =
        Bridge.expectText(ticketed { it.dump(reason = reason) })

    /**
     * Asks a device to pair, and says where it stands until the two are
     * paired or are not going to be. Leaving the flow early withdraws the ask.
     */
    fun pair(target: PairTarget): Flow<PairProgress> = loop.followPairing(
        start = { withOpen(0UL) { it.pair(target = target) } },
        stop = { ticket -> withOpen(Unit) { it.stopPairing(ticket = ticket) } },
    )

    suspend fun offerSignIn(hostId: ByteKey): Result<Unit> =
        Bridge.expectUnit(ticketed { it.offerSignIn(hostId = hostId) })

    suspend fun answerSignInOffer(answer: SignInAnswer): Result<SignInOfferOutcome> =
        Bridge.expectSignInOfferOutcome(ticketed { it.answerSignInOffer(answer = answer) })

    suspend fun answerOnboarding(answer: OnboardingAnswer): Result<OnboardingState> =
        Bridge.expectOnboarding(ticketed { it.answerOnboarding(answer = answer) })

    suspend fun unpair(hostId: ByteKey, othersToo: Boolean): Result<Unit> =
        Bridge.expectUnit(ticketed { it.unpair(hostId = hostId, othersToo = othersToo) })

    suspend fun setIgnored(hostId: ByteKey, ignored: Boolean): Result<Unit> =
        Bridge.expectUnit(ticketed { it.setIgnored(hostId = hostId, ignored = ignored) })

    suspend fun devicesSeen(): Result<Unit> =
        Bridge.expectUnit(ticketed { it.devicesSeen() })

    suspend fun roster(): Result<Roster> =
        Bridge.expectRoster(ticketed { it.roster() })

    /** What the host answered the start of [agent], once it has. */
    suspend fun startAnswer(agent: AgentKey): Result<StartOutcome> =
        Bridge.expectStarted(ticketed { it.startAnswer(agent = agent) })

    suspend fun directories(hostId: ByteKey, query: String, limit: UInt): Result<Directories> =
        Bridge.expectDirectories(ticketed { it.directories(hostId = hostId, query = query, limit = limit) })

    suspend fun pinFolder(hostId: ByteKey, path: String, pinned: Boolean): Result<Unit> =
        Bridge.expectUnit(ticketed { it.pinFolder(hostId = hostId, path = path, pinned = pinned) })

    suspend fun removeFolder(hostId: ByteKey, path: String): Result<Unit> =
        Bridge.expectUnit(ticketed { it.removeFolder(hostId = hostId, path = path) })

    suspend fun agentAct(agent: AgentKey, act: AgentAct): Result<Unit> =
        Bridge.expectUnit(ticketed { it.agentAct(agent = agent, act = act) })

    suspend fun deleteWarning(agent: AgentKey): Result<DeleteWarning?> =
        Bridge.expectDeleteWarning(ticketed { it.deleteWarning(agent = agent) })

    /** Opens a preview's proxy to the device [hostId]: a SOCKS5 port on this phone's loopback. */
    suspend fun openPreview(hostId: ByteKey): Result<PreviewProxy> =
        Bridge.expectPreview(ticketed { it.openPreview(hostId = hostId) })

    suspend fun hostCatalogue(hostId: ByteKey, provider: String): Result<Catalogue> =
        Bridge.expectCatalogue(ticketed { it.hostCatalogue(hostId = hostId, provider = provider) })

    /** What the agents used over [range], by the days of the zone named [zone]. */
    override suspend fun activity(range: ActivityRange, zone: String): Result<ActivityView> =
        Bridge.expectActivity(ticketed { it.activity(range = range, zone = zone) })

    /** Has every device in reach read its accounts' limits again. */
    override suspend fun refreshLimits(): Result<Unit> =
        Bridge.expectUnit(ticketed { it.refreshLimits() })

    /** Redeems a reset of an account, which cannot be undone. */
    override suspend fun redeemReset(account: ByteKey, credit: String): Result<ResetRedeemed> =
        Bridge.expectResetRedeemed(ticketed { it.redeemReset(account = account, credit = credit) })

    override suspend fun submitReport(upload: ReportUpload): Result<ReportSent> =
        Bridge.expectReportSent(
            ticketed { it.submitReport(dumpPath = upload.path, header = upload.header, frame = upload.frame) },
        )

    // --- Chats -------------------------------------------------------------

    @Throws(RuntimeFailure::class)
    suspend fun openChat(agent: AgentKey): Chat {
        return try {
            loop.runOnCore(dispose = Chat::close) {
                val live = lock.withLock { if (open) handle else null }
                    ?: throw RuntimeFailure("the chat did not open")
                val chatHandle = try {
                    live.openChat(agent = agent)
                } catch (e: BridgeException) {
                    throw RuntimeFailure(e.detail)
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
            throw RuntimeFailure(t.failureDescription)
        }
    }

    /** Looks through the files of an agent, or of a device. */
    @Throws(RuntimeFailure::class)
    suspend fun openFiles(of: FilesOf): Files = try {
        loop.runOnCore(dispose = Files::close) {
            val live = lock.withLock { if (open) handle else null }
                ?: throw RuntimeFailure(Bridge.STOPPED_REASON)
            Files(handle = live.openFiles(hostId = of.host, agent = of.agent), loop = loop)
        }
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        throw RuntimeFailure(t.failureDescription)
    }

    // --- Internal act helpers ----------------------------------------------

    private suspend fun ticketed(start: (AmuxProfile) -> ULong): ActResult = try {
        loop.awaitAct { withOpen(0UL, start) }
    } catch (c: CancellationException) {
        throw c
    } catch (t: Throwable) {
        ActResult.Err(t.failureDescription)
    }
}
