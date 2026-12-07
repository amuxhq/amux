package sh.amux.core.runtime

import sh.amux.wire.ByteKey

import java.nio.file.Files
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.appvalues.ActOutcome
import sh.amux.uistate.AgentKey
import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.appvalues.AskMoved
import sh.amux.uiview.AttachmentView
import sh.amux.wire.BlobRef
import sh.amux.uiview.CallPhase
import sh.amux.uiview.CardState
import sh.amux.wire.ChangeTotals
import sh.amux.uiview.Changeability
import sh.amux.uiview.ChangedFile
import sh.amux.uiview.Changes
import sh.amux.uiview.ChatAgents
import sh.amux.appvalues.ChatDelta
import sh.amux.appvalues.ChatFrame
import sh.amux.appvalues.Capabilities
import sh.amux.uiview.Placement
import sh.amux.appvalues.ProviderLabel
import sh.amux.uiview.ClientCommand
import sh.amux.appvalues.CommandOutcome
import sh.amux.uiview.CommandView
import sh.amux.uiview.Comparison
import sh.amux.uistate.Composer
import sh.amux.uiview.ComposerView
import sh.amux.uistate.Connection
import sh.amux.uiview.ControlsSummary
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.uistate.ExitCause
import sh.amux.uiview.FieldProblem
import sh.amux.uiview.FileStatus
import sh.amux.uiview.Folder
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FormField
import sh.amux.uiview.FormFieldKind
import sh.amux.uiview.FormValue
import sh.amux.wire.Git
import sh.amux.uiview.GroupState
import sh.amux.uiview.GroupView
import sh.amux.uistate.InputState
import sh.amux.uistate.JobStop
import sh.amux.appvalues.KeysMoved
import sh.amux.wire.Kind
import sh.amux.uiview.Lands
import sh.amux.uiview.ModelChoice
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.Overview
import sh.amux.appvalues.PageOutcome
import sh.amux.uistate.PhaseView
import sh.amux.uiview.QuestionResponse
import sh.amux.uiview.QueuedRow
import sh.amux.uistate.Refusal
import sh.amux.uistate.RefusalReason
import sh.amux.uiview.RefusedPrompt
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.uiview.Run
import sh.amux.uiview.RunCounts
import sh.amux.uiview.Markdown
import sh.amux.uiview.ProsePart
import sh.amux.uiview.Segment
import sh.amux.appvalues.SendOutcome
import sh.amux.uiview.SentPrompt
import sh.amux.uiview.SettingChange
import sh.amux.uiview.Splice
import sh.amux.uiview.TurnEnding
import sh.amux.uiview.TurnLine
import sh.amux.uiview.SettingsView
import sh.amux.uiview.SubagentGroup
import sh.amux.uiview.Underway
import sh.amux.uistate.Waiting
import sh.amux.uiview.AgentStanding
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AskEvent
import sh.amux.uiview.AskMode
import sh.amux.uiview.AskSpec
import sh.amux.uiview.AskSpecBody
import sh.amux.uiview.AskSubmit
import sh.amux.uiview.QuestionDraftItem
import sh.amux.uiview.QuestionSpec
import sh.amux.uiview.StandingCount
import sh.amux.uiview.SubagentGroupSummary
import sh.amux.words.ChatWords
import sh.amux.words.EMPTY_GROUP_STATE
import sh.amux.words.agentStandingOf
import sh.amux.words.nativeStop
import sh.amux.words.subagentGroupStanding
import sh.amux.words.subagentGroupState
import org.junit.Assert.assertNotSame
import sh.amux.uiview.SentReviewRef
import sh.amux.uiview.ReviewEmpty
import sh.amux.uiview.ReviewBanner
import sh.amux.appvalues.ReviewOutcome
import sh.amux.appvalues.ReviewChange
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.ReviewChip

@OptIn(ExperimentalCoroutinesApi::class)
/** The rows the fake hands over for each page older. */
private const val PAGE = 24

class ChatModelTest {
    // Runs what a model launches at once, for tests that never wait on it.
    private val idle = CoroutineScope(Dispatchers.Unconfined)

    private data class ChatChanges(
        val keys: MutableList<String> = mutableListOf(),
        var reloaded: Boolean = false,
        var session: Boolean = false,
    )

