package sh.amux.features

import sh.amux.uiformat.SentReviewRef
import sh.amux.wire.ByteKey

import android.graphics.Bitmap
import android.media.ExifInterface
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.click
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import sh.amux.design.ThumbTarget
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import sh.amux.appcore.TurnLine
import sh.amux.appcore.TurnClosing
import sh.amux.appcore.TurnEnding
import androidx.compose.ui.test.assert
import java.io.File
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
import sh.amux.appcore.AnswerView
import sh.amux.appcore.AskRow
import sh.amux.uiformat.AttachmentView
import sh.amux.wire.BlobRef
import sh.amux.wire.BoundaryKind
import sh.amux.appcore.CallPhase
import sh.amux.appcore.ChildAction
import sh.amux.appcore.Decision
import sh.amux.appcore.DecisionView
import sh.amux.wire.EnvelopeKind
import sh.amux.appcore.ExploreVerb
import sh.amux.appcore.FileChangeView
import sh.amux.uiformat.FileLink
import sh.amux.appcore.FileRow
import sh.amux.appcore.Granted
import sh.amux.appcore.GroupState
import sh.amux.wire.Kind
import sh.amux.appcore.OpenedAgent
import sh.amux.appcore.PermissionGrant
import sh.amux.uistate.PhaseView
import sh.amux.appcore.Placement
import sh.amux.appcore.PlanVerdict
import sh.amux.appcore.QuestionView
import sh.amux.appcore.Resolution
import sh.amux.wire.ReviewStatus
import sh.amux.appcore.Row
import sh.amux.appcore.RowKind
import sh.amux.appcore.Run
import sh.amux.appcore.RunCounts
import sh.amux.uiformat.Segment
import sh.amux.wire.SendState
import sh.amux.appcore.SubagentGroup
import sh.amux.uiformat.ProsePart
import sh.amux.testsupport.plainMarkdown
import sh.amux.testsupport.OptionView
import sh.amux.testsupport.QuestionView
import sh.amux.testsupport.AnswerView
import sh.amux.testsupport.prosePart
import sh.amux.testsupport.MarkdownFixtures

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class ChatRowsTest {
    @get:Rule
    val composeRule = createComposeRule()

    private fun makeRow(
        id: String,
        kind: RowKind,
        attention: Boolean = false,
        decision: Decision? = null,
        group: SubagentGroup? = null,
        opens: ByteKey? = null,
        reads: FileLink? = null,
        run: Run? = null,
    ): Row = Row(
        id = id,
        order = 1uL,
        atMs = 1_750_000_000_000L,
        kind = kind,
        placement = Placement.Own,
        attention = attention,
        decision = decision,
        group = group,
        opens = opens,
        reads = reads,
        run = run,
    )

    @Test
    fun rendersPromptWithAttachmentAndSteeredTag() {
        val fileBlob = BlobRef(hash = ByteKey.of(1, 2, 3), name = "spec.md", mime = "text/markdown", size = 4_096uL)
        val openedAttachments = mutableListOf<AttachmentView>()
        val promptRow = makeRow(
            id = "p1",
            kind = RowKind.Prompt(
                text = listOf(
                    ProsePart.Text(plainMarkdown("Update the parser")),
                    ProsePart.Attachment(AttachmentView.File(fileBlob)),
                ),
                steered = true,
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(
                    row = promptRow,
                    callbacks = ChatRowCallbacks(onOpenAttachment = { openedAttachments += it }),
                )
            }
        }

        // The file's chip sits in the line of words, and opens on a tap.
        composeRule.onNodeWithText("Update the parser", substring = true).assertIsDisplayed()
        composeRule.onNodeWithText("steered").assertIsDisplayed()
        composeRule.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.LinkTestMarker))[0].performClick()
        assertEquals(listOf(AttachmentView.File(fileBlob)), openedAttachments)
    }

    @Test
    fun aSentReviewsChipOpensItsRound() {
        val review = AttachmentView.SentReview(
            comments = 2u,
            review = SentReviewRef(reviewId = ByteKey.of(1), round = 1u, inputId = ByteKey.of(2)),
            text = "",
        )
        val opened = mutableListOf<AttachmentView>()
        val promptRow = makeRow(
            id = "p2",
            kind = RowKind.Prompt(
                text = listOf(ProsePart.Text(plainMarkdown("Fix these")), ProsePart.Attachment(review)),
                steered = false,
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = promptRow, callbacks = ChatRowCallbacks(onOpenAttachment = { opened += it }))
            }
        }

        composeRule.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.LinkTestMarker))[0].performClick()
        assertEquals(listOf<AttachmentView>(review), opened)
    }

    @Test
    fun aLongPasteShowsItsStartUntilOpened() {
        val text = (1..30).joinToString("\n") { "line $it" }
        val toggled = mutableListOf<String>()
        val promptRow = makeRow(
            id = "p3",
            kind = RowKind.Prompt(
                text = listOf(ProsePart.Attachment(AttachmentView.Text(name = "Pasted text", lines = 30u, text = text))),
                steered = false,
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = promptRow, callbacks = ChatRowCallbacks(onToggleExpand = { toggled += it }))
            }
        }

        composeRule.onNodeWithText("line 8", substring = true).assertIsDisplayed()
        composeRule.onNodeWithText("line 9", substring = true).assertDoesNotExist()
        composeRule.onNodeWithText("Show all 30 lines").performClick()
        assertEquals(listOf("p3"), toggled)
    }

    @Test
    fun rendersProseAndThinkingRows() {
        val toggled = mutableListOf<String>()
        val prose = makeRow(
            id = "prose1",
            kind = RowKind.Prose(
                text = listOf(ProsePart.Text(plainMarkdown("Everything compiles."))),
                streaming = true,
                workingNote = true,
            ),
        )
        val thinking = makeRow(
            id = "think1",
            kind = RowKind.Thinking(text = "Checking edge cases.", open = false, durationMs = 8_000L),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Column {
                    ChatRowView(row = prose)
                    ChatRowView(
                        row = thinking,
                        expanded = true,
                        callbacks = ChatRowCallbacks(onToggleExpand = { toggled += it }),
                    )
                }
            }
        }

        composeRule.onNodeWithText("Everything compiles.").assertIsDisplayed()
        composeRule.onNodeWithText("Thought for 8s").assertIsDisplayed()
        composeRule.onNodeWithText("Checking edge cases.").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.kind("thinking")).performClick()
        assertEquals(listOf("think1"), toggled)
    }

    @Test
    fun rendersFoldedAndExpandedExploreRunAndUnresolvedFailure() {
        val toggledRuns = mutableListOf<String>()
        val counts = RunCounts(
            commands = 1u,
            edits = 0u,
            reads = 3u,
            searches = 0u,
            lists = 0u,
            fetches = 0u,
            subagents = 0u,
            other = 0u,
            denied = 0u,
        )
        val foldedRun = Run(
            last = "e4",
            steps = 4u,
            live = false,
            openBelow = false,
            gapBelow = false,
            recent = 0u,
        )
        val exploreFailure = makeRow(
            id = "e4",
            kind = RowKind.Explore(
                verb = ExploreVerb.READ,
                subject = "src/main.rs",
                state = CallPhase.FAILED,
                result = "permission denied",
            ),
            run = foldedRun,
        ).copy(placement = Placement.Folded(counts = counts, clauses = emptyList(), kept = true))

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(
                    row = exploreFailure,
                    callbacks = ChatRowCallbacks(onToggleRun = { toggledRuns += it }),
                )
            }
        }

        composeRule.onNodeWithText("Read 3 files, ran 1 command").assertIsDisplayed()
        composeRule.onNodeWithText("src/main.rs").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.RUN_HEADER).performClick()
        assertEquals(listOf("e4"), toggledRuns)
    }

    @Test
    fun aCommandDrawsNoOutputUntilOpenedThenItsTailUnderTheLinesBefore() {
        val commandRow = makeRow(
            id = "cmd1",
            kind = RowKind.Command(
                command = "cargo test -p store",
                description = "Run store unit tests",
                state = CallPhase.FAILED,
                outputTrimmed = true,
                outputTail = listOf("summary: 1 failed"),
                outputLines = 15u,
                durationMs = 4_200L,
                exitCode = 101,
            ),
            decision = Decision(
                outcome = DecisionView.ALLOWED,
                granted = PermissionGrant.Session,
            ),
        )

        var expanded by mutableStateOf(false)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = commandRow, expanded = expanded)
            }
        }

        composeRule.onNodeWithText("Run store unit tests").assertIsDisplayed()
        composeRule.onNodeWithText("$ cargo test -p store").assertIsDisplayed()
        composeRule.onNodeWithText("summary: 1 failed", useUnmergedTree = true).assertDoesNotExist()
        composeRule.onNodeWithTag(ChatRowTags.COMMAND_EARLIER_LINES, useUnmergedTree = true).assertDoesNotExist()

        expanded = true
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ChatRowTags.COMMAND_OUTPUT_TRIMMED, useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithText("··· 14 earlier lines", useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithText("summary: 1 failed", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun rendersFileChangeRowsListedOnly() {
        val edited = FileRow(path = "src/lib.rs", change = FileChangeView.Edited, added = 14u, removed = 3u)
        val created = FileRow(path = "src/new.rs", change = FileChangeView.Created(lines = 42u), added = 42u, removed = 0u)
        val row = makeRow(
            id = "fc1",
            kind = RowKind.FileChange(files = listOf(edited, created), state = CallPhase.SUCCEEDED),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(
                    row = row,
                )
            }
        }

        composeRule.onNodeWithText("src/lib.rs").assertIsDisplayed()
        composeRule.onNodeWithText("src/new.rs").assertIsDisplayed()
        composeRule.onNodeWithText("Created").assertIsDisplayed()
        // A landed edit's files open nothing: the review opens from the chat's header.
        composeRule.onAllNodesWithTag(ChatRowTags.FILE_CHANGE_ITEM)[0].assertHasNoClickAction()
    }

    @Test
    fun aStepsFileNameOpensTheFileAndTheRestOfItsRowDoesWhatItDid() {
        val opened = mutableListOf<FileLink>()
        val toggled = mutableListOf<String>()
        val read = makeRow(
            "r1",
            RowKind.Explore(ExploreVerb.READ, "src/lib.rs", CallPhase.SUCCEEDED, "fn main() {}"),
            reads = FileLink(path = "src/lib.rs"),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(
                    row = read,
                    callbacks = ChatRowCallbacks(onOpenFile = { opened += it }, onToggleExpand = { toggled += it }),
                )
            }
        }
        composeRule.onNodeWithTag(ChatRowTags.OPEN_FILE, useUnmergedTree = true).performTouchInput { click() }
        assertEquals(listOf(FileLink(path = "src/lib.rs")), opened)
        assertEquals(emptyList<String>(), toggled)

        composeRule.onNodeWithText("Read", useUnmergedTree = true).performTouchInput { click(centerLeft) }
        assertEquals(listOf("r1"), toggled)
        assertEquals(1, opened.size)

        // TalkBack hears the step as one stop, and opens the file from it.
        val step = composeRule.onNode(hasText("Read") and hasText("src/lib.rs")).fetchSemanticsNode()
        val action = step.config[SemanticsActions.CustomActions].single()
        assertEquals("Open File", action.label)
        composeRule.runOnIdle { action.action() }
        assertEquals(2, opened.size)
    }

    @Test
    fun onlyAStepThatLeftAFileOpensIt() {
        val files = listOf(
            FileRow(path = "a.rs", change = FileChangeView.Edited, added = 1u, removed = 0u, line = 7u),
            FileRow(path = "b.rs", change = FileChangeView.Moved(to = "c.rs"), added = 0u, removed = 0u),
            FileRow(path = "d.rs", change = FileChangeView.Deleted, added = 0u, removed = 1u),
        )
        val opened = mutableListOf<FileLink>()
        var row by mutableStateOf(makeRow("fc", RowKind.FileChange(files = files, state = CallPhase.SUCCEEDED)))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = row, callbacks = ChatRowCallbacks(onOpenFile = { opened += it }))
            }
        }
        val names = composeRule.onAllNodesWithTag(ChatRowTags.OPEN_FILE, useUnmergedTree = true)
        names.assertCountEquals(2)
        names[0].performTouchInput { click() }
        names[1].performTouchInput { click() }
        assertEquals(listOf(FileLink(path = "a.rs", line = 7u), FileLink(path = "c.rs")), opened)

        row = makeRow("fc", RowKind.FileChange(files = files, state = CallPhase.FAILED))
        composeRule.waitForIdle()
        names.assertCountEquals(0)

        // A read whose provider named no file, such as a command reading two.
        row = makeRow("s", RowKind.Explore(ExploreVerb.READ, "cat a.rs b.rs", CallPhase.SUCCEEDED, ""))
        composeRule.waitForIdle()
        names.assertCountEquals(0)
    }

    @Test
    fun subagentKeepsOpenAgentSeparateFromExpandAnswerAndHandlesFoldedGroup() {
        val openedAgents = mutableListOf<AgentKey>()
        val expandedRows = mutableListOf<String>()
        val toggledGroups = mutableListOf<String>()

        val agentBytes = ByteKey.of(9, 8, 7)
        val agentKey = AgentKey(host = ByteKey.of(1, 2), agent = agentBytes)
        val opened = OpenedAgent(
            agent = agentKey,
            name = "audit-pass",
            kind = Kind.CLAUDE,
            phase = PhaseView.NeedsYou,
            standing = sh.amux.appcore.AgentStanding.NEEDS_YOU,
        )

        val subagentRow = makeRow(
            id = "sub1",
            kind = RowKind.Subagent(
                description = "Audit error handling",
                continued = false,
                background = false,
                state = CallPhase.SUCCEEDED,
                answer = "Found two unchecked unwraps.",
                durationMs = 15_000L,
            ),
            opens = agentBytes,
        )

        val groupRow = makeRow(
            id = "sub-group-1",
            kind = RowKind.Subagent(
                description = "Subagent A",
                continued = false,
                background = false,
                state = CallPhase.RUNNING,
                answer = "",
                durationMs = null,
            ),
            group = SubagentGroup(
                first = "sub-group-1",
                agents = listOf(ByteKey.of(1), ByteKey.of(2), ByteKey.of(3), ByteKey.of(4)),
                open = false,
            ),
        )
        val groupState = GroupState(
            agents = 4u,
            running = 2u,
            needsYou = 1u,
            idle = 0u,
            finished = 1u,
            ended = 0u,
            failed = 0u,
            unknown = 0u,
            summary = sh.amux.appcore.SubagentGroupSummary(
                total = 4u,
                parts = listOf(
                    sh.amux.appcore.StandingCount(sh.amux.appcore.AgentStanding.RUNNING, 2u),
                    sh.amux.appcore.StandingCount(sh.amux.appcore.AgentStanding.NEEDS_YOU, 1u),
                    sh.amux.appcore.StandingCount(sh.amux.appcore.AgentStanding.DONE, 1u),
                ),
                standing = sh.amux.appcore.AgentStanding.NEEDS_YOU,
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Column {
                    ChatRowView(
                        row = subagentRow,
                        openedAgents = mapOf(agentBytes to opened),
                        callbacks = ChatRowCallbacks(
                            onOpenAgent = { openedAgents += it },
                            onToggleExpand = { expandedRows += it },
                        ),
                    )
                    ChatRowView(
                        row = groupRow,
                        groupState = groupState,
                        callbacks = ChatRowCallbacks(onToggleGroup = { toggledGroups += it }),
                    )
                }
            }
        }

        // Open agent and toggle answer are distinct targets.
        composeRule.onNodeWithTag(ChatRowTags.SUBAGENT_OPEN_AGENT).performClick()
        assertEquals(listOf(agentKey), openedAgents)
        assertTrue(expandedRows.isEmpty())

        composeRule.onNodeWithTag(ChatRowTags.SUBAGENT_TOGGLE_ANSWER).performClick()
        assertEquals(listOf("sub1"), expandedRows)
        assertEquals(1, openedAgents.size)

        // Folded subagent group row toggles group cleanly.
        composeRule.onNodeWithText("4 subagents").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.SUBAGENT_GROUP).performClick()
        assertEquals(listOf("sub-group-1"), toggledGroups)
    }

    @Test
    fun talkBackReadsAPlansStepsAndTheAnswersGivenWithTheirRow() {
        val rows = listOf(
            makeRow(
                id = "ask-plan",
                kind = RowKind.Ask(
                    AskRow.Plan(
                        body = MarkdownFixtures.parsed("1. Split the read path.\n2. Run the spec suite."),
                        verdict = PlanVerdict.OPEN,
                        mode = "",
                        modeName = "",
                        writing = false,
                        note = null,
                        title = "Refactor cache",
                    ),
                ),
            ),
            makeRow(
                id = "ask-q",
                kind = RowKind.Ask(
                    AskRow.Questions(
                        questions = listOf(
                            QuestionView(
                                header = "Storage",
                                question = "Which backend?",
                                multiSelect = false,
                                options = emptyList(),
                                allowOther = true,
                                secret = false,
                            ),
                        ),
                        answers = listOf(
                            AnswerView(picked = listOf("SQLite"), hidden = false, skipped = false, note = null),
                        ),
                        skipped = 0u,
                        resolution = Resolution.ANSWERED,
                        reply = null,
                    ),
                ),
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Column {
                    rows.forEach { row -> ChatRowView(row = row, callbacks = ChatRowCallbacks()) }
                }
            }
        }

        // Each row is one stop whose words carry what it shows under its head,
        // and no label stands in for them.
        composeRule.onNode(
            hasText("Plan proposed") and hasText("Run the spec suite.", substring = true) and
                !SemanticsMatcher.keyIsDefined(SemanticsProperties.ContentDescription),
        ).assertExists()
        composeRule.onNode(
            hasText("Answered") and hasText("SQLite") and
                !SemanticsMatcher.keyIsDefined(SemanticsProperties.ContentDescription),
        ).assertExists()
    }

    @Test
    fun rendersAgentMessageAskRowsErrorCompactionTurnLineAndUnrecognized() {
        val openedImages = mutableListOf<Pair<ByteKey, String>>()
        val rows = listOf(
            makeRow(
                id = "am1",
                kind = RowKind.AgentMessage(
                    from = "worker-1",
                    kind = EnvelopeKind.FINISHED,
                    text = listOf(ProsePart.Text(plainMarkdown("Completed migration."))),
                    to = "",
                    sent = SendState.SENT,
                    rejection = "",
                ),
            ),
            makeRow(
                id = "ask-q",
                kind = RowKind.Ask(
                    AskRow.Questions(
                        questions = listOf(
                            QuestionView(
                                header = "Storage",
                                question = "Which backend?",
                                multiSelect = false,
                                options = emptyList(),
                                allowOther = true,
                                secret = false,
                            ),
                        ),
                        answers = listOf(
                            AnswerView(
                                picked = listOf("SQLite"),
                                hidden = false,
                                skipped = false,
                                note = "Keep bundled",
                            ),
                        ),
                        skipped = 0u,
                        resolution = Resolution.ANSWERED,
                        reply = null,
                    ),
                ),
            ),
            makeRow(
                id = "ask-grant",
                kind = RowKind.Ask(
                    AskRow.Grant(
                        reason = "Write cache",
                        read = emptyList(),
                        write = listOf("target/"),
                        network = false,
                        hosts = emptyList(),
                        resolution = Resolution.ANSWERED,
                        granted = Granted(read = emptyList(), write = listOf("target/"), network = false, forSession = false),
                    ),
                ),
            ),
            makeRow(
                id = "err1",
                kind = RowKind.Error(
                    errorKind = "Rate limit",
                    message = "Quota exhausted for this window.",
                    attempts = 3u,
                    gaveUp = true,
                ),
                attention = true,
            ),
            makeRow(
                id = "cmp1",
                kind = RowKind.Compaction(
                    automatic = true,
                    idle = false,
                    tokensBefore = 148_000uL,
                    tokensAfter = 22_000uL,
                ),
            ),
            makeRow(
                id = "te1",
                kind = RowKind.TurnLine(
                    TurnLine(
                        turn = 3uL,
                        outcome = TurnEnding.COMPLETED,
                        work = true,
                        open = false,
                        loading = false,
                        unreachable = false,
                        failed = false,
                        durationMs = 102_000L,
                    ),
                ),
            ),
            makeRow(
                id = "unrec1",
                kind = RowKind.Unrecognized(what = "future.v2", summary = "unknown payload"),
            ),
            makeRow(
                id = "img1",
                kind = RowKind.Image(
                    path = "diagram.png",
                    generated = true,
                    image = BlobRef(
                        hash = ByteKey.of(7, 7), name = "diagram.png", mime = "image/png", size = 1024uL,
                        width = 600u, height = 400u,
                    ),
                ),
            ),
            makeRow(
                id = "tc1",
                kind = RowKind.ToolCall(
                    server = "github",
                    tool = "create_issue",
                    fact = "#42",
                    state = CallPhase.SUCCEEDED,
                    result = "created",
                ),
            ),
            makeRow(
                id = "child1",
                kind = RowKind.Child(
                    action = ChildAction.START,
                    name = "payment-tests",
                    host = "build",
                    kind = "Codex",
                    state = CallPhase.SUCCEEDED,
                    result = "",
                ),
            ),
            makeRow(
                id = "ar1",
                kind = RowKind.AutoReview(
                    status = ReviewStatus.APPROVED,
                    statusWord = "approved",
                    risk = "low",
                    rationale = "Safe refactor",
                    subject = "diff",
                ),
            ),
            makeRow(
                id = "bnd1",
                kind = RowKind.Boundary(kind = BoundaryKind.CLEARED, cause = ""),
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Column {
                    rows.forEach { row ->
                        ChatRowView(
                            row = row,
                            callbacks = ChatRowCallbacks(
                                onOpenImage = { hash, label -> openedImages += hash to label },
                            ),
                        )
                    }
                }
            }
        }

        composeRule.onNodeWithText("worker-1").assertIsDisplayed()
        composeRule.onNodeWithText("SQLite").assertIsDisplayed()
        composeRule.onNodeWithText("Granted").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.ERROR).assertIsDisplayed()
        composeRule.onNodeWithText("Rate limit").assertIsDisplayed()
        composeRule.onNodeWithText("Compacted · 148k → 22k · automatic").assertIsDisplayed()
        composeRule.onNodeWithText("Worked for 1m 42s").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.UNRECOGNIZED).assertIsDisplayed()
        composeRule.onNodeWithText("future.v2").assertIsDisplayed()
        composeRule.onNodeWithText("github · create_issue").assertIsDisplayed()
        composeRule.onNodeWithText("payment-tests on build").assertIsDisplayed()
        composeRule.onNodeWithText("Auto-approved").assertIsDisplayed()
        composeRule.onNodeWithText("Cleared").assertIsDisplayed()

        composeRule.onNodeWithTag(ChatRowTags.IMAGE_THUMBNAIL).performClick()
        assertEquals(listOf(ByteKey.of(7, 7) to "diagram.png"), openedImages)
    }

    @Test
    fun aPictureTakesItsOwnRoomBeforeItsBytesAreHere() {
        // As a camera held upright stores it: lying down, with a note to turn it.
        val file = File.createTempFile("photo", ".jpg")
        file.outputStream().use {
            Bitmap.createBitmap(90, 30, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.JPEG, 90, it)
        }
        ExifInterface(file.path).run {
            setAttribute(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_ROTATE_90.toString())
            saveAttributes()
        }
        val photo = file.readBytes()
        file.delete()
        val drawn = DecodedImages.decode(photo, maxPx = 90).bitmapOrNull!!
        assertEquals("drawn upright", 30 to 90, drawn.width to drawn.height)

        val blob = BlobRef(
            hash = ByteKey.of(8, 8), name = "photo.jpg", mime = "image/jpeg", size = photo.size.toULong(),
            width = 30u, height = 90u,
        )
        var bytes by mutableStateOf<ByteArray?>(null)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                val here = bytes
                PictureTile(blob = blob, alone = true, imageBytes = { here }, onOpen = {})
            }
        }
        fun size() = composeRule.onNodeWithTag(ChatRowTags.IMAGE_THUMBNAIL).fetchSemanticsNode().size
        val before = size()
        assertEquals(1f / 3f, before.width.toFloat() / before.height, 0.02f)
        bytes = photo
        composeRule.waitForIdle()
        assertEquals(before, size())
    }

    @Test
    fun aFinishedTurnsLineOpensOnTapAndSaysWhenItCannot() {
        val toggled = mutableListOf<Long>()
        fun line(open: Boolean = false, unreachable: Boolean = false, failed: Boolean = false) = makeRow(
            id = "turn-line:4",
            kind = RowKind.TurnLine(
                TurnLine(
                    turn = 4uL,
                    outcome = TurnEnding.FAILED,
                    work = true,
                    open = open,
                    loading = false,
                    unreachable = unreachable,
                    failed = failed,
                    durationMs = 40_000L,
                ),
            ),
        )
        var row by mutableStateOf(line())
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = row, host = "desk", callbacks = ChatRowCallbacks(onToggleTurn = { toggled += it }))
            }
        }

        composeRule.onNodeWithTag(ChatRowTags.TURN_LINE).assertIsDisplayed()
        composeRule.onNodeWithText("Failed after 40s", useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.TURN_LINE)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Collapsed"))
        composeRule.onNodeWithTag(ChatRowTags.TURN_LINE).performClick()
        assertEquals(listOf(4L), toggled)

        row = line(unreachable = true)
        composeRule.waitForIdle()
        composeRule.onNodeWithText("· Can’t reach desk", useUnmergedTree = true).assertIsDisplayed()

        row = line(failed = true)
        composeRule.waitForIdle()
        composeRule.onNodeWithText("· Couldn’t load this turn", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun theRunningTurnsEarlierWorkOpensOnTapAndSaysWhenItCannot() {
        val toggled = mutableListOf<Long>()
        fun earlier(open: Boolean = false, loading: Boolean = false, unreachable: Boolean = false, failed: Boolean = false) =
            makeRow(
                id = "earlier-work:6",
                kind = RowKind.EarlierWork(turn = 6uL, open = open, loading = loading, unreachable = unreachable, failed = failed),
            )
        var row by mutableStateOf(earlier())
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = row, host = "desk", callbacks = ChatRowCallbacks(onToggleTurn = { toggled += it }))
            }
        }

        composeRule.onNodeWithText("Earlier work", useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.EARLIER_WORK)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Collapsed"))
        composeRule.onNodeWithTag(ChatRowTags.EARLIER_WORK).performClick()
        assertEquals(listOf(6L), toggled)

        row = earlier(open = true, loading = true)
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ChatRowTags.EARLIER_WORK)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Expanded"))
        composeRule.onNodeWithText("· Loading…", useUnmergedTree = true).assertIsDisplayed()

        row = earlier(unreachable = true)
        composeRule.waitForIdle()
        composeRule.onNodeWithText("· Can’t reach desk", useUnmergedTree = true).assertIsDisplayed()

        row = earlier(failed = true)
        composeRule.waitForIdle()
        composeRule.onNodeWithText("· Couldn’t load this turn", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun aBackgroundTasksEndReadsAsOneLineAndOpensToItsWords() {
        var expanded by mutableStateOf(false)
        val row = makeRow(
            id = "task-1",
            kind = RowKind.Task(
                description = "Run the nightly build\nwith every suite",
                state = CallPhase.SUCCEEDED,
                result = "all 214 tests passed",
                exitCode = null,
            ),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = row, expanded = expanded)
            }
        }

        composeRule.onNodeWithText("Background task finished: Run the nightly build", useUnmergedTree = true)
            .assertIsDisplayed()
        composeRule.onAllNodesWithTag(ChatRowTags.DISCLOSURE, useUnmergedTree = true).assertCountEquals(1)
        composeRule.onNodeWithText("all 214 tests passed", useUnmergedTree = true).assertDoesNotExist()
        expanded = true
        composeRule.waitForIdle()
        composeRule.onNodeWithText("all 214 tests passed", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun aBackgroundTasksEndWithNothingSaidNeitherOpensNorSaysItCould() {
        val row = makeRow(
            id = "task-2",
            kind = RowKind.Task(description = "Run the nightly build", state = CallPhase.SUCCEEDED, result = "", exitCode = null),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = row)
            }
        }

        composeRule.onAllNodes(hasClickAction()).assertCountEquals(0)
        composeRule.onAllNodesWithTag(ChatRowTags.DISCLOSURE, useUnmergedTree = true).assertCountEquals(0)
    }

    @Test
    fun aRunsLineLeadsWithItsGlyphAndTrailsItsDisclosure() {
        val counts = RunCounts(
            commands = 0u, edits = 0u, reads = 5u, searches = 0u, lists = 0u, fetches = 0u, subagents = 0u,
            other = 0u, denied = 0u,
        )
        val run = Run(last = "r5", steps = 5u, live = false, openBelow = false, gapBelow = false, recent = 0u)
        val row = makeRow(
            id = "r5",
            kind = RowKind.Explore(
                verb = ExploreVerb.READ, subject = "crates/store/README.md", state = CallPhase.SUCCEEDED, result = "",
            ),
            run = run,
        ).copy(placement = Placement.Folded(counts = counts, clauses = emptyList(), kept = false))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = row)
            }
        }

        // As the Mac draws it: the words, then the mark that it opens, the
        // glyph column left to the run's glyph as it is to every step's.
        val words = composeRule.onNodeWithText("Read 5 files", useUnmergedTree = true).fetchSemanticsNode()
        val disclosures = composeRule.onAllNodesWithTag(ChatRowTags.DISCLOSURE, useUnmergedTree = true)
        disclosures.assertCountEquals(1)
        val disclosure = disclosures[0].fetchSemanticsNode()
        assertTrue(
            "the disclosure trails the words",
            disclosure.boundsInRoot.left >= words.boundsInRoot.right,
        )
        val header = composeRule.onNodeWithTag(ChatRowTags.RUN_HEADER).fetchSemanticsNode()
        assertTrue(
            "the words leave the glyph's cell before them",
            words.boundsInRoot.left - header.boundsInRoot.left >= 20f,
        )
    }

    @Test
    fun aOneLineStepThatOpensUnderAMessageReachesIntoItsGapForItsTarget() {
        val toggled = mutableListOf<String>()
        val row = makeRow(
            id = "task-3",
            kind = RowKind.Task(description = "Run the nightly build", state = CallPhase.SUCCEEDED, result = "done", exitCode = null),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Column {
                    Spacer(Modifier.height(40.dp))
                    ChatRowView(
                        row = row,
                        roomAbove = RowGridMetrics.ProseBottom,
                        callbacks = ChatRowCallbacks(onToggleExpand = { toggled += it }),
                    )
                }
            }
        }

        val density = composeRule.density
        val placed = composeRule.onNodeWithTag(ChatRowTags.kind("task")).fetchSemanticsNode().boundsInRoot
        val target = composeRule.onNode(hasClickAction()).fetchSemanticsNode().boundsInRoot
        val minimum = with(density) { ThumbTarget.MinSize.toPx() }
        val room = with(density) { RowGridMetrics.ProseBottom.toPx() }
        // The audit's 48 dp is the target, which takes the room above first.
        assertTrue("the target is ${target.height}px", target.height >= minimum - 1f)
        assertEquals(placed.top - room, target.top, 1f)
        assertEquals(placed.bottom, target.bottom, 1f)
        // So the row adds that much less to the chat than 48 dp.
        assertEquals(minimum - room, placed.height, 1f)
        // A tap just above the row, in that room, opens it.
        composeRule.onRoot().performTouchInput {
            click(Offset(placed.center.x, placed.top - with(density) { 4.dp.toPx() }))
        }
        assertEquals(listOf("task-3"), toggled)
    }

    @Test
    fun aTurnsClosingWordsDrawUnderTheRowTheyAreGiven() {
        val answer = makeRow(
            id = "answer",
            kind = RowKind.Prose(listOf(ProsePart.Text(plainMarkdown("Partly done."))), false, false),
        ).copy(closing = TurnClosing(words = "Claude exited: exit code 1", failed = false))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatRowView(row = answer)
            }
        }
        composeRule.onNodeWithText("Partly done.", substring = true).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.TURN_NOTE, useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNodeWithText("Claude exited: exit code 1", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun aStepAndFormFieldNamesRender() {
        val childStep = makeRow(
            id = "legacy-child",
            kind = RowKind.Explore(
                verb = ExploreVerb.READ,
                subject = "src/lib.rs",
                state = CallPhase.SUCCEEDED,
                result = "",
            ),
        )
        val formRow = makeRow(
            id = "form-1",
            kind = RowKind.Ask(
                AskRow.Form(
                    server = "deploy",
                    message = "Release settings",
                    fields = listOf("version", "dry_run"),
                    resolution = Resolution.ANSWERED,
                ),
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Column {
                    ChatRowView(row = childStep)
                    ChatRowView(row = formRow)
                }
            }
        }

        composeRule.onNodeWithTag(ChatRowTags.row("legacy-child")).assertIsDisplayed()
        composeRule.onNodeWithText("src/lib.rs").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatRowTags.row("form-1")).assertIsDisplayed()
        composeRule.onNodeWithText("version, dry_run").assertIsDisplayed()
    }
}
