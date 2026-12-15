package sh.amux.features

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.words.EMPTY_DRAFT
import sh.amux.words.draftOf
import sh.amux.wire.ByteKey



import sh.amux.appcore.TaskMark
import sh.amux.appcore.TaskLine
import sh.amux.appcore.TasksView
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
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
import sh.amux.uistate.Activity
import sh.amux.uistate.ActivityKind
import sh.amux.uiformat.AttachmentView
import sh.amux.wire.BlobRef
import sh.amux.appcore.CommandMatch
import sh.amux.appcore.CommandView
import sh.amux.uistate.Composer
import sh.amux.appcore.SessionComposer
import sh.amux.appcore.ControlsSummary
import sh.amux.uistate.ExitCause
import sh.amux.appcore.GroupState
import sh.amux.uistate.JobStop
import sh.amux.wire.Kind
import sh.amux.appcore.Lands
import sh.amux.appcore.Offline
import sh.amux.uistate.PhaseView
import sh.amux.appcore.QueuedRow
import sh.amux.appcore.Reach
import sh.amux.uistate.Refusal
import sh.amux.uistate.RefusalReason
import sh.amux.appcore.RefusedPrompt
import sh.amux.uiformat.Segment
import sh.amux.testsupport.plainMarkdown
import sh.amux.uiformat.ProsePart
import sh.amux.appcore.SentPrompt
import sh.amux.wire.SignInState
import sh.amux.appcore.SignInView
import sh.amux.appcore.Underway
import sh.amux.uistate.Waiting

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
@OptIn(ExperimentalTestApi::class, ExperimentalFoundationApi::class)
class ChatComposerTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun deniedDictationOffersTheWayToSettings() {
        var opened = 0
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = ChatComposerState(
                        composer = SessionComposer(mode = Composer.Send),
                        dictationEnabled = true,
                        dictationSentence = "Dictation needs microphone and speech access. You can allow them in Settings.",
                        dictationDenied = true,
                    ),
                    callbacks = ChatComposerCallbacks(onOpenDictationSettings = { opened++ }),
                )
            }
        }

        // A real press, not only the accessibility action: the message
        // field's touch area must not cover the button.
        composeRule.onNodeWithTag(ChatComposerTags.DICTATION_SETTINGS).performClick()
        assertEquals(1, opened)
    }

    /** A message written over a review opens ready to type; a chat gone back to does not. */
    @Test
    fun onlyAPageOpenedToWriteTakesTheKeyboardAndOnlyOnce() {
        var writing by mutableStateOf(true)
        val restoration = StateRestorationTester(composeRule)
        restoration.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                key(writing) {
                    ChatComposer(
                        state = ChatComposerState(composer = SessionComposer(mode = Composer.Send), writing = writing),
                        callbacks = ChatComposerCallbacks(),
                    )
                }
            }
        }
        val field = composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD)
        field.assertIsFocused()

        restoration.emulateSavedInstanceStateRestore()
        field.assertIsNotFocused()

        writing = false
        field.assertIsNotFocused()
    }

    @Test
    fun sendDisabledWhenEmptyAndEnabledWithDraft() {
        var sentCount = 0
        val emptyState = ChatComposerState(
            composer = SessionComposer(mode = Composer.Send),
            message = EMPTY_DRAFT,
            canSend = true,
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = emptyState,
                    callbacks = ChatComposerCallbacks(onSend = { sentCount++ }),
                )
            }
        }

        composeRule.onNodeWithTag(ChatComposerTags.SEND_BUTTON).assertIsNotEnabled()
    }

    @Test
    fun sendEnabledWithDraftDispatchesOnSend() {
        var sentCount = 0
        val state = ChatComposerState(
            composer = SessionComposer(mode = Composer.Send),
            message = draftOf("Run the migration tests"),
            canSend = true,
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = state,
                    callbacks = ChatComposerCallbacks(onSend = { sentCount++ }),
                )
            }
        }

        composeRule.onNodeWithTag(ChatComposerTags.SEND_BUTTON).assertIsEnabled().performClick()
        assertEquals(1, sentCount)
    }

    @Test
    fun workingWithoutDraftShowsInterruptAndActivityWithSubagents() {
        var interrupted = false
        val state = ChatComposerState(
            composer = SessionComposer(
                mode = Composer.Send,
                activity = Activity(
                    kind = ActivityKind.Subagents(count = 3u),
                    sinceMs = 1_000L,
                    turnSinceMs = 1_000L,
                ),
            ),
            phase = PhaseView.Working,
            message = EMPTY_DRAFT,
            liveSubagents = GroupState(
                agents = 3u,
                running = 2u,
                needsYou = 1u,
                idle = 0u,
                finished = 0u,
                ended = 0u,
                failed = 0u,
                unknown = 0u,
                summary = sh.amux.appcore.SubagentGroupSummary(
                    total = 3u,
                    parts = listOf(
                        sh.amux.appcore.StandingCount(sh.amux.appcore.AgentStanding.RUNNING, 2u),
                        sh.amux.appcore.StandingCount(sh.amux.appcore.AgentStanding.NEEDS_YOU, 1u),
                    ),
                    standing = sh.amux.appcore.AgentStanding.NEEDS_YOU,
                ),
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = state,
                    callbacks = ChatComposerCallbacks(onInterrupt = { interrupted = true }),
                )
            }
        }

        composeRule.onNodeWithTag(ChatComposerTags.INTERRUPT_BUTTON).assertIsDisplayed().performClick()
        assertTrue(interrupted)
    }

    @Test
    fun resumeModeWaitsForADraft() {
        var resumeCount = 0
        val emptyState = ChatComposerState(
            composer = SessionComposer(mode = Composer.Resume),
            phase = PhaseView.Exited(ExitCause.Finished),
            message = EMPTY_DRAFT,
            canResume = true,
            host = "desk",
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = emptyState,
                    callbacks = ChatComposerCallbacks(onResume = { resumeCount += 1 }),
                )
            }
        }

        // A stopped agent's composer is the ordinary one: send resumes.
        composeRule.onNodeWithTag(ChatComposerTags.EXITED_HEAD).assertDoesNotExist()
        composeRule.onNodeWithTag(ChatComposerTags.SEND_BUTTON).assertIsNotEnabled().performClick()
        assertEquals(0, resumeCount)
    }

    @Test
    fun sendingToAStoppedAgentResumesIt() {
        var resumed = false
        val state = ChatComposerState(
            composer = SessionComposer(mode = Composer.Resume),
            phase = PhaseView.Exited(ExitCause.Finished),
            message = draftOf("Pick up from step 3"),
            canResume = true,
            host = "desk",
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = state,
                    callbacks = ChatComposerCallbacks(onResume = { resumed = true }),
                )
            }
        }

        composeRule.onNodeWithTag(ChatComposerTags.SEND_BUTTON).assertIsEnabled().performClick()
        assertTrue(resumed)
    }

    @Test
    fun waitingModeDisablesSendAndShowsKeptDraftPlaceholder() {
        val state = ChatComposerState(
            composer = SessionComposer(mode = Composer.Waiting(Waiting.DETACHED)),
            message = EMPTY_DRAFT,
            host = "desk",
            reach = Reach.Offline(Offline.PLAIN),
            canSend = true,
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(state = state)
            }
        }

        composeRule.onNodeWithText("desk is out of reach · your draft is kept").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatComposerTags.SEND_BUTTON).assertIsNotEnabled()
    }

    @Test
    fun nativeSubagentComposerShowsRunnerStopAndRefusal() {
        val stoppedKeys = mutableListOf<String>()
        val state = ChatComposerState(
            composer = SessionComposer(
                mode = Composer.Native(
                    stop = JobStop.Refused(key = "sub-7", error = "Subagent already finishing"),
                ),
            ),
            provider = "Codex",
            phase = PhaseView.Working,
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = state,
                    callbacks = ChatComposerCallbacks(onStopNative = { stoppedKeys += it }),
                )
            }
        }

        composeRule.onNodeWithTag(ChatComposerTags.NATIVE_COMPOSER).assertIsDisplayed()
        composeRule.onNodeWithText("Codex runs this subagent").assertIsDisplayed()
        composeRule.onNodeWithText("It takes no messages.").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatComposerTags.NATIVE_REFUSED).assertIsDisplayed()
        assertEquals(0, composeRule.onAllNodesWithTag(ChatComposerTags.INPUT_FIELD).fetchSemanticsNodes().size)
        composeRule.onNodeWithTag(ChatComposerTags.NATIVE_STOP).performClick()
        assertEquals(listOf("sub-7"), stoppedKeys)
    }

    @Test
    fun queuedUnderwayAndRefusedPromptsDispatchActions() {
        val sentNow = mutableListOf<QueuedRow>()
        val withdrawn = mutableListOf<QueuedRow>()
        val resent = mutableListOf<ByteKey>()
        val discarded = mutableListOf<ByteKey>()
        val dismissedRefused = mutableListOf<ByteKey>()

        val queuedRow = QueuedRow(
            inputId = ByteKey.of(1),
            text = listOf(Segment.Text("Check lint too")),
            steered = true,
            canWithdraw = true,
            canSendNow = true,
        )
        val underwayRow = SentPrompt(
            inputId = ByteKey.of(2),
            text = listOf(ProsePart.Text(plainMarkdown("Uncertain message"))),
            lands = Lands.QUEUE,
            underway = Underway.MayNotHaveArrived,
        )
        val refusedRow = RefusedPrompt(
            inputId = ByteKey.of(3),
            reason = Refusal(reason = RefusalReason.HOST_UNREACHABLE, detail = null),
        )

        val state = ChatComposerState(
            composer = SessionComposer(mode = Composer.Send),
            queued = listOf(queuedRow),
            underway = listOf(underwayRow),
            refused = listOf(refusedRow),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = state,
                    callbacks = ChatComposerCallbacks(
                        onSendNow = { sentNow += it },
                        onWithdraw = { withdrawn += it },
                        onResend = { resent += it },
                        onDiscard = { discarded += it },
                        onDismissRefused = { dismissedRefused += it },
                    ),
                )
            }
        }

        composeRule.onNodeWithText("Check lint too").assertIsDisplayed()
        composeRule.onNodeWithText("steered").assertIsDisplayed()
        composeRule.onNodeWithTag(ChatComposerTags.queuedSendNow(0)).performClick()
        composeRule.onNodeWithTag(ChatComposerTags.queuedWithdraw(0)).performClick()
        composeRule.onNodeWithTag(ChatComposerTags.underwayResend(0)).performClick()
        composeRule.onNodeWithTag(ChatComposerTags.underwayDiscard(0)).performClick()
        composeRule.onNodeWithTag(ChatComposerTags.refusedDismiss(0)).performClick()

        assertEquals(listOf(queuedRow), sentNow)
        assertEquals(listOf(queuedRow), withdrawn)
        assertEquals(listOf(ByteKey.of(2)), resent)
        assertEquals(listOf(ByteKey.of(2)), discarded)
        assertEquals(listOf(ByteKey.of(3)), dismissedRefused)
    }

    @Test
    fun slashPopupLimitsToFiveItemsAndSelectsCommand() {
        val picked = mutableListOf<CommandMatch>()
        val matches = (1..7).map { idx ->
            CommandMatch(
                command = CommandView(
                    name = "cmd$idx",
                    description = "Run command $idx",
                    argumentHint = "<arg>",
                    source = "built-in",
                    sigil = "/",
                    anywhere = false,
                ),
                picked = "/cmd$idx ",
            )
        }
        val state = ChatComposerState(
            composer = SessionComposer(mode = Composer.Send),
            message = draftOf("/cmd"),
            slashMatches = matches,
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = state,
                    callbacks = ChatComposerCallbacks(onPickCommand = { picked += it }),
                )
            }
        }

        composeRule.onNodeWithTag(ChatComposerTags.SLASH_POPUP).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatComposerTags.slashMatch("cmd5")).assertIsDisplayed()
        assertEquals(0, composeRule.onAllNodesWithTag(ChatComposerTags.slashMatch("cmd6")).fetchSemanticsNodes().size)
        composeRule.onNodeWithTag(ChatComposerTags.slashMatch("cmd2")).performClick()
        assertEquals(listOf(matches[1]), picked)
    }

    @Test
    fun aStartNobodyHeardTheEndOfIsSaidAboveTheComposer() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = ChatComposerState(
                        composer = SessionComposer(mode = Composer.Send),
                        host = "studio",
                        startUnknown = true,
                    ),
                    callbacks = ChatComposerCallbacks(),
                )
            }
        }
        composeRule.onNodeWithTag(ChatComposerTags.START_UNKNOWN).assertIsDisplayed()
        composeRule.onNodeWithText("The connection dropped before studio answered. If it did start, this chat carries on.").assertIsDisplayed()
    }

    @Test
    fun signInAttachmentsModelChipAndDockWork() {
        var openedSettings = false
        val changed = mutableListOf<Draft>()
        val attached = mutableListOf<Pair<AttachChoice, Int?>>()

        val blob = BlobRef(hash = ByteKey.of(4, 5), name = "screenshot.png", mime = "image/png", size = 512_000uL)
        val state = ChatComposerState(
            composer = SessionComposer(mode = Composer.Send),
            host = "studio",
            provider = "Claude",
            signIn = SignInView(state = SignInState.SIGNED_OUT, account = "ada@example.com", message = "Session expired.", providerName = "Claude", hint = "Run claude and sign in with /login."),
            message = Draft(listOf(DraftPart.Text("Look at "), DraftPart.Attachment(DraftAttachment.Image(blob)), DraftPart.Text(" now"))),
            controls = ControlsSummary(model = "Sonnet 4.6", effort = "high"),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = state,
                    callbacks = ChatComposerCallbacks(
                        onDraftChange = { changed += it },
                        onOpenSettings = { openedSettings = true },
                        onAttach = { choice, at -> attached += choice to at },
                    ),
                )
            }
        }

        composeRule.onNodeWithTag(ChatComposerTags.SIGN_IN_NOTICE).assertIsDisplayed()
        // The picture's chip is in the field, among the words; TalkBack
        // takes it out by the action named for it.
        composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD).performCustomAccessibilityActionWithLabel("Remove screenshot.png")
        composeRule.waitForIdle()
        assertEquals(draftOf("Look at  now"), changed.last())

        composeRule.onNodeWithTag(ChatComposerTags.MODEL_CHIP).performClick()
        assertTrue(openedSettings)

        composeRule.onNodeWithTag(ChatComposerTags.ATTACH_BUTTON).performClick()
        composeRule.onNodeWithTag(ChatComposerTags.ATTACH_MENU_PHOTO).performClick()
        // The pick goes where the caret is: the end, as the field opened.
        assertEquals(listOf(AttachChoice.Photo to "Look at  now".length), attached)
    }

    /**
     * Stands in for the chat model: it takes each draft the field hands it
     * and answers with it, as `ChatModel.compose` does. [answering] off holds
     * answers back, as a model whose state has not reached the screen yet.
     */
    private class ComposingModel(initial: Draft) {
        var message by mutableStateOf(initial)
        var edits by mutableIntStateOf(0)
        var answering = true
        var heard = initial

        fun compose(written: Draft) {
            heard = written
            if (answering) answer()
        }

        fun answer() {
            message = heard
            edits += 1
        }
    }

    private fun composerOver(model: ComposingModel) {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatComposer(
                    state = ChatComposerState(
                        composer = SessionComposer(mode = Composer.Send),
                        message = model.message,
                        draftEdits = model.edits,
                    ),
                    callbacks = ChatComposerCallbacks(
                        onDraftChange = { model.compose(it) },
                        pastesAsAttachment = { it.length >= 40 },
                    ),
                )
            }
        }
    }

    /** The field's words, each chip's character and the joiners around it taken out. */
    private fun fieldShows(words: String) {
        composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD).assert(
            SemanticsMatcher("shows \"$words\"") { node ->
                node.config.getOrNull(SemanticsProperties.EditableText)?.text
                    ?.filterNot { it in DraftField.FIRST_MARK..DraftField.LAST_MARK || it == DraftField.JOINER } == words
            },
        )
    }

    private val longPaste = "a pasted log line that runs on well past forty characters"
    private val pasted = DraftAttachment.Text(name = "Pasted text", text = longPaste)

    @Test
    fun aLongPasteIntoAnEmptyFieldBecomesAChip() {
        val model = ComposingModel(EMPTY_DRAFT)
        composerOver(model)

        composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD).performTextInput(longPaste)
        composeRule.waitForIdle()

        assertEquals(Draft(listOf(DraftPart.Attachment(pasted))), model.message)
        fieldShows("")
    }

    /**
     * The symbols a terminal prompt draws from an icon font (a branch, a
     * Powerline arrow) are private-use characters, as chips' characters
     * are: pasted, they stay words, and a long paste holding them is a chip
     * like any other.
     */
    @Test
    fun iconFontSymbolsPastedInStayAsWords() {
        val model = ComposingModel(EMPTY_DRAFT)
        composerOver(model)
        val prompt = "\ue0a0 main \ue0b0 \uf113 ok"

        val input = composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD)
        input.performTextInput(prompt)
        composeRule.waitForIdle()
        assertEquals(draftOf(prompt), model.message)

        input.performTextReplacement("")
        composeRule.waitForIdle()
        val log = "\ue0a0 main \ue0b0 cargo test finished with every suite passing"
        input.performTextInput(log)
        composeRule.waitForIdle()
        assertEquals(Draft(listOf(DraftPart.Attachment(DraftAttachment.Text(name = "Pasted text", text = log)))), model.message)
    }

    @Test
    fun aLongPasteMidSentenceSitsWhereItWasPasted() {
        val model = ComposingModel(draftOf("hello world"))
        composerOver(model)

        val input = composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD)
        input.performTextInputSelection(TextRange(6))
        input.performTextInput(longPaste)
        composeRule.waitForIdle()

        assertEquals(
            Draft(listOf(DraftPart.Text("hello "), DraftPart.Attachment(pasted), DraftPart.Text("world"))),
            model.message,
        )
        fieldShows("hello world")
        // Typing goes on after the chip.
        input.performTextInput("big ")
        composeRule.waitForIdle()
        assertEquals(
            Draft(listOf(DraftPart.Text("hello "), DraftPart.Attachment(pasted), DraftPart.Text("big world"))),
            model.message,
        )
    }

    @Test
    fun aChipTakenOutComesBackOnUndo() {
        val blob = BlobRef(hash = ByteKey.of(4, 5), name = "screenshot.png", mime = "image/png", size = 512_000uL)
        val withChip = Draft(listOf(DraftPart.Text("Look at "), DraftPart.Attachment(DraftAttachment.Image(blob)), DraftPart.Text(" now")))
        val handed = mutableListOf<Draft>()
        lateinit var field: DraftField
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                field = rememberDraftField(withChip, 0, { false }, { handed += it })
                DraftTextField(
                    field = field,
                    images = { null },
                    placeholder = "Message",
                    style = AmuxTheme.typography.body,
                    outputTransformation = null,
                    modifier = Modifier.testTag(ChatComposerTags.INPUT_FIELD),
                )
            }
        }
        val input = composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD)

        input.performCustomAccessibilityActionWithLabel("Remove screenshot.png")
        composeRule.waitForIdle()
        assertEquals(draftOf("Look at  now"), handed.last())

        composeRule.runOnIdle { field.state.undoState.undo() }
        composeRule.waitForIdle()
        assertEquals("the same attachment is back where it was", withChip, handed.last())
    }

    @Test
    fun aChipAloneHasALineAsTallAsWordsHave() {
        val blob = BlobRef(hash = ByteKey.of(4, 5), name = "screenshot.png", mime = "image/png", size = 512_000uL)
        val chip = DraftPart.Attachment(DraftAttachment.Image(blob))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Column {
                    for ((tag, draft) in listOf("words" to draftOf("now"), "chip" to Draft(listOf(chip)))) {
                        DraftTextField(
                            field = rememberDraftField(draft, 0, { false }, {}),
                            images = { null },
                            placeholder = "Message",
                            style = AmuxTheme.typography.body,
                            outputTransformation = null,
                            modifier = Modifier.testTag(tag),
                        )
                    }
                }
            }
        }
        val height = { tag: String -> composeRule.onNodeWithTag(tag).fetchSemanticsNode().size.height }
        assertEquals(height("words"), height("chip"))
    }

    @Test
    fun aRewriteSeenAfterTheFieldMovedOnDoesNotUndoTyping() {
        val model = ComposingModel(draftOf("hello"))
        composerOver(model)
        val input = composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD)
        input.performTextInputSelection(TextRange(5))

        // The person types while the model's answers have not reached the
        // screen; meanwhile an older rewrite (a send clearing the draft) does.
        composeRule.runOnIdle { model.answering = false }
        input.performTextInput("x")
        composeRule.waitForIdle()
        composeRule.runOnIdle { model.message = EMPTY_DRAFT }
        composeRule.waitForIdle()
        fieldShows("hellox")

        // Then the answer arrives, and the person deletes what they typed.
        composeRule.runOnIdle {
            model.answering = true
            model.answer()
        }
        composeRule.waitForIdle()
        input.performTextReplacement("hello")
        composeRule.waitForIdle()

        fieldShows("hello")
        assertEquals(draftOf("hello"), model.message)
    }

    @Test
    fun theCaretStaysInSightAsTheFieldGrowsPastItsHeight() {
        val scroll = ScrollState(0)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                val field = rememberDraftField(EMPTY_DRAFT, 0, { false }, {})
                DraftTextField(
                    field = field,
                    images = { null },
                    placeholder = "Message",
                    style = AmuxTheme.typography.body,
                    outputTransformation = null,
                    scrollState = scroll,
                    modifier = Modifier.testTag(ChatComposerTags.INPUT_FIELD),
                )
            }
        }
        val input = composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD)
        input.performClick()
        for (line in 1..20) {
            input.performTextInput(if (line == 1) "line 1" else "\nline $line")
        }
        composeRule.waitForIdle()

        assertTrue("the field stopped growing and scrolls", scroll.maxValue > 0)
        assertEquals("the caret's line is in sight", scroll.maxValue, scroll.value)
    }
}
