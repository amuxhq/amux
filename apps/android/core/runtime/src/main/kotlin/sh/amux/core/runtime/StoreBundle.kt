package sh.amux.core.runtime

import sh.amux.uiview.FamilyHeader
import kotlinx.coroutines.withContext
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.CoroutineDispatcher
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import sh.amux.appvalues.AccountView
import sh.amux.appvalues.Draft
import sh.amux.uistate.Composer
import sh.amux.wire.ByteKey
import sh.amux.words.isBlank
import sh.amux.words.trimmed
import sh.amux.appvalues.AgentAct
import sh.amux.uistate.AgentKey
import sh.amux.appvalues.ChatDelta
import sh.amux.uistate.DeleteWarning
import sh.amux.appvalues.FleetDelta
import sh.amux.uiview.FleetFilter
import sh.amux.uiview.FleetView
import sh.amux.appvalues.HostView
import sh.amux.appvalues.PairingWindowView
import sh.amux.appvalues.PairRequest
import sh.amux.appvalues.PendingPair
import sh.amux.appvalues.PreviewProblem
import sh.amux.appvalues.PreviewProxy
import sh.amux.uiview.PreviewTarget
import sh.amux.appvalues.SignInAnswer
import sh.amux.appvalues.SignInOfferOutcome
import sh.amux.appvalues.SignInOfferView

/**
 * A balanced viewer lease on an open [ChatModel] in [StoreBundle].
 *
 * Call [release] when the UI surface displaying [agent] leaves composition;
 * releasing is idempotent and never disturbs other routes displaying the same
 * agent (such as transitioning between Conversation and Changes).
 */
class ChatLease internal constructor(
    val agent: AgentKey,
    val model: ChatModel,
    private val onRelease: () -> Unit,
) {
    private var released = false

    fun release() {
        if (released) return
        released = true
        onRelease()
    }
}

/**
 * Everything one account's screens draw over the [Profile] serving it.
 *
 * The fleet opens whole on [attach], then moves by incremental [FleetEvent]
 * deltas. Actions go through [Profile] and update the observable stores.
 *
 * [scope] must run on the main thread, as every caller does: the bundle's
 * maps and the stores it feeds are read and written there without locks.
 */
