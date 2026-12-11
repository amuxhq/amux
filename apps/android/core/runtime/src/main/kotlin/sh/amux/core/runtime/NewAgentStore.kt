package sh.amux.core.runtime

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import sh.amux.uistate.AgentKey
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.wire.ByteKey
import sh.amux.words.ChatNotices
import sh.amux.words.EMPTY_DRAFT
import sh.amux.words.attachments
import sh.amux.words.blob
import sh.amux.words.inserting
import sh.amux.words.isBlank
import sh.amux.words.trimmed
import sh.amux.wire.AgentNameProblem
import sh.amux.wire.Catalogue
import sh.amux.appvalues.Directories
import sh.amux.appvalues.Directory
import sh.amux.uiview.FleetRow
import sh.amux.appvalues.HostProvider
import sh.amux.appvalues.HostView
import sh.amux.appvalues.NewAgent
import sh.amux.appvalues.OutsideChat
import sh.amux.uiview.NewAgentChoices
import sh.amux.uiview.NewAgentPick
import sh.amux.uiview.SettingsView
import sh.amux.appvalues.FirstTrouble
import sh.amux.appvalues.HeldFile
import sh.amux.appvalues.StartedAgent

/**
 * Runtime seam consumed by [NewAgentStore] so the store can be tested without
 * opening an embedded profile while delegating directly to [Profile] in app
 * wiring.
 */
interface NewAgentSource {
    suspend fun hostCatalogue(host: HostId, provider: String): Result<Catalogue>
    suspend fun directories(host: HostId, query: String, limit: Int): Result<Directories>
    suspend fun pinFolder(host: HostId, path: String, pinned: Boolean): Result<Unit>
    suspend fun createAgent(agent: NewAgent): Result<StartedAgent>

    /**
     * The chats a person had outside amux on [host], newest first: what
     * "Continue a chat…" lists. None where the host cannot say.
     */
    suspend fun outsideChats(host: HostId): Result<List<OutsideChat>> = Result.success(emptyList())
}

/** Wraps a live [Profile] as a [NewAgentSource]. */
fun Profile.asNewAgentSource(): NewAgentSource = object : NewAgentSource {
    override suspend fun hostCatalogue(host: HostId, provider: String): Result<Catalogue> =
        hostCatalogue(hostId = host.bytes, provider = provider)

    override suspend fun directories(host: HostId, query: String, limit: Int): Result<Directories> =
        directories(hostId = host.bytes, query = query, limit = limit.toUInt())

    override suspend fun pinFolder(host: HostId, path: String, pinned: Boolean): Result<Unit> =
        pinFolder(hostId = host.bytes, path = path, pinned = pinned)

    // Qualified: unqualified, the call is this override itself, and
    // starting an agent recurses until the stack overflows.
    override suspend fun createAgent(agent: NewAgent): Result<StartedAgent> =
        this@asNewAgentSource.createAgent(agent)

    override suspend fun outsideChats(host: HostId): Result<List<OutsideChat>> =
        outsideChats(hostId = host.bytes)
}

/**
 * Pure bridge functions used by [NewAgentStore] to resolve offered settings,
 * apply picks, and validate typed agent names. Defaults to the native Rust
 * bridge.
 */
interface NewAgentBridge {
    fun newAgentSettings(catalogue: Catalogue, chosen: NewAgentChoices): SettingsView?
    fun newAgentPick(catalogue: Catalogue, chosen: NewAgentChoices, pick: NewAgentPick): NewAgentChoices?
    fun agentNameProblem(name: String): AgentNameProblem?
}

object NativeNewAgentBridge : NewAgentBridge {
    override fun newAgentSettings(catalogue: Catalogue, chosen: NewAgentChoices): SettingsView? =
        runCatching { Bridge.newAgentSettings(catalogue = catalogue, chosen = chosen) }.getOrNull()

    override fun newAgentPick(
        catalogue: Catalogue,
        chosen: NewAgentChoices,
        pick: NewAgentPick,
    ): NewAgentChoices? =
        runCatching { Bridge.newAgentPick(catalogue = catalogue, chosen = chosen, pick = pick) }.getOrNull()

    override fun agentNameProblem(name: String): AgentNameProblem? =
        runCatching { Bridge.agentNameProblem(name) }.getOrNull()
}

