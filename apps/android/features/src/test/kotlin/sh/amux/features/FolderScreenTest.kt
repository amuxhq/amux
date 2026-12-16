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
import sh.amux.appcore.FileCrumb
import sh.amux.appcore.FilesFound
import sh.amux.appcore.FilesProblem
import sh.amux.appcore.FolderPage
import sh.amux.appcore.FolderRow
import sh.amux.appcore.FolderRowOf
import sh.amux.appcore.FoundFile
import sh.amux.appcore.FoundText
import sh.amux.appcore.FoundTextLine
import sh.amux.appcore.LinesChanged
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.uiformat.FoundRun

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class FolderScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val top = "/home/ada/src/amux"
    private val homePath = "/home/ada"

    private fun crumbs(rel: String): List<FileCrumb> {
        val parts = rel.split('/').filter { it.isNotEmpty() }
        return buildList {
            add(FileCrumb("amux", top))
            var cur = top
            for (part in parts) {
                cur = "$cur/$part"
                add(FileCrumb(part, cur))
            }
        }
    }

    private fun row(
        name: String,
        parent: String = top,
        file: Int? = null,
        repository: Boolean = false,
        changed: LinesChanged? = null,
        inside: Boolean = false,
    ) = FolderRow(
        path = "$parent/$name",
        name = name,
        depth = 0u,
        of = if (file != null) FolderRowOf.File(size = file.toULong()) else FolderRowOf.Folder(open = false),
        ignored = false,
        repository = repository,
        changed = changed,
        changedInside = inside,
    )

    private fun folder(path: String, name: String, crumbs: List<FileCrumb>, repository: Boolean, rows: List<FolderRow>) =
        FolderPage(asked = path, path = path, name = name, shown = name, crumbs = crumbs, repository = repository, rows = rows)

    private val repository = folder(
        top, "amux", crumbs(""), repository = true,
        rows = listOf(
            row("crates", inside = true),
            row("README.md", file = 8_802),
        ),
    )

    private val deep = folder(
        "$top/crates/store/src/migrations", "migrations", crumbs("crates/store/src/migrations"), repository = true,
        rows = listOf(row("mod.rs", parent = "$top/crates/store/src/migrations", file = 912)),
    )

    private val home = folder(
        homePath, "~", listOf(FileCrumb("~", homePath)), repository = false,
        rows = listOf(
            row("notes", parent = homePath),
            row("amux", parent = homePath, repository = true),
            row("todo.md", parent = homePath, file = 640),
        ),
    )

    private fun holding(of: FolderRowOf): FolderPage = folder(
        "$top/crates/link", "link", crumbs("crates/link"), repository = true,
        rows = listOf(
            FolderRow(
                path = "$top/crates/link",
                name = "",
                depth = 0u,
                of = of,
                ignored = false,
                repository = false,
                changed = null,
                changedInside = false,
            ),
        ),
    )

    private fun foundFile(place: String, name: String, changed: LinesChanged? = null) = FoundFile(
        path = listOf(top, place, name).filter { it.isNotEmpty() }.joinToString("/"),
        folder = false,
        name = listOf(FoundRun(name, lit = false)),
        place = if (place.isEmpty()) emptyList() else listOf(FoundRun(place, lit = false)),
        changed = changed,
    )

    @Test
    fun aFoldersRowsCrumbsAndSearchEachOpenWhatTheyName() {
        val actions = mutableListOf<FolderAction>()
        var state by mutableStateOf(FolderScreenState(device = "desk", page = repository, branch = "main"))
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

        state = FolderScreenState(device = "desk", page = deep)
        composeRule.onNodeWithTag(FilesTags.crumb("store")).performClick()
        assertEquals(FolderAction.OpenFolder("$top/crates/store"), actions.last())
    }

    @Test
    fun aDevicesFoldersStartAnAgentWhereTheyAre() {
        val actions = mutableListOf<FolderAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                FolderScreen(
                    state = FolderScreenState(device = "desk", page = home, startsAgents = true),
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
            listOf(FolderAction.NewAgentHere(homePath), FolderAction.NewAgentHere("$homePath/notes")),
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
            state = FolderScreenState(device = "desk", page = holding(FolderRowOf.Problem(problem)))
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
        val lately = FilesFound(
            words = "",
            files = listOf(foundFile("crates/store/src", "open.rs", changed = LinesChanged(added = 3u, removed = 2u))),
            filesTotal = 1u,
            filesMore = false,
            lately = listOf(foundFile("crates/link/src", "lease.rs"), foundFile("docs", "WIRE.md")),
            text = emptyList(),
            linesTotal = 0u,
            linesMore = false,
            searching = false,
            problem = null,
        )
        val matches = FilesFound(
            words = "lease",
            files = listOf(foundFile("crates/link/src", "lease.rs")),
            filesTotal = 1u,
            filesMore = false,
            lately = emptyList(),
            text = listOf(
                FoundText(
                    path = "$top/crates/link/src/lease.rs",
                    name = "lease.rs",
                    place = "crates/link/src",
                    lines = listOf(FoundTextLine(line = 5u, runs = listOf(FoundRun("pub struct Lease {", lit = false)))),
                    more = 5u,
                ),
                FoundText(
                    path = "$top/docs/WIRE.md",
                    name = "WIRE.md",
                    place = "docs",
                    lines = listOf(FoundTextLine(line = 88u, runs = listOf(FoundRun("A lapsed lease keeps carrying a direct path.", lit = false)))),
                    more = 0u,
                ),
            ),
            linesTotal = 7u,
            linesMore = false,
            searching = false,
            problem = null,
        )
        val searching = FilesFound("", emptyList(), 0u, false, emptyList(), emptyList(), 0u, false, searching = true, problem = null)
        val nothing = FilesFound("zebra", emptyList(), 0u, false, emptyList(), emptyList(), 0u, false, searching = false, problem = null)

        var state by mutableStateOf(FilesSearchState(device = "desk", words = "", found = lately))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                FilesSearchScreen(state = state, onAction = { actions += it })
            }
        }
        composeRule.onNodeWithText("Changed by this agent").assertIsDisplayed()
        composeRule.onNodeWithText("Opened lately").assertIsDisplayed()
        composeRule.onNodeWithTag(FilesTags.FIELD).performTextInput("l")
        assertEquals(FilesSearchAction.Type("l"), actions.last())

        state = state.copy(words = "lease", found = matches)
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
        state = state.copy(found = searching)
        composeRule.onNodeWithTag(FilesTags.NOTHING).assertDoesNotExist()
        state = state.copy(words = "zebra", found = nothing)
        composeRule.onNodeWithTag(FilesTags.NOTHING).assertTextEquals("Nothing matches.")
        composeRule.onNodeWithTag(FilesTags.CLOSE).performClick()
        assertTrue(actions.last() is FilesSearchAction.Close)
    }
}
