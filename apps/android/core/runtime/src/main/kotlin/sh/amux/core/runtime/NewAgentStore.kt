package sh.amux.core.runtime

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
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
import sh.amux.uiview.FilesProblem
import sh.amux.uiview.FleetRow
import sh.amux.uiview.FolderChoice
import sh.amux.uiview.FolderChoices
import sh.amux.appvalues.HostProvider
import sh.amux.appvalues.HostView
import sh.amux.appvalues.NewAgent
import sh.amux.uiview.NewAgentChoices
import sh.amux.uiview.NewAgentPick
import sh.amux.uiview.SettingsView
import sh.amux.appvalues.HeldFile
import sh.amux.appvalues.StartOutcome
import sh.amux.words.likelyFolders
import sh.amux.words.local
import sh.amux.words.online

/**
 * Runtime seam consumed by [NewAgentStore] so the store can be tested without
 * opening an embedded profile while delegating directly to [Profile] in app
 * wiring.
 */
interface NewAgentSource {
    suspend fun hostCatalogue(host: HostId, provider: String): Result<Catalogue>

    /** The folders used at [host], for the one to start in. */
    suspend fun directories(host: HostId): Result<Directories>

    /** Looks through the folders at [host], for another to start in. */
    suspend fun openFiles(host: HostId): Result<FilesSource>
    suspend fun pinFolder(host: HostId, path: String, pinned: Boolean): Result<Unit>
    suspend fun removeFolder(host: HostId, path: String): Result<Unit>
    /** Starts an agent; its chat opens at once on the key this returns. */
    fun startAgent(agent: NewAgent): Result<AgentKey>
    /** What the host answered the start of [agent], once it has. */
    suspend fun startAnswer(agent: AgentKey): Result<StartOutcome>
}

private const val DIRECTORY_LIMIT: UInt = 200u

