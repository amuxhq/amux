package sh.amux.features

import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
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
import sh.amux.wire.BackgroundKind
import sh.amux.wire.ChangeTotals
import sh.amux.uiview.ChangedFile
import sh.amux.uiview.Changes
import sh.amux.uiview.Comparison
import sh.amux.uiview.ContextView
import sh.amux.uiview.FileStatus
import sh.amux.uiview.Folder
import sh.amux.uiview.JobRow
import sh.amux.uistate.JobStop
import sh.amux.uiview.Overview
import sh.amux.uiview.ServerView
import sh.amux.uiview.TaskLine
import sh.amux.uiview.TaskMark
import sh.amux.uiview.TasksView
import sh.amux.uiview.UsageLabel
import sh.amux.wire.UsageState
import sh.amux.uiview.UsageView
import sh.amux.uiview.UsageWindowView

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class ChatOverviewSheetTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val nowMs = 1_750_000_000_000L

    private fun sampleState(): ChatOverviewState = ChatOverviewState(
        subject = ChatSubjectUi(
            name = "refactor-auth",
            host = "studio",
            directory = "/Users/ada/source/amux",
            branch = "android",
            address = "studio/refactor-auth",
        ),
        overview = Overview(
            tasks = TasksView(
                done = 3u,
                total = 7u,
                current = "Updating the pairing copy",
                entries = listOf(
                    TaskLine("Audit strings", TaskMark.DONE),
                    TaskLine("Updating the pairing copy", TaskMark.CURRENT),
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
            failedServers = listOf(
                ServerView(name = "github", error = "token expired", needsAuth = true),
            ),
            usageNearLimit = UsageView(
                blocked = false,
                windows = listOf(
                    UsageWindowView(
                        label = UsageLabel.FiveHour,
                        state = UsageState.NEAR_LIMIT,
                        resetsAtMs = nowMs + 3_600_000L,
                        usedPercent = 88.0,
                    ),
                ),
                credits = "$4.20 left",
            ),
            changes = Changes(
                totals = ChangeTotals(files = 2u, added = 25u, removed = 8u),
                folders = listOf(
                    Folder(
                        path = "",
                        files = listOf(
                            ChangedFile(path = "README.md", name = "README.md", added = 5u, removed = 1u, status = FileStatus.MODIFIED, binary = false, language = ""),
                        ),
                    ),
                    Folder(
                        path = "src/auth/",
                        files = listOf(
                            ChangedFile(path = "src/auth/token.rs", name = "token.rs", added = 20u, removed = 7u, status = FileStatus.MODIFIED, binary = false, language = ""),
                        ),
                    ),
                ),
            ),
        ),
        context = ContextView(
            usedTokens = 168_000uL,
            nearFull = true,
            percent = 84uL,
            windowTokens = 200_000uL,
        ),
        comparisons = listOf(Comparison.UNCOMMITTED, Comparison.ON_BRANCH),
        comparison = Comparison.UNCOMMITTED,
        baseBranch = "main",
        nowMs = nowMs,
    )

    @Test
    fun overviewRendersJobsStopConfirmationServersUsageAndChangedFiles() {
        val actions = mutableListOf<ChatOverviewAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatOverviewSheetContent(
                    state = sampleState(),
                    onAction = { actions += it },
                )
            }
        }

        // The task list docks above the composer, so the overview leaves it out.
        composeRule.onNodeWithText("Updating the pairing copy").assertDoesNotExist()

        // Background jobs & stop confirmation AlertDialog
        composeRule.onNodeWithTag(AskReviewTags.overviewJob(0)).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("Stopping…").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.overviewJobStop(0)).performScrollTo().performClick()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_STOP_DIALOG).assertIsDisplayed()
        assertTrue("stop must not fire before confirmation", actions.isEmpty())
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_STOP_CONFIRM).performClick()
        assertEquals(ChatOverviewAction.StopJob("job-1"), actions.last())

        // Failed tool server
        composeRule.onNodeWithTag(AskReviewTags.overviewServer("github")).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("github needs sign-in").assertIsDisplayed()

        // Usage warning
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_USAGE).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("88% used").assertIsDisplayed()

        // Context
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_CONTEXT).performScrollTo().assertIsDisplayed()

        // The changed files are listed only; the link under them opens the review.
        composeRule.onNodeWithTag(AskReviewTags.overviewFile("src/auth/token.rs"))
            .performScrollTo()
            .assertIsDisplayed()
            .assertHasNoClickAction()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_REVIEW).performScrollTo().performClick()
        assertEquals(ChatOverviewAction.OpenReview, actions.last())
    }

    @Test
    fun mismatchedComparisonHidesStaleFilesAndErrorOffersRetry() {
        val actions = mutableListOf<ChatOverviewAction>()
        val mismatched = sampleState().copy(
            comparison = Comparison.ON_BRANCH,
            changesComparison = Comparison.UNCOMMITTED,
            changesLoading = true,
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatOverviewSheetContent(
                    state = mismatched,
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_CHANGES_LOADING).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.overviewFile("src/auth/token.rs")).assertDoesNotExist()
    }

    @Test
    fun failedFileListingShowsErrorAndEmitsRetry() {
        val actions = mutableListOf<ChatOverviewAction>()
        val failed = sampleState().copy(
            comparison = Comparison.ON_BRANCH,
            changesComparison = Comparison.UNCOMMITTED,
            changesLoading = false,
            changesError = "host away",
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatOverviewSheetContent(
                    state = failed,
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_CHANGES_ERROR).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_CHANGES_RETRY).performScrollTo().performClick()
        assertEquals(listOf(ChatOverviewAction.RetryChanges), actions)
    }
}
