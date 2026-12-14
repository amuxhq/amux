package sh.amux.core.runtime

import sh.amux.fixtures.deviceFixture
import sh.amux.wire.ByteKey

import java.util.UUID
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.words.draftOf
import sh.amux.uistate.AgentKey
import sh.amux.wire.AgentNameProblem
import sh.amux.uistate.Attention
import sh.amux.wire.Catalogue
import sh.amux.appvalues.Directories
import sh.amux.appvalues.Directory
import sh.amux.wire.Filing
import sh.amux.uiview.FleetCard
import sh.amux.uiview.FilesDelta
import sh.amux.uiview.FilesProblem
import sh.amux.uiview.FleetRow
import sh.amux.uiview.FolderChoice
import sh.amux.uiview.FolderChoices
import sh.amux.appvalues.Capabilities
import sh.amux.appvalues.HostProvider
import sh.amux.appvalues.HostView
import sh.amux.wire.Kind
import sh.amux.appvalues.NewAgent
import sh.amux.uiview.NewAgentPick
import sh.amux.wire.OfferedMode
import sh.amux.wire.OfferedModel
import sh.amux.wire.OfferedPermission
import sh.amux.uiview.Offline
import sh.amux.uiview.Reach
import sh.amux.wire.RouteKind
import sh.amux.uiview.Repository
import sh.amux.uiview.RowState
import sh.amux.uiview.SecondLine
import sh.amux.appvalues.StartOutcome
import sh.amux.appvalues.HeldFile
import sh.amux.words.blob

@OptIn(ExperimentalCoroutinesApi::class)
class NewAgentStoreTest {
    private val deskId = HostId(UUID.fromString("11111111-1111-1111-1111-111111111111"))
    private val studioId = HostId(UUID.fromString("22222222-2222-2222-2222-222222222222"))
    private val awayId = HostId(UUID.fromString("33333333-3333-3333-3333-333333333333"))
    private val agentUuid = UUID.fromString("99999999-9999-9999-9999-999999999999")

    private val codexCatalogue = Catalogue(
        models = listOf(
            OfferedModel(
                value = "gpt-6-astra",
                displayName = "GPT-6-Astra",
                description = "Fast reasoning model",
                efforts = listOf("low", "high"),
                resolvedModel = "gpt-6-astra",
                defaultEffort = "low",
                default = false,
            ),
            OfferedModel(
                value = "gpt-6-sol",
                displayName = "GPT-6-Sol",
                description = "Compact model",
                efforts = listOf("low"),
                resolvedModel = "gpt-6-sol",
                defaultEffort = "low",
                default = false,
            ),
        ),
        commands = emptyList(),
        permissions = listOf(
            OfferedPermission(
                value = "default",
                displayName = "Default",
                normal = true,
                neverAsks = false,
                models = emptyList(),
            ),
            OfferedPermission(
                value = "auto",
                displayName = "Auto",
                normal = false,
                neverAsks = false,
                models = listOf("gpt-6-astra"),
            ),
        ),
        modes = listOf(
            OfferedMode(
                value = "default",
                displayName = "Default",
                normal = true,
                plans = false,
                holdsPermission = false,
                afterPermission = "",
                notPlanning = "",
            ),
            OfferedMode(
                value = "plan",
                displayName = "Plan",
                normal = false,
                plans = true,
                holdsPermission = false,
                afterPermission = "",
                notPlanning = "default",
            ),
        ),
        skills = emptyList(),
        newAgent = null,
    )

    private val claudeCatalogue = Catalogue(
        models = listOf(
            OfferedModel(
                value = "claude-sonnet",
                displayName = "Sonnet",
                description = "Balanced model",
                efforts = listOf("medium", "high"),
                resolvedModel = "claude-sonnet-4",
                defaultEffort = "medium",
                default = false,
            ),
        ),
        commands = emptyList(),
        permissions = listOf(
            OfferedPermission(
                value = "default",
                displayName = "Default",
                normal = true,
                neverAsks = false,
                models = emptyList(),
            ),
        ),
        modes = emptyList(),
        skills = emptyList(),
        newAgent = null,
    )