/** Wraps a live [Profile] as a [NewAgentSource]. */
fun Profile.asNewAgentSource(): NewAgentSource = object : NewAgentSource {
    override suspend fun hostCatalogue(host: HostId, provider: String): Result<Catalogue> =
        hostCatalogue(hostId = host.bytes, provider = provider)

    override suspend fun directories(host: HostId): Result<Directories> =
        directories(hostId = host.bytes, query = "", limit = DIRECTORY_LIMIT)

    override suspend fun openFiles(host: HostId): Result<FilesSource> = try {
        Result.success(openFiles(FilesOf(host.bytes)))
    } catch (f: RuntimeFailure) {
        Result.failure(f)
    }

    override suspend fun pinFolder(host: HostId, path: String, pinned: Boolean): Result<Unit> =
        pinFolder(hostId = host.bytes, path = path, pinned = pinned)

    override suspend fun removeFolder(host: HostId, path: String): Result<Unit> =
        removeFolder(hostId = host.bytes, path = path)

    // Qualified: unqualified, each call is this override itself, and
    // starting an agent recurses until the stack overflows.
    override fun startAgent(agent: NewAgent): Result<AgentKey> =
        this@asNewAgentSource.startAgent(agent)

    override suspend fun startAnswer(agent: AgentKey): Result<StartOutcome> =
        this@asNewAgentSource.startAnswer(agent)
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
    /** The folder the agent starts in; empty until one is known or chosen. */
    val directory: String = "",
    /** [directory] is in a repository, where the agent can have a workspace of its own. */
    val inRepository: Boolean = false,
    /** Choosing the folder: the page is open, with what was typed on it and what that offers. */
    val browsing: Boolean = false,
    val folderWords: String = "",
    val choices: FolderChoices? = null,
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
                newWorktree = newWorktree && inRepository,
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
) {
    private val _state = MutableStateFlow(NewAgentState())
    val state: StateFlow<NewAgentState> = _state.asStateFlow()

    val snapshot: NewAgentState
        get() = _state.value

    private var worked: Map<HostId, List<Directory>> = emptyMap()
    private var offerGeneration: Int = 0
    private val offerAsked: MutableMap<String, Int> = mutableMapOf()
    private var machineOnline: Boolean? = null
    private var providerPicked: Boolean = false

    /** The agent most recently at work in the fleet: the one to start with wherever the host offers it. */
    private var usual: String? = null
    private var directoryJob: Job? = null
    private var lookJob: Job? = null
    private var look: FilesSource? = null

    /** The folder walked to while choosing one. */
    private var walkedTo: String? = null
    private val offerJobs: MutableMap<String, Job> = mutableMapOf()

    /**
     * Opens a fresh New Agent flow. Automatically selects [initialHost] if
     * given, else the first online paired host (preferring one advertising
     * providers), in [folder] if given. When [source] is provided and a host is selected, directory
     * listings and provider catalogues are fetched automatically.
     */
    fun open(
        hosts: List<HostView> = emptyList(),
        initialHost: HostId? = null,
        rows: List<FleetRow> = emptyList(),
        folder: FolderChoice? = null,
    ) {
        cancelInFlight()
        val chosenHost = pickInitialHost(hosts, initialHost)
        val hostView = chosenHost?.let { id -> hosts.firstOrNull { it.id == id } }
        machineOnline = hostView?.online
        providerPicked = false
        usual = null

        _state.value = NewAgentState(
            hosts = hosts,
            machine = chosenHost,
            directory = folder?.path.orEmpty(),
            inRepository = folder?.inRepository == true,
        )

        if (rows.isNotEmpty()) {
            remember(rows)
        }
        reconcileProviderForHost(hostView)

        if (chosenHost != null && source != null && (hostView == null || hostView.online)) {
            fetchDirectories(chosenHost)
            fetchAllOffers(chosenHost)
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
            fetchDirectories(host)
        }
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

        _state.update { state ->
            state.copy(
                machine = host,
                listing = ListingState.None,
                repositories = emptyList(),
                recent = emptyList(),
                directory = "",
                inRepository = false,
                browsing = false,
                folderWords = "",
                choices = null,
                offers = emptyMap(),
                chosen = NewAgentChoices(),
                settings = null,
                failure = null,
            )
        }
        reconcileProviderForHost(hostView)

        if (source != null && (hostView == null || hostView.online)) {
            fetchDirectories(host)
            fetchAllOffers(host)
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
        _state.update { it.copy(failure = null) }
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

    /**
     * Opens the page that chooses a folder, on those used at the chosen
     * host, or puts it away. The look through the host's folders lasts as
     * long as the page.
     */
    fun setBrowsing(open: Boolean) {
        stopLooking()
        _state.update { it.copy(browsing = open, folderWords = "", choices = null) }
        if (open) openLook()
    }

    private fun openLook() {
        val host = _state.value.machine ?: return
        val runtimeSource = source ?: return
        lookJob = scope.launch {
            runtimeSource.openFiles(host).fold(
                onSuccess = { opened ->
                    look = opened
                    opened.follow { delta ->
                        delta.choices?.let { choices -> _state.update { it.copy(choices = choices) } }
                    }
                    opened.chooseFolder(_state.value.folderWords, walkedTo)
                },
                onFailure = { failure ->
                    val problem = FilesProblem.Failed(failure.failureDescription)
                    _state.update { it.copy(choices = noChoices(problem)) }
                },
            )
        }
    }

    private fun stopLooking() {
        lookJob?.cancel()
        lookJob = null
        look?.close()
        look = null
        walkedTo = null
    }

    /**
     * Looks for a folder by [words]: part of one used before, or a path. The
     * same words again ask once more for what could not be read.
     */
    fun searchFolders(words: String) {
        _state.update { it.copy(folderWords = words) }
        val open = look
        when {
            open != null -> open.chooseFolder(words, walkedTo)
            lookJob?.isActive != true -> openLook()
        }
    }

    /** Looks inside the folder at [path], or with none goes back to those used before. */
    fun walkTo(path: String?) {
        walkedTo = path
        _state.update { it.copy(folderWords = "") }
        look?.chooseFolder("", path)
    }

    /** Takes [path] to start in, and puts the page that chose it away. */
    fun chooseDirectory(path: String, inRepository: Boolean) {
        _state.update { it.copy(directory = path, inRepository = inRepository, failure = null) }
        if (_state.value.browsing) setBrowsing(false)
    }

    /** Keeps the folder at [path] among the chosen host's repositories, or takes it out of them. */
    fun pinFolder(path: String, pinned: Boolean) = changeFolders { host -> pinFolder(host, path, pinned) }

    /** Takes the folder at [path] off the chosen host's recent ones, until an agent starts there again. */
    fun removeFolder(path: String) = changeFolders { host -> removeFolder(host, path) }

    /** Sends a change to the host's folders, and lists them as it keeps them now; a refusal says why. */
    private fun changeFolders(send: suspend NewAgentSource.(HostId) -> Result<Unit>) {
        val host = _state.value.machine ?: return
        val runtimeSource = source ?: return
        _state.update { it.copy(failure = null) }
        scope.launch {
            val result = runtimeSource.send(host)
            if (_state.value.machine != host) return@launch
            result.onFailure { error -> _state.update { it.copy(failure = error.failureDescription) } }
            fetchDirectories(host)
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
     * Starts the agent: the key its chat opens on at once, while its host
     * makes it; [started] hears how that went. Null when it cannot start,
     * or one is starting already.
     */
    fun start(): AgentKey? {
        val current = _state.value
        if (source == null) return null
        val req = current.request ?: return null
        val first = current.message.trimmed().takeUnless { it.isBlank }
        val files = first?.attachments.orEmpty().mapNotNull { attachment ->
            val hash = attachment.blob?.hash ?: return@mapNotNull null
            current.files[hash]?.let { bytes -> HeldFile(hash = hash, bytes = bytes) }
        }
        val started = source.startAgent(req.copy(first = first, files = files))
        _state.update {
            it.copy(starting = started.isSuccess, failure = started.exceptionOrNull()?.failureDescription)
        }
        return started.getOrNull()
    }

    /**
     * Waits for the host's answer to the start of [agent]: whether it was
     * made, as one whose answer was lost may have been. If not, [NewAgentState.failure] says why, with everything
     * chosen and written kept, what was written and attached in its chat
     * meanwhile after the first message, for the person to try again.
     */
    suspend fun started(agent: AgentKey): Boolean {
        val answer = checkNotNull(source) { "nothing starts without a source" }.startAnswer(agent)
        val refused = answer.getOrNull() as? StartOutcome.Refused
        val failure = refused?.reason ?: answer.exceptionOrNull()?.failureDescription
        _state.update {
            it.copy(
                starting = false,
                failure = failure,
                message = refused?.asked?.first ?: it.message,
                files = it.files + refused?.asked?.files.orEmpty().associate { file -> file.hash to file.bytes },
            )
        }
        return failure == null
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

    private fun fetchDirectories(host: HostId) {
        val runtimeSource = source ?: return
        directoryJob?.cancel()
        if (_state.value.listing != ListingState.Ready) {
            _state.update { it.copy(listing = ListingState.Asking) }
        }
        directoryJob = scope.launch {
            val listed = runtimeSource.directories(host)
            if (_state.value.machine != host) return@launch
            listed.fold(
                onSuccess = { show(it.recent, it.repositories, ListingState.Ready) },
                onFailure = { show(worked[host].orEmpty(), emptyList(), ListingState.Unavailable) },
            )
        }
    }

    /** Shows the folders used at the host, starting in the likeliest until another is chosen. */
    private fun show(recent: List<Directory>, repositories: List<Directory>, listing: ListingState) =
        _state.update { state ->
            val kept = repositories.map { it.path }.toSet()
            val lately = recent.filter { it.path !in kept }
            val start = likelyFolders(lately, repositories).firstOrNull().takeIf { state.directory.isEmpty() }
            state.copy(
                repositories = repositories,
                recent = lately,
                listing = listing,
                directory = start?.path ?: state.directory,
                inRepository = start?.let { it.repository != null } ?: state.inRepository,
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

    private fun cancelInFlight() {
        offerGeneration += 1
        offerAsked.clear()
        directoryJob?.cancel()
        directoryJob = null
        stopLooking()
        for (job in offerJobs.values) {
            job.cancel()
        }
        offerJobs.clear()
    }

    companion object {
        private fun noChoices(problem: FilesProblem) = FolderChoices(
            words = "",
            folders = emptyList(),
            recent = emptyList(),
            problem = problem,
            loading = false,
        )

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