/** What the chosen host said a provider offers. */
sealed interface OfferState {
    data object Asking : OfferState
    data class Offered(val catalogue: Catalogue) : OfferState
    data object Unavailable : OfferState
}

/** Status of the directory listing for the chosen host. */
enum class ListingState {
    None,
    Asking,
    Ready,
    Unavailable,
}

/** Immutable UI snapshot held by [NewAgentStore]. */
data class NewAgentState(
    val hosts: List<HostView> = emptyList(),
    val machine: HostId? = null,
    val listing: ListingState = ListingState.None,
    val repositories: List<Directory> = emptyList(),
    val recent: List<Directory> = emptyList(),
    val history: List<Directory> = emptyList(),
    val capped: Boolean = false,
    val directory: String = "",
    val query: String = "",
    val typed: String = "",
    val browsing: Boolean = false,
    /** The chosen agent's id; null while the host lists none. */
    val provider: String? = null,
    /** What the chosen host offers, per agent id, once asked. */
    val offers: Map<String, OfferState> = emptyMap(),
    val chosen: NewAgentChoices = NewAgentChoices(),
    val settings: SettingsView? = null,
    val newWorktree: Boolean = false,
    val name: String = "",
    val nameProblem: AgentNameProblem? = null,
    val starting: Boolean = false,
    val failure: String? = null,
    val created: AgentKey? = null,
    /**
     * What kept the started agent's first message from going, if anything
     * did; the message waits in its chat's composer.
     */
    val trouble: FirstTrouble? = null,
    /**
     * The agent's first message, its attachments where they were put among
     * its words. It goes with the agent when it starts.
     */
    val message: Draft = EMPTY_DRAFT,
    /** How many of the field's edits [message] answers. */
    val messageEdits: Int = 0,
    /**
     * The bytes of every file put into the message, by hash, those taken
     * out again too: an agent's files are kept with it on its host, so they
     * wait here until it is there.
     */
    val files: Map<ByteKey, ByteArray> = emptyMap(),
    /** Why the last file picked for the message was not attached. */
    val refusal: String? = null,
    /** The chats the chosen host has from outside amux, newest first. */
    val outsideChats: List<OutsideChat> = emptyList(),
    /**
     * The outside chat the agent continues a copy of; its agent and folder
     * are the chat's own.
     */
    val continues: OutsideChat? = null,
) {
    val selectedHost: HostView?
        get() = machine?.let { id -> hosts.firstOrNull { it.id == id } }

    /**
     * The agents the chosen host offers, in its order, named as it names
     * them, a person's own among them; empty until it has said.
     */
    val availableProviders: List<HostProvider>
        get() = selectedHost?.providers.orEmpty().filter { it.provider.isNotEmpty() }

    /** The chosen agent as the host lists it. */
    val chosenAgent: HostProvider?
        get() = availableProviders.firstOrNull { it.provider == provider }

    /** What the host said the chosen agent offers; null before it was asked. */
    val offer: OfferState?
        get() = provider?.let { offers[it] }

    val catalogue: Catalogue?
        get() = (offer as? OfferState.Offered)?.catalogue

    val model: String?
        get() = chosen.model

    val effort: String?
        get() = chosen.effort

    val permission: String?
        get() = chosen.permission

    val mode: String?
        get() = chosen.mode

    val searching: Boolean
        get() = query.trim().isNotEmpty()

    /** Repositories and recent/history folders matching [query], repositories first. */
    val found: List<Directory>
        get() {
            val wanted = query.trim().lowercase()
            if (wanted.isEmpty()) return emptyList()
            return (repositories + recent + history).filter { dir ->
                dir.name.lowercase().contains(wanted) || dir.path.lowercase().contains(wanted)
            }
        }

    /** Most likely folders for quick chips under the directory row. */
    val likely: List<Directory>
        get() = recent + repositories

    /** Whether a search must query the host because its initial listing hit the cap. */
    val searchesTheMachine: Boolean
        get() = capped && searching

    val typedPath: String
        get() = typed.trim()

    val chosenName: String
        get() = name.trim()

    fun isPinned(path: String): Boolean = repositories.any { it.path == path }

    val ready: Boolean
        get() {
            val host = machine ?: return false
            val view = hosts.firstOrNull { it.id == host }
            if (view != null && !view.online) return false
            return provider != null && directory.isNotEmpty() && nameProblem == null && !starting
        }

    /** Payload sent to the host when starting the agent; `null` until [ready]. */
    val request: NewAgent?
        get() {
            val host = machine ?: return null
            val provider = provider ?: return null
            if (!ready) return null
            // Only what the person picked from what the agent offers:
            // anything else is the host's remembered pick or the agent's
            // own default.
            return NewAgent(
                hostId = host.bytes,
                provider = provider,
                folder = directory,
                name = chosenName,
                model = model,
                effort = effort,
                permission = permission,
                mode = mode,
                newWorktree = newWorktree,
                continues = continues,
            )
        }
}

