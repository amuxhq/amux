package sh.amux.features

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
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
import sh.amux.testsupport.FilesStory
import sh.amux.appcore.FilesProblem
import sh.amux.appcore.FolderRowOf

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class FolderScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val top = FilesStory.REPOSITORY

    @Test
    fun aFoldersRowsCrumbsAndSearchEachOpenWhatTheyName() {
        val actions = mutableListOf<FolderAction>()
        var state by mutableStateOf(FolderScreenState(device = "desk", page = FilesStory.repository, branch = "main"))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) { FolderScreen(state = state, onAction = { actions += it }) }
        }
        composeRule.onNodeWithText("main · desk").assertIsDisplayed()
        composeRule.onNodeWithTag(FilesTags.CRUMBS).assertDoesNotExist()
        composeRule.onNodeWithTag(FilesTags.row("crates")).performClick()
        composeRule.onNodeWithTag(FilesTags.row("README.md")).performClick()
        composeRule.onNodeWithText("Search files and text").assertIsDisplayed()
        composeRule.onNodeWithTag(FilesTags.FINDER).performClick()
        assertEquals(
            listOf(FolderAction.OpenFolder("$top/crates"), FolderAction.OpenFile("$top/README.md"), FolderAction.Search),
            actions,
        )
        // An agent's own files start no other agent.
        composeRule.onNodeWithTag(FilesTags.row("crates")).performTouchInput { longClick() }
        composeRule.onNodeWithTag(FilesTags.NEW_AGENT).assertDoesNotExist()

        state = FolderScreenState(device = "desk", page = FilesStory.deep)
        composeRule.onNodeWithTag(FilesTags.crumb("store")).performClick()
        assertEquals(FolderAction.OpenFolder("$top/crates/store"), actions.last())
    }

    @Test
    fun aDevicesFoldersStartAnAgentWhereTheyAre() {
        val actions = mutableListOf<FolderAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                FolderScreen(
                    state = FolderScreenState(device = "desk", page = FilesStory.home, startsAgents = true),
                    onAction = { actions += it },
                )
            }
        }
        composeRule.onNodeWithText("Filter this folder").assertIsDisplayed()
        composeRule.onNodeWithTag(FilesTags.MORE).performClick()
        composeRule.onNodeWithTag(FilesTags.NEW_AGENT).performClick()
        composeRule.onNodeWithTag(FilesTags.row("notes")).performTouchInput { longClick() }
        composeRule.onNodeWithTag(FilesTags.NEW_AGENT).performClick()
        assertEquals(
            listOf(FolderAction.NewAgentHere(FilesStory.HOME), FolderAction.NewAgentHere("${FilesStory.HOME}/notes")),
            actions,
        )
    }

    /** Why a folder is not shown stands where its rows would, with the way to try again. */
    @Test
    fun aFolderNotReadSaysWhyWhereItsRowsWouldBe() {
        val actions = mutableListOf<FolderAction>()
        var state by mutableStateOf(FolderScreenState(device = "desk"))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) { FolderScreen(state = state, onAction = { actions += it }) }
        }
        composeRule.onNodeWithTag(FilesTags.LOADING).assertIsDisplayed()
        fun says(problem: FilesProblem, words: String) {
            state = FolderScreenState(device = "desk", page = FilesStory.holding(FolderRowOf.Problem(problem)))
            composeRule.onNodeWithText(words).assertIsDisplayed()
        }
        says(FilesProblem.Offline, "desk is offline.")
        says(FilesProblem.Gone, "This folder is gone.")
        says(FilesProblem.NotAllowed, "amux can\u2019t read this folder on desk.")
        says(FilesProblem.Failed("Too many open files."), "Too many open files.")
        composeRule.onNodeWithTag(FilesTags.TRY_AGAIN).performClick()
        assertEquals(listOf<FolderAction>(FolderAction.Refresh), actions)
        says(FilesProblem.Ask, "Allow amux on desk")
        composeRule.onNodeWithText("macOS is asking on that Mac\u2019s own screen.").assertIsDisplayed()
    }

    @Test
    fun aSearchOpensWhatItFindsAndSaysWhenNothingMatches() {
        val actions = mutableListOf<FilesSearchAction>()
        var state by mutableStateOf(FilesSearchState(device = "desk", words = "", found = FilesStory.lately))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                FilesSearchScreen(state = state, onAction = { actions += it })
            }
        }
        composeRule.onNodeWithText("Changed by this agent").assertIsDisplayed()
        composeRule.onNodeWithText("Opened lately").assertIsDisplayed()
        composeRule.onNodeWithTag(FilesTags.FIELD).performTextInput("l")
        assertEquals(FilesSearchAction.Type("l"), actions.last())

        state = state.copy(words = "lease", found = FilesStory.matches)
        composeRule.onNodeWithTag(FilesTags.found("$top/crates/link/src/lease.rs")).performClick()
        assertEquals(FilesSearchAction.OpenFile("$top/crates/link/src/lease.rs"), actions.last())
        fun scrollTo(tag: String) = composeRule.onNodeWithTag(FilesTags.ROWS).performScrollToNode(hasTestTag(tag))
        val line = FilesTags.foundLine("$top/docs/WIRE.md", 88)
        scrollTo(FilesTags.foundMore("$top/crates/link/src/lease.rs"))
        composeRule.onNodeWithTag(FilesTags.foundMore("$top/crates/link/src/lease.rs")).performClick()
        assertEquals(FilesSearchAction.ShowAll("$top/crates/link/src/lease.rs"), actions.last())
        scrollTo(line)
        composeRule.onNodeWithTag(line).performClick()
        assertEquals(FilesSearchAction.OpenFile("$top/docs/WIRE.md", line = 88u), actions.last())

        // Still looking is not yet nothing.
        state = state.copy(found = FilesStory.searching)
        composeRule.onNodeWithTag(FilesTags.NOTHING).assertDoesNotExist()
        state = state.copy(words = "zebra", found = FilesStory.nothing)
        composeRule.onNodeWithTag(FilesTags.NOTHING).assertTextEquals("Nothing matches.")
        composeRule.onNodeWithTag(FilesTags.CLOSE).performClick()
        assertTrue(actions.last() is FilesSearchAction.Close)
    }
}