    private val relay = Repository(key = "amuxhq/relay", name = "relay", mark = "ry", tint = 1u, colour = 0x3B7DDDu)

    private val sampleDirectories = Directories(
        recent = listOf(Directory(path = "/src/scratch", name = "scratch", lastUsedMs = 1)),
        repositories = listOf(
            Directory(path = "/src/web", name = "web"),
            Directory(path = "/src/relay", name = "relay", repository = relay, lastUsedMs = 2),
        ),
    )

    private fun hostView(
        id: HostId,
        name: String,
        reach: Reach = Reach.Online(RouteKind.DIRECT),
        providers: List<HostProvider> = listOf(offered("claude", "Claude"), offered("codex", "Codex")),
    ): HostView = deviceFixture(
        hostId = id.bytes,
        name = name,
        reach = reach,
        providers = providers,
    )

    /** An agent a host lists, by its id and the name the host gives it. */
    private fun offered(provider: String, name: String, signedIn: Boolean? = true): HostProvider = HostProvider(
        provider = provider,
        name = name,
        signInHint = "",
        version = "",
        capabilities = Capabilities(
            stopsJob = true,
            resumable = true,
            sendsNow = true,
            images = true,
            passesUnknownCommands = true,
        ),
        signedIn = signedIn,
    )

    private fun fleetRow(
        host: HostId,
        name: String,
        folder: String,
        kind: Kind = Kind.CLAUDE,
        phaseSinceMs: Long = 1000L,
    ): FleetRow = FleetRow(
        card = FleetCard(
            agent = AgentKey(host = host.bytes, agent = ByteKey(ByteArray(16) { 5 })),
            name = name,
            handle = name,
            kind = kind,
            provider = if (kind == Kind.CODEX) "codex" else "claude",
            providerName = if (kind == Kind.CODEX) "Codex" else "Claude",
            attention = Attention.IDLE,
            state = RowState.Idle,
            folder = folder,
            phaseSinceMs = phaseSinceMs,
            host = "desk",
            hostReach = Reach.Online(RouteKind.DIRECT),
            place = folder.trimEnd('/').substringAfterLast('/'),
            placeAndDevice = folder.trimEnd('/').substringAfterLast('/'),
            familyAttention = Attention.IDLE,
            members = 1u,
            descendants = 0u,
            backgroundJobs = 0u,
            unseen = false,
            done = false,
            closeHeld = false,
            filing = Filing.OPEN,
            topLevel = true,
            native = false,
        ),
        secondLine = SecondLine.Blank,
    )

    private class FakeNewAgentSource : NewAgentSource {
        var catalogueHandler: suspend (HostId, String) -> Result<Catalogue> =
            { _, _ -> Result.failure(RuntimeFailure("no catalogue")) }
        var directoriesHandler: suspend (HostId) -> Result<Directories> =
            { Result.failure(RuntimeFailure("no directories")) }
        var pinHandler: suspend (HostId, String, Boolean) -> Result<Unit> =
            { _, _, _ -> Result.success(Unit) }
        var startHandler: (NewAgent) -> Result<AgentKey> =
            { Result.failure(RuntimeFailure("not configured")) }
        var answerHandler: suspend (AgentKey) -> Result<StartOutcome> =
            { agent -> Result.success(StartOutcome.Started(agent)) }

        var directoriesAsked = 0
        val looks = mutableListOf<ScriptedLook>()
        var filesFailure: RuntimeFailure? = null
        val pinCalls = mutableListOf<Triple<HostId, String, Boolean>>()
        val startRequests = mutableListOf<NewAgent>()

        override suspend fun hostCatalogue(host: HostId, provider: String): Result<Catalogue> =
            catalogueHandler(host, provider)

        override suspend fun directories(host: HostId): Result<Directories> {
            directoriesAsked += 1
            return directoriesHandler(host)
        }

        override suspend fun openFiles(host: HostId): Result<FilesSource> =
            filesFailure?.let { Result.failure(it) } ?: Result.success(ScriptedLook().also(looks::add))