/**
 * State holder for the New Agent flow: host selection, provider catalogue
 * fetching, directory browsing and pinning, live agent-name validation,
 * settings picks, worktree option, and submission with double-submit and
 * stale-response guards.
 */
class NewAgentStore(
    private val source: NewAgentSource? = null,
    private val scope: CoroutineScope,
    private val bridge: NewAgentBridge = NativeNewAgentBridge,
    private val searchDebounceMs: Long = DEFAULT_SEARCH_DEBOUNCE_MS,
) {
    private val _state = MutableStateFlow(NewAgentState())
    val state: StateFlow<NewAgentState> = _state.asStateFlow()

    val snapshot: NewAgentState
        get() = _state.value

    private data class UnfilteredListing(
        val repositories: List<Directory>,
        val recent: List<Directory>,
        val history: List<Directory>,
        val capped: Boolean,
    )

    private var worked: Map<HostId, List<Directory>> = emptyMap()
    private var unfilteredListing: UnfilteredListing? = null
    private var directoryGeneration: Int = 0
    private var offerGeneration: Int = 0
    private val offerAsked: MutableMap<String, Int> = mutableMapOf()
    private var machineOnline: Boolean? = null
    private var providerPicked: Boolean = false

    /** The agent most recently at work in the fleet: the one to start with wherever the host offers it. */
    private var usual: String? = null
    private var directoryJob: Job? = null
    private var outsideJob: Job? = null
    private var searchJob: Job? = null
    private val offerJobs: MutableMap<String, Job> = mutableMapOf()

    /**
     * Opens a fresh New Agent flow. Automatically selects [initialHost] if
     * given, else the first online paired host (preferring one advertising
     * providers). When [source] is provided and a host is selected, directory
     * listings and provider catalogues are fetched automatically.
     */
    fun open(
        hosts: List<HostView> = emptyList(),
        initialHost: HostId? = null,
        rows: List<FleetRow> = emptyList(),
    ) {
        cancelInFlight()
        val chosenHost = pickInitialHost(hosts, initialHost)
        val hostView = chosenHost?.let { id -> hosts.firstOrNull { it.id == id } }
        machineOnline = hostView?.online
        providerPicked = false
        usual = null
        unfilteredListing = null

        _state.value = NewAgentState(
            hosts = hosts,
            machine = chosenHost,
        )

        if (rows.isNotEmpty()) {
            remember(rows)
        }
        reconcileProviderForHost(hostView)

        if (chosenHost != null && source != null && (hostView == null || hostView.online)) {
            fetchDirectories(chosenHost, query = "", quiet = false)
            fetchAllOffers(chosenHost)
            fetchOutsideChats(chosenHost)
        }
    }

    /**
     * Updates the known host list while the screen is open: follows the
     * agents the selected host lists, asks each newly listed one what it
     * offers, clears transient unreachable errors when the host comes back
     * online, reloads missing or failed directories and catalogues on
     * reconnect, and auto-selects a ready host if none is chosen yet.
     */
    fun syncHosts(hosts: List<HostView>) {
        val current = _state.value
        val currentMachine = current.machine
        val selected = currentMachine?.let { id -> hosts.firstOrNull { it.id == id } }
        if (currentMachine == null) {
            val auto = pickInitialHost(hosts, initialHost = null)
            _state.update { it.copy(hosts = hosts) }
            if (auto != null) {
                selectHost(auto)
            }
            return
        }

        _state.update { state -> state.copy(hosts = hosts) }
        reconcileProviderForHost(selected)
        if (selected != null) {
            machineReached(selected.online)
            // A host lists each agent once it has asked it: ask the ones
            // listed since the host was chosen what they offer.
            if (source != null && selected.online) {
                for (offered in _state.value.availableProviders) {
                    if (offerAsked[offered.provider] == null) fetchOffer(currentMachine, offered.provider)
                }
            }
        }
    }

    /**
     * Records whether the selected host is reachable now, clearing stale
     * offline failures and retrying missing or failed directory/catalogue
     * fetches when the host transitions back online.
     */
    fun machineReached(online: Boolean) {
        val wasOffline = machineOnline == false
        machineOnline = online
        if (!online || !wasOffline) return

        val current = _state.value
        if (current.failure != null) {
            _state.update { it.copy(failure = null) }
        }
        val host = current.machine ?: return
        if (source == null) return

        if (current.listing != ListingState.Ready) {
            val query = if (current.searchesTheMachine) current.query.trim() else ""
            fetchDirectories(host, query = query, quiet = false)
        }
        if (current.outsideChats.isEmpty()) fetchOutsideChats(host)
        for (offered in current.availableProviders) {
            val offer = current.offers[offered.provider]
            if (offer !is OfferState.Offered) {
                fetchOffer(host, offered.provider)
            }
        }
    }

    /**
     * Remembers recent directories per host and the agent to start with:
     * the one most recently at work, since with several to choose from that
     * is the one most often wanted again. It is chosen only where the host
     * offers it, and only before the person picks an agent or any of its
     * settings.
     */
    fun remember(rows: List<FleetRow>) {
        val sorted = rows.sortedByDescending { it.lastActivityMs }
        val latest = sorted.firstOrNull { it.card.provider.isNotEmpty() }?.card?.provider
        if (latest != null) {
            usual = latest
            val state = _state.value
            if (!providerPicked &&
                state.provider != latest &&
                state.chosen == NewAgentChoices() &&
                state.availableProviders.any { it.provider == latest }
            ) {
                useProvider(latest)
            }
        }

        val places = mutableMapOf<HostId, MutableList<Directory>>()
        for (row in sorted) {
            val host = row.hostId ?: continue
            val path = row.card.folder
            if (path.isEmpty()) continue
            val list = places.getOrPut(host) { mutableListOf() }
            if (list.any { it.path == path }) continue
            val name = path.trimEnd('/').substringAfterLast('/').ifEmpty { path }
            list.add(Directory(path = path, name = name, repository = null))
        }
        worked = places
    }

    /** Selects a different host, cancelling and forgetting everything learned from the previous host. */
    fun selectHost(host: HostId) {
        if (_state.value.machine == host) return
        cancelInFlight()
        val hostView = _state.value.hosts.firstOrNull { it.id == host }
        machineOnline = hostView?.online
        unfilteredListing = null

        _state.update { state ->
            state.copy(
                machine = host,
                listing = ListingState.None,
                repositories = emptyList(),
                recent = emptyList(),
                history = emptyList(),
                capped = false,
                directory = "",
                query = "",
                offers = emptyMap(),
                chosen = NewAgentChoices(),
                settings = null,
                failure = null,
                outsideChats = emptyList(),
                continues = null,
            )
        }
        reconcileProviderForHost(hostView)

        if (source != null && (hostView == null || hostView.online)) {
            fetchDirectories(host, query = "", quiet = false)
            fetchAllOffers(host)
            fetchOutsideChats(host)
        }
    }

    /**
     * Switches to the agent the host lists as [provider], by its id; its
     * model, effort, permission and mode start afresh, as they do not carry
     * across agents.
     */
    fun selectProvider(provider: String) {
        providerPicked = true
        if (_state.value.provider == provider) return
        useProvider(provider)
        // Another agent cannot continue the chat: it is a new one.
        _state.update { it.copy(failure = null, continues = null) }
    }

    /**
     * "Continue a chat…": the agent continues a copy of [chat], on the
     * chat's own agent and in its folder; null starts a new chat, keeping
     * the agent and folder as they are.
     */
    fun continueChat(chat: OutsideChat?) {
        if (chat == null) {
            _state.update { it.copy(continues = null) }
            return
        }
        providerPicked = true
        if (_state.value.provider != chat.provider) useProvider(chat.provider)
        _state.update { it.copy(continues = chat, directory = chat.folder, failure = null) }
    }

    /** Makes [provider] the chosen agent with its settings afresh, asking the host what it offers if not yet asked. */
    private fun useProvider(provider: String?) {
        val freshChoices = NewAgentChoices()
        _state.update { state ->
            val cat = provider?.let { (state.offers[it] as? OfferState.Offered)?.catalogue }
            state.copy(
                provider = provider,
                chosen = freshChoices,
                settings = cat?.let { bridge.newAgentSettings(it, freshChoices) },
            )
        }
        val host = _state.value.machine
        // A host out of reach is asked once it comes back (machineReached).
        if (provider != null && host != null && source != null && machineOnline != false && offerAsked[provider] == null) {
            fetchOffer(host, provider)
        }
    }

    fun setBrowsing(open: Boolean) {
        _state.update { it.copy(browsing = open) }
    }

    fun chooseDirectory(path: String) {
        _state.update { it.copy(directory = path, failure = null) }
    }

    fun updateTypedPath(typed: String) {
        _state.update { it.copy(typed = typed) }
    }

    fun useTypedPath() {
        val path = _state.value.typedPath
        if (path.isEmpty()) return
        _state.update { it.copy(directory = path, browsing = false, failure = null) }
    }

    /**
     * Updates the folder search query immediately for local filtering and
     * triggers a debounced host search when the host's unfiltered listing was
     * capped. Clearing the query restores the cached unfiltered listing.
     */
    fun updateQuery(query: String) {
        val wasSearchingMachine = _state.value.searchesTheMachine
        _state.update { it.copy(query = query) }
        val host = _state.value.machine ?: return
        if (source == null) return

        searchJob?.cancel()
        searchJob = null
        val trimmed = query.trim()
        if (_state.value.searchesTheMachine) {
            searchJob = scope.launch {
                if (searchDebounceMs > 0L) {
                    delay(searchDebounceMs)
                }
                fetchDirectories(host, query = trimmed, quiet = true)
            }
        } else if (wasSearchingMachine && trimmed.isEmpty()) {
            directoryJob?.cancel()
            directoryJob = null
            directoryGeneration += 1
            val cached = unfilteredListing
            if (cached != null) {
                _state.update { state ->
                    state.copy(
                        repositories = cached.repositories,
                        recent = cached.recent,
                        history = cached.history,
                        capped = cached.capped,
                        listing = ListingState.Ready,
                    )
                }
            } else {
                searchJob = scope.launch {
                    fetchDirectories(host, query = "", quiet = true)
                }
            }
        }
    }

    /**
     * Moves [directory] in or out of the repositories at once, ahead of the
     * host saying so, and sends the change to the chosen host. A refusal says
     * why and lists the host's folders again, which puts the folder back
     * where the host keeps it.
     */
    fun pinFolder(directory: Directory, pinned: Boolean) {
        val host = _state.value.machine ?: return
        val runtimeSource = source ?: return
        // A listing asked for before this pin can answer from before it and
        // undo the move, so it is dropped and asked again once the pin lands.
        val listingDropped = directoryJob?.isActive == true
        if (listingDropped) {
            directoryJob?.cancel()
            directoryJob = null
            directoryGeneration += 1
        }
        applyPinOptimistically(directory, pinned)
        scope.launch {
            val result = try {
                runtimeSource.pinFolder(host, directory.path, pinned)
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                Result.failure(RuntimeFailure(t.failureDescription))
            }
            if (_state.value.machine != host) return@launch
            val current = _state.value
            result.onFailure { error ->
                _state.update { it.copy(failure = error.failureDescription) }
                // The cached unsearched listing holds the refused move too;
                // while a search shows, only the host can put it right.
                if (current.searchesTheMachine) unfilteredListing = null
            }
            if (result.isFailure || listingDropped) {
                val query = if (current.searchesTheMachine) current.query.trim() else ""
                fetchDirectories(host, query = query, quiet = true)
            }
        }
    }

    /**
     * The first message as its field has it after one of the person's
     * edits. A refusal is said until they write on, not until the files
     * taken along with the refused one are in. The bytes of a file taken
     * out stay, since an undo can put its chip back; only those the message
     * still names go with the agent.
     */
    fun compose(written: Draft) {
        _state.update { current ->
            val refusal = if (written.attachments == current.message.attachments) null else current.refusal
            current.copy(message = written, messageEdits = current.messageEdits + 1, refusal = refusal)
        }
    }

    /**
     * Puts a picked photo or file into the first message at [at], counted as
     * [Draft.text] counts, or after everything. Whether the agent takes a
     * file of its kind is known only once it runs, and its chat says so
     * then; here only the size every agent allows is checked.
     */
    fun take(picked: PickedAttachment, at: Int?): DraftAttachment? {
        val limit = Bridge.attachmentLimit
        if (picked.size > limit) {
            refuse(picked.name)
            return null
        }
        val blob = blobNaming(picked.data, picked.name, picked.mime)
        val attachment = if (picked.image) DraftAttachment.Image(blob) else DraftAttachment.File(blob)
        _state.update { current ->
            current.copy(
                message = current.message.inserting(attachment, at),
                files = current.files + (blob.hash to picked.data),
                refusal = null,
            )
        }
        return attachment
    }

    /** Says [name] is not attached for being over the limit. */
    fun refuse(name: String): Boolean {
        _state.update { it.copy(refusal = ChatNotices.overLimit(name, Bridge.attachmentLimit)) }
        return true
    }

    /** Says [name] could not be read, and so is not attached. */
    fun notRead(name: String, failure: Throwable) {
        _state.update { it.copy(refusal = ChatNotices.notAttached(name, failure.failureDescription)) }
    }

    /** Whether the shared layer takes [words], pasted, as an attachment rather than as words. */
    fun pastesAsAttachment(words: String): Boolean = runCatching { Bridge.pastesAsAttachment(words) }.getOrDefault(false)

    /** Applies a model, effort, permission, or mode pick through the shared Rust rules. */
    fun pick(pick: NewAgentPick) {
        providerPicked = true
        val current = _state.value
        val offered = current.catalogue ?: EMPTY_CATALOGUE
        val next = bridge.newAgentPick(offered, current.chosen, pick) ?: return
        val nextSettings = current.catalogue?.let { bridge.newAgentSettings(it, next) }
        _state.update { it.copy(chosen = next, settings = nextSettings, failure = null) }
    }

    fun setNewWorktree(enabled: Boolean) {
        _state.update { it.copy(newWorktree = enabled) }
    }

    /** Updates the agent name and runs live validation when non-empty. */
    fun updateName(written: String) {
        val trimmed = written.trim()
        val problem = if (trimmed.isEmpty()) null else bridge.agentNameProblem(trimmed)
        _state.update { it.copy(name = written, nameProblem = problem, failure = null) }
    }

    /**
     * Submits the new agent request to [source], guarding against double
     * submission and surfacing any refusal in [NewAgentState.failure].
     */
    suspend fun submit(): Result<StartedAgent> {
        val current = _state.value
        if (current.starting) {
            return Result.failure(RuntimeFailure("already starting"))
        }
        val req = current.request
            ?: return Result.failure(RuntimeFailure("agent is not ready to start"))
        val runtimeSource = source
            ?: return Result.failure(RuntimeFailure("no host connection available"))

        _state.update { it.copy(starting = true, failure = null) }
        val first = current.message.trimmed().takeUnless { it.isBlank }
        val files = first?.attachments.orEmpty().mapNotNull { attachment ->
            val hash = attachment.blob?.hash ?: return@mapNotNull null
            current.files[hash]?.let { bytes -> HeldFile(hash = hash, bytes = bytes) }
        }
        val result = try {
            runtimeSource.createAgent(req.copy(first = first, files = files))
        } catch (e: CancellationException) {
            _state.update { it.copy(starting = false) }
            throw e
        } catch (t: Throwable) {
            Result.failure(RuntimeFailure(t.failureDescription))
        }
        result.fold(
            onSuccess = { started ->
                _state.update {
                    it.copy(starting = false, created = started.agent, trouble = started.trouble, failure = null)
                }
            },
            onFailure = { error ->
                _state.update { it.copy(starting = false, failure = error.failureDescription) }
            },
        )
        return result
    }

    /** Launches [submit] on [scope] for fire-and-observe UI callers. */
    fun start() {
        if (!_state.value.ready) return
        scope.launch { submit() }
    }

    /** Cancels all in-flight asynchronous requests owned by this store. */
    fun close() {
        cancelInFlight()
    }

    // --- Internal orchestration --------------------------------------------

    private fun pickInitialHost(hosts: List<HostView>, initialHost: HostId?): HostId? {
        if (initialHost != null) return initialHost
        val online = hosts.filter { it.online && !it.local }
        val withProviders = online.firstOrNull { host ->
            host.providers.any { it.provider.isNotEmpty() }
        }
        return (withProviders ?: online.firstOrNull())?.id
    }

    /**
     * Follows the agents the chosen host lists. Until the person picks one,
     * the agent is the one most recently at work, where the host offers it,
     * else the host's first; a pick the host stops offering gives way the
     * same way.
     */
    private fun reconcileProviderForHost(hostView: HostView?) {
        if (hostView == null) return
        val ids = hostView.providers.map { it.provider }.filter { it.isNotEmpty() }
        fun offering(id: String?): String? = id?.takeIf { it in ids }
        val current = _state.value.provider
        val wanted = if (providerPicked) {
            offering(current) ?: offering(usual) ?: ids.firstOrNull()
        } else {
            offering(usual) ?: offering(current) ?: ids.firstOrNull()
        }
        if (wanted != current) useProvider(wanted)
    }

    private fun fetchOutsideChats(host: HostId) {
        val runtimeSource = source ?: return
        outsideJob?.cancel()
        outsideJob = scope.launch {
            val chats = try {
                runtimeSource.outsideChats(host).getOrDefault(emptyList())
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                emptyList()
            }
            if (_state.value.machine == host) _state.update { it.copy(outsideChats = chats) }
        }
    }

    private fun fetchDirectories(host: HostId, query: String, quiet: Boolean) {
        val runtimeSource = source ?: return
        directoryJob?.cancel()
        directoryGeneration += 1
        val gen = directoryGeneration
        if (!quiet) {
            _state.update { it.copy(listing = ListingState.Asking) }
        }
        directoryJob = scope.launch {
            val result = try {
                runtimeSource.directories(host, query, DIRECTORY_LIMIT)
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                Result.failure(RuntimeFailure(t.failureDescription))
            }
            applyDirectories(host, query = query, result = result, generation = gen)
        }
    }

    private fun applyDirectories(
        host: HostId,
        query: String,
        result: Result<Directories>,
        generation: Int,
    ) {
        if (generation != directoryGeneration || _state.value.machine != host) return
        val fallback = worked[host].orEmpty()
        var prefillCandidate = fallback.firstOrNull()

        result.fold(
            onSuccess = { dirs ->
                val repos = dirs.repositories
                val lately = if (dirs.recent.isEmpty()) fallback else dirs.recent
                prefillCandidate = lately.firstOrNull()
                val repoPaths = repos.map { it.path }.toSet()
                val filteredRecent = lately.filter { it.path !in repoPaths }
                val shownPaths = repoPaths + filteredRecent.map { it.path }
                val filteredHistory = dirs.history.orEmpty().filter { it.path !in shownPaths }
                val totalCount = dirs.recent.size + dirs.repositories.size + dirs.history.orEmpty().size
                val nextCapped = if (query.isEmpty()) {
                    val isCapped = totalCount >= DIRECTORY_LIMIT
                    unfilteredListing = UnfilteredListing(
                        repositories = repos,
                        recent = filteredRecent,
                        history = filteredHistory,
                        capped = isCapped,
                    )
                    isCapped
                } else {
                    unfilteredListing?.capped ?: _state.value.capped
                }

                _state.update { state ->
                    val nextDir = if (state.directory.isEmpty()) {
                        (prefillCandidate ?: repos.firstOrNull())?.path.orEmpty()
                    } else {
                        state.directory
                    }
                    state.copy(
                        repositories = repos,
                        recent = filteredRecent,
                        history = filteredHistory,
                        capped = nextCapped,
                        listing = ListingState.Ready,
                        directory = nextDir,
                    )
                }
            },
            onFailure = {
                if (query.isEmpty()) {
                    unfilteredListing = null
                }
                val preservedCapped = if (query.isEmpty()) false else (unfilteredListing?.capped ?: _state.value.capped)
                _state.update { state ->
                    val nextDir = if (state.directory.isEmpty()) {
                        prefillCandidate?.path.orEmpty()
                    } else {
                        state.directory
                    }
                    state.copy(
                        repositories = emptyList(),
                        recent = fallback,
                        history = emptyList(),
                        capped = preservedCapped,
                        listing = ListingState.Unavailable,
                        directory = nextDir,
                    )
                }
            },
        )
    }

    private fun fetchAllOffers(host: HostId) {
        for (offered in _state.value.availableProviders) {
            if (offerAsked[offered.provider] == null) fetchOffer(host, offered.provider)
        }
    }

    private fun fetchOffer(host: HostId, provider: String) {
        val runtimeSource = source ?: return
        offerJobs.remove(provider)?.cancel()
        offerGeneration += 1
        val gen = offerGeneration
        offerAsked[provider] = gen
        _state.update { state ->
            state.copy(offers = state.offers + (provider to OfferState.Asking))
        }
        offerJobs[provider] = scope.launch {
            val result = try {
                runtimeSource.hostCatalogue(host, provider)
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                Result.failure(RuntimeFailure(t.failureDescription))
            }
            applyOffer(host, provider, result, generation = gen)
        }
    }

    private fun applyOffer(
        host: HostId,
        provider: String,
        result: Result<Catalogue>,
        generation: Int,
    ) {
        if (offerAsked[provider] != generation || _state.value.machine != host) return
        val nextOffer = result.fold(
            onSuccess = { OfferState.Offered(it) },
            onFailure = { OfferState.Unavailable },
        )
        _state.update { state ->
            val updatedOffers = state.offers + (provider to nextOffer)
            val updatedSettings = if (state.provider == provider) {
                (nextOffer as? OfferState.Offered)?.catalogue?.let {
                    bridge.newAgentSettings(it, state.chosen)
                }
            } else {
                state.settings
            }
            state.copy(
                offers = updatedOffers,
                settings = updatedSettings,
            )
        }
    }

    private fun applyPinOptimistically(directory: Directory, pinned: Boolean) {
        val path = directory.path
        _state.update { state ->
            val (nextRepos, nextRecent, nextHistory) = mutatePinLists(
                repositories = state.repositories,
                recent = state.recent,
                history = state.history,
                directory = directory,
                pinned = pinned,
            )
            state.copy(
                repositories = nextRepos,
                recent = nextRecent,
                history = nextHistory,
                failure = null,
            )
        }
        unfilteredListing?.let { cached ->
            val (nextRepos, nextRecent, nextHistory) = mutatePinLists(
                repositories = cached.repositories,
                recent = cached.recent,
                history = cached.history,
                directory = directory,
                pinned = pinned,
            )
            unfilteredListing = cached.copy(
                repositories = nextRepos,
                recent = nextRecent,
                history = nextHistory,
            )
        }
    }

    private fun mutatePinLists(
        repositories: List<Directory>,
        recent: List<Directory>,
        history: List<Directory>,
        directory: Directory,
        pinned: Boolean,
    ): Triple<List<Directory>, List<Directory>, List<Directory>> {
        val path = directory.path
        return if (pinned) {
            val nextRepos = if (repositories.any { it.path == path }) repositories else repositories + directory
            Triple(
                nextRepos,
                recent.filterNot { it.path == path },
                history.filterNot { it.path == path },
            )
        } else {
            val nextRecent = if (recent.any { it.path == path }) recent else listOf(directory) + recent
            Triple(
                repositories.filterNot { it.path == path },
                nextRecent,
                history,
            )
        }
    }

    private fun cancelInFlight() {
        directoryGeneration += 1
        offerGeneration += 1
        offerAsked.clear()
        directoryJob?.cancel()
        directoryJob = null
        searchJob?.cancel()
        searchJob = null
        outsideJob?.cancel()
        outsideJob = null
        for (job in offerJobs.values) {
            job.cancel()
        }
        offerJobs.clear()
    }

    companion object {
        const val DIRECTORY_LIMIT: Int = 200
        const val DEFAULT_SEARCH_DEBOUNCE_MS: Long = 200L

        private val EMPTY_CATALOGUE = Catalogue(
            models = emptyList(),
            commands = emptyList(),
            permissions = emptyList(),
            modes = emptyList(),
            skills = emptyList(),
            newAgent = null,
        )
    }
}
