package sh.amux.features

import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.activity.OnBackPressedDispatcher
import androidx.compose.ui.test.click
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.geometry.Offset
import sh.amux.wire.BackgroundKind
import sh.amux.uistate.JobStop
import sh.amux.appcore.JobRow
import sh.amux.appcore.ChildStanding
import sh.amux.appcore.FamilyChild
import sh.amux.words.draftOf
import sh.amux.words.words
import sh.amux.wire.ByteKey

import androidx.compose.ui.unit.dp
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.unit.height
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import java.io.File
import sh.amux.appcore.CommandView
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.AnnotatedString
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.uistate.AgentKey
import sh.amux.appcore.AskBody
import sh.amux.appcore.AskCard
import sh.amux.uistate.Attention
import sh.amux.appcore.CardState
import sh.amux.wire.ChangeTotals
import sh.amux.appcore.Changeability
import sh.amux.appvalues.ChatFrame
import sh.amux.appcore.Choice
import sh.amux.appcore.ChoiceOutcome
import sh.amux.uistate.Composer
import sh.amux.appcore.SessionComposer
import sh.amux.uistate.Connection
import sh.amux.appcore.ControlsSummary
import sh.amux.appcore.FamilyHeader
import sh.amux.wire.Filing
import sh.amux.appcore.FleetCard
import sh.amux.wire.Kind
import sh.amux.appcore.ModelChoice
import sh.amux.appcore.Offline
import sh.amux.appcore.Overview
import sh.amux.uistate.PhaseView
import sh.amux.appcore.Placement
import sh.amux.appcore.RowState
import sh.amux.appcore.TurnEnding
import sh.amux.appcore.TurnLine
import sh.amux.appcore.Reach
import sh.amux.wire.RouteKind
import sh.amux.appcore.Row
import sh.amux.appcore.RowKind
import sh.amux.uiformat.Segment
import sh.amux.uiformat.SentReviewRef
import sh.amux.appcore.SettingsView
import sh.amux.appcore.TaskLine
import sh.amux.appcore.TaskMark
import sh.amux.appcore.TasksView
import sh.amux.uistate.Waiting
import sh.amux.testsupport.DoorReading
import sh.amux.uiformat.ProsePart
import sh.amux.testsupport.plainMarkdown
import sh.amux.testsupport.prosePart
import sh.amux.testsupport.MarkdownFixtures
import sh.amux.testsupport.FixtureProviders

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class ChatScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val agentKey = AgentKey(host = ByteKey(ByteArray(16) { 1 }), agent = ByteKey(ByteArray(16) { 2 }))
    private val parentKey = AgentKey(host = ByteKey(ByteArray(16) { 1 }), agent = ByteKey(ByteArray(16) { 1 }))
    private val childKey = AgentKey(host = ByteKey(ByteArray(16) { 1 }), agent = ByteKey(ByteArray(16) { 3 }))

    private fun baseFrame(
        name: String = "refactor-auth",
        phase: PhaseView = PhaseView.Idle,
        mode: Composer = Composer.Send,
        arrivalsHeld: Boolean = false,
        ended: String? = null,
    ): ChatFrame = ChatFrame(
        agent = agentKey,
        name = name,
        provider = FixtureProviders.of(Kind.CLAUDE).first,
        capabilities = FixtureProviders.of(Kind.CLAUDE).second,
        phase = phase,
        composer = SessionComposer(mode = mode, activity = null),
        controls = ControlsSummary(effort = null, mode = null, model = "Opus 4.6", permission = null),
        connection = Connection.LIVE,
        caughtUp = true,
        hasOlder = false,
        arrivalsHeld = arrivalsHeld,
        queue = emptyList(),
        underway = emptyList(),
        refused = emptyList(),
        askInput = null,
        git = null,
        ended = ended,
        changes = null,
        signIn = null,
    )

    private fun sampleRows(): List<Row> = listOf(
        Row(
            id = "r1",
            order = 1uL,
            atMs = 1_000L,
            kind = RowKind.Prompt(text = listOf(ProsePart.Text(plainMarkdown("Fix the retry loop."))), steered = false),
            placement = Placement.Own,
            attention = false,
        ),
        Row(
            id = "r2",
            order = 2uL,
            atMs = 2_000L,
            kind = RowKind.Prose(
                text = listOf(prosePart("Updated backoff logic in `retry.rs`.")),
                streaming = false,
                workingNote = false,
            ),
            placement = Placement.Own,
            attention = false,
        ),
    )

    private fun sampleSettings(): SettingsView = SettingsView(
        models = listOf(
            ModelChoice("opus", "Opus 4.6", "Deep reasoning", listOf("high"), current = true, unlisted = false),
        ),
        efforts = emptyList(),
        permissions = emptyList(),
        modes = emptyList(),
        changeable = Changeability(
            model = true,
            effort = false,
            permission = false,
            mode = false,
        ),
        commands = emptyList(),
    )

    private fun sampleFleetCard(agent: AgentKey, name: String, attention: Attention): FleetCard = FleetCard(
        agent = agent,
        name = name,
        handle = name,
        kind = Kind.CLAUDE,
        provider = "claude",
        providerName = "Claude",
        attention = attention,
        state = if (attention == Attention.NEEDS_YOU) RowState.NeedsYou else RowState.Working,
        folder = "/Users/ada/source/amux",
        phaseSinceMs = 1_000L,
        host = "desk",
        hostReach = Reach.Online(RouteKind.DIRECT),
        place = "amux",
        placeAndDevice = "amux",
        familyAttention = attention,
        members = 1u,
        descendants = 0u,
        backgroundJobs = 0u,
        unseen = false,
        done = false,
        closeHeld = false,
        filing = Filing.OPEN,
        topLevel = false,
        native = false,
    )

    @Test
    fun rendersHeaderTranscriptChangesChipNewActivityPillAndBanners() {
        var jumpedToNewest = false
        var openedReview = false
        var cancelledStop = false
        val rows = sampleRows()
        val state = ChatScreenState(
            subject = ChatSubject(
                name = "refactor-auth",
                host = "desk",
                directory = "/Users/ada/source/amux",
                closeHeld = true,
            ),
            keys = rows.map { it.id },
            frame = baseFrame(arrivalsHeld = true, ended = "This agent was deleted on desk."),
            following = false,
            changes = ChangeTotals(files = 2u, added = 18u, removed = 4u),
            paging = ChatPagingUi.Fetching,
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(
                        onJumpToNewest = { jumpedToNewest = true },
                        onOpenReview = { openedReview = true },
                        onCancelSettle = { cancelledStop = true },
                    ),
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.TITLE).assertIsDisplayed()
        composeRule.onNodeWithText("refactor-auth").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.HELD_STOP).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.ENDED_BANNER).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.PAGING).assertIsDisplayed()
        composeRule.onNodeWithText("Loading earlier…").assertIsDisplayed()
        composeRule.onNodeWithText("Fix the retry loop.").assertIsDisplayed()

        // New activity pill jumps to newest
        composeRule.onNodeWithTag(ChatScreenTags.NEW_ACTIVITY).assertIsDisplayed().performClick()
        assertTrue(jumpedToNewest)

        // Held stop banner cancel button
        composeRule.onNodeWithTag(ChatScreenTags.HELD_STOP_CANCEL).performClick()
        assertTrue(cancelledStop)

        // Changes chip opens review
        composeRule.onNodeWithTag(ChatScreenTags.CHANGES).performClick()
        assertTrue(openedReview)
    }

    /**
     * The journeys check that a chat is current by its header, and read its
     * name after a rename by its title, as on the other clients.
     */
    @Test
    fun titleAndHeaderReadAsTheJourneysCheckThem() {
        var subject by mutableStateOf(ChatSubject(name = "helper", host = "desk", directory = "/Users/ada/source/amux"))
        var mode by mutableStateOf<Composer>(Composer.Send)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = ChatScreenState(
                        subject = subject,
                        keys = emptyList(),
                        frame = baseFrame(name = "helper", mode = mode),
                    ),
                    rowSource = StaticChatRowSource(emptyList()),
                    callbacks = ChatScreenCallbacks(),
                )
            }
        }
        fun read(tag: String) = composeRule.onNodeWithTag(tag).fetchSemanticsNode()
            .let { DoorReading.label(it) to DoorReading.value(it) }

        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()
        assertEquals("helper" to "helper", read(ChatScreenTags.TITLE))
        assertEquals("live", read(ChatScreenTags.HEADER).second)

        subject = subject.copy(reach = Reach.Offline(Offline.PLAIN))
        composeRule.waitForIdle()
        assertEquals("desk · away" to "away", read(ChatScreenTags.HEADER))

        subject = subject.copy(reach = Reach.Online(RouteKind.DIRECT))
        mode = Composer.Waiting(Waiting.DETACHED)
        composeRule.waitForIdle()
        assertEquals("detached", read(ChatScreenTags.HEADER).second)
    }

    @Test
    fun overflowMenuSupportsOverviewSettingsRenameSettleAndOmitsNativeRestrictedItems() {
        var renamedTo: String? = null
        var settled = false
        val rows = sampleRows()
        val state = ChatScreenState(
            subject = ChatSubject(
                name = "refactor-auth",
                host = "studio",
                directory = "/Users/ada/source/amux",
                filing = Filing.OPEN,
                topLevel = true,
                native = false,
            ),
            keys = rows.map { it.id },
            frame = baseFrame(phase = PhaseView.Working),
            overview = Overview(
                jobs = emptyList(),
                failedServers = emptyList(),
                tasks = TasksView(1u, 2u, "Verify", listOf(TaskLine("Verify", TaskMark.CURRENT))),
                limitReached = null,
            ),
            settings = sampleSettings(),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(
                        onRename = { renamedTo = it },
                        onSettle = { settled = true },
                    ),
                )
            }
        }

        // Overview from overflow menu
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_OVERVIEW).performClick()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW).assertIsDisplayed()
        composeRule.onRoot().performTouchInput { swipeRight() }
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW).assertDoesNotExist()

        // Settings from overflow menu
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_SETTINGS).performClick()
        composeRule.onNodeWithTag(AskReviewTags.CHAT_SETTINGS_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.CHAT_SETTINGS_CLOSE).performClick()

        // Rename dialog validates invalid names and confirms valid name
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_RENAME).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.RENAME_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.RENAME_INPUT).performSemanticsAction(SemanticsActions.SetText) {
            it(AnnotatedString("Bad Name!"))
        }
        composeRule.onNodeWithTag(ChatScreenTags.RENAME_PROBLEM).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.RENAME_CONFIRM).assertIsNotEnabled()
        composeRule.onNodeWithTag(ChatScreenTags.RENAME_INPUT).performSemanticsAction(SemanticsActions.SetText) {
            it(AnnotatedString("auth-v2"))
        }
        composeRule.onNodeWithTag(ChatScreenTags.RENAME_CONFIRM).assertIsEnabled().performClick()
        assertEquals("auth-v2", renamedTo)

        // Settling a working agent asks confirmation first
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_SETTLE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.SETTLE_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.SETTLE_CONFIRM).performClick()
        assertTrue(settled)
    }

    @Test
    fun nativeSubagentMenuOmitsDelete() {
        val state = ChatScreenState(
            subject = ChatSubject(
                name = "sub-1",
                host = "desk",
                filing = Filing.CLOSED,
                topLevel = false,
                native = true,
            ),
            family = FamilyHeader(
                children = emptyList(),
                attention = Attention.NEEDS_YOU,
                needYou = 1u,
                parent = sampleFleetCard(parentKey, "parent-agent", Attention.NEEDS_YOU),
            ),
            frame = baseFrame(name = "sub-1"),
        )

        val opened = mutableListOf<AgentKey>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(emptyList()),
                    callbacks = ChatScreenCallbacks(onOpenAgent = { opened += it }),
                )
            }
        }

        composeRule.onNodeWithTag(ChatScreenTags.FAMILY_PARENT).assertIsDisplayed().performClick()
        assertEquals(listOf(parentKey), opened)

        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_UNSETTLE).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_DELETE).assertDoesNotExist()
    }

    @Test
    fun overviewListsStartedAgentsAndOpensOne() {
        val opened = mutableListOf<AgentKey>()
        val state = ChatScreenState(
            subject = ChatSubject(name = "head-agent", host = "desk"),
            family = FamilyHeader(
                children = listOf(FamilyChild(sampleFleetCard(childKey, "worker-a", Attention.NEEDS_YOU), ChildStanding.WAITING)),
                attention = Attention.NEEDS_YOU,
                needYou = 1u,
                parent = null,
            ),
            frame = baseFrame(name = "head-agent"),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(emptyList()),
                    callbacks = ChatScreenCallbacks(onOpenAgent = { opened += it }),
                )
            }
        }

        // The agents this one started are in its overview, which the title opens.
        composeRule.onNodeWithTag(ChatScreenTags.familyChild("worker-a")).assertDoesNotExist()
        composeRule.onNodeWithTag(ChatScreenTags.TITLE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.familyChild("worker-a")).assertIsDisplayed().performClick()
        assertEquals(listOf(childKey), opened)
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW).assertDoesNotExist()
    }

    @Test
    fun askCardTakesOverComposerAreaAndEmitsAnswer() {
        val askActions = mutableListOf<AskAction>()
        val rows = sampleRows()
        val ask = AskCard(
            kind = Kind.CLAUDE,
            key = "ask-1",
            itemKey = "item-1",
            position = 1u,
            count = 1u,
            body = AskBody.Command("cargo test", "", "Verify changes", ""),
            choices = listOf(
                Choice(ChoiceOutcome.AllowOnce, primary = true, takesNote = false, refuses = false),
                Choice(ChoiceOutcome.Deny, primary = false, takesNote = false, refuses = true),
            ),
            replyInstead = false,
            stopsTurn = true,
            defaultToNo = false,
            state = CardState.Open,
        )
        val state = ChatScreenState(
            subject = ChatSubject(name = "refactor-auth", host = "desk"),
            keys = rows.map { it.id },
            frame = baseFrame(phase = PhaseView.NeedsYou),
            ask = ask,
            message = draftOf("kept draft text"),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(
                        onAskAction = { askActions += it },
                        askReducer = sh.amux.testsupport.TestAskReducer,
                    ),
                )
            }
        }

        // Transcript stays visible above ask card, composer is hidden
        composeRule.onNodeWithText("Fix the retry loop.").assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.ASK_CARD).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatComposerTags.ROOT).assertDoesNotExist()

        composeRule.onNodeWithTag(AskReviewTags.askChoice(0)).performClick()
        assertEquals(listOf(AskAction.Choose(0, null, askKey = "ask-1")), askActions)
    }

    private fun accessAsk(paths: Int): AskCard = AskCard(
        kind = Kind.CLAUDE,
        key = "ask-access",
        itemKey = "item-access",
        position = 1u,
        count = 1u,
        body = AskBody.Access(
            reason = "Read build inputs",
            read = (1..paths).map { "/var/cache/module-$it/artifacts" },
            write = emptyList(),
            network = false,
            hosts = emptyList(),
        ),
        choices = listOf(
            Choice(ChoiceOutcome.GrantForTurn, primary = true, takesNote = false, refuses = false),
            Choice(ChoiceOutcome.Deny, primary = false, takesNote = false, refuses = true),
        ),
        replyInstead = false,
        stopsTurn = true,
        defaultToNo = false,
        state = CardState.Open,
    )

    @Test
    fun tallAskLeavesAGlimpseOfTheTranscriptUnderBannersAndANotice() {
        val rows = sampleRows()
        val state = ChatScreenState(
            subject = ChatSubject(name = "refactor-auth", host = "desk", closeHeld = true),
            keys = rows.map { it.id },
            frame = baseFrame(phase = PhaseView.NeedsYou),
            ask = accessAsk(paths = 60),
            notice = "File exceeds the 64 MB limit.",
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(askReducer = sh.amux.testsupport.TestAskReducer),
                )
            }
        }

        val feed = composeRule.onNodeWithTag(ChatScreenTags.FEED).getBoundsInRoot()
        assertTrue("feed is ${feed.height}", feed.height >= 48.dp)
        composeRule.onNodeWithTag(AskReviewTags.ASK_GRANT).assertIsDisplayed()
    }

    @Test
    fun theTabShowsWhileSomethingIsLiveAndBringsTheOverviewIn() {
        val state = ChatScreenState(
            subject = ChatSubject(name = "refactor-auth", host = "desk", key = agentKey),
            frame = baseFrame(),
        )
        var shown by mutableStateOf(state)
        var back: OnBackPressedDispatcher? = null
        composeRule.setContent {
            back = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = shown,
                    rowSource = StaticChatRowSource(emptyList()),
                    callbacks = ChatScreenCallbacks(),
                )
            }
        }
        val tab = composeRule.onNodeWithTag(ChatScreenTags.TAB)
        val card = composeRule.onNodeWithTag(AskReviewTags.OVERVIEW)

        // Changed files are in the overview, but nothing about them is live.
        tab.assertDoesNotExist()
        shown = state.copy(changes = ChangeTotals(files = 2u, added = 18u, removed = 4u))
        tab.assertDoesNotExist()

        val job = JobRow(command = "npm run dev", startedAtMs = 0L, kind = BackgroundKind.SHELL, stop = JobStop.Unavailable)
        shown = state.copy(overview = Overview(jobs = listOf(job), failedServers = emptyList()))
        tab.assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.TAB_WORDS, useUnmergedTree = true).assertExists()

        // A drag brings the card in; one too short springs back.
        tab.performTouchInput { swipe(center, center - Offset(60.dp.toPx(), 0f), durationMillis = 600) }
        card.assertDoesNotExist()
        tab.performTouchInput { swipe(center, center - Offset(240.dp.toPx(), 0f), durationMillis = 600) }
        card.assertIsDisplayed()
        tab.assertDoesNotExist()

        // A swipe to the right over it, a tap on the chat and Back each put it away.
        card.performTouchInput { swipe(center, center + Offset(150.dp.toPx(), 0f), durationMillis = 200) }
        card.assertDoesNotExist()
        tab.performClick()
        card.assertIsDisplayed()
        composeRule.onRoot().performTouchInput { click(Offset(4.dp.toPx(), height / 2f)) }
        card.assertDoesNotExist()
        tab.performClick()
        card.assertIsDisplayed()
        composeRule.runOnUiThread { back!!.onBackPressed() }
        card.assertDoesNotExist()
    }

    @Test
    fun openedAttachmentRendersFullScreenPreviewDialogWithOpenAndShare() {
        var cleared = false
        val openedExternal = mutableListOf<File>()
        val shared = mutableListOf<File>()
        val localFile = File("/tmp/trace.txt")
        val state = ChatScreenState(
            subject = ChatSubject(name = "refactor-auth", host = "desk"),
            frame = baseFrame(),
            openedAttachment = ChatOpenedAttachmentUi(
                name = "trace.txt",
                bytes = null,
                isImage = false,
                file = localFile,
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(emptyList()),
                    callbacks = ChatScreenCallbacks(
                        onOpenAttachmentExternally = { openedExternal += it },
                        onShareAttachment = { shared += it },
                        onClearOpenedAttachment = { cleared = true },
                    ),
                )
            }
        }

        composeRule.onNodeWithTag(ChatScreenTags.PREVIEW_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.PREVIEW_OPEN).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.PREVIEW_SHARE).performClick()
        assertEquals(listOf(localFile), openedExternal)
        assertEquals(listOf(localFile), shared)
        composeRule.onNodeWithTag(ChatScreenTags.PREVIEW_CLOSE).performClick()
        assertTrue(cleared)
    }

    @Test
    fun scrollableTranscriptDoesNotEmitFrameZeroReadingOrPagingAndFollowsCappedTail() {
        val readingEvents = mutableListOf<Boolean>()
        val reachedTopEvents = mutableListOf<Int>()

        fun makeRows(range: IntRange): List<Row> = range.map { i ->
            Row(
                id = "m$i",
                order = i.toULong(),
                atMs = i * 1_000L,
                kind = RowKind.Prose(
                    text = listOf(ProsePart.Text(plainMarkdown("Transcript message number $i with enough text to occupy vertical space."))),
                    streaming = false,
                    workingNote = false,
                ),
                placement = Placement.Own,
                attention = false,
            )
        }

        var rows by mutableStateOf(makeRows(1..50))
        var screenState by mutableStateOf(
            ChatScreenState(
                subject = ChatSubject(name = "long-chat", host = "desk", key = agentKey),
                keys = rows.map { it.id },
                frame = baseFrame(name = "long-chat").copy(hasOlder = true),
                following = true,
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = screenState,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(
                        onReadingChange = { readingEvents += it },
                        onReachedTop = { reachedTopEvents += 0 },
                    ),
                )
            }
        }
        composeRule.waitForIdle()

        assertTrue("frame-0 must never report reading=false: $readingEvents", readingEvents.isEmpty())
        assertTrue("frame-0 while following must never trigger reachedTop: $reachedTopEvents", reachedTopEvents.isEmpty())
        composeRule.onNodeWithText("Transcript message number 50 with enough text to occupy vertical space.")
            .assertIsDisplayed()

        // Cap-scrolling: drop oldest (m1) and append newest (m51) -> same key count (50), new tail key.
        rows = makeRows(2..51)
        screenState = screenState.copy(keys = rows.map { it.id })
        composeRule.waitForIdle()

        assertTrue("cap-scroll must not spuriously unfollow: $readingEvents", readingEvents.isEmpty())
        composeRule.onNodeWithText("Transcript message number 51 with enough text to occupy vertical space.")
            .assertIsDisplayed()

        // Non-drag scroll (e.g. accessibility scroll / mouse wheel) updates reading=false and enables paging.
        composeRule.onNodeWithTag(ChatScreenTags.FEED).performScrollToIndex(0)
        composeRule.waitForIdle()
        assertEquals(listOf(false), readingEvents)
        assertTrue("scrolling to top via non-drag input must trigger paging", reachedTopEvents.isNotEmpty())
    }

    @Test
    fun aFollowingReaderStaysAtTheNewestRowAsTheFeedIsSplicedUnderIt() {
        val readingEvents = mutableListOf<Boolean>()

        fun prose(id: String, words: String): Row = Row(
            id = id,
            order = 0uL,
            atMs = 0L,
            kind = RowKind.Prose(
                text = listOf(ProsePart.Text(plainMarkdown(words))),
                streaming = false,
                workingNote = false,
            ),
            placement = Placement.Own,
            attention = false,
        )
        fun message(i: Int, tall: Boolean = false): Row = prose(
            "m$i",
            if (tall) {
                "Step $i, now running with enough words to wrap over several lines of the feed. ".repeat(4)
            } else {
                "Transcript message number $i with enough text to occupy vertical space."
            },
        )

        var rows by mutableStateOf((1..50).map { message(it) })
        var screenState by mutableStateOf(
            ChatScreenState(
                subject = ChatSubject(name = "long-chat", host = "desk", key = agentKey),
                keys = rows.map { it.id },
                frame = baseFrame(name = "long-chat"),
                following = true,
            ),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = screenState,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(onReadingChange = { readingEvents += it }),
                )
            }
        }
        composeRule.waitForIdle()

        // A live run's step replaced in place by a taller one, the feed
        // keeping its length, its first row and its last.
        rows = rows.mapIndexed { index, row -> if (index == 45) message(46, tall = true).copy(id = "s46") else row }
        screenState = screenState.copy(keys = rows.map { it.id })
        composeRule.waitForIdle()
        assertTrue("a splice under the reader is not the reader moving: $readingEvents", readingEvents.isEmpty())

        // Steps arrive just above the newest row as the oldest rows leave
        // the top: the feed's length and its newest row stay, its first row
        // and every index under the top change.
        rows = rows.drop(3).dropLast(1) + (51..53).map { message(it).copy(id = "s$it") } + message(50)
        screenState = screenState.copy(keys = rows.map { it.id })
        composeRule.waitForIdle()
        assertTrue("rows in and out around the reader are not the reader moving: $readingEvents", readingEvents.isEmpty())
        composeRule.onNodeWithText("Transcript message number 50 with enough text to occupy vertical space.")
            .assertIsDisplayed()

        // Two leave the top and two arrive above the newest, the first row
        // staying: nothing but indexes moves under the anchor.
        rows = rows.take(1) + rows.drop(3).dropLast(1) + listOf(message(54).copy(id = "s54"), message(55).copy(id = "s55")) + message(50)
        screenState = screenState.copy(keys = rows.map { it.id })
        composeRule.waitForIdle()
        assertTrue("a splice keeping the ends is not the reader moving: $readingEvents", readingEvents.isEmpty())
        composeRule.onNodeWithText("Transcript message number 50 with enough text to occupy vertical space.")
            .assertIsDisplayed()

        // The turn ends: its work goes and its line takes its place, the
        // answer staying the newest row.
        rows = rows.take(10) + prose("turn-line:1", "Worked for 41s") + rows.last()
        screenState = screenState.copy(keys = rows.map { it.id })
        composeRule.waitForIdle()
        assertTrue("a turn folding is not the reader moving: $readingEvents", readingEvents.isEmpty())
        composeRule.onNodeWithText("Transcript message number 50 with enough text to occupy vertical space.")
            .assertIsDisplayed()
    }

    @Test
    fun anOpenedTurnsLineStaysWhereItWasTappedThroughOpenPagesAndClose() {
        fun prose(id: String): Row = Row(
            id = id,
            order = 0uL,
            atMs = 0L,
            kind = RowKind.Prose(
                text = listOf(ProsePart.Text(plainMarkdown("Row $id, with enough words to take up a line or two of the feed."))),
                streaming = false,
                workingNote = false,
            ),
            placement = Placement.Own,
            attention = false,
        )
        val line = Row(
            id = "turn-line:7",
            order = 0uL,
            atMs = 0L,
            kind = RowKind.TurnLine(
                TurnLine(
                    turn = 7uL,
                    outcome = TurnEnding.COMPLETED,
                    work = true,
                    open = false,
                    loading = false,
                    unreachable = false,
                    failed = false,
                    durationMs = 91_000L,
                ),
            ),
            placement = Placement.Own,
            attention = false,
        )
        val before = (1..30).map { prose("b$it") }
        val answer = prose("answer")
        val after = (1..3).map { prose("a$it") }
        val toggled = mutableListOf<Long>()
        var rows by mutableStateOf(before + line + answer + after)
        var screenState by mutableStateOf(
            ChatScreenState(
                subject = ChatSubject(name = "long-chat", host = "desk", key = agentKey),
                keys = rows.map { it.id },
                frame = baseFrame(name = "long-chat"),
                following = true,
            ),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = screenState,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(
                        onToggleTurn = { turn ->
                            toggled += turn
                            // As the chat's model does: the reader reads the turn now.
                            screenState = screenState.copy(following = false)
                        },
                    ),
                )
            }
        }
        composeRule.waitForIdle()
        fun lineTop(): Float =
            composeRule.onNodeWithTag(ChatRowTags.row(line.id)).fetchSemanticsNode().boundsInRoot.top
        val tapped = lineTop()

        fun show(next: List<Row>) {
            rows = next
            screenState = screenState.copy(keys = next.map { it.id })
            composeRule.waitForIdle()
        }
        val opened = line.copy(kind = RowKind.TurnLine((line.kind as RowKind.TurnLine).v1.copy(open = true, loading = true)))
        composeRule.onNodeWithTag(ChatRowTags.TURN_LINE).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf(7L), toggled)
        show(before + opened + answer + after)
        assertEquals("opened, reading", tapped, lineTop())
        val first = (1..8).map { prose("w$it") }
        show(before + opened + first + answer + after)
        assertEquals("the first page under the line", tapped, lineTop())
        val second = (9..16).map { prose("w$it") }
        show(before + opened + first + second + answer + after)
        assertEquals("a later page above the answer", tapped, lineTop())
        show(before + line + answer + after)
        assertEquals("closed", tapped, lineTop())
    }

    @Test
    fun theEarlierWorkRowStaysWhereItWasTappedThroughOpenPagesAndClose() {
        fun prose(id: String): Row = Row(
            id = id,
            order = 0uL,
            atMs = 0L,
            kind = RowKind.Prose(
                text = listOf(ProsePart.Text(plainMarkdown("Row $id, with enough words to take up a line or two of the feed."))),
                streaming = false,
                workingNote = false,
            ),
            placement = Placement.Own,
            attention = false,
        )
        fun earlier(open: Boolean, loading: Boolean) = Row(
            id = "earlier-work:7",
            order = 0uL,
            atMs = 0L,
            kind = RowKind.EarlierWork(turn = 7uL, open = open, loading = loading, unreachable = false, failed = false),
            placement = Placement.Own,
            attention = false,
        )
        // A chat opened on a running turn: what came before and the turn's
        // prompt, the row standing for its earlier work, its newest items.
        val before = (1..30).map { prose("b$it") }
        val row = earlier(open = false, loading = false)
        val newest = (1..3).map { prose("n$it") }
        val toggled = mutableListOf<Long>()
        var rows by mutableStateOf(before + row + newest)
        var screenState by mutableStateOf(
            ChatScreenState(
                subject = ChatSubject(name = "long-turn", host = "desk", key = agentKey),
                keys = rows.map { it.id },
                frame = baseFrame(name = "long-turn"),
                following = true,
            ),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = screenState,
                    rowSource = StaticChatRowSource(rows),
                    callbacks = ChatScreenCallbacks(
                        onToggleTurn = { turn ->
                            toggled += turn
                            // As the chat's model does: the reader reads the turn now.
                            screenState = screenState.copy(following = false)
                        },
                    ),
                )
            }
        }
        composeRule.waitForIdle()
        fun rowTop(): Float =
            composeRule.onNodeWithTag(ChatRowTags.row(row.id)).fetchSemanticsNode().boundsInRoot.top
        val tapped = rowTop()

        fun show(next: List<Row>) {
            rows = next
            screenState = screenState.copy(keys = next.map { it.id })
            composeRule.waitForIdle()
        }
        val opened = earlier(open = true, loading = true)
        composeRule.onNodeWithTag(ChatRowTags.EARLIER_WORK).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf(7L), toggled)
        show(before + opened + newest)
        assertEquals("opened, reading", tapped, rowTop())
        val first = (1..8).map { prose("w$it") }
        show(before + opened + first + newest)
        assertEquals("the first page under the row", tapped, rowTop())
        val second = (9..16).map { prose("w$it") }
        val whole = earlier(open = true, loading = false)
        show(before + whole + first + second + newest)
        assertEquals("the last page above the newest items", tapped, rowTop())
        show(before + row + newest)
        assertEquals("closed", tapped, rowTop())
    }

    @Test
    fun failedPagingOffersRetryAndSettingsCommandPreservesNonBlankDraft() {
        val retried = mutableListOf<Int>()
        val draftChanges = mutableListOf<String>()
        val settingsWithCmd = sampleSettings().copy(
            commands = listOf(
                CommandView("compact", "Compact history", "", "built-in", "/", false),
            ),
        )
        val state = ChatScreenState(
            subject = ChatSubject(name = "refactor-auth", host = "desk", key = agentKey),
            keys = emptyList(),
            frame = baseFrame().copy(hasOlder = true),
            paging = ChatPagingUi.Failed("timeout"),
            settings = settingsWithCmd,
            message = draftOf("important unsent prompt"),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = state,
                    rowSource = StaticChatRowSource(emptyList()),
                    callbacks = ChatScreenCallbacks(
                        onReachedTop = { retried += 0 },
                        onDraftChange = { draftChanges += it.words },
                    ),
                )
            }
        }

        // Failed paging notice offers Retry button
        composeRule.onNodeWithTag(ChatScreenTags.PAGING_RETRY).assertIsDisplayed().performClick()
        assertEquals(listOf(0), retried)

        // Selecting a command from Settings while draft is non-blank asks confirmation first
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_SETTINGS).performClick()
        composeRule.onNodeWithTag(AskReviewTags.chatSettingsCommand("compact")).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.COMMAND_REPLACE_DIALOG).assertIsDisplayed()
        assertTrue("draft must not be overwritten before confirmation", draftChanges.isEmpty())

        composeRule.onNodeWithTag(ChatScreenTags.COMMAND_REPLACE_KEEP).performClick()
        assertTrue(draftChanges.isEmpty())

        // Confirming replaces the draft with the command prefix
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_SETTINGS).performClick()
        composeRule.onNodeWithTag(AskReviewTags.chatSettingsCommand("compact")).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.COMMAND_REPLACE_CONFIRM).performClick()
        assertEquals(listOf("/compact "), draftChanges)
    }

    @Test
    fun settingsCommandPreservesExistingCommandArgumentsAndConfirmsDifferentPrefix() {
        val draftChanges = mutableListOf<String>()
        val settingsWithCmd = sampleSettings().copy(
            commands = listOf(
                CommandView("compact", "Compact history", "", "built-in", "/", false),
            ),
        )
        var screenState by mutableStateOf(
            ChatScreenState(
                subject = ChatSubject(name = "refactor-auth", host = "desk", key = agentKey),
                keys = emptyList(),
                frame = baseFrame(),
                settings = settingsWithCmd,
                message = draftOf("/compact keep context"),
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatScreen(
                    state = screenState,
                    rowSource = StaticChatRowSource(emptyList()),
                    callbacks = ChatScreenCallbacks(
                        onDraftChange = { draftChanges += it.words },
                    ),
                )
            }
        }

        // Same command with arguments stays untouched without opening a confirmation dialog.
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_SETTINGS).performClick()
        composeRule.onNodeWithTag(AskReviewTags.chatSettingsCommand("compact")).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.COMMAND_REPLACE_DIALOG).assertDoesNotExist()
        assertTrue("existing arguments for the same command must not be overwritten", draftChanges.isEmpty())

        // Different command sharing a prefix prompts confirmation before overwriting.
        screenState = screenState.copy(message = draftOf("/compact-other"))
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_SETTINGS).performClick()
        composeRule.onNodeWithTag(AskReviewTags.chatSettingsCommand("compact")).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.COMMAND_REPLACE_DIALOG).assertIsDisplayed()
        assertTrue(draftChanges.isEmpty())
    }

    /**
     * A round raised from its chip is the screen's once raised: the model
     * lets it go, the sheet stays, and a chat left and come back to (a tab,
     * a link) does not raise it again.
     */
    @Test
    fun aRaisedRoundGoesWithTheScreen() {
        val sent = SentReviewRef(reviewId = ByteKey.of(1), round = 1u, inputId = ByteKey.of(7))
        var state by mutableStateOf(
            ChatScreenState(
                subject = ChatSubject(name = "refactor-auth", host = "desk", directory = "/Users/ada/source/amux"),
                frame = baseFrame(),
                round = OpenedRound(sent = sent, text = "Name it."),
            ),
        )
        var raised = 0
        var shown by mutableStateOf(true)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                if (shown) {
                    ChatScreen(
                        state = state,
                        rowSource = StaticChatRowSource(emptyList()),
                        callbacks = ChatScreenCallbacks(
                            onRoundRaised = {
                                raised += 1
                                state = state.copy(round = null)
                            },
                        ),
                    )
                }
            }
        }
        composeRule.waitForIdle()
        assertEquals(1, raised)
        composeRule.onNodeWithTag(ReviewTags.ROUND).assertIsDisplayed()

        shown = false
        composeRule.waitForIdle()
        shown = true
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ReviewTags.ROUND).assertDoesNotExist()
        assertEquals("nothing raised it again", 1, raised)
    }
}