    private class FakeChat(
        rows: List<Row>,
        var current: ChatFrame,
    ) : ChatSource {
        val ordered = rows.toMutableList()
        var card: AskCard? = null
        var pending = ChatChanges()
        val fetched = mutableListOf<List<String>>()
        val paged = mutableListOf<Int>()
        val earlier = mutableListOf<Row>()
        val sent = mutableListOf<Draft>()
        val resumed = mutableListOf<Draft>()
        val withdrawn = mutableListOf<ByteKey>()
        val sentNow = mutableListOf<ByteKey>()
        val discarded = mutableListOf<ByteKey>()
        val toggled = mutableListOf<String>()
        val groupsToggled = mutableListOf<String>()
        val answeredChoices = mutableListOf<Triple<String, Int, String?>>()
        val responded = mutableListOf<List<QuestionResponse>>()
        val replied = mutableListOf<String>()
        val submittedForms = mutableListOf<List<FormValue>>()
        val drafts = mutableMapOf<ByteKey, Draft>()
        var interrupts = 0

        /** When set, an interrupt waits for this before it answers. */
        var interruptAnswer: CompletableDeferred<ActOutcome?>? = null
        val stopped = mutableListOf<String>()
        var agents = ChatAgents(emptyList(), emptyList(), EMPTY_GROUP_STATE)
        var facts: Overview? = null
        var offered: SettingsView? = null
        val changed = mutableListOf<SettingChange>()
        val listings = mutableListOf<Comparison>()
        var files: Changes? = null
        var overviewGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null
        var overviewFailure: RuntimeFailure? = null
        val draftEvents = mutableListOf<String>()
        var cap = Int.MAX_VALUE
        val follows = mutableListOf<Boolean>()
        var following = true
        val held = mutableListOf<Row>()
        var pageOutcomeOverride: PageOutcome? = null
        var blobFailure: RuntimeFailure? = null
        /** What the shared layer would say refusing an attachment, by its name. */
        val refusals = mutableMapOf<String, String>()
        val stored = mutableListOf<String>()
        val landed = mutableMapOf<ByteKey, ByteArray>()
        val failedFetches = mutableSetOf<ByteKey>()
        val fetchedAgain = mutableListOf<ByteKey>()
        var initialKeptDraft: Draft? = null
        val keptDrafts = mutableListOf<Draft>()
        val commands = mutableListOf<Draft>()
        var commandOutcome: CommandOutcome? = CommandOutcome.Send

        private var sentKeys: List<String> = emptyList()
        private var sentFrame: ChatFrame? = null
        private var hasSentCard = false
        private var sentCard: AskCard? = null
        private var hasSentFacts = false
        private var sentFacts: Overview? = null
        private var hasSentOffered = false
        private var sentOffered: SettingsView? = null
        private var sentAgents: ChatAgents? = null

        override fun opening(): ChatDelta {
            pending = ChatChanges()
            sentKeys = ordered.map { it.id }
            sentFrame = current
            hasSentCard = true
            sentCard = card
            hasSentFacts = true
            sentFacts = facts
            hasSentOffered = true
            sentOffered = offered
            sentAgents = agents
            return ChatDelta(
                chat = 0uL,
                rows = emptyList(),
                agents = agents,
                ask = AskMoved(card = card),
                frame = current,
                keys = KeysMoved.Reload(sentKeys),
                overview = facts,
                settings = offered,
            )
        }

        fun delta(): ChatDelta? {
            val taken = pending
            pending = ChatChanges()
            val now = ordered.map { it.id }
            var keysMoved: KeysMoved? = null
            var wanted: Set<String>
            val splices = if (!taken.reloaded) splices(sentKeys, now) else null
            if (splices != null) {
                if (splices.isNotEmpty()) keysMoved = KeysMoved.Splices(splices)
                wanted = taken.keys.toSet().intersect(now.toSet()) + splices.flatMap { it.inserted }
            } else {
                keysMoved = KeysMoved.Reload(now)
                wanted = now.toSet()
            }
            sentKeys = now
            val rows = ordered.filter { it.id in wanted }
            val nextFrame = if (current == sentFrame) null else current
            sentFrame = current
            val nextAsk = if (hasSentCard && sentCard == card) null else AskMoved(card = card)
            hasSentCard = true
            sentCard = card
            val nextOverview = if (hasSentFacts && sentFacts == facts) null else facts
            hasSentFacts = true
            sentFacts = facts
            val nextSettings = if (hasSentOffered && sentOffered == offered) null else offered
            hasSentOffered = true
            sentOffered = offered
            val nextAgents = if (sentAgents == agents) null else agents
            sentAgents = agents
            val nextReview = if (reviewMoved) reviewOpen else null
            reviewMoved = false
            if (keysMoved == null && rows.isEmpty() && nextFrame == null && nextAsk == null &&
                nextOverview == null && nextSettings == null && nextAgents == null && nextReview == null
            ) {
                return null
            }
            return ChatDelta(
                chat = 0uL,
                rows = rows,
                agents = nextAgents,
                ask = nextAsk,
                frame = nextFrame,
                keys = keysMoved,
                overview = nextOverview,
                review = nextReview,
                settings = nextSettings,
            )
        }

        fun deliver(to: ChatModel) {
            delta()?.let { to.apply(it) }
        }

        fun arrive(rows: List<Row>) {
            if (following) {
                ordered.addAll(rows)
                pending.keys.addAll(rows.map { it.id })
                trim()
            } else {
                held.addAll(rows)
                current = current.copy(arrivalsHeld = true)
                pending.session = true
            }
        }

        private fun trim() {
            while (ordered.size > cap) {
                pending.keys.add(ordered.removeAt(0).id)
            }
        }

        override fun follow(following: Boolean) {
            follows.add(following)
            this.following = following
            if (!following || held.isEmpty()) return
            current = current.copy(arrivalsHeld = false)
            pending.session = true
            if (held.size > cap) {
                val combined = (ordered + held).takeLast(cap)
                ordered.clear()
                ordered.addAll(combined)
                pending.reloaded = true
            } else {
                ordered.addAll(held)
                pending.keys.addAll(held.map { it.id })
                trim()
            }
            held.clear()
        }

        override fun rowsFor(keys: List<String>): List<Row> {
            fetched.add(keys)
            val set = keys.toSet()
            return ordered.filter { it.id in set }
        }

        override suspend fun send(draft: Draft): Result<SendOutcome> {
            sent.add(draft)
            return Result.success(SendOutcome(inputId = ByteKey.of(sent.size), state = InputState.Sent))
        }

        override suspend fun answer(ask: String, choice: Int, note: String?): ActOutcome {
            answeredChoices.add(Triple(ask, choice, note))
            return ActOutcome.Done
        }

        override suspend fun answerQuestions(ask: String, responses: List<QuestionResponse>): ActOutcome {
            responded.add(responses)
            return ActOutcome.Done
        }

        override suspend fun replyInstead(ask: String, text: String, soFar: List<QuestionResponse>): ActOutcome {
            replied.add(text)
            responded.add(soFar)
            return ActOutcome.Done
        }

        override suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome {
            submittedForms.add(values)
            return ActOutcome.Done
        }

        override fun toggleRun(member: String) {
            toggled.add(member)
        }

        override fun toggleGroup(member: String) {
            groupsToggled.add(member)
            val first = ordered.firstOrNull { it.id == member }?.group?.first ?: return
            for (i in ordered.indices) {
                val grp = ordered[i].group
                if (grp != null && grp.first == first) {
                    val nowOpen = !grp.open
                    ordered[i] = ordered[i].copy(group = grp.copy(open = nowOpen))
                    pending.keys.add(ordered[i].id)
                }
            }
        }

        val turnsToggled = mutableListOf<Long>()
        override fun toggleTurn(turn: ULong) {
            turnsToggled.add(turn.toLong())
        }

        override suspend fun withdraw(inputId: ByteKey): ActOutcome {
            withdrawn.add(inputId)
            return ActOutcome.Done
        }

        override fun draftOf(inputId: ByteKey): Draft? = drafts[inputId]

        override suspend fun sendNow(inputId: ByteKey): ActOutcome {
            sentNow.add(inputId)
            return ActOutcome.Done
        }

        override suspend fun resend(inputId: ByteKey): SendOutcome? = null

        override fun discard(inputId: ByteKey) {
            draftEvents.add("discard")
            discarded.add(inputId)
            current = current.copy(
                underway = current.underway.filterNot { it.inputId == inputId },
                refused = current.refused.filterNot { it.inputId == inputId },
            )
        }

        override suspend fun interrupt(): ActOutcome? {
            interrupts += 1
            val gate = interruptAnswer ?: return ActOutcome.Done
            return gate.await()
        }

        override suspend fun stopJob(key: String): ActOutcome {
            stopped.add(key)
            return ActOutcome.Done
        }

        override suspend fun command(draft: Draft): CommandOutcome? {
            commands.add(draft)
            return commandOutcome
        }

        override suspend fun changeSetting(setting: SettingChange): ActOutcome {
            changed.add(setting)
            return ActOutcome.Done
        }

        override suspend fun resume(draft: Draft): ActOutcome {
            resumed.add(draft)
            return ActOutcome.Done
        }

        override suspend fun pageOlder(): PageOutcome {
            paged.add(PAGE)
            pageOutcomeOverride?.let { return it }
            val count = PAGE.coerceAtMost(earlier.size)
            val page = earlier.subList(earlier.size - count, earlier.size).toList()
            earlier.subList(earlier.size - count, earlier.size).clear()
            ordered.addAll(0, page)
            pending.keys.addAll(page.map { it.id })
            return PageOutcome.Arrived(page.size.toUInt())
        }

        override suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef> {
            stored.add(name)
            blobFailure?.let { return Result.failure(it) }
            return Result.success(BlobRef(hash = ByteKey.of(9), name = name, mime = mime, size = data.size.toULong()))
        }

        override fun blob(hash: ByteKey): ByteArray? = landed[hash]
        override fun blobFailed(hash: ByteKey): Boolean = hash in failedFetches
        override fun fetchBlob(hash: ByteKey) { fetchedAgain.add(hash) }

        override suspend fun readFile(link: FileLink): Result<FilePage> =
            Result.failure(RuntimeFailure("no files"))

        override suspend fun openOverview(comparison: Comparison): Result<Overview> {
            listings.add(comparison)
            overviewGate?.await()
            overviewFailure?.let { return Result.failure(it) }
            val updated = (facts ?: Overview(jobs = emptyList(), failedServers = emptyList(), changes = null, tasks = null, usageNearLimit = null)).copy(changes = files)
            facts = updated
            return Result.success(updated)
        }

        override fun attachmentRefusal(name: String, mime: String, size: Long): String? = refusals[name]

        override fun keptDraft(): Draft? = initialKeptDraft
        override fun keep(draft: Draft) {
            draftEvents.add("keep:${draft.words}")
            keptDrafts.add(draft)
        }

        // The agent's review.
        val sentWithReview = mutableListOf<Draft>()
        var withReview: Result<SendOutcome>? = null
        /** What opening the review shows on the chat. */
        var reviewToShow: ReviewPage? = null
        /** The page open on the chat, as the next delta carries it when [reviewMoved]. */
        var reviewOpen: ReviewPage? = null
        var reviewMoved = false
        var reviewOpens = 0
        var reviewCloses = 0
        val reviewEdits = mutableListOf<List<ReviewChange>>()
        var editAnswer: ReviewOutcome? = ReviewOutcome.Done

        override suspend fun sendWithReview(draft: Draft): Result<SendOutcome> {
            sentWithReview.add(draft)
            return withReview ?: Result.success(SendOutcome(inputId = ByteKey.of(100 + sentWithReview.size), state = InputState.Sent))
        }

        override suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome? {
            reviewOpens += 1
            reviewOpen = reviewToShow
            reviewMoved = reviewToShow != null
            return ReviewOutcome.Done
        }

        override suspend fun editReview(changes: List<ReviewChange>): ReviewOutcome? {
            reviewEdits.add(changes)
            return editAnswer
        }

        override fun reviewPage(): ReviewPage? = reviewOpen

        override fun closeReview() {
            reviewCloses += 1
            reviewOpen = null
        }

        /** How a feed moved from [before] to [now], as the runtime splices it. */
        private fun splices(before: List<String>, now: List<String>): List<Splice> {
            val inNow = now.toSet()
            val inBefore = before.toSet()
            val out = mutableListOf<Splice>()
            var anchor: String? = null
            var i = 0
            var j = 0
            while (i < before.size || j < now.size) {
                val removed = mutableListOf<String>()
                while (i < before.size && before[i] !in inNow) removed += before[i++]
                val inserted = mutableListOf<String>()
                while (j < now.size && now[j] !in inBefore) inserted += now[j++]
                if (removed.isNotEmpty() || inserted.isNotEmpty()) {
                    out += Splice(removed = removed, inserted = inserted, after = anchor)
                }
                if (i < before.size && j < now.size) {
                    anchor = now[j]
                    i += 1
                    j += 1
                }
            }
            return out
        }
    }

    private fun lineRow(turn: Long, atMs: Long): Row =
        proseRow("turn-line:$turn", 0).copy(
            atMs = atMs,
            kind = RowKind.TurnLine(
                TurnLine(
                    turn = turn.toULong(),
                    outcome = TurnEnding.COMPLETED,
                    work = true,
                    open = false,
                    loading = false,
                    unreachable = false,
                    failed = false,
                    durationMs = 40_000L,
                ),
            ),
        )

    @Test
    fun aTurnOpensAndFoldsBySplicesKeepingTheRowsAroundIt() {
        val prompt = proseRow("p", 1)
        val answer = proseRow("a", 9)
        val source = FakeChat(listOf(prompt, lineRow(1, 0), answer), chatFrame())
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)
        val promptCell = model.cell("p")
        val answerCell = model.cell("a")

        model.toggleTurn(1L)
        assertEquals(listOf(1L), source.turnsToggled)
        assertFalse("the reader reads the turn they opened", model.isFollowing)
        assertEquals(listOf(false), source.follows)
        source.ordered.addAll(2, listOf(proseRow("w1", 3), proseRow("w2", 4)))
        source.deliver(model)
        assertEquals(listOf("p", "turn-line:1", "w1", "w2", "a"), model.keys)
        assertSame("rows around the turn keep their cells", promptCell, model.cell("p"))
        assertSame(answerCell, model.cell("a"))
        assertEquals("w1", model.cell("w1").row?.id)