        override suspend fun pinFolder(host: HostId, path: String, pinned: Boolean): Result<Unit> {
            pinCalls.add(Triple(host, path, pinned))
            return pinHandler(host, path, pinned)
        }

        var removeHandler: suspend (HostId, String) -> Result<Unit> = { _, _ -> Result.success(Unit) }

        override suspend fun removeFolder(host: HostId, path: String): Result<Unit> = removeHandler(host, path)

        override fun startAgent(agent: NewAgent): Result<AgentKey> {
            startRequests.add(agent)
            return startHandler(agent)
        }

        override suspend fun startAnswer(agent: AgentKey): Result<StartOutcome> = answerHandler(agent)
    }

    @Test
    fun autoSelectsFirstReadyHostPrefillsRecentDirectoryAndDeduplicatesLists() = runTest {
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            catalogueHandler = { _, provider ->
                when (provider) {
                    "claude" -> Result.success(claudeCatalogue)
                    "codex" -> Result.success(codexCatalogue)
                    else -> Result.failure(RuntimeFailure("unknown"))
                }
            }
        }
        val store = NewAgentStore(source = source, scope = this)

        store.open(
            hosts = listOf(
                hostView(awayId, "away-box", reach = Reach.Away),
                hostView(deskId, "desk"),
                hostView(studioId, "studio"),
            ),
        )
        advanceUntilIdle()

