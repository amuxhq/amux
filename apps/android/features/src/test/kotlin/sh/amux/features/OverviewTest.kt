package sh.amux.features

import android.content.Context
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.appvalues.BranchView
import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalRunState
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.uistate.AgentKey
import sh.amux.uistate.JobStop
import sh.amux.appcore.JobRow
import sh.amux.appcore.Overview
import sh.amux.appcore.ServerView
import sh.amux.appcore.TaskLine
import sh.amux.appcore.TaskMark
import sh.amux.appcore.TasksView
import sh.amux.wire.BackgroundKind
import sh.amux.wire.ByteKey
import sh.amux.wire.ChangeTotals
import sh.amux.words.ChatCard
import sh.amux.words.LiveWork

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class OverviewTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val nowMs = 1_750_000_000_000L
    private val actions = mutableListOf<OverviewAction>()

    private fun show(changes: ChangeTotals? = ChangeTotals(files = 2u, added = 25u, removed = 8u)) {
        val card = ChatCard.of(
            git = BranchView(name = "android", base = "main"),
            folder = "/Users/ada/source/amux",
            native = false,
            changes = changes,
            overview = Overview(
                tasks = TasksView(
                    done = 1u,
                    total = 3u,
                    current = "Updating the pairing copy",
                    entries = listOf(
                        TaskLine("Audit strings", TaskMark.DONE),
                        TaskLine("Update the pairing copy", TaskMark.CURRENT),
                        TaskLine("Run tests", TaskMark.TODO),
                    ),
                ),
                jobs = listOf(
                    JobRow(
                        command = "cargo test -p store",
                        startedAtMs = nowMs - 45_000L,
                        kind = BackgroundKind.SHELL,
                        stop = JobStop.Offered("job-1"),
                    ),
                    JobRow(
                        command = "npm run dev",
                        startedAtMs = nowMs - 120_000L,
                        kind = BackgroundKind.SHELL,
                        stop = JobStop.Stopping,
                    ),
                ),
                failedServers = listOf(ServerView(name = "linear", error = "connection refused", needsAuth = false)),
            ),
            family = null,
            terminals = listOf(
                TerminalItem(
                    id = "t1", name = "zsh", state = TerminalRunState.RUNNING, command = "just dev", exitCode = null,
                    lastLine = "", cwd = "", views = 1u, runningSinceMs = 0uL, usedAtMs = 0uL,
                ),
            ),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                OverviewCard(
                    state = OverviewState(card = card, name = "refactor-auth", place = "amux", device = "studio"),
                    onAction = { actions += it },
                    clock = { nowMs },
                )
            }
        }
    }

    @Test
    fun theCardSaysWhereItWorksAndItsChangesOpenTheReview() {
        show()
        composeRule.onNodeWithText("android").assertIsDisplayed()
        composeRule.onNodeWithText("from main · amux on studio").assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_CHANGES).performClick()
        assertEquals(listOf<OverviewAction>(OverviewAction.Review), actions)

        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_BRANCH).performSemanticsAction(SemanticsActions.OnLongClick)
        composeRule.onNodeWithText("Copy Branch").performClick()
        assertEquals(OverviewAction.Copy("android"), actions.last())
    }

    /** The files are there whether or not the agent changed any. */
    @Test
    fun withNothingChangedThereIsNothingToReviewAndTheFilesStillOpen() {
        show(changes = null)
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_FILES).performClick()
        assertEquals(listOf<OverviewAction>(OverviewAction.Files), actions)
        composeRule.onNodeWithText("No changes yet").assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_CHANGES).assertDoesNotExist()
    }

    @Test
    fun aJobsStopAsksUnderItsRowFirst() {
        show()
        composeRule.onNodeWithText("Stopping…").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.overviewJobStop(1)).assertDoesNotExist()
        composeRule.onNodeWithTag(AskReviewTags.overviewJobStop(0)).performScrollTo().performClick()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_STOP_CANCEL).performScrollTo().performClick()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_STOP_CONFIRM).assertDoesNotExist()
        composeRule.onNodeWithTag(AskReviewTags.overviewJobStop(0)).performClick()
        assertTrue("a stop must not go before it is confirmed", actions.isEmpty())
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_STOP_CONFIRM).performScrollTo().performClick()
        assertEquals(listOf<OverviewAction>(OverviewAction.StopJob("job-1")), actions)
    }

    @Test
    fun whatIsDoneAndWhatWentWrongOpenUnderTheirRows() {
        show()
        composeRule.onNodeWithTag(ChatComposerTags.task(0)).assertDoesNotExist()
        composeRule.onNodeWithTag(ChatComposerTags.task(1)).assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_DONE).performClick()
        composeRule.onNodeWithTag(ChatComposerTags.task(0)).assertIsDisplayed()

        composeRule.onNodeWithText("connection refused").assertDoesNotExist()
        composeRule.onNodeWithTag(AskReviewTags.overviewServer("linear")).performScrollTo().performClick()
        composeRule.onNodeWithText("connection refused").performScrollTo().assertIsDisplayed()

        composeRule.onNodeWithTag(AskReviewTags.overviewTerminal(0)).performScrollTo().performClick()
        assertEquals(listOf<OverviewAction>(OverviewAction.OpenTerminal("t1")), actions)
    }

    @Test
    fun aDragSettlesTheWayItWasGoing() {
        fun settles(shown: Float, from: Boolean, inward: Float = 0f) =
            OverviewReveal.settles(shown, wasOpen = from, inward = inward)
        assertFalse(settles(0.3f, from = false))
        assertTrue(settles(0.45f, from = false))
        assertTrue(settles(0.7f, from = true))
        assertFalse(settles(0.55f, from = true))
        assertTrue("a flick inward opens it", settles(0.05f, from = false, inward = 800f))
        assertFalse("a flick outward shuts it", settles(0.95f, from = true, inward = -800f))
    }

    private lateinit var reveal: OverviewReveal
    private var live by mutableStateOf<LiveWork?>(LiveWork.Background(1))

    private fun layer() {
        composeRule.mainClock.autoAdvance = false
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light) {
                reveal = rememberOverviewReveal()
                OverviewLayer(
                    reveal = reveal, live = live, agent = agent(1), insets = PaddingValues(), dock = { 100.dp },
                    onOpen = { reveal.open() },
                ) { Box(Modifier.size(300.dp, 400.dp).testTag("card")) }
            }
        }
        composeRule.mainClock.advanceTimeBy(1_000L)
    }

    @Test
    fun openedWhileItLeansInItStaysOpen() {
        layer()
        composeRule.runOnUiThread { reveal.leanIn() }
        // Out at its furthest, about to spring back.
        composeRule.mainClock.advanceTimeBy(540L)
        assertTrue(reveal.showing)
        composeRule.runOnUiThread { reveal.open() }
        composeRule.mainClock.advanceTimeBy(3_000L)
        assertEquals(1f, reveal.shown.value, 0f)
        composeRule.onNodeWithTag("card").assertIsDisplayed()
    }

    @Test
    fun aTabComesBackOnlyForWhatIsStillUnderWay() {
        layer()
        composeRule.onNodeWithTag(ChatScreenTags.TAB).assertIsDisplayed()
        composeRule.runOnUiThread { reveal.open() }
        composeRule.mainClock.advanceTimeBy(1_000L)
        live = null
        composeRule.mainClock.advanceTimeBy(1_000L)
        // Swiped away again: nothing is live, so there is no tab on its edge.
        composeRule.runOnUiThread { reveal.drag(200f) }
        composeRule.mainClock.advanceTimeBy(500L)
        composeRule.onNodeWithTag(ChatScreenTags.TAB).assertDoesNotExist()
        composeRule.runOnUiThread { reveal.release(5_000f) }
        composeRule.mainClock.advanceTimeBy(1_000L)
        composeRule.onNodeWithTag(ChatScreenTags.TAB).assertDoesNotExist()
        composeRule.onNodeWithTag("card").assertDoesNotExist()
    }

    @Test
    fun theTabSaysItsWordsOnceNotAfterEveryClose() {
        layer()
        composeRule.onNodeWithTag(ChatScreenTags.TAB_WORDS, useUnmergedTree = true).assertExists()
        composeRule.runOnUiThread { reveal.open() }
        composeRule.mainClock.advanceTimeBy(1_000L)
        composeRule.runOnUiThread { reveal.close() }
        composeRule.mainClock.advanceTimeBy(1_000L)
        composeRule.onNodeWithTag(ChatScreenTags.TAB).assertIsDisplayed()
        composeRule.onNodeWithTag(ChatScreenTags.TAB_WORDS, useUnmergedTree = true).assertDoesNotExist()
    }

    private fun lesson(): OverviewLesson = OverviewLesson(
        ApplicationProvider.getApplicationContext<Context>()
            .getSharedPreferences("overview-test", Context.MODE_PRIVATE)
            .also { it.edit().clear().commit() },
    )

    private fun agent(number: Byte) = AgentKey(host = ByteKey(byteArrayOf(1)), agent = ByteKey(byteArrayOf(number)))

    @Test
    fun itLeansInOnceInAChatAndInThreeChatsAtMost() {
        val lesson = lesson()
        assertFalse(lesson.begins(null))
        assertTrue(lesson.begins(agent(1)))
        assertFalse(lesson.begins(agent(1)))
        assertTrue(lesson.begins(agent(2)))
        assertTrue(lesson.begins(agent(3)))
        assertFalse(lesson.begins(agent(4)))
    }

    @Test
    fun itStopsLeaningInForGoodOnceTheOverviewHasBeenOpened() {
        val lesson = lesson()
        assertTrue(lesson.begins(agent(1)))
        lesson.learned()
        assertFalse(lesson.begins(agent(2)))
    }
}