class StoreBundle(
    val account: AccountId,
    private val scope: CoroutineScope,
    val clock: () -> Long = System::currentTimeMillis,
    val sessionRetentionMs: Long = DEFAULT_SESSION_RETENTION_MS,
    private val chatBridge: ChatBridge = NativeChatBridge,
    private val attachmentDir: File = File(System.getProperty("java.io.tmpdir", "/tmp"), "amux-attachments"),
    private val opener: ((AgentKey) -> OpenChat)? = null,
    private val acting: (suspend (AgentAct, AgentKey) -> Result<Unit>)? = null,
    private val warning: (suspend (AgentKey) -> Result<DeleteWarning?>)? = null,
    private val beginPairOp: (suspend (PairRequest) -> Result<PendingPair>)? = null,
    private val abandonPairOp: (suspend (PendingPair) -> Result<Unit>)? = null,
    private val answerSignInOfferOp: (suspend (SignInOfferView, Boolean) -> Result<SignInOfferOutcome>)? = null,
) {
    val fleet: FleetStore = FleetStore(clock = clock)
    val hosts: HostsStore = HostsStore(scope = scope, clock = clock)
    val pairing: PairingStore = PairingStore(clock = clock)
    val offers: SignInOffers = SignInOffers()
    val usage: UsageStore = UsageStore(scope = scope, clock = clock)

    private val _applied = MutableStateFlow(0)
    val applied: StateFlow<Int> = _applied.asStateFlow()

    private val _profileReady = MutableStateFlow(false)
    val profileReady: StateFlow<Boolean> = _profileReady.asStateFlow()

    private val _profileVersion = MutableStateFlow(0)
    val profileVersion: StateFlow<Int> = _profileVersion.asStateFlow()

    var profile: Profile? = null
        private set

    var saw: ((hosts: Int, attention: Int) -> Unit)? = null
    var trusts: (() -> Unit)? = null

    private data class CachedChat(
        val chat: OpenChat,
        val model: ChatModel,
    )

    private var listedView: FleetView? = null
    private var listedHosts: List<HostView>? = null
    private var hostsShown = false
    private val chats = mutableMapOf<ULong, Pair<OpenChat, (ChatDelta) -> Unit>>()
    private val models = mutableMapOf<AgentKey, CachedChat>()
    private val shownCounts = mutableMapOf<AgentKey, Int>()
    private val warming = mutableSetOf<AgentKey>()
    private val viewedAtMs = mutableMapOf<AgentKey, Long>()
    private val expiryJobs = mutableMapOf<AgentKey, Job>()

    init {
        fleet.actions = object : FleetActions {
            override fun filterFleet(filter: FleetFilter) {
                profile?.filter(filter)
            }

            override suspend fun pin(agent: AgentKey): Result<Unit> =
                this@StoreBundle.pin(agent)

            override suspend fun settle(agent: AgentKey): Result<Unit> =
                this@StoreBundle.close(agent)

            override suspend fun unsettle(agent: AgentKey): Result<Unit> =
                this@StoreBundle.unfile(agent)

            override suspend fun rename(name: String, agent: AgentKey): Result<Unit> =
                this@StoreBundle.rename(name, agent)

            override suspend fun delete(agent: AgentKey, discardingChanges: Boolean): Result<Unit> =
                this@StoreBundle.delete(agent, discardingChanges)

            override suspend fun cancelStop(agent: AgentKey): Result<Unit> =
                this@StoreBundle.cancelClose(agent)

            override suspend fun previewDelete(agent: AgentKey): Result<DeleteWarning?> =
                this@StoreBundle.deleteWarning(agent)
        }

        hosts.actions = object : HostActions {
            override fun dialling(hosts: Set<HostId>) {
                profile?.dialling(hosts.map { it.bytes })
            }

            override fun offerSignIn(host: HostView) {
                offerAccount(host)
            }

            override suspend fun offerPairing(ttlSeconds: Long): Result<PairingWindowView> {
                val activeProfile = profile
                    ?: return Result.failure(RuntimeFailure("nothing is running"))
                return activeProfile.openPairing(ttlSeconds = ttlSeconds.toULong())
            }
        }
    }

    /** Attaches a live [Profile] and loads its initial fleet snapshot, or detaches when `null`. */
    fun attach(profile: Profile?) {
        this.profile = profile
        _profileReady.value = profile != null
        if (profile == null) {
            hostsShown = false
            closeChats()
        } else {
            // A profile opened afresh holds no machines as being dialled.
            val connecting = hosts.snapshot.connecting
            if (connecting.isNotEmpty()) {
                profile.dialling(connecting.map { it.bytes })
            }
            profile.fleetOpening().onSuccess { apply(it) }
        }
        usage.attach(profile)
        _profileVersion.value += 1
    }

    /**
     * [agent]'s family as it stands now, read on the calling thread: the
     * first frame of a chat draws its family bar from this, then follows
     * [family].
     */
    fun familyNow(agent: AgentKey): FamilyHeader? = profile?.familyOf(agent)

    /**
     * The family header of [agent]'s chat: its parent and its subagents, as
     * the fleet currently stands.
     *
     * Read again off the main thread whenever the fleet's rows move, since a
     * family changes with any of its members, and given out only when it
     * changes, so a chat that draws it does not recompose for a fleet change
     * elsewhere.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    fun family(agent: AgentKey, reading: CoroutineDispatcher = Dispatchers.Default): Flow<FamilyHeader?> =
        combine(profileVersion, fleet.state.map { it.rows }.distinctUntilChanged()) { _, _ -> profile }
            .mapLatest { current -> current?.let { withContext(reading) { it.familyOf(agent) } } }
            .distinctUntilChanged()

    private fun Profile.familyOf(agent: AgentKey): FamilyHeader? = family(agent)

    /** Applies one event stepped out of the runtime for this profile. */
    fun moved(event: FleetEvent) {
        when (event) {
            is FleetEvent.Fleet -> apply(event.delta)
            is FleetEvent.Chat -> chats[event.delta.chat]?.second?.invoke(event.delta)
            is FleetEvent.SignInOffers -> offers.listed(event.offers)
            is FleetEvent.Onboarding,
            is FleetEvent.Pairing,
            -> Unit
        }
    }

    private fun apply(delta: FleetDelta) {
        if (delta.view != null) {
            listedView = delta.view
        }
        if (delta.hosts != null) {
            listedHosts = delta.hosts
        }
        val view = listedView ?: return
        val hostViews = listedHosts ?: return

        val shouldShowHosts = delta.hosts != null || !hostsShown
        fleet.show(view, hostViews)
        if (shouldShowHosts) {
            hostsShown = true
            hosts.show(hostViews)
            sawDevices()
            usage.read()
            if (hosts.snapshot.hosts.isNotEmpty()) {
                trusts?.invoke()
            }
        }
        saw?.invoke(fleet.snapshot.machines.size, fleet.snapshot.needYou)
        _applied.value += 1
        keepSessions()
        if (shouldShowHosts && hosts.snapshot.rosterBehind) {
            scope.launch { refreshRoster() }
        }
    }

    fun showAccount(account: AccountView) {
        hosts.showAccount(account)
        fleet.relay(account.relay)
    }

    suspend fun refreshRoster() {
        val activeProfile = profile ?: return
        activeProfile.roster().onSuccess { hosts.showRoster(it) }
    }

    fun filterFleet(filter: FleetFilter) {
        fleet.setFilter(filter)
    }

    // --- Chats -------------------------------------------------------------

    @Throws(RuntimeFailure::class)
    private suspend fun openChat(agent: AgentKey): OpenChat {
        if (opener != null) return opener.invoke(agent)
        val activeProfile = profile
            ?: throw RuntimeFailure("nothing is running for this account")
        val opened = activeProfile.openChat(agent)
        // The profile can be detached while the chat opens on the core thread.
        if (profile !== activeProfile) {
            opened.close()
            throw RuntimeFailure("nothing is running for this account")
        }
        return opened
    }

    private fun closeChat(chat: OpenChat) {
        chats.remove(chat.id)
        chat.close()
    }

    /**
     * A lease on [agent]'s chat if it is already open here, taken without
     * reaching the core thread, so a route coming back to a chat draws it at
     * once. Otherwise `null`, and [acquireChat] opens it.
     */
    fun leaseCached(agent: AgentKey): ChatLease? {
        val model = models[agent]?.model ?: return null
        return lease(agent, model)
    }

    /**
     * Opens [agent]'s chat if it is not open yet and takes a lease keeping it
     * open until released. The open runs on the core thread; the caller's
     * thread draws meanwhile.
     */
    @Throws(RuntimeFailure::class)
    suspend fun acquireChat(agent: AgentKey): ChatLease = lease(agent, cachedModel(agent))

    private fun lease(agent: AgentKey, model: ChatModel): ChatLease {
        shownCounts[agent] = (shownCounts[agent] ?: 0) + 1
        expiryJobs.remove(agent)?.cancel()
        return ChatLease(agent = agent, model = model) {
            if (models[agent]?.model === model) {
                leave(agent)
            }
        }
    }

    @Throws(RuntimeFailure::class)
    private suspend fun cachedModel(agent: AgentKey): ChatModel {
        models[agent]?.let { return it.model }
        val opened = openChat(agent)
        // Two routes can open one chat at once; the first to land keeps it.
        models[agent]?.let { cached ->
            opened.close()
            return cached.model
        }
        chats[opened.id] = opened to { delta -> models[agent]?.model?.apply(delta) }
        val model = ChatModel(
            source = opened,
            scope = scope,
            bridge = chatBridge,
            attachmentDir = attachmentDir,
        )
        models[agent] = CachedChat(chat = opened, model = model)
        return model
    }

    /**
     * Releases one active viewer for [agent]. When the last active viewer
     * leaves, the session stays cached for [sessionRetentionMs] so returning
     * is instant, then closes cleanly.
     */
    private fun leave(agent: AgentKey) {
        if (agent !in models) {
            shownCounts.remove(agent)
            return
        }
        val remaining = (shownCounts[agent] ?: 0) - 1
        if (remaining > 0) {
            shownCounts[agent] = remaining
            return
        }
        shownCounts.remove(agent)
        viewedAtMs[agent] = clock()
        expiryJobs.remove(agent)?.cancel()
        if (sessionRetentionMs <= 0L) {
            keepSessions()
        } else {
            expiryJobs[agent] = scope.launch {
                delay(sessionRetentionMs)
                expiryJobs.remove(agent)
                keepSessions()
            }
        }
    }

    /**
     * Reconciles cached chat sessions: keeps every chat currently shown, every
     * chat viewed within [sessionRetentionMs], and every chat currently being
     * warmed for a push notification; closes all others cleanly.
     */
    fun keepSessions() {
        val now = clock()
        val toClose = mutableListOf<AgentKey>()
        for (agent in models.keys) {
            if ((shownCounts[agent] ?: 0) > 0 || agent in warming) continue
            val lastViewed = viewedAtMs[agent]
            if (lastViewed != null && now - lastViewed < sessionRetentionMs) continue
            toClose.add(agent)
        }
        for (agent in toClose) {
            evictCachedChat(agent)
        }
    }

    /**
     * Brings [agent]'s chat current for a push wakeup, keeping its session open
     * across fleet updates until caught up or [timeoutMs] elapses.
     */
    suspend fun warm(
        agent: AgentKey,
        timeoutMs: Long = DEFAULT_WARM_TIMEOUT_MS,
    ): Boolean {
        val model = try {
            cachedModel(agent)
        } catch (_: RuntimeFailure) {
            return false
        }
        warming.add(agent)
        val caughtUp = try {
            withTimeoutOrNull(timeoutMs) {
                model.state.first { it.frame?.caughtUp == true }
                true
            } ?: (model.currentFrame?.caughtUp == true)
        } finally {
            warming.remove(agent)
            keepSessions()
        }
        return caughtUp
    }

    /**
     * Waits for [made] to say whether [agent], whose chat is open meanwhile,
     * was made by its host. If not, its chat goes and [refused] is called.
     * The wait runs on the bundle's scope, so the screen that started the
     * agent can go.
     */
    fun awaitStart(agent: AgentKey, made: suspend (AgentKey) -> Boolean, refused: () -> Unit) {
        scope.launch {
            if (made(agent)) return@launch
            evictCachedChat(agent)
            refused()
        }
    }

    private fun evictCachedChat(agent: AgentKey) {
        expiryJobs.remove(agent)?.cancel()
        shownCounts.remove(agent)
        warming.remove(agent)
        viewedAtMs.remove(agent)
        val cached = models.remove(agent) ?: return
        cached.model.close()
        closeChat(cached.chat)
    }

    /** Stops any active dictation state on open chat models (e.g. when the Activity backgrounds). */
    fun stopAllDictation() {
        for (cached in models.values) {
            cached.model.stopDictation()
        }
    }

    fun closeChats() {
        val pendingJobs = expiryJobs.values.toList()
        expiryJobs.clear()
        for (job in pendingJobs) {
            job.cancel()
        }
        val openModels = models.values.map { it.model }
        models.clear()
        shownCounts.clear()
        warming.clear()
        viewedAtMs.clear()
        for (model in openModels) {
            model.close()
        }
        val openChats = chats.values.map { it.first }
        chats.clear()
        for (chat in openChats) {
            chat.close()
        }
    }

    // --- Pairing -----------------------------------------------------------

    fun pairDigits(typed: String): Boolean {
        pairing.enter(typed)
        val request = pairing.snapshot.request ?: return false
        beginPair(request, relayOnly = pairing.snapshot.machine?.addrs?.isEmpty() ?: true)
        return true
    }

    fun pairLink(link: String, relayOnly: Boolean = false): Boolean {
        if (profile == null && beginPairOp == null) return false
        pairing.open()
        beginPair(PairRequest.Link(link), relayOnly = relayOnly)
        return true
    }

    private fun beginPair(request: PairRequest, relayOnly: Boolean) {
        val activeProfile = profile
        val pairAction = beginPairOp
        if (activeProfile == null && pairAction == null) return
        val attempt = pairing.checking()
        val unsubscribed = relayOnly && hosts.snapshot.account?.pro == false
        scope.launch {
            val reached = if (pairAction != null) {
                pairAction(request)
            } else {
                activeProfile!!.beginPair(request)
            }
            val accepted = pairing.reached(reached, attempt = attempt, relayOnly = unsubscribed)
            if (!accepted) {
                reached.getOrNull()?.let { stalePending ->
                    abandonPair(activeProfile, stalePending)
                }
            }
        }
    }

    fun confirmPairing(pending: PendingPair) {
        val activeProfile = profile ?: return
        val attempt = pairing.checking()
        scope.launch {
            val confirmed = activeProfile.confirmPair(token = pending.token)
            if (confirmed.isSuccess) {
                HostId.fromBytes(pending.hostId)?.let { offers.paired(it) }
            }
            pairing.paired(confirmed.map { pending.name }, attempt = attempt)
            refreshRoster()
        }
    }

    fun abandonPairing(pending: PendingPair) {
        pairing.abandoned()
        val activeProfile = profile
        if (activeProfile == null && abandonPairOp == null) return
        scope.launch {
            abandonPair(activeProfile, pending)
        }
    }

    /**
     * Cancels the current pairing modal: abandons an already-returned
     * [PendingPair] if confirming, or invalidates any in-flight `beginPair`
     * attempt so its late-arriving token is abandoned automatically.
     */
    fun cancelPairing() {
        val currentPhase = pairing.snapshot.phase
        if (currentPhase is PairingStore.Phase.Confirming) {
            abandonPairing(currentPhase.pending)
        } else {
            pairing.abandoned()
        }
    }

    private suspend fun abandonPair(activeProfile: Profile?, pending: PendingPair) {
        val abandonAction = abandonPairOp
        if (abandonAction != null) {
            abandonAction(pending)
        } else {
            activeProfile?.abandonPair(token = pending.token)
        }
    }

    // --- Sign-in offers ----------------------------------------------------

    fun answerOffer(offer: SignInOfferView, accept: Boolean) {
        val activeProfile = profile
        val answerAction = answerSignInOfferOp
        if (activeProfile == null && answerAction == null) return
        if (offers.snapshot.answering != null) return
        offers.answers(offer.hostId)
        scope.launch {
            val outcome = if (answerAction != null) {
                answerAction(offer, accept)
            } else {
                activeProfile!!.answerSignInOffer(SignInAnswer(hostId = offer.hostId, accept = accept))
            }
            offers.answered(outcome, fromHostId = offer.hostId)
        }
    }

    fun offerAccount(host: HostView) {
        val activeProfile = profile ?: return
        val hostId = host.id ?: return
        if (offers.snapshot.answering != null) return
        offers.answers(host.hostId)
        scope.launch {
            offers.offered(activeProfile.offerSignIn(hostId = hostId.bytes), to = hostId)
        }
    }

    // --- The device list -----------------------------------------------------

    /**
     * Stops trusting a device. Its row leaves the list when the profile says
     * so; what went wrong comes back to be said, since a person who unpairs a
     * lost phone has to know whether it worked.
     */
    suspend fun unpair(host: HostId): Result<Unit> {
        val activeProfile = profile ?: return Result.failure(RuntimeFailure("nothing is running"))
        val outcome = activeProfile.unpair(hostId = host.bytes)
        refreshRoster()
        return outcome
    }

    /** Keeps a device nobody paired out of what is offered, or offers it again. */
    fun ignore(host: HostId, ignored: Boolean = true) {
        val activeProfile = profile ?: return
        scope.launch { activeProfile.setIgnored(hostId = host.bytes, ignored = ignored) }
    }

    /** The list came in front of somebody, or left: while it is, nothing on it is new. */
    fun lookAtDevices(looking: Boolean) {
        hosts.look(looking)
        sawDevices()
    }

    private fun sawDevices() {
        val activeProfile = profile ?: return
        if (!hosts.looking || !hosts.snapshot.anyNew) return
        scope.launch { activeProfile.devicesSeen() }
    }

    // --- Agents ------------------------------------------------------------

    suspend fun rename(name: String, agent: AgentKey): Result<Unit> {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) {
            return Result.failure(RuntimeFailure("a name cannot be empty"))
        }
        return agentAct(AgentAct.Rename(trimmed), agent)
    }

    suspend fun close(agent: AgentKey): Result<Unit> = agentAct(AgentAct.Close, agent)

    suspend fun cancelClose(agent: AgentKey): Result<Unit> = agentAct(AgentAct.CancelClose, agent)

    suspend fun pin(agent: AgentKey): Result<Unit> = agentAct(AgentAct.Pin, agent)

    suspend fun unfile(agent: AgentKey): Result<Unit> = agentAct(AgentAct.Unfile, agent)

    suspend fun delete(agent: AgentKey, discardingChanges: Boolean = false): Result<Unit> {
        val outcome = agentAct(
            if (discardingChanges) AgentAct.DeleteDiscardingChanges else AgentAct.Delete,
            agent,
        )
        if (outcome.isSuccess) {
            models[agent]?.model?.stopKeepingDraft()
            evictCachedChat(agent)
        }
        return outcome
    }

    suspend fun deleteWarning(agent: AgentKey): Result<DeleteWarning?> {
        warning?.let { return it(agent) }
        val activeProfile = profile ?: return Result.failure(RuntimeFailure("nothing is running"))
        return activeProfile.deleteWarning(agent)
    }

    private suspend fun agentAct(act: AgentAct, agent: AgentKey): Result<Unit> {
        acting?.let { return it(act, agent) }
        val activeProfile = profile ?: return Result.failure(RuntimeFailure("nothing is running"))
        return activeProfile.agentAct(agent = agent, act = act)
    }

    // --- Previews ----------------------------------------------------------

    /** Where [agent]'s pages are previewed; null when they cannot be. */
    fun previewTarget(agent: AgentKey): PreviewTarget? = profile?.previewTarget(agent)

    /**
     * Every workspace id the fleet's rows carry, once the fleet has been
     * shown at least once; null before, so a fleet not yet read never
     * reads as one with no workspaces.
     */
    fun previewWorkspaces(): List<String>? =
        if (_applied.value > 0) profile?.previewWorkspaces() else null

    /** Opens a preview's proxy to [hostId], the device a [PreviewTarget] names. */
    suspend fun openPreview(hostId: ByteKey): Result<PreviewProxy> {
        val activeProfile = profile ?: return Result.failure(RuntimeFailure("nothing is running"))
        return activeProfile.openPreview(hostId)
    }

    fun closePreview(preview: ULong) {
        profile?.closePreview(preview)
    }

    fun previewProblem(preview: ULong): PreviewProblem? = profile?.previewProblem(preview)

    /** Whether a suspension cut the preview's connections since last asked; asking clears it. */
    fun previewCut(preview: ULong): Boolean = profile?.previewCut(preview) ?: false

    // --- Diagnostics -------------------------------------------------------

    suspend fun dump(reason: String): Result<File> {
        val activeProfile = profile ?: return Result.failure(RuntimeFailure("nothing is running"))
        return activeProfile.dump(reason = reason).map { File(it) }
    }

    companion object {
        /** Retained open-chat duration after leaving a chat screen (5 minutes). */
        const val DEFAULT_SESSION_RETENTION_MS: Long = 300_000L

        /** Maximum time [warm] waits for a push-opened chat to catch up. */
        const val DEFAULT_WARM_TIMEOUT_MS: Long = 25_000L
    }
}