        val s = store.snapshot
        assertEquals(deskId, s.machine)
        assertEquals(ListingState.Ready, s.listing)
        assertEquals("/src/relay", s.directory)
        assertEquals(listOf("web", "relay"), s.repositories.map { it.name })
        assertEquals(listOf("scratch"), s.recent.map { it.name })
        assertTrue("the folder it starts in is a repository's", s.inRepository)
        assertEquals("", s.name)
        assertNull(s.nameProblem)
        assertTrue(s.ready)
        assertEquals(
            NewAgent(
                hostId = deskId.bytes,
                provider = "claude",
                folder = "/src/relay",
                name = "",
                effort = null,
                mode = null,
                model = null,
                newWorktree = false,
                permission = null,
            ),
            s.request,
        )
        store.close()
    }

    @Test
    fun realBridgeAppliesNewAgentSettingsAndPickRulesAndOnlyCodexCarriesMode() = runTest {
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            catalogueHandler = { _, provider ->
                if (provider == "codex") Result.success(codexCatalogue) else Result.success(claudeCatalogue)
            }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        advanceUntilIdle()

        store.selectProvider("codex")
        assertEquals(codexCatalogue, store.snapshot.catalogue)

        // Before picking a model, permissions scoped to a specific model are withheld.
        assertEquals(
            listOf("default"),
            store.snapshot.settings?.permissions?.map { it.value },
        )

        store.pick(NewAgentPick.Model("gpt-6-astra"))
        assertNull(store.snapshot.effort)
        assertEquals("low", store.snapshot.settings?.efforts?.firstOrNull { it.current }?.value)
        assertEquals(listOf("low", "high"), store.snapshot.settings?.efforts?.map { it.value })
        assertEquals(listOf("default", "auto"), store.snapshot.settings?.permissions?.map { it.value })
        assertEquals("default", store.snapshot.settings?.modes?.firstOrNull { it.current }?.value)

        store.pick(NewAgentPick.Effort("high"))
        store.pick(NewAgentPick.Permission("auto"))
        store.pick(NewAgentPick.Mode("plan"))
        store.setNewWorktree(true)

        assertEquals(
            NewAgent(
                hostId = deskId.bytes,
                provider = "codex",
                folder = "/src/relay",
                name = "",
                effort = "high",
                mode = "plan",
                model = "gpt-6-astra",
                newWorktree = true,
                permission = "auto",
            ),
            store.snapshot.request,
        )

        // Picking a model that does not support "auto" resets permission to "default" and effort back to default.
        store.pick(NewAgentPick.Model("gpt-6-sol"))
        assertNull(store.snapshot.effort)
        assertEquals("default", store.snapshot.permission)

        // Picking the normal mode leaves mode unset.
        store.pick(NewAgentPick.Mode("default"))
        assertNull(store.snapshot.mode)

        // Switching to Claude resets provider-specific choices and strips mode from request.
        store.selectProvider("claude")
        assertNull(store.snapshot.model)
        assertNull(store.snapshot.effort)
        assertNull(store.snapshot.permission)
        assertNull(store.snapshot.mode)
        assertNull(store.snapshot.request?.mode)
        store.close()
    }

    @Test
    fun liveNameValidationUsesRealBridgeAndBlocksInvalidNames() = runTest {
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            catalogueHandler = { _, _ -> Result.success(claudeCatalogue) }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        advanceUntilIdle()

        // Blank name is optional.
        store.updateName("   ")
        assertNull(store.snapshot.nameProblem)
        assertTrue(store.snapshot.ready)
        assertEquals("", store.snapshot.request?.name)

        // Valid lowercase hyphenated name passes.
        store.updateName("fix-auth-2")
        assertNull(store.snapshot.nameProblem)
        assertTrue(store.snapshot.ready)
        assertEquals("fix-auth-2", store.snapshot.request?.name)

        // Uppercase or spaces trigger Characters problem and block submission.
        store.updateName("Bad Name")
        assertEquals(AgentNameProblem.CHARACTERS, store.snapshot.nameProblem)
        assertFalse(store.snapshot.ready)
        assertNull(store.snapshot.request)

        // Over 64 characters triggers TooLong.
        store.updateName("a".repeat(65))
        assertEquals(AgentNameProblem.TOO_LONG, store.snapshot.nameProblem)
        assertFalse(store.snapshot.ready)

        // Clearing recovers readiness.
        store.updateName("")
        assertNull(store.snapshot.nameProblem)
        assertTrue(store.snapshot.ready)
        store.close()
    }

    @Test
    fun staleCatalogueAndDirectoryResponsesAreDroppedAfterHostSwitch() = runTest {
        val staleDirs = CompletableDeferred<Result<Directories>>()
        val staleCatalogue = CompletableDeferred<Result<Catalogue>>()
        val studioDirs = Directories(
            recent = listOf(Directory(path = "/studio/app", name = "app")),
            repositories = emptyList(),
        )

        val source = FakeNewAgentSource().apply {
            directoriesHandler = { host ->
                if (host == deskId) staleDirs.await() else Result.success(studioDirs)
            }
            catalogueHandler = { host, _ ->
                if (host == deskId) staleCatalogue.await() else Result.success(claudeCatalogue)
            }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk"), hostView(studioId, "studio")))
        runCurrent()

        // Switch to studio while desk responses are still in flight.
        store.selectHost(studioId)
        advanceUntilIdle()
        assertEquals(studioId, store.snapshot.machine)
        assertEquals("/studio/app", store.snapshot.directory)
        assertEquals(OfferState.Offered(claudeCatalogue), store.snapshot.offers["claude"])

        // Late responses from desk must not overwrite studio's state.
        staleDirs.complete(Result.success(sampleDirectories))
        staleCatalogue.complete(Result.success(codexCatalogue))
        advanceUntilIdle()

        assertEquals(studioId, store.snapshot.machine)
        assertEquals("/studio/app", store.snapshot.directory)
        assertEquals(OfferState.Offered(claudeCatalogue), store.snapshot.offers["claude"])
        store.close()
    }

    /** The host's own folders: [sampleDirectories] with whatever it has pinned among the repositories. */
    private fun hostListing(pinned: Set<String>): Directories {
        val all = sampleDirectories.repositories + sampleDirectories.recent
        return Directories(
            recent = sampleDirectories.recent.filter { it.path !in pinned },
            repositories = all.filter { it.path in pinned },
        )
    }

    @Test
    fun aFolderIsKeptOrNotAsTheHostSaysAndARefusalSaysWhy() = runTest {
        var failNextPin = false
        val hostPinned = mutableSetOf("/src/web", "/src/relay")
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(hostListing(hostPinned)) }
            catalogueHandler = { _, _ -> Result.success(claudeCatalogue) }
            pinHandler = { _, path, pinned ->
                if (failNextPin) {
                    Result.failure(RuntimeFailure("disk read-only"))
                } else {
                    if (pinned) hostPinned.add(path) else hostPinned.remove(path)
                    Result.success(Unit)
                }
            }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        advanceUntilIdle()

        val scratch = "/src/scratch"
        assertFalse(store.snapshot.isPinned(scratch))
        store.pinFolder(scratch, pinned = true)
        advanceUntilIdle()
        assertTrue(store.snapshot.isPinned(scratch))
        assertTrue(store.snapshot.recent.isEmpty())
        assertEquals(listOf(Triple(deskId, scratch, true)), source.pinCalls)

        failNextPin = true
        store.pinFolder(scratch, pinned = false)
        advanceUntilIdle()
        assertTrue(store.snapshot.isPinned(scratch))
        assertEquals("disk read-only", store.snapshot.failure)
        store.close()
    }

    @Test
    fun aFolderIsTakenOffTheListAndStaysIfTheHostRefuses() = runTest {
        var recent = listOf("app", "notes").map { Directory(path = "/src/$it", name = it) }
        var refuses = false
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ ->
                Result.success(Directories(recent = recent, repositories = emptyList()))
            }
            catalogueHandler = { _, _ -> Result.success(claudeCatalogue) }
            removeHandler = { _, path ->
                if (refuses) {
                    Result.failure(RuntimeFailure("disk read-only"))
                } else {
                    recent = recent.filterNot { it.path == path }
                    Result.success(Unit)
                }
            }
        }
        val store = NewAgentStore(source = source, scope = this)
        // An agent in the fleet works there: the host's word is still what is listed.
        store.open(
            hosts = listOf(hostView(deskId, "desk")),
            rows = listOf(fleetRow(deskId, "agent-1", "/src/notes", kind = Kind.CODEX, phaseSinceMs = 5000L)),
        )
        advanceUntilIdle()
        val (app, notes) = recent

        refuses = true
        store.removeFolder(notes.path)
        advanceUntilIdle()
        assertEquals(listOf(app, notes), store.snapshot.recent)
        assertEquals("disk read-only", store.snapshot.failure)

        refuses = false
        store.removeFolder(notes.path)
        store.removeFolder(app.path)
        advanceUntilIdle()
        assertEquals(emptyList<Directory>(), recent)
        store.open(
            hosts = listOf(hostView(deskId, "desk")),
            rows = listOf(fleetRow(deskId, "agent-1", "/src/notes", kind = Kind.CODEX, phaseSinceMs = 5000L)),
        )
        advanceUntilIdle()
        assertEquals("a host that lists none has none", emptyList<Directory>(), store.snapshot.recent)
        store.close()
    }

    @Test
    fun aListingAskedForBeforeAPinCannotUndoIt() = runTest {
        val hostPinned = mutableSetOf("/src/web", "/src/relay")
        val held = CompletableDeferred<Unit>()
        val source = FakeNewAgentSource().apply {
            // Each listing is what the host held when it was asked for.
            directoriesHandler = { _ ->
                val asked = hostListing(hostPinned.toSet())
                held.await()
                Result.success(asked)
            }
            catalogueHandler = { _, _ -> Result.success(claudeCatalogue) }
            pinHandler = { _, path, pinned ->
                if (pinned) hostPinned.add(path) else hostPinned.remove(path)
                Result.success(Unit)
            }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        runCurrent()
        assertEquals(1, source.directoriesAsked)

        store.pinFolder("/src/scratch", pinned = true)
        runCurrent()
        held.complete(Unit)
        advanceUntilIdle()

        assertTrue("the listing from before the pin must not unpin it", store.snapshot.isPinned("/src/scratch"))
        assertEquals("the host is asked again once the pin lands", 2, source.directoriesAsked)
        assertEquals(ListingState.Ready, store.snapshot.listing)
        store.close()
    }

    /** With a host that lists nothing, the folder the last agent worked in there is still the one offered. */
    @Test
    fun aHostThatListsNothingStillStartsWhereTheLastAgentDid() = runTest {
        val store = NewAgentStore(source = FakeNewAgentSource(), scope = this)
        store.open(
            hosts = listOf(hostView(deskId, "desk")),
            rows = listOf(fleetRow(deskId, "agent-1", "/Users/ada/work/api", kind = Kind.CODEX, phaseSinceMs = 5000L)),
        )
        advanceUntilIdle()
        assertEquals(ListingState.Unavailable, store.snapshot.listing)
        assertEquals("codex", store.snapshot.provider)
        assertEquals("/Users/ada/work/api", store.snapshot.directory)
        store.close()
    }

    @Test
    fun theFolderIsFoundByWordsOrWalkedToAndTakenWithWhatItIs() = runTest {
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            catalogueHandler = { _, _ -> Result.success(claudeCatalogue) }
            startHandler = { Result.success(AgentKey(host = deskId.bytes, agent = HostId(agentUuid).bytes)) }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        advanceUntilIdle()
        store.setNewWorktree(true)
        store.setBrowsing(true)
        advanceUntilIdle()
        val look = source.looks.single()
        look.tell(FilesDelta(folders = emptyList(), marks = emptyList(), choices = choices("notes")))
        assertEquals(listOf("notes"), store.snapshot.choices?.recent?.map { it.path })

        store.searchFolders("~/no")
        assertEquals("~/no", store.snapshot.folderWords)
        // Walking into a folder puts away what was typed to reach it.
        store.walkTo("/home/ada")
        assertEquals("", store.snapshot.folderWords)
        store.walkTo(null)
        assertEquals(listOf("" to null, "~/no" to null, "" to "/home/ada", "" to null), look.chosen)

        store.chooseDirectory("/home/ada/notes", inRepository = false)
        assertFalse(store.snapshot.browsing)
        assertNull(store.snapshot.choices)
        assertTrue(look.closed)
        assertEquals("/home/ada/notes", store.snapshot.request?.folder)
        assertFalse("there is no repository to make a workspace from", store.snapshot.request!!.newWorktree)

        store.chooseDirectory("/src/relay", inRepository = true)
        assertTrue(store.snapshot.request!!.newWorktree)
        store.close()
    }

    @Test
    fun aDeviceWhoseFilesCannotBeOpenedSaysWhyAndCanBeAskedAgain() = runTest {
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            filesFailure = RuntimeFailure("nothing is running")
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        store.setBrowsing(true)
        advanceUntilIdle()
        assertEquals(FilesProblem.Failed("nothing is running"), store.snapshot.choices?.problem)

        // Asked again, the files are opened again.
        source.filesFailure = null
        store.searchFolders("")
        advanceUntilIdle()
        assertEquals(listOf("" to null), source.looks.single().chosen)
        store.close()
    }

    private fun choices(recent: String) = FolderChoices(
        words = "", inside = null, above = null, folders = emptyList(),
        recent = listOf(
            FolderChoice(path = recent, shown = recent, name = emptyList(), takes = true, inRepository = false, mark = null),
        ),
        take = null, missing = null, problem = null, loading = false,
    )

    @Test
    fun aStartIsNotMadeTwiceAndARefusalKeepsTheMessageAndSaysWhyUntilTheHostIsBack() = runTest {
        val key = AgentKey(host = deskId.bytes, agent = HostId(agentUuid).bytes)
        val attached = HeldFile(hash = ByteKey(byteArrayOf(7)), bytes = byteArrayOf(1, 2))
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            catalogueHandler = { _, _ -> Result.success(claudeCatalogue) }
            startHandler = { Result.success(key) }
        }
        source.answerHandler = { agent ->
            // With it comes what was written and attached in its chat meanwhile.
            val asked = source.startRequests.last().copy(
                first = draftOf("Say hello\nand goodbye"),
                files = listOf(attached),
            )
            Result.success(StartOutcome.Refused(agent, "host is away", asked))
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        advanceUntilIdle()
        store.compose(draftOf("Say hello"))

        assertEquals(key, store.start())
        assertTrue(store.snapshot.starting)
        assertFalse(store.snapshot.ready)

        // A second press while the first is under way starts nothing.
        assertNull(store.start())
        assertEquals(1, source.startRequests.size)

        assertFalse(store.started(key))
        assertFalse(store.snapshot.starting)
        assertEquals("host is away", store.snapshot.failure)
        assertEquals(draftOf("Say hello\nand goodbye"), store.snapshot.message)
        assertArrayEquals(attached.bytes, store.snapshot.files[attached.hash])

        // Host goes offline then back online -> stale offline failure clears.
        store.syncHosts(listOf(hostView(deskId, "desk", reach = Reach.Offline(Offline.PLAIN))))
        assertFalse(store.snapshot.ready)
        store.syncHosts(listOf(hostView(deskId, "desk", reach = Reach.Online(RouteKind.DIRECT))))
        assertNull(store.snapshot.failure)
        assertTrue(store.snapshot.ready)

        // Tried again, the host makes it.
        source.answerHandler = { agent -> Result.success(StartOutcome.Started(agent)) }
        assertEquals(key, store.start())
        assertTrue(store.started(key))
        assertNull(store.snapshot.failure)

        // One that cannot even be asked for opens no chat, and says why.
        source.startHandler = { Result.failure(RuntimeFailure("nothing is running")) }
        assertNull(store.start())
        assertFalse(store.snapshot.starting)
        assertEquals("nothing is running", store.snapshot.failure)
        store.close()
    }

    @Test
    fun offlineToOnlineTransitionReloadsMissingDirectoriesAndCatalogues() = runTest {
        var online = false
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ ->
                if (online) Result.success(sampleDirectories) else Result.failure(RuntimeFailure("offline"))
            }
            catalogueHandler = { _, provider ->
                if (!online) {
                    Result.failure(RuntimeFailure("offline"))
                } else if (provider == "codex") {
                    Result.success(codexCatalogue)
                } else {
                    Result.success(claudeCatalogue)
                }
            }
        }
        val store = NewAgentStore(source = source, scope = this)

        // Open explicitly targeting an offline host: no initial fetches succeed.
        store.open(
            hosts = listOf(hostView(deskId, "desk", reach = Reach.Offline(Offline.PLAIN))),
            initialHost = deskId,
        )
        advanceUntilIdle()
        assertEquals(ListingState.None, store.snapshot.listing)
        assertTrue(store.snapshot.offers.isEmpty())

        // Host comes online -> store automatically fetches directories and catalogues.
        online = true
        store.syncHosts(listOf(hostView(deskId, "desk", reach = Reach.Online(RouteKind.DIRECT))))
        advanceUntilIdle()
        assertEquals(ListingState.Ready, store.snapshot.listing)
        assertEquals("/src/relay", store.snapshot.directory)
        assertEquals(OfferState.Offered(claudeCatalogue), store.snapshot.offers["claude"])
        assertEquals(OfferState.Offered(codexCatalogue), store.snapshot.offers["codex"])
        store.close()
    }

    @Test
    fun editingProviderSettingsLocksProviderAgainstSubsequentFleetUpdates() = runTest {
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            catalogueHandler = { _, provider ->
                if (provider == "codex") Result.success(codexCatalogue) else Result.success(claudeCatalogue)
            }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        advanceUntilIdle()
        assertEquals("claude", store.snapshot.provider)

        // Edit a Claude setting without tapping the provider picker.
        store.pick(NewAgentPick.Model("claude-sonnet"))
        assertEquals("claude-sonnet", store.snapshot.model)

        // A newer Codex fleet row must not hijack the draft mid-edit.
        store.remember(
            listOf(fleetRow(deskId, "codex-1", "/src/codex", kind = Kind.CODEX, phaseSinceMs = 99_999L)),
        )
        assertEquals("claude", store.snapshot.provider)
        assertEquals("claude-sonnet", store.snapshot.model)
        store.close()
    }

    @Test
    fun closeCancelsInFlightRequestsWithoutWritingUnavailableState() = runTest {
        val dirsGate = CompletableDeferred<Result<Directories>>()
        val catGate = CompletableDeferred<Result<Catalogue>>()
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> dirsGate.await() }
            catalogueHandler = { _, _ -> catGate.await() }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        runCurrent()
        assertEquals(ListingState.Asking, store.snapshot.listing)

        store.close()
        advanceUntilIdle()
        assertEquals(ListingState.Asking, store.snapshot.listing)
        assertEquals(OfferState.Asking, store.snapshot.offers["claude"])
    }

    @Test
    fun aFirstMessageHoldsItsFilesUntilTheAgentRuns() = runTest {
        val store = NewAgentStore(source = FakeNewAgentSource(), scope = this)
        store.compose(draftOf("Fix the overflow in  please"))

        val picture = PickedAttachment(data = byteArrayOf(1, 2, 3), name = "sheet.png", mime = "image/png", image = true)
        val taken = store.take(picture, at = "Fix the overflow in ".length)
        assertNotNull(taken)
        val blob = (taken as DraftAttachment.Image).v1
        assertEquals(
            Draft(
                listOf(DraftPart.Text("Fix the overflow in "), DraftPart.Attachment(taken), DraftPart.Text(" please")),
            ),
            store.snapshot.message,
        )
        assertEquals("named by its bytes, as its host will name it", blobNaming(picture.data, "sheet.png", "image/png"), blob)
        assertTrue(store.snapshot.files.containsKey(blob.hash))

        // Taken out of the message, its bytes stay, so an undo that puts the
        // chip back has them.
        val withPicture = store.snapshot.message
        store.compose(draftOf("Fix the overflow in  please"))
        assertTrue(store.snapshot.files.containsKey(blob.hash))
        store.compose(withPicture)
        assertTrue(store.snapshot.files.containsKey(blob.hash))
        store.compose(draftOf("Fix the overflow in  please"))

        // One over every agent's limit is refused, saying why.
        val huge = PickedAttachment(data = ByteArray(1), name = "huge.bin", mime = "application/octet-stream", image = false)
        assertTrue(store.refuse(huge.name))
        assertTrue("huge.bin" in store.snapshot.refusal.orEmpty())
        // Said until the person writes on.
        store.compose(draftOf("Fix it"))
        assertNull(store.snapshot.refusal)
        store.close()
    }

    @Test
    fun theAgentIsStartedWithItsFirstMessageAndOnlyTheFilesItStillNames() = runTest {
        val key = AgentKey(host = deskId.bytes, agent = HostId(agentUuid).bytes)
        val source = FakeNewAgentSource().apply {
            directoriesHandler = { _ -> Result.success(sampleDirectories) }
            catalogueHandler = { _, _ -> Result.success(claudeCatalogue) }
            startHandler = { Result.success(key) }
        }
        val store = NewAgentStore(source = source, scope = this)
        store.open(hosts = listOf(hostView(deskId, "desk")))
        advanceUntilIdle()
        store.compose(draftOf("Compare  and "))
        val kept = PickedAttachment(data = byteArrayOf(1), name = "kept.png", mime = "image/png", image = true)
        val dropped = PickedAttachment(data = byteArrayOf(2), name = "dropped.png", mime = "image/png", image = true)
        val keptChip = store.take(kept, at = "Compare ".length)!!
        store.take(dropped, at = null)
        // The second chip is deleted again.
        store.compose(Draft(listOf(DraftPart.Text("Compare "), DraftPart.Attachment(keptChip), DraftPart.Text(" and "))))

        assertEquals(key, store.start())

        val request = source.startRequests.single()
        assertEquals(
            Draft(listOf(DraftPart.Text("Compare "), DraftPart.Attachment(keptChip), DraftPart.Text(" and"))),
            request.first,
        )
        assertEquals(listOf(keptChip.blob?.hash), request.files.map { it.hash })
        assertArrayEquals(kept.data, request.files.single().bytes)
        store.close()
    }
}