        source.ordered.removeAll { it.id == "w1" || it.id == "w2" }
        source.deliver(model)
        assertEquals(listOf("p", "turn-line:1", "a"), model.keys)
        assertEquals("a", model.rowBelow("turn-line:1")?.id)
    }

    private fun proseRow(id: String, order: Long, text: String = "", run: Run? = null): Row = Row(
        id = id,
        order = order.toULong(),
        atMs = 0L,
        kind = RowKind.Prose(
            text = listOf(ProsePart.Text(Markdown(text.ifEmpty { id }, emptyList()))),
            streaming = false,
            workingNote = false,
        ),
        placement = Placement.Own,
        attention = false,
        decision = null,
        group = null,
        opens = null,
        run = run,
    )

    private fun subagentCallRow(
        id: String,
        order: Long,
        opensAgent: Int,
        group: SubagentGroup? = null,
    ): Row = Row(
        id = id,
        order = order.toULong(),
        atMs = 0L,
        kind = RowKind.Subagent(
            description = "Survey $id",
            continued = false,
            background = false,
            state = CallPhase.SUCCEEDED,
            answer = "",
            durationMs = null,
        ),
        placement = Placement.Own,
        attention = false,
        decision = null,
        group = group,
        opens = ByteKey.of(opensAgent),
        run = null,
    )

    private fun standingOf(phase: PhaseView): AgentStanding = when (phase) {
        PhaseView.Starting, PhaseView.Working -> AgentStanding.RUNNING
        PhaseView.NeedsYou -> AgentStanding.NEEDS_YOU
        PhaseView.Idle -> AgentStanding.IDLE
        is PhaseView.Exited -> when (phase.cause) {
            ExitCause.Finished -> AgentStanding.DONE
            ExitCause.Ended -> AgentStanding.STOPPED
            is ExitCause.Failed -> AgentStanding.FAILED
        }
    }

    private fun chatAgents(vararg standing: Pair<Int, PhaseView>): ChatAgents = ChatAgents(
        agents = standing.map { (id, phase) ->
            OpenedAgent(
                agent = AgentKey(host = ByteKey.of(1), agent = ByteKey.of(id)),
                name = "sub-$id",
                kind = Kind.CLAUDE,
                phase = phase,
                standing = standingOf(phase),
            )
        },
        groups = emptyList(),
        live = EMPTY_GROUP_STATE,
    )

    private fun chatFrame(
        mode: Composer = Composer.Send,
        caughtUp: Boolean = true,
        hasOlder: Boolean = false,
        phase: PhaseView = PhaseView.Idle,
        kind: Kind = Kind.CLAUDE,
        ended: String? = null,
        reviewChip: ReviewChip? = null,
    ): ChatFrame = ChatFrame(
        agent = AgentKey(host = ByteKey.of(1), agent = ByteKey.of(2)),
        name = "a",
        provider = if (kind == Kind.CODEX) ProviderLabel("codex", "Codex") else ProviderLabel("claude", "Claude"),
        capabilities = Capabilities(
            stopsJob = true,
            resumable = true,
            sendsNow = true,
            images = true,
            passesUnknownCommands = kind != Kind.CODEX,
        ),
        phase = phase,
        composer = ComposerView(mode = mode, activity = null),
        controls = ControlsSummary(),
        connection = Connection.LIVE,
        caughtUp = caughtUp,
        hasOlder = hasOlder,
        arrivalsHeld = false,
        queue = emptyList(),
        underway = emptyList(),
        refused = emptyList(),
        askInput = null,
        context = null,
        ended = ended,
        git = null,
        reviewChip = reviewChip,
        signIn = null,
    )

    private fun numbered(range: IntRange): List<Row> = range.map { proseRow("m$it", it.toLong()) }

    private fun offering(names: List<String>, skills: List<String> = emptyList()): SettingsView = SettingsView(
        models = emptyList(),
        efforts = emptyList(),
        permissions = emptyList(),
        modes = emptyList(),
        changeable = Changeability(
            model = false,
            effort = false,
            permission = false,
            mode = false,
        ),
        commands = names.map {
            CommandView(name = it, description = "", argumentHint = "", source = "", sigil = "/", anywhere = false)
        } + skills.map {
            CommandView(name = it, description = "", argumentHint = "", source = "", sigil = "$", anywhere = true)
        },
    )

    @Test
    fun openingReadsKeysLazilyAndDeltaUpdatesSingleKeyedCell() {
        val source = FakeChat(listOf(proseRow("a", 1), proseRow("b", 2), proseRow("c", 3)), chatFrame())
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)

        assertEquals(listOf("a", "b", "c"), model.keys)
        assertTrue("no row is read before its cell is drawn", source.fetched.isEmpty())

        val cellB = model.cell("b")
        assertEquals("b", cellB.row?.id)
        assertSame(cellB, model.cell("b"))
        assertEquals(listOf(listOf("b")), source.fetched)

        val cellC = model.cell("c")
        source.fetched.clear()
        val beforeRev = model.snapshot.revision

        // Streamed revision of c and new row d at top edge.
        source.ordered[2] = proseRow("c", 3, "c, longer")
        source.ordered.add(proseRow("d", 4))
        source.pending.keys.addAll(listOf("c", "d"))
        source.deliver(model)

        assertEquals(listOf("a", "b", "c", "d"), model.keys)
        assertTrue("changed row arrived in delta without refetch", source.fetched.isEmpty())
        assertEquals(proseRow("c", 3, "c, longer").kind, cellC.row?.kind)
        assertTrue(cellC.revision > beforeRev)
        assertEquals(beforeRev, cellB.revision)
        // A row new to the feed comes with its delta and is held from there.
        assertEquals("d", model.cell("d").row?.id)
        assertTrue("new row arrived in delta without a fetch", source.fetched.isEmpty())

        // Unchanged re-delivery of b keeps its revision unchanged.
        val revAfterC = model.snapshot.revision
        source.pending.keys.add("b")
        source.deliver(model)
        assertEquals(revAfterC, model.snapshot.revision)
        assertEquals(beforeRev, cellB.revision)

        // Page below the oldest edge.
        source.ordered.add(0, proseRow("z", 0))
        source.pending.keys.add("z")
        source.deliver(model)
        assertEquals(listOf("z", "a", "b", "c", "d"), model.keys)
    }

    @Test
    fun resetReloadSwapsSequenceInPlaceAndRestoresFollowing() {
        val source = FakeChat(listOf(proseRow("a", 1), proseRow("b", 2)), chatFrame())
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)
        val cellB = model.cell("b")
        model.reading(atNewest = false)
        val beforeToNewest = model.snapshot.toNewest

        source.ordered.clear()
        source.ordered.addAll(listOf(proseRow("b", 20, "b again"), proseRow("x", 21), proseRow("y", 22)))
        source.pending.reloaded = true
        source.pending.session = true
        source.deliver(model)

        assertEquals(listOf("b", "x", "y"), model.keys)
        assertSame("kept key preserves its cell", cellB, model.cell("b"))
        assertEquals(20uL, cellB.row?.order)
        assertTrue(model.isFollowing)
        assertFalse(model.newActivity)
        assertEquals(beforeToNewest + 1, model.snapshot.toNewest)
    }

    @Test
    fun followingAndArrivalsHeldAndReturnPathsWork() = runTest {
        val source = FakeChat(numbered(1..50), chatFrame())
        source.cap = 200
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        assertEquals(emptyList<Boolean>(), source.follows)
        model.reading(atNewest = false)
        model.reading(atNewest = false)
        assertEquals(listOf(false), source.follows)

        val beforeToNewest = model.snapshot.toNewest
        source.arrive(listOf(proseRow("m51", 51)))
        source.deliver(model)
        assertTrue(model.arrivalsHeld)
        assertTrue(model.newActivity)
        assertEquals(50, model.keys.size)
        assertEquals(beforeToNewest, model.snapshot.toNewest)

        model.jumpToNewest()
        assertTrue(model.isFollowing)
        assertFalse(model.newActivity)
        assertEquals(beforeToNewest + 1, model.snapshot.toNewest)
        assertEquals(listOf(false, true), source.follows)
        source.deliver(model)
        assertEquals("m51", model.keys.last())

        // Sending also restores following before the send runs.
        model.reading(atNewest = false)
        model.setDraft("go on")
        val sendJob = model.send()
        assertNotNull(sendJob)
        assertTrue(model.isFollowing)
        assertEquals(listOf(false, true, false, true), source.follows)
        sendJob!!.join()
        assertEquals(1, source.sent.size)
    }

    @Test
    fun followingUnderFloodDropsOldestKeysWithoutPaging() {
        val source = FakeChat(numbered(801..1000), chatFrame(hasOlder = true))
        source.cap = 200
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)

        for (n in 1001..1300) {
            source.arrive(listOf(proseRow("m$n", n.toLong())))
            source.deliver(model)
            model.reading(atNewest = true)
        }
        assertTrue(source.paged.isEmpty())
        assertEquals((1101..1300).map { "m$it" }, model.keys)
        assertEquals(emptyList<Boolean>(), source.follows)
    }

    @Test
    fun reachedTopPagesOnceAndHandlesUnreachable() = runTest {
        val source = FakeChat(numbered(1001..1020), chatFrame(hasOlder = true))
        source.earlier.addAll(numbered(1..1000))
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        val pageJob = model.reachedTop()
        assertNotNull(pageJob)
        assertEquals(ChatPaging.Fetching, model.snapshot.paging)
        assertNull("in-flight page is not requested twice", model.reachedTop())
        pageJob!!.join()
        assertEquals(ChatPaging.Idle, model.snapshot.paging)
        assertEquals(listOf(PAGE), source.paged)
        source.deliver(model)
        assertEquals("m${1001 - PAGE}", model.keys.first())

        // Origin unreachable sets ChatPaging.Unreachable with clear message.
        source.pageOutcomeOverride = PageOutcome.OriginUnreachable
        model.reachedTop()!!.join()
        assertEquals(ChatPaging.Unreachable, model.snapshot.paging)
    }

    @Test
    fun draftPersistenceReadsOnOpenSavesInOrderAndStopsWhenAgentDeleted() {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame())
        source.initialKeptDraft = draftOf("kept earlier")
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)

        assertEquals("kept earlier", model.draft)
        assertTrue("reading keptDraft on open does not immediately echo a keep", source.keptDrafts.isEmpty())

        model.setDraft("kept earlier plus more")
        model.setDraft("final draft")
        assertEquals(listOf("kept earlier plus more", "final draft"), source.keptDrafts.map { it.words })

        // Agent deleted/ended via frame.ended stops further draft saves.
        source.current = source.current.copy(ended = "agent deleted")
        source.pending.session = true
        source.deliver(model)

        model.setDraft("typed while leaving deleted chat")
        assertEquals(2, source.keptDrafts.size)
    }

    @Test
    fun anAttachmentTheSharedLayerRefusesIsRefusedBeforeReadingOrUploading() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        val refusal = "huge.bin is not attached because it is over the 64 MB limit for attachments."
        source.refusals["huge.bin"] = refusal

        var readCalled = false
        val rejectedJob = model.attachCheckingSize(
            name = "huge.bin",
            size = 64L * 1024L * 1024L + 1L,
            mime = "application/octet-stream",
            image = false,
        ) {
            readCalled = true
            ByteArray(1)
        }

        assertNull(rejectedJob)
        assertFalse("oversized file must be refused before reading bytes", readCalled)
        assertTrue("oversized file must not be uploaded", source.stored.isEmpty())
        assertTrue(model.attachments.isEmpty())
        assertEquals("the shared layer's words are the notice", refusal, model.snapshot.notice)

        // Upload failure names file and reason.
        source.blobFailure = RuntimeFailure("desk stopped answering")
        val failedJob = model.attach(
            PickedAttachment(data = ByteArray(16), name = "mid.bin", mime = "application/octet-stream", image = false),
        )
        assertNotNull(failedJob)
        failedJob!!.join()
        assertTrue("mid.bin" in model.snapshot.notice.orEmpty())
        assertTrue("desk stopped answering" in model.snapshot.notice.orEmpty())

        // Successful upload adds chip and send puts U+FFFC placeholders in text.
        source.blobFailure = null
        val pngHeader = byteArrayOf(
            0x89.toByte(),
            0x50,
            0x4E,
            0x47,
            0x0D,
            0x0A,
            0x1A,
            0x0A,
        )
        model.attach(PickedAttachment.fromFile(pngHeader, "red.png"))!!.join()
        model.attach(PickedAttachment.fromFile("hello".encodeToByteArray(), "notes.txt"))!!.join()
        assertEquals(2, model.attachments.size)
        assertTrue(model.attachments[0] is DraftAttachment.Image)
        assertTrue(model.attachments[1] is DraftAttachment.File)

        model.type("Check these")
        model.send()!!.join()
        val sent = source.sent.single()
        assertEquals("Check these\uFFFC\uFFFC", sent.text)
        assertEquals(2, sent.attachments.size)
    }

    @Test
    fun pasteAsAttachmentExtractsLongPasteAndDeduplicatesFieldEcho() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        model.type("Look at this: ")
        val crlfLog = (1..12).joinToString("\r\n") { "line $it" } + "\r\n"
        model.type("Look at this: $crlfLog")

        assertEquals("Look at this: ", model.draft)
        val normalized = (1..12).joinToString("\n") { "line $it" } + "\n"
        assertEquals(listOf(DraftAttachment.Text(name = "Pasted text", text = normalized)), model.attachments)
        assertEquals(12, ChatModel.lines(normalized))

        // Echo of paste from text field does not create a second attachment.
        model.type("Look at this: $crlfLog")
        assertEquals(1, model.attachments.size)

        // Typing while field still echoes the paste keeps typed suffix cleanly.
        model.type("Look at this: ${crlfLog}now")
        assertEquals("Look at this: now", model.draft)
        assertEquals(1, model.attachments.size)

        // Short paste stays inline text; explicit long paste becomes attachment chip.
        model.paste("short\ntext")
        assertEquals("Look at this: nowshort\ntext", model.draft)
        assertEquals(1, model.attachments.size)

        model.paste("x".repeat(1_000))
        assertEquals(2, model.attachments.size)
    }

    @Test
    fun slashCommandAutocompleteAndClientCommandOutcomesWork() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        source.offered = offering(
            names = listOf(
                "clear",
                "compact",
                "context",
                "cost",
                "config-check",
                "code-review:review",
                "documents:documents",
                "init",
            ),
            skills = listOf("autopilot", "documents:documents"),
        )
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        model.setDraft("/c")
        assertEquals(
            listOf("clear", "compact", "context", "cost", "config-check"),
            model.snapshot.slashMatches.map { it.command.name },
        )

        model.setDraft("/rev")
        assertEquals(listOf("code-review:review"), model.snapshot.slashMatches.map { it.command.name })

        model.setDraft("please use \$auto")
        assertEquals(listOf("autopilot"), model.snapshot.slashMatches.map { it.command.name })
        model.pick(model.snapshot.slashMatches.first())
        assertEquals("please use \$autopilot ", model.draft)
        assertTrue(model.snapshot.slashMatches.isEmpty())

        // Client command Pick opens settings and clears draft.
        source.commandOutcome = CommandOutcome.Pick(ClientCommand.MODEL)
        model.setDraft("/model")
        model.send()!!.join()
        assertEquals(ChatAsk.Settings(ClientCommand.MODEL), model.snapshot.asks)
        assertEquals("", model.draft)
        model.clearAsk()
        assertNull(model.snapshot.asks)

        // Client command AskName opens rename.
        source.commandOutcome = CommandOutcome.AskName
        model.setDraft("/rename")
        model.send()!!.join()
        assertEquals(ChatAsk.Rename, model.snapshot.asks)
        assertEquals("", model.draft)

        // Client command Refused with skill hint keeps draft and shows notice.
        source.current = chatFrame(kind = Kind.CODEX)
        source.pending.session = true
        source.deliver(model)
        source.commandOutcome = CommandOutcome.Refused(command = "/lint", offered = listOf("compact"), hint = "\$lint")
        model.setDraft("/lint")
        model.send()!!.join()
        assertEquals("/lint", model.draft)
        assertEquals("Codex takes a skill as a mention: type \$lint.", model.snapshot.notice)

        // Client command Send forwards to agent as typed.
        source.commandOutcome = CommandOutcome.Send
        model.setDraft("/compact")
        model.send()!!.join()
        assertEquals(listOf("/compact"), source.sent.map { it.text })
    }

    @Test
    fun askCardAnswersAndUnsentQuestionAndFormStateSurviveUntilAskCloses() = runTest {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame())
        val fields = listOf(
            FormField(
                name = "title",
                title = "Title",
                description = "",
                required = true,
                kind = FormFieldKind.Text(maxLength = 50u, minLength = 3u),
                initial = FormValue.Text(""),
            ),
        )
        source.card = AskCard(
            kind = Kind.CLAUDE,
            key = "ask:1",
            itemKey = "item:1",
            position = 1u,
            count = 1u,
            body = AskBody.Question(emptyList()),
            choices = emptyList(),
            replyInstead = false,
            stopsTurn = true,
            defaultToNo = false,
            state = CardState.Open,
        )
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        // Permission/choice answer records choice + note.
        model.answer(choice = 1, note = "only read-only")!!.join()
        assertEquals(listOf(Triple("ask:1", 1, "only read-only")), source.answeredChoices)

        // Ask draft persists per ask key and clears when head ask changes.
        val keptDraft = AskDraft(
            askKey = "ask:1",
            mode = AskMode.NORMAL,
            note = "",
            reply = "",
            planAutoAccept = false,
            grantForSession = false,
            linkOpened = false,
            step = 1u,
            reviewing = false,
            questions = listOf(
                QuestionDraftItem(
                    picked = listOf(0u, 2u),
                    skipped = false,
                    confirmedEmpty = false,
                    note = "staging only",
                    noteOpen = true,
                    highlighted = 2u,
                    other = "custom option",
                ),
                QuestionDraftItem(
                    picked = emptyList(),
                    skipped = true,
                    confirmedEmpty = false,
                    note = "",
                    noteOpen = false,
                    highlighted = null,
                    other = null,
                ),
            ),
            formValues = emptyList(),
            formTouched = emptyList(),
            formSubmitAttempted = false,
        )
        model.keepAskDraft("ask:1", keptDraft)
        model.keepAskDraft("ask:other", keptDraft)
        assertEquals(keptDraft, model.askDraft("ask:1"))
        assertNull(model.askDraft("ask:other"))

        val encoded = listOf(
            QuestionResponse(note = "staging only", other = "custom option", picked = listOf(0u, 2u)),
            QuestionResponse(note = "", other = null, picked = emptyList()),
        )
        model.answerQuestions(encoded)!!.join()
        assertEquals(listOf(encoded), source.responded)
        model.replyInstead("Hold off", encoded)!!.join()
        assertEquals(listOf("Hold off"), source.replied)

        // Form draft + live validation through the bridge's form check.
        val emptyValues = listOf(FormValue.Text(""))
        val problems = model.formProblems(fields, emptyValues)
        assertEquals(1, problems.size)
        assertEquals(FieldProblem.Required, problems.first().problem)

        val validValues = listOf(FormValue.Text("Fix login"))
        assertTrue(model.formProblems(fields, validValues).isEmpty())
        model.submitForm(validValues)!!.join()
        assertEquals(listOf(validValues), source.submittedForms)

        // When head ask changes to ask:2, unsent draft for ask:1 clears permanently.
        source.card = source.card!!.copy(key = "ask:2")
        source.pending.session = true
        source.deliver(model)
        assertNull(model.askDraft("ask:1"))
    }

    @Test
    fun subagentStandingAndGroupsRestampOnlyAffectedCells() {
        val group = SubagentGroup(first = "c1", agents = listOf(ByteKey.of(9), ByteKey.of(10)), open = false)
        val rows = listOf(
            proseRow("p1", 1, "hello"),
            subagentCallRow("c1", 2, opensAgent = 9, group = group),
            subagentCallRow("c2", 3, opensAgent = 10, group = group),
        )
        val source = FakeChat(rows, chatFrame())
        val initialStanding = GroupState(
            agents = 2u,
            running = 2u,
            needsYou = 0u,
            idle = 0u,
            finished = 0u,
            ended = 0u,
            failed = 0u,
            unknown = 0u,
            summary = SubagentGroupSummary(
                total = 2u,
                parts = listOf(StandingCount(AgentStanding.RUNNING, 2u)),
                standing = AgentStanding.RUNNING,
            ),
        )
        source.agents = ChatAgents(
            agents = listOf(
                OpenedAgent(AgentKey(ByteKey.of(1), ByteKey.of(9)), "sub-9", Kind.CLAUDE, PhaseView.Working, AgentStanding.RUNNING),
                OpenedAgent(AgentKey(ByteKey.of(1), ByteKey.of(10)), "sub-10", Kind.CLAUDE, PhaseView.Working, AgentStanding.RUNNING),
            ),
            groups = listOf(GroupView(first = "c1", state = initialStanding)),
            live = initialStanding,
        )
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)

        val proseCell = model.cell("p1")
        val callCell = model.cell("c1")
        val beforeProseRev = proseCell.revision
        val beforeCallRev = callCell.revision
        assertEquals(AgentStanding.RUNNING, agentStandingOf(callCell.openedAgent, CallPhase.SUCCEEDED))
        // A folded group draws at its first call alone.
        fun drawn(id: String): Boolean = model.cell(id).row!!.let { row ->
            row.group?.let { it.open || it.first == row.id } ?: true
        }
        assertEquals(listOf("p1", "c1"), listOf("p1", "c1", "c2").filter(::drawn))

        // Fleet reports sub-9 now needs you -> only call/group cells restamp, prose cell untouched.
        val nextStanding = GroupState(
            agents = 2u,
            running = 1u,
            needsYou = 1u,
            idle = 0u,
            finished = 0u,
            ended = 0u,
            failed = 0u,
            unknown = 0u,
            summary = SubagentGroupSummary(
                total = 2u,
                parts = listOf(
                    StandingCount(AgentStanding.RUNNING, 1u),
                    StandingCount(AgentStanding.NEEDS_YOU, 1u),
                ),
                standing = AgentStanding.NEEDS_YOU,
            ),
        )
        source.agents = ChatAgents(
            agents = listOf(
                OpenedAgent(AgentKey(ByteKey.of(1), ByteKey.of(9)), "sub-9", Kind.CLAUDE, PhaseView.NeedsYou, AgentStanding.NEEDS_YOU),
                OpenedAgent(AgentKey(ByteKey.of(1), ByteKey.of(10)), "sub-10", Kind.CLAUDE, PhaseView.Working, AgentStanding.RUNNING),
            ),
            groups = listOf(GroupView(first = "c1", state = nextStanding)),
            live = nextStanding,
        )
        source.deliver(model)

        assertEquals(beforeProseRev, proseCell.revision)
        assertTrue(callCell.revision > beforeCallRev)
        assertEquals(AgentStanding.NEEDS_YOU, agentStandingOf(callCell.openedAgent, CallPhase.SUCCEEDED))
        assertEquals("1 running · 1 waiting on you", ChatWords.subagentGroupState(callCell.groupState!!))
        assertEquals(AgentStanding.NEEDS_YOU, ChatWords.subagentGroupStanding(callCell.groupState!!))
        assertEquals(nextStanding, model.snapshot.liveSubagents)

        // Toggling group expands all group calls.
        model.toggleGroup(callCell.row!!.group!!)
        source.deliver(model)
        assertEquals(listOf("p1", "c1", "c2"), listOf("p1", "c1", "c2").filter(::drawn))
    }

    @Test
    fun nativeStopWithdrawRefusedAndSettingsWork() = runTest {
        // Native subagent composer cannot send and stops its job by key.
        val nativeSource = FakeChat(
            emptyList(),
            chatFrame(mode = Composer.Native(stop = JobStop.Offered(key = "task-7")), phase = PhaseView.Working),
        )
        val nativeModel = ChatModel(source = nativeSource, scope = this, loadingHintAfterMs = -1L)
        nativeModel.setDraft("hello")
        assertFalse(nativeModel.canSend)
        assertFalse(nativeModel.canResume)
        assertEquals(JobStop.Offered("task-7"), nativeModel.currentFrame?.composer?.mode?.nativeStop)
        nativeModel.stopJob("task-7")!!.join()
        assertEquals(listOf("task-7"), nativeSource.stopped)

        // Withdraw restores words + attachments; refused prompt auto-restores with reason and discards.
        val photo = BlobRef(hash = ByteKey.of(5), name = "shot.png", mime = "image/png", size = 100uL)
        val refusingFrame = chatFrame().copy(
            refused = listOf(
                RefusedPrompt(
                    inputId = ByteKey.of(8),
                    reason = Refusal(reason = RefusalReason.HOST_UNREACHABLE, detail = null),
                ),
            ),
        )
        val source = FakeChat(emptyList(), refusingFrame)
        source.drafts[ByteKey.of(8)] = draftOf("retry me", listOf(DraftAttachment.Image(photo)))
        source.drafts[ByteKey.of(7)] = draftOf("queued prompt")
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        assertEquals("retry me", model.draft)
        assertEquals(listOf(DraftAttachment.Image(photo)), model.attachments)
        assertEquals("Not sent: its device is away", model.snapshot.notice)
        assertEquals(listOf(ByteKey.of(8)), source.discarded)
        assertTrue(model.currentFrame!!.refused.isEmpty())

        val queued = QueuedRow(
            inputId = ByteKey.of(7),
            text = listOf(Segment.Text("queued prompt")),
            steered = false,
            canWithdraw = true,
            canSendNow = true,
        )
        model.withdraw(queued)!!.join()
        assertEquals("queued prompt\nretry me", model.draft)
        model.sendNow(queued)!!.join()
        assertEquals(listOf(ByteKey.of(7)), source.sentNow)

        // Settings change sends SettingChange and waits for agent delta.
        model.change(SettingChange.Model("sonnet"))!!.join()
        assertEquals(listOf(SettingChange.Model("sonnet")), source.changed)
        model.interrupt()!!.join()
        assertEquals(1, source.interrupts)

        // Catching up disables send without dropping draft.
        source.current = chatFrame(mode = Composer.Waiting(Waiting.CATCHING_UP), caughtUp = false)
        source.pending.session = true
        source.deliver(model)
        assertFalse(model.canSend)
        assertNull(model.send())

        // Exited agent resumes with draft.
        source.current = chatFrame(mode = Composer.Resume, phase = PhaseView.Exited(ExitCause.Ended))
        source.pending.session = true
        source.deliver(model)
        assertTrue(model.canResume)
        model.clearDraft()
        model.setDraft("carry on")
        model.resume()!!.join()
        assertEquals(listOf("carry on"), source.resumed.map { it.text })
        assertEquals("", model.draft)
    }

    @Test
    fun blobCacheAttachmentPreviewOverviewAndLoadingHintWork() = runTest {
        val tempDir = Files.createTempDirectory("amux-chat-attachments").toFile()
        try {
            val shot = BlobRef(hash = ByteKey.of(5, 6), name = "../shots/screen.png", mime = "image/png", size = 4uL)
            val imageRow = Row(
                id = "r1",
                order = 1uL,
                atMs = 0L,
                kind = RowKind.Prose(
                    text = listOf(ProsePart.Attachment(AttachmentView.Image(shot))),
                    streaming = false,
                    workingNote = false,
                ),
                placement = Placement.Own,
                attention = false,
            )
            val git = Git(
                baseBranch = "main",
                branch = "fix",
                uncommitted = ChangeTotals(files = 1u, added = 2u, removed = 0u),
                onBranch = ChangeTotals(files = 2u, added = 9u, removed = 1u),
            )
            val source = FakeChat(listOf(imageRow), chatFrame().copy(git = git))
            source.files = Changes(
                totals = ChangeTotals(1u, 2u, 0u),
                folders = listOf(Folder("", listOf(ChangedFile(path = "README.md", name = "README.md", added = 2u, removed = 0u, status = FileStatus.MODIFIED, binary = false, language = "")))),
            )
            val model = ChatModel(
                source = source,
                scope = this,
                attachmentDir = tempDir,
                loadingHintAfterMs = -1L,
                ioDispatcher = UnconfinedTestDispatcher(testScheduler),
            )

            // Failed attachment fetch retries on openAttachment.
            source.failedFetches.add(shot.hash)
            model.openAttachment(shot)
            assertEquals(listOf(shot.hash), source.fetchedAgain)
            assertNull(model.snapshot.openedAttachment)

            // Landing bytes + unchanged row re-delivery bumps attachmentRevision and opens file safely.
            val cell = model.cell("r1")
            val beforeAttRev = cell.attachmentRevision
            source.failedFetches.clear()
            source.landed[shot.hash] = "png!".encodeToByteArray()
            model.openAttachment(shot)
            runCurrent()
            val opened = model.snapshot.openedAttachment
            assertNotNull(opened)
            assertEquals("screen.png", opened!!.name)
            assertEquals("png!", opened.readText())
            model.apply(ChatDelta(chat = 0uL, rows = listOf(imageRow)))
            assertEquals(beforeAttRev + 1, cell.attachmentRevision)

            // Overview changed files fetch when shown and on comparison switch.
            model.showOverview(true)
            model.listingJob?.join()
            assertEquals(listOf(Comparison.UNCOMMITTED), source.listings)
            assertEquals(source.files, model.currentOverview?.changes)

            model.compare(Comparison.ON_BRANCH)
            model.listingJob?.join()
            assertEquals(listOf(Comparison.UNCOMMITTED, Comparison.ON_BRANCH), source.listings)

            val explicit = model.openOverview(Comparison.ON_BRANCH).await()
            assertTrue(explicit.isSuccess)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun emptyChatShowsLoadingHintAfterDelayAndClearsOnArrival() = runTest(StandardTestDispatcher()) {
        val source = FakeChat(emptyList(), chatFrame(caughtUp = false))
        val model = ChatModel(source = source, scope = this)

        assertFalse(model.snapshot.loadingHint)
        advanceTimeBy(ChatModel.LOADING_HINT_DELAY_MS)
        runCurrent()
        assertTrue(model.snapshot.loadingHint)

        source.arrive(listOf(proseRow("a", 1)))
        source.deliver(model)
        assertFalse(model.snapshot.loadingHint)
        model.close()
    }

    @Test
    fun askAnswersRejectStaleExpectedKeyAndDispatchMatchingKey() = runTest {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame())
        source.card = AskCard(
            kind = Kind.CLAUDE,
            key = "ask:new",
            itemKey = "item:2",
            position = 1u,
            count = 1u,
            body = AskBody.Question(emptyList()),
            choices = emptyList(),
            replyInstead = false,
            stopsTurn = true,
            defaultToNo = false,
            state = CardState.Open,
        )
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        // Stale ask key must be rejected silently without dispatching to source.
        assertNull(model.answer(choice = 0, note = "old", expectedKey = "ask:old"))
        assertNull(model.answerQuestions(emptyList(), expectedKey = "ask:old"))
        assertNull(model.replyInstead("old", emptyList(), expectedKey = "ask:old"))
        assertNull(model.submitForm(emptyList(), expectedKey = "ask:old"))
        assertTrue(source.answeredChoices.isEmpty())
        assertTrue(source.responded.isEmpty())
        assertTrue(source.replied.isEmpty())
        assertTrue(source.submittedForms.isEmpty())

        // Matching ask key dispatches cleanly.
        model.answer(choice = 0, note = "ok", expectedKey = "ask:new")!!.join()
        assertEquals(listOf(Triple("ask:new", 0, "ok")), source.answeredChoices)
    }

    @Test
    fun openingRefusedPromptPersistsCombinedDraftBeforeDiscarding() {
        val refusingFrame = chatFrame().copy(
            refused = listOf(
                RefusedPrompt(
                    inputId = ByteKey.of(42),
                    reason = Refusal(reason = RefusalReason.HOST_UNREACHABLE, detail = null),
                ),
            ),
        )
        val source = FakeChat(emptyList(), refusingFrame)
        source.initialKeptDraft = draftOf("already typed")
        source.drafts[ByteKey.of(42)] = draftOf("refused prompt")

        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)

        assertEquals("refused prompt\nalready typed", model.draft)
        assertEquals(listOf("keep:refused prompt\nalready typed", "discard"), source.draftEvents)
        assertEquals(1, source.keptDrafts.size)
        assertEquals(listOf(ByteKey.of(42)), source.discarded)
    }

    @Test
    fun unarrivedKeyLookupDoesNotCacheNullRowAndPopulatesOnEdgeArrival() {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame())
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)

        // Look up a key before it arrives in the held window (e.g. ActivityKind.Running).
        assertNull(model.rowOrNull("cmd-late"))
        assertNull(model.cell("cmd-late").row)

        // Key arrives as a new edge key without row payload in delta.rows.
        source.ordered.add(proseRow("cmd-late", 2, "running cargo test"))
        source.pending.keys.add("cmd-late")
        source.deliver(model)

        // First draw reads the arrived row instead of reusing a cached null cell.
        val cell = model.cell("cmd-late")
        assertEquals("cmd-late", cell.row?.id)
        assertEquals(proseRow("cmd-late", 2, "running cargo test").kind, cell.row?.kind)
    }

    @Test
    fun middleOfSentencePastePreservesPositionOnSendEditAndReopen() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        model.type("Start  end")
        val bigPaste = (1..10).joinToString("\n") { "line $it" }
        model.type("Start ${bigPaste} end")

        assertEquals("Start  end", model.draft)
        assertEquals(1, model.attachments.size)
        val kept = source.keptDrafts.last()
        assertEquals("Start \uFFFC end", kept.text)
        assertEquals("Start  end", kept.words)

        // Editing before the paste shifts its offset so the placeholder stays in place.
        model.type("Hey! Start  end")
        assertEquals("Hey! Start \uFFFC end", source.keptDrafts.last().text)

        // Reopening the persisted draft in a fresh ChatModel preserves the position.
        val reopenedSource = FakeChat(emptyList(), chatFrame())
        reopenedSource.initialKeptDraft = source.keptDrafts.last()
        val reopened = ChatModel(source = reopenedSource, scope = this, loadingHintAfterMs = -1L)
        assertEquals("Hey! Start  end", reopened.draft)
        reopened.send()!!.join()
        assertEquals("Hey! Start \uFFFC end", reopenedSource.sent.single().text)
    }

    @Test
    fun aDraftPutBackAheadOfAHeldPasteMovesThatPastePastItsWords() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        val held = (1..10).joinToString("\n") { "held $it" }
        model.type(held)
        assertEquals("", model.draft)
        assertEquals(1, model.attachments.size)

        val returned = (1..10).joinToString("\n") { "returned $it" }
        model.reopen(
            Draft(
                parts = listOf(
                    DraftPart.Text("Read "),
                    DraftPart.Attachment(DraftAttachment.Text(name = "Pasted text", text = returned)),
                    DraftPart.Text(" closely."),
                ),
            ),
        )

        assertEquals("Read  closely.", model.draft)
        assertEquals("Read \uFFFC closely.\uFFFC", source.keptDrafts.last().text)
    }

    @Test
    fun aPasteMovesByTheFieldsOwnEditAmongRepeatedCharacters() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        model.type("abc")
        val paste = (1..10).joinToString("\n") { "line $it" }
        model.type("ab${paste}c")
        assertEquals("ab\uFFFCc", source.keptDrafts.last().text)

        // A b typed between a and b: only the field knows it went before the
        // paste, since "abbc" reads the same with it typed after.
        model.type("abbc", DraftEdit(original = "abc", start = 1, removedEnd = 1, insertedEnd = 2))
        assertEquals("abb\uFFFCc", source.keptDrafts.last().text)

        // The b before the paste deleted, out of the two.
        model.type("abc", DraftEdit(original = "abbc", start = 1, removedEnd = 2, insertedEnd = 1))
        assertEquals("ab\uFFFCc", source.keptDrafts.last().text)

        // An account of an edit to some other text is not this one's: the
        // two texts decide, which put the b typed after the first.
        model.type("abbc", DraftEdit(original = "elsewhere", start = 1, removedEnd = 1, insertedEnd = 2))
        assertEquals("ab\uFFFCbc", source.keptDrafts.last().text)
    }

    @Test
    fun aPasteBetweenDoubledSpacesOrLineBreaksStaysWithTheOneLeft() = runTest {
        val paste = (1..10).joinToString("\n") { "line $it" }
        for (gap in listOf(" ", "\n")) {
            val source = FakeChat(emptyList(), chatFrame())
            val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
            model.type("a${gap}${gap}b")
            model.type("a${gap}${paste}${gap}b")
            assertEquals("a${gap}\uFFFC${gap}b", source.keptDrafts.last().text)
            // The first of the two deleted: the paste follows the a.
            model.type("a${gap}b", DraftEdit(original = "a${gap}${gap}b", start = 1, removedEnd = 2, insertedEnd = 1))
            assertEquals("a\uFFFC${gap}b", source.keptDrafts.last().text)
            // The one after the paste typed twice more: it stays put.
            model.type("a${gap}${gap}${gap}b", DraftEdit(original = "a${gap}b", start = 2, removedEnd = 2, insertedEnd = 4))
            assertEquals("a\uFFFC${gap}${gap}${gap}b", source.keptDrafts.last().text)
        }
    }

    @Test
    fun aPasteAfterEveryWordKeepsItsPlaceWhenPutBack() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        model.type("Look: ")
        val paste = (1..10).joinToString("\n") { "line $it" }
        model.type("Look: $paste")
        val kept = source.keptDrafts.last()
        assertEquals("Look: \uFFFC", kept.text)

        val reopenedSource = FakeChat(emptyList(), chatFrame())
        reopenedSource.initialKeptDraft = kept
        val reopened = ChatModel(source = reopenedSource, scope = this, loadingHintAfterMs = -1L)
        reopened.type("Look:  now")
        assertEquals("Look: \uFFFC now", reopenedSource.keptDrafts.last().text)
    }

    @Test
    fun overviewListingCancelsPriorJobTracksComparisonAndRetriesAfterFailure() =
        runTest(StandardTestDispatcher()) {
            val git = Git(
                baseBranch = "main",
                branch = "fix",
                uncommitted = ChangeTotals(files = 1u, added = 2u, removed = 0u),
                onBranch = ChangeTotals(files = 2u, added = 9u, removed = 1u),
            )
            val source = FakeChat(emptyList(), chatFrame().copy(git = git))
            source.files = Changes(
                totals = ChangeTotals(1u, 2u, 0u),
                folders = listOf(Folder("", listOf(ChangedFile(path = "a.kt", name = "a.kt", added = 2u, removed = 0u, status = FileStatus.MODIFIED, binary = false, language = "")))),
            )
            source.overviewGate = kotlinx.coroutines.CompletableDeferred()
            val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

            model.showOverview(true)
            val firstJob = model.listingJob
            assertNotNull(firstJob)
            assertTrue(model.snapshot.overviewChangesLoading)

            // Switching comparison cancels the prior in-flight listing job immediately.
            model.compare(Comparison.ON_BRANCH)
            assertTrue(firstJob!!.isCancelled)
            assertEquals(Comparison.ON_BRANCH, model.snapshot.comparison)
            assertNull(model.snapshot.overviewChangesComparison)

            // Simulate failure on OnBranch -> error exposed and listed cleared for retry.
            source.overviewFailure = RuntimeFailure("host away")
            source.overviewGate!!.complete(Unit)
            runCurrent()
            assertFalse(model.snapshot.overviewChangesLoading)
            assertEquals("host away", model.snapshot.overviewChangesError)
            assertNull(model.snapshot.overviewChangesComparison)

            // Retrying succeeds and binds overviewChangesComparison to OnBranch.
            source.overviewFailure = null
            source.overviewGate = null
            model.retryChangedFiles()
            runCurrent()
            assertFalse(model.snapshot.overviewChangesLoading)
            assertNull(model.snapshot.overviewChangesError)
            assertEquals(Comparison.ON_BRANCH, model.snapshot.overviewChangesComparison)
            assertEquals(source.files, model.currentOverview?.changes)
        }

    @Test
    fun blobCacheEvictsLeastRecentlyUsedWithinByteBudget() {
        val source = FakeChat(emptyList(), chatFrame())
        source.landed[ByteKey.of(1)] = ByteArray(6) { 1 }
        source.landed[ByteKey.of(2)] = ByteArray(4) { 2 }
        source.landed[ByteKey.of(3)] = ByteArray(5) { 3 }
        source.landed[ByteKey.of(4)] = ByteArray(12) { 4 }
        val model = ChatModel(
            source = source,
            scope = idle,
            loadingHintAfterMs = -1L,
            blobCacheMaxBytes = 10L,
        )

        assertNotNull(model.blob(ByteKey.of(1)))
        assertNotNull(model.blob(ByteKey.of(2)))
        assertEquals(10L, model.blobCacheBytes)

        // Touch key 1 so key 2 becomes least recently used.
        assertNotNull(model.blob(ByteKey.of(1)))
        // Adding key 3 (5B) evicts key 2 (4B), leaving 1 (6B) + 3 (5B) -> also evicts 1 -> 5B.
        assertNotNull(model.blob(ByteKey.of(3)))
        assertTrue(model.blobCacheBytes <= 10L)

        // Oversized blob (> budget) is returned without exceeding budget.
        assertNotNull(model.blob(ByteKey.of(4)))
        assertTrue(model.blobCacheBytes <= 10L)
    }

    @Test
    fun runCommandSendStillDispatchesOriginalTypedDraftIfDraftChanged() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        source.commandOutcome = CommandOutcome.Send
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        model.setDraft("/compact")
        val job = model.send()!!
        // User begins typing a new draft before command coroutine finishes.
        model.setDraft("next prompt")
        job.join()

        assertEquals(listOf("/compact"), source.sent.map { it.text })
        assertEquals("next prompt", model.draft)
    }

    @Test
    fun nativeImageSnifferDetectsMagicBytesAndRejectsMisnamedFiles() {
        val png = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00)
        val jpeg = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte())
        val gif87 = "GIF87a...".encodeToByteArray()
        val gif89 = "GIF89a...".encodeToByteArray()
        val webp = "RIFF1234WEBP....".encodeToByteArray()
        val heic = byteArrayOf(0, 0, 0, 24) + "ftypheic".encodeToByteArray()
        val fakePng = "not actually a png".encodeToByteArray()

        assertEquals("image/png", PickedAttachment.sniffNativeImageMime(png))
        assertEquals("image/jpeg", PickedAttachment.sniffNativeImageMime(jpeg))
        assertEquals("image/gif", PickedAttachment.sniffNativeImageMime(gif87))
        assertEquals("image/gif", PickedAttachment.sniffNativeImageMime(gif89))
        assertEquals("image/webp", PickedAttachment.sniffNativeImageMime(webp))
        assertNull(PickedAttachment.sniffNativeImageMime(heic))
        assertNull(PickedAttachment.sniffNativeImageMime(fakePng))

        val misnamed = PickedAttachment.fromFile(fakePng, "fake.png", "image/png")
        assertFalse("misnamed PNG must be classified as non-image file", misnamed.image)

        val realJpeg = PickedAttachment.fromFile(jpeg, "photo.bin", "application/octet-stream")
        assertTrue(realJpeg.image)
        assertEquals("image/jpeg", realJpeg.mime)
    }

    @Test
    fun attachmentPreparationBlocksSendAndResumeUntilDoneFailureOrCancellation() =
        runTest(StandardTestDispatcher()) {
            val source = FakeChat(emptyList(), chatFrame())
            val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
            model.setDraft("ship this with attachment")
            assertTrue(model.canSend)

            // Normal completion keeps canSend == false while active and restores it after.
            val gate = CompletableDeferred<Unit>()
            val prepJob = launch {
                model.withAttachmentPreparation {
                    assertFalse(model.canSend)
                    assertEquals(1, model.snapshot.uploading)
                    assertNull(model.send())
                    gate.await()
                }
            }
            runCurrent()
            assertFalse(model.canSend)
            assertEquals(1, model.snapshot.uploading)
            gate.complete(Unit)
            prepJob.join()
            assertTrue(model.canSend)
            assertEquals(0, model.snapshot.uploading)

            // Failure releases the preparation count.
            runCatching {
                model.withAttachmentPreparation {
                    assertFalse(model.canSend)
                    throw IllegalStateException("disk error")
                }
            }
            assertTrue(model.canSend)
            assertEquals(0, model.snapshot.uploading)

            // Cancellation releases the preparation count and restores canResume in Resume mode.
            source.current = chatFrame(mode = Composer.Resume, phase = PhaseView.Exited(ExitCause.Ended))
            source.pending.session = true
            source.deliver(model)
            assertTrue(model.canResume)

            val cancelGate = CompletableDeferred<Unit>()
            val cancelJob = launch {
                model.withAttachmentPreparation {
                    cancelGate.await()
                }
            }
            runCurrent()
            assertFalse(model.canResume)
            assertEquals(1, model.snapshot.uploading)
            cancelJob.cancel()
            cancelJob.join()
            assertTrue(model.canResume)
            assertEquals(0, model.snapshot.uploading)
        }

    @Test
    fun outOfOrderUncommittedDeltaDoesNotOverwriteOnBranchOverviewState() =
        runTest(StandardTestDispatcher()) {
            val git = Git(
                baseBranch = "main",
                branch = "fix",
                uncommitted = ChangeTotals(files = 1u, added = 2u, removed = 0u),
                onBranch = ChangeTotals(files = 2u, added = 9u, removed = 1u),
            )
            val uncommittedChanges = Changes(
                totals = ChangeTotals(1u, 2u, 0u),
                folders = listOf(Folder("", listOf(ChangedFile(path = "dirty.kt", name = "dirty.kt", added = 2u, removed = 0u, status = FileStatus.MODIFIED, binary = false, language = "")))),
            )
            val onBranchChanges = Changes(
                totals = ChangeTotals(2u, 9u, 1u),
                folders = listOf(Folder("", listOf(ChangedFile(path = "branch.kt", name = "branch.kt", added = 9u, removed = 1u, status = FileStatus.MODIFIED, binary = false, language = "")))),
            )
            val source = FakeChat(emptyList(), chatFrame().copy(git = git))
            source.files = uncommittedChanges
            source.overviewGate = CompletableDeferred()
            val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

            model.showOverview(true)
            assertTrue(model.snapshot.overviewChangesLoading)

            // Switch to OnBranch while Uncommitted is in flight.
            model.compare(Comparison.ON_BRANCH)
            assertTrue(model.snapshot.overviewChangesLoading)
            assertNull(model.snapshot.overviewChangesComparison)

            // Late untagged delta from the cancelled Uncommitted request arrives while OnBranch is loading.
            model.apply(
                ChatDelta(
                    chat = 0uL,
                    rows = emptyList(),
                    overview = Overview(jobs = emptyList(), failedServers = emptyList(), changes = uncommittedChanges),
                ),
            )
            assertTrue(model.snapshot.overviewChangesLoading)
            assertNull(model.snapshot.overviewChangesComparison)
            assertNull(model.currentOverview?.changes)

            // OnBranch fails; another stale Uncommitted delta must not clear the error or masquerade as OnBranch.
            source.overviewFailure = RuntimeFailure("host away")
            source.overviewGate!!.complete(Unit)
            runCurrent()
            assertFalse(model.snapshot.overviewChangesLoading)
            assertEquals("host away", model.snapshot.overviewChangesError)

            model.apply(
                ChatDelta(
                    chat = 0uL,
                    rows = emptyList(),
                    overview = Overview(jobs = emptyList(), failedServers = emptyList(), changes = uncommittedChanges),
                ),
            )
            assertEquals("host away", model.snapshot.overviewChangesError)
            assertNull(model.snapshot.overviewChangesComparison)
            assertNull(model.currentOverview?.changes)

            // Retry succeeds with OnBranch changes; a subsequent stale delta keeps OnBranch intact.
            source.overviewFailure = null
            source.overviewGate = null
            source.files = onBranchChanges
            model.retryChangedFiles()
            runCurrent()
            assertEquals(Comparison.ON_BRANCH, model.snapshot.overviewChangesComparison)
            assertEquals(onBranchChanges, model.currentOverview?.changes)

            model.apply(
                ChatDelta(
                    chat = 0uL,
                    rows = emptyList(),
                    overview = Overview(jobs = emptyList(), failedServers = emptyList(), changes = uncommittedChanges),
                ),
            )
            assertEquals(Comparison.ON_BRANCH, model.snapshot.overviewChangesComparison)
            assertEquals(onBranchChanges, model.currentOverview?.changes)
        }

    @Test
    fun restoringRefusedPromptWithTrailingFileAheadOfNewerDraftPreservesOrder() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        // Newer draft contains text with an inline paste B in the middle.
        model.type("Newer  end")
        val pasteText = (1..10).joinToString("\n") { "pasted line $it" }
        model.type("Newer ${pasteText} end")
        val pasteB = model.attachments.single()

        // A refused prompt ended with trailing file A.
        val fileA = DraftAttachment.File(
            BlobRef(hash = ByteKey.of(1, 2, 3), name = "report.pdf", mime = "application/pdf", size = 128uL),
        )
        source.drafts[ByteKey.of(99)] = Draft(
            parts = listOf(
                DraftPart.Text("First"),
                DraftPart.Attachment(fileA),
            ),
        )
        model.apply(
            ChatDelta(
                chat = 0uL,
                rows = emptyList(),
                frame = chatFrame().copy(
                    refused = listOf(
                        RefusedPrompt(
                            inputId = ByteKey.of(99),
                            reason = Refusal(reason = RefusalReason.HOST_UNREACHABLE, detail = null),
                        ),
                    ),
                ),
            ),
        )

        assertEquals("First\nNewer  end", model.draft)
        assertEquals(listOf(fileA, pasteB), model.attachments)

        model.send()!!.join()
        val sent = source.sent.single()
        assertEquals(
            listOf(
                DraftPart.Text("First"),
                DraftPart.Attachment(fileA),
                DraftPart.Text("\nNewer "),
                DraftPart.Attachment(pasteB),
                DraftPart.Text(" end"),
            ),
            sent.parts,
        )
    }

    @Test
    fun questionDraftToResponsesPreservesNonblankOtherVerbatimAndDropsBlank() {
        val spec = AskSpec(
            key = "ask-secret",
            body = AskSpecBody.Question(
                listOf(
                    QuestionSpec(multiSelect = false, allowOther = true, secret = true, options = emptyList()),
                    QuestionSpec(multiSelect = false, allowOther = true, secret = false, options = emptyList()),
                ),
            ),
            choices = emptyList(),
            replyInstead = false,
            defaultToNo = false,
        )
        var t = NativeChatBridge.init(spec, null)
        t = NativeChatBridge.reduce(spec, t.draft, AskEvent.SetOther(question = 0u, text = "  secret  "))
        t = NativeChatBridge.reduce(spec, t.draft, AskEvent.SetOther(question = 1u, text = "   "))
        t = NativeChatBridge.reduce(spec, t.draft, AskEvent.SkipQuestion(question = 1u, advance = sh.amux.uiview.StepAdvance.SEQUENTIAL))
        t = NativeChatBridge.reduce(spec, t.draft, AskEvent.SubmitQuestions)
        val submit = t.submit as AskSubmit.Questions
        assertEquals("  secret  ", submit.responses[0].other)
        assertNull(submit.responses[1].other)
    }

    @Test
    fun anActCancelledByClosingTheChatSetsNoNotice() = runTest {
        val source = FakeChat(emptyList(), chatFrame())
        val answer = CompletableDeferred<ActOutcome?>()
        source.interruptAnswer = answer
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)

        val interrupting = model.interrupt()!!
        runCurrent()
        assertEquals(1, source.interrupts)

        // Closing the chat cancels the act; a closed chat's answer must not
        // read as "This chat is closed." over whatever the person sees next.
        model.close()
        answer.complete(null)
        runCurrent()
        assertTrue(interrupting.isCancelled)
        assertNull(model.snapshot.notice)
    }

    // --- The review ----------------------------------------------------------

    @Test
    fun theChipFromTheRowSendsTheReviewsDrafts() = runTest {
        val chip = ReviewChip(comments = 2u, moved = false)
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame(reviewChip = chip))
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        assertEquals(chip, model.reviewChip)
        assertFalse(model.snapshot.hasDraft)
        assertTrue("the chip's drafts are a message", model.snapshot.hasMessage)
        assertTrue(model.snapshot.canSend)

        model.type("Look at these first.")
        model.send()!!.join()
        assertEquals(listOf("Look at these first."), source.sentWithReview.map { it.text })
        assertTrue(source.sent.isEmpty())
        assertNull("the drafts just sent are not offered again", model.reviewChip)
        assertFalse(model.snapshot.canSend)

        // Before the row says they were sent, a send carries words alone.
        model.type("And the docs.")
        model.send()!!.join()
        assertEquals(listOf("And the docs."), source.sent.map { it.text })

        // The host marked them sent: the row has no chip. A chip after it is new drafts.
        source.current = source.current.copy(reviewChip = null)
        source.deliver(model)
        assertNull(model.reviewChip)
        source.current = source.current.copy(reviewChip = chip)
        source.deliver(model)
        assertEquals("a chip like the one sent is new drafts", chip, model.reviewChip)

        // The chip alone sends.
        model.send()!!.join()
        assertEquals(2, source.sentWithReview.size)
        source.current = source.current.copy(reviewChip = ReviewChip(comments = 3u, moved = true))
        source.deliver(model)
        assertEquals(ReviewChip(comments = 3u, moved = true), model.reviewChip)
    }

    /** While the agent works the chip is a message, so the round button sends rather than interrupts. */
    @Test
    fun theChipAloneIsAMessageWhileTheAgentWorks() {
        val source = FakeChat(
            listOf(proseRow("a", 1)),
            chatFrame(phase = PhaseView.Working, reviewChip = ReviewChip(comments = 1u, moved = true)),
        )
        val model = ChatModel(source = source, scope = idle, loadingHintAfterMs = -1L)
        assertFalse(model.snapshot.hasDraft)
        assertTrue(model.snapshot.hasMessage)
        assertTrue(model.snapshot.canSend)
    }

    /**
     * A queued prompt that carried the review, withdrawn, closed no round:
     * its words come back without the review, and the chip is back, so the
     * next send reads the drafts as they are then.
     */
    @Test
    fun aWithdrawnReviewPromptBringsTheChipBack() = runTest {
        val chip = ReviewChip(comments = 2u, moved = false)
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame(phase = PhaseView.Working, reviewChip = chip))
        source.withReview = Result.success(SendOutcome(inputId = ByteKey.of(7), state = InputState.Queued))
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        model.type("Look at these.")
        model.send()!!.join()
        assertNull("held back while the prompt waits", model.reviewChip)

        // The bridge's draft of a queued prompt never carries the review.
        source.drafts[ByteKey.of(7)] = draftOf("Look at these.")
        val sent = SentReviewRef(reviewId = ByteKey.of(1), round = 1u, inputId = ByteKey.of(7))
        val queued = QueuedRow(
            inputId = ByteKey.of(7),
            text = listOf(
                Segment.Text("Look at these. "),
                Segment.Attachment(AttachmentView.SentReview(comments = 2u, review = sent, text = "")),
            ),
            steered = false,
            canWithdraw = true,
            canSendNow = true,
            fromAgent = null,
        )
        model.withdraw(queued)!!.join()
        assertEquals(listOf(ByteKey.of(7)), source.withdrawn)
        assertEquals("Look at these.", model.draft)
        assertEquals("the drafts are the chip's again", chip, model.reviewChip)

        model.send()!!.join()
        assertEquals("the next send reads the drafts afresh", 2, source.sentWithReview.size)
    }

    /**
     * A queued prompt that carried the review, refused once its host tried
     * it, marked nothing sent: its words come back, the chip is back, and the
     * next send carries the drafts rather than dropping them.
     */
    @Test
    fun aReviewPromptRefusedAfterItQueuedBringsTheChipBack() = runTest {
        val chip = ReviewChip(comments = 2u, moved = false)
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame(phase = PhaseView.Working, reviewChip = chip))
        source.withReview = Result.success(SendOutcome(inputId = ByteKey.of(7), state = InputState.Queued))
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        model.type("Look at these.")
        model.send()!!.join()
        assertNull("held back while the prompt waits", model.reviewChip)

        source.drafts[ByteKey.of(7)] = draftOf("Look at these.")
        source.current = source.current.copy(
            refused = listOf(
                RefusedPrompt(inputId = ByteKey.of(7), reason = Refusal(reason = RefusalReason.HOST_UNREACHABLE, detail = null)),
            ),
        )
        source.deliver(model)
        assertEquals("Look at these.", model.draft)
        assertEquals("Not sent: its device is away", model.snapshot.notice)
        assertEquals("the drafts are the chip's again", chip, model.reviewChip)

        source.withReview = null
        model.send()!!.join()
        assertEquals("the next send carries the drafts", 2, source.sentWithReview.size)
        assertTrue(source.sent.isEmpty())
    }

    @Test
    fun aSendWithTheReviewThatFailsKeepsTheWordsAndTheChip() = runTest {
        val chip = ReviewChip(comments = 1u, moved = false)
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame(reviewChip = chip))
        source.withReview = Result.failure(RuntimeFailure("the review holds no drafts to send"))
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        model.type("Summary.")
        model.send()!!.join()
        assertEquals("Summary.", model.draft)
        assertEquals("the review holds no drafts to send", model.snapshot.notice)
        assertEquals(chip, model.reviewChip)

        // Not known to have landed: the drafts stay drafts until the agent
        // takes a message carrying them, so the chip shows them again.
        source.withReview = Result.success(SendOutcome(inputId = ByteKey.of(8), state = InputState.Uncertain))
        model.send()!!.join()
        assertEquals(chip, model.reviewChip)
    }

    @Test
    fun withoutAChipASendCarriesNoReview() = runTest {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        assertNull(model.reviewChip)
        assertFalse("nothing to send", model.snapshot.canSend)
        model.type("Hello.")
        model.send()!!.join()
        assertEquals(1, source.sent.size)
        assertTrue(source.sentWithReview.isEmpty())
    }

    /**
     * The page opens for a look, moves with the chat's deltas while it is
     * open, and stops when it closes; each look opens the review again.
     */
    @Test
    fun theReviewPageFollowsTheChatsDeltasWhileOpen() = runTest {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame())
        val page = ReviewPage(
            banners = listOf(ReviewBanner.ChangedSince), rows = emptyList(), toFetch = emptyList(),
            opening = false, empty = ReviewEmpty.NOTHING, header = null,
        )
        source.reviewToShow = page
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        assertNull(model.reviewPage)
        val session = model.openReviewPage()
        assertSame(session, model.reviewPage)
        session.latest?.join()
        assertEquals(1, source.reviewOpens)
        source.deliver(model)
        assertEquals(page, session.page)

        val moved = page.copy(banners = emptyList())
        source.reviewOpen = moved
        source.reviewMoved = true
        source.deliver(model)
        assertEquals(moved, session.page)

        val again = model.openReviewPage()
        assertSame("the page open on the chat is the one looked at again", session, again)
        again.latest?.join()
        assertEquals(2, source.reviewOpens)

        model.closeReviewPage()
        assertNull(model.reviewPage)
        assertTrue(session.closed)
        assertEquals(1, source.reviewCloses)
        source.reviewOpen = page
        source.reviewMoved = true
        source.deliver(model)
        assertEquals("a closed page is handed nothing", moved, session.page)

        source.reviewOpen = null
        val next = model.openReviewPage()
        assertNotSame(session, next)
        assertEquals(ReviewSession.OPENING, next.page)
        next.latest?.join()
    }

    @Test
    fun theChipsCrossDiscardsTheDraftsAtTheHost() = runTest {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame(reviewChip = ReviewChip(comments = 2u, moved = false)))
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        model.discardReviewDrafts().join()
        assertEquals(listOf(listOf(ReviewChange.DiscardDrafts)), source.reviewEdits)
        assertNull(model.snapshot.notice)
        assertNull("no page opens for it", model.reviewPage)

        source.editAnswer = ReviewOutcome.Unreachable
        model.discardReviewDrafts().join()
        assertEquals("This agent\u2019s computer can\u2019t be reached, so nothing changed.", model.snapshot.notice)
    }

    @Test
    fun aSentRoundIsRaisedAndReadFromTheHost() = runTest {
        val source = FakeChat(listOf(proseRow("a", 1)), chatFrame())
        val model = ChatModel(source = source, scope = this, loadingHintAfterMs = -1L)
        val sent = SentReviewRef(reviewId = ByteKey.of(1), round = 1u, inputId = ByteKey.of(7))
        model.open(SentRound(sent = sent, text = "Name it."))
        assertEquals(SentRound(sent = sent, text = "Name it."), model.snapshot.roundOpened)
        assertNull("a host that keeps no rounds answers none", model.reviewRound(sent))
        model.roundRaised()
        assertNull(model.snapshot.roundOpened)
    }
}

