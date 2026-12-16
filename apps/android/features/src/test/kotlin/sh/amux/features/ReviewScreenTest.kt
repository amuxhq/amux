package sh.amux.features

import sh.amux.wire.ByteKey

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.longClick
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import sh.amux.appcore.ReviewJump
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.uiformat.CodeScope
import sh.amux.appcore.FileStatus
import sh.amux.uiformat.FoundRun
import sh.amux.uiformat.LineKind
import sh.amux.appcore.ReviewAnchor
import sh.amux.appcore.ReviewBanner
import sh.amux.appcore.ReviewBreak
import sh.amux.appcore.ReviewCodeLine
import sh.amux.appcore.ReviewCommentAt
import sh.amux.appcore.ReviewCommentRow
import sh.amux.appcore.ReviewCommentState
import sh.amux.appcore.ReviewFileHead
import sh.amux.appcore.ReviewFound
import sh.amux.appcore.ReviewFoundLine
import sh.amux.appcore.ReviewHeader
import sh.amux.appcore.ReviewLines
import sh.amux.appcore.ReviewOutlineEntry
import sh.amux.appcore.ReviewPage
import sh.amux.appcore.ReviewRow
import sh.amux.appcore.ReviewRowOf
import sh.amux.appcore.ReviewView
import sh.amux.appcore.ReviewViewTab
import sh.amux.appcore.ReviewWhole
import sh.amux.appcore.ReviewWholeOf
import sh.amux.uiformat.SentReviewRef

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class ReviewScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val path = "src/lib.rs"
    private val above = ReviewLines(start = 1u, end = 9u, hold = "l/$path/0/10")
    private val anchor = ReviewAnchor(commit = "5555", path = path, start = 10u, end = 11u)
    private val draft = ReviewCommentRow(
        id = ByteKey.of(1), path = path, text = "Say why.", state = ReviewCommentState.Draft,
        at = ReviewCommentAt.Lines(start = 11u, end = 11u), changedNear = false, scope = emptyList(),
        snippet = emptyList(), folded = false,
    )

    private fun line(number: Int, kind: LineKind = LineKind.ADDED): ReviewRow = ReviewRow(
        key = "l/$path/0/$number",
        of = ReviewRowOf.Line(
            ReviewCodeLine(
                path = path, kind = kind, text = "let x = $number;", runs = emptyList(), commented = false,
                extra = false, newLine = number.toUInt(), oldLine = null,
            ),
        ),
    )

    private fun header(views: List<ReviewViewTab> = listOf(ReviewViewTab(ReviewView.ALL, 1u)), drafts: Int = 1) =
        ReviewHeader(
            baseBranch = "main", baseCommit = "bbbb", snapshot = "5555", view = ReviewView.ALL, comparedWith = "bbbb",
            comparedBase = "", views = views, rounds = (views.size - 1).toUInt(), files = 1u, added = 2u, removed = 0u,
            read = 0u, drafts = drafts.toUInt(), sent = 0u, discardDrafts = drafts > 0, startOver = true,
        )

    private fun head(
        path: String = this.path,
        read: Boolean = false,
        folded: Boolean = false,
        opened: Boolean = false,
        outline: List<ReviewOutlineEntry> = emptyList(),
        scopes: List<CodeScope> = emptyList(),
    ) = ReviewRow(
        key = "f/$path",
        of = ReviewRowOf.File(
            ReviewFileHead(
                path = path, status = FileStatus.MODIFIED, added = 2u, removed = 0u, binary = false,
                language = "rust", flags = emptyList(), folded = folded, changedSinceLast = false,
                inChange = true, comments = 1u, outline = outline, oldPath = null, read = read, opened = opened,
                scopes = scopes,
            ),
        ),
    )

    private fun breakRow(
        hidden: Int,
        scope: List<String> = emptyList(),
        all: ReviewLines? = null,
        whole: ReviewWhole? = null,
        up: ReviewLines? = null,
        down: ReviewLines? = null,
        loading: Boolean = false,
    ) = ReviewRow(
        key = "b/$path/1",
        of = ReviewRowOf.Break(
            ReviewBreak(
                path = path, hidden = hidden.toUInt(), scope = scope, all = all, whole = whole, up = up, down = down,
                loading = loading,
            ),
        ),
    )

    private fun page(
        banners: List<ReviewBanner> = emptyList(),
        header: ReviewHeader? = header(),
    ): ReviewPage = ReviewPage(
        banners = banners,
        rows = listOf(
            head(),
            breakRow(hidden = 9, all = above),
            line(10),
            line(11),
            ReviewRow(key = "c/01", of = ReviewRowOf.Comment(draft)),
        ),
        toFetch = emptyList(),
        opening = false,
        empty = null,
        header = header,
    )

    private fun show(state: ReviewScreenState, actions: MutableList<ReviewAction>) {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = { actions += it })
            }
        }
    }

    @Test
    fun aTapSelectsALineAndAnotherInItsFileStretchesTheSelection() {
        val actions = mutableListOf<ReviewAction>()
        var state by mutableStateOf(ReviewScreenState(page = page()))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = { actions += it })
            }
        }
        composeRule.onNodeWithTag(ReviewTags.line("l/$path/0/10")).performClick()
        assertEquals(ReviewAction.Select(2), actions.last())

        state = state.copy(selected = 2..2, anchor = anchor.copy(end = 10u))
        composeRule.onNodeWithTag(ReviewTags.line("l/$path/0/11")).performClick()
        assertEquals(ReviewAction.Extend(3), actions.last())

        // The selection's foot offers the comment, and Cancel ends it.
        state = state.copy(selected = 2..3, anchor = anchor)
        composeRule.onNodeWithText("2 lines").assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.DESELECT).performClick()
        assertEquals(ReviewAction.ClearSelection, actions.last())
    }

    @Test
    fun aCommentIsWrittenInTheSheetOnTheSelection() {
        val actions = mutableListOf<ReviewAction>()
        show(ReviewScreenState(page = page(), selected = 2..3, anchor = anchor), actions)
        composeRule.onNodeWithTag(ReviewTags.COMMENT_ON).performClick()
        composeRule.onNodeWithTag(ReviewTags.ADD).assertIsNotEnabled()
        composeRule.onNodeWithTag(ReviewTags.NOTE).performTextInput("  Name it.  ")
        composeRule.onNodeWithTag(ReviewTags.ADD).performClick()
        assertEquals(ReviewAction.Comment("Name it."), actions.last())
    }

    /** A selection with no lines a comment can take, such as one across files, says so and offers nothing. */
    @Test
    fun aSelectionWithoutLinesOffersNoComment() {
        val actions = mutableListOf<ReviewAction>()
        show(ReviewScreenState(page = page(), selected = 0..3, anchor = null), actions)
        composeRule.onNodeWithText("Select lines in one file").assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.COMMENT_ON).performClick()
        assertTrue(actions.none { it is ReviewAction.Comment })
    }

    @Test
    fun aCommentOpensToBeRewordedOrDeleted() {
        val actions = mutableListOf<ReviewAction>()
        show(ReviewScreenState(page = page()), actions)
        composeRule.onNodeWithTag(ReviewTags.COMMENT).performClick()
        composeRule.onNodeWithTag(ReviewTags.SAVE).assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.NOTE).performTextInput(" More.")
        composeRule.onNodeWithTag(ReviewTags.SAVE).performClick()
        assertEquals(ReviewAction.Reword(ByteKey.of(1), "Say why. More."), actions.last())

        composeRule.onNodeWithTag(ReviewTags.COMMENT).performClick()
        composeRule.onNodeWithTag(ReviewTags.DELETE).performClick()
        assertEquals(ReviewAction.Delete(ByteKey.of(1)), actions.last())
    }

    @Test
    fun theFileFoldsIsReadAndOpensWhole() {
        val actions = mutableListOf<ReviewAction>()
        show(ReviewScreenState(page = page().let { it.copy(rows = listOf(head(opened = true)) + it.rows.drop(1)) }), actions)
        composeRule.onNodeWithTag(ReviewTags.FILE).performClick()
        assertEquals(ReviewAction.Fold(path, folded = true), actions.last())
        composeRule.onNodeWithTag(ReviewTags.READ).performClick()
        assertEquals(ReviewAction.MarkRead(path, read = true), actions.last())
        composeRule.onNodeWithTag(ReviewTags.ONLY_CHANGES).performClick()
        assertEquals(ReviewAction.OnlyChanges(path), actions.last())
        composeRule.onNodeWithTag(ReviewTags.FILE_OPEN).performClick()
        assertEquals(ReviewAction.OpenFile(path, line = 10), actions.last())
    }

    /** A short break opens whole; a long one on either side, or to the ends of the function it is in. */
    @Test
    fun aBreakOpensWhatItOffers() {
        val actions = mutableListOf<ReviewAction>()
        var state by mutableStateOf(ReviewScreenState(page = page()))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = { actions += it })
            }
        }
        composeRule.onNodeWithText("Show 9 lines").performClick()
        assertEquals(ReviewAction.ShowLines(path, above), actions.last())

        val down = ReviewLines(start = 12u, end = 31u, hold = "l/$path/0/11")
        val up = ReviewLines(start = 280u, end = 299u, hold = "l/$path/0/300")
        val whole = ReviewWhole(ReviewLines(start = 40u, end = 299u, hold = "l/$path/0/300"), of = ReviewWholeOf.FUNCTION, count = 286u)
        val long = breakRow(hidden = 288, scope = listOf("impl Store", "fn migrate"), whole = whole, up = up, down = down)
        state = state.copy(page = page().copy(rows = listOf(head(), line(10), line(11), long, line(300))))
        composeRule.onNodeWithText("fn migrate").assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.BREAK_DOWN).performClick()
        assertEquals(ReviewAction.ShowLines(path, down), actions.last())
        composeRule.onNodeWithTag(ReviewTags.BREAK_UP).performClick()
        assertEquals(ReviewAction.ShowLines(path, up), actions.last())
        composeRule.onNodeWithText("Whole function").assertIsDisplayed()
        composeRule.onNodeWithText("286 lines").assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.BREAK_WHOLE).performClick()
        assertEquals(ReviewAction.ShowLines(path, whole.lines), actions.last())
    }

    /** Where the list goes once a file is marked read is the review's to say, by a jump. */
    @Test
    fun markingAFileReadAsksTheReviewAndStays() {
        val actions = mutableListOf<ReviewAction>()
        val rows = listOf(head("a.rs")) + (1..60).map { line(it).copy(key = "l/a.rs/0/$it") } +
            head("c.rs") + (1..60).map { line(it).copy(key = "l/c.rs/0/$it") }
        show(ReviewScreenState(page = page().copy(rows = rows)), actions)
        composeRule.onNodeWithTag(ReviewTags.READ).performClick()
        assertEquals(listOf(ReviewAction.MarkRead("a.rs", true)), actions.filterNot { it is ReviewAction.Reading })
        composeRule.onNodeWithTag(ReviewTags.line("l/a.rs/0/1")).assertIsDisplayed()
    }

    /** Scrolled into a file, its head names the function the code at the top is in. */
    @Test
    fun aPinnedHeadNamesTheFunctionBeingRead() {
        val scopes = listOf(
            CodeScope(line = 1u, labels = listOf("impl Store", "fn open")),
            CodeScope(line = 41u, labels = listOf("fn migrate")),
        )
        val rows = listOf(head(scopes = scopes)) + (1..120).map { number ->
            val row = line(number)
            row.copy(of = ReviewRowOf.Line((row.of as ReviewRowOf.Line).v1.copy(scope = if (number < 41) 0u else 1u)))
        }
        show(ReviewScreenState(page = page().copy(rows = rows)), mutableListOf())
        composeRule.onNode(hasScrollToIndexAction()).performScrollToIndex(10)
        composeRule.onNodeWithText("fn open", useUnmergedTree = true).assertIsDisplayed()
        composeRule.onNode(hasScrollToIndexAction()).performScrollToIndex(60)
        composeRule.onNodeWithText("fn migrate", useUnmergedTree = true).assertIsDisplayed()
    }

    /** The review decides where it goes: the list goes to the row once it is there, once for each jump. */
    @Test
    fun theListGoesWhereTheReviewJumpsOnceItsRowIsThere() {
        val actions = mutableListOf<ReviewAction>()
        val jump = ReviewJump(n = 1uL, row = "l/b.rs/0/80", below = 0)
        var state by mutableStateOf(ReviewScreenState(page = page().copy(rows = listOf(head("a.rs"), head("b.rs"))), jump = jump))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = { actions += it })
            }
        }
        val lines = (1..120).map { line(it).copy(key = "l/b.rs/0/$it") }
        state = state.copy(page = page().copy(rows = listOf(head("a.rs"), head("b.rs")) + lines))
        composeRule.onNodeWithTag(ReviewTags.line("l/b.rs/0/80")).assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.line("l/b.rs/0/60")).assertDoesNotExist()
        composeRule.waitForIdle()
        assertTrue(actions.any { it is ReviewAction.Reading && it.jump == 1uL && it.at?.row == "l/b.rs/0/80" })
    }

    private fun entry(name: String, target: String) = ReviewOutlineEntry(
        word = "fn", name = name, scope = emptyList(), added = 1u, removed = 0u, gone = false, target = target,
    )

    @Test
    fun theMapAsksToGoToAFileOrAFunctionInIt() {
        val actions = mutableListOf<ReviewAction>()
        val rows = listOf(head("src/a.rs", outline = listOf(entry("first", "l/src/a.rs/0/1")))) +
            (1..80).map { line(it).copy(key = "l/src/a.rs/0/$it") } +
            head("tests/b.rs", outline = listOf(entry("second", "l/tests/b.rs/0/70"))) +
            (1..80).map { line(it).copy(key = "l/tests/b.rs/0/$it") }
        show(ReviewScreenState(page = page().copy(rows = rows)), actions)
        composeRule.onNodeWithTag(ReviewTags.FILES).performClick()
        composeRule.onNodeWithTag(ReviewTags.MAP).assertIsDisplayed()
        composeRule.onNodeWithText("tests").assertIsDisplayed()
        // The file being read lists what changed in it; another once it is opened.
        composeRule.onNodeWithTag(ReviewTags.mapDefinition("first")).assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.mapDefinition("second")).assertDoesNotExist()
        composeRule.onNodeWithTag(ReviewTags.mapOutline("tests/b.rs")).performClick()
        composeRule.onNodeWithTag(ReviewTags.mapDefinition("second")).performClick()
        composeRule.onNodeWithTag(ReviewTags.MAP).assertDoesNotExist()
        assertEquals(ReviewAction.GoTo("tests/b.rs", "l/tests/b.rs/0/70"), actions.last { it is ReviewAction.GoTo })

        composeRule.onNodeWithTag(ReviewTags.FILES).performClick()
        composeRule.onNodeWithTag(ReviewTags.mapFile("src/a.rs")).performClick()
        assertEquals(ReviewAction.GoTo("src/a.rs", null), actions.last { it is ReviewAction.GoTo })
    }

    @Test
    fun theMapSearchesTheChange() {
        val asked = mutableListOf<String>()
        val actions = mutableListOf<ReviewAction>()
        val found = ReviewFound(
            files = emptyList(), definitions = emptyList(),
            lines = listOf(
                ReviewFoundLine(path = path, added = true, text = listOf(FoundRun("let x", lit = true)), target = "l/$path/0/90"),
            ),
            count = 1u,
        )
        val nothing = found.copy(lines = emptyList(), count = 0u)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(
                    state = ReviewScreenState(page = page().copy(rows = listOf(head()) + (1..120).map { line(it) })),
                    onAction = { actions += it },
                    find = { words ->
                        asked += words
                        if (words == "let") found else nothing
                    },
                )
            }
        }
        composeRule.onNodeWithTag(ReviewTags.FILES).performClick()
        composeRule.onNodeWithTag(ReviewTags.MAP_FIELD).performTextInput("zzz")
        composeRule.onNodeWithTag(ReviewTags.MAP_NOTHING).assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.MAP_CLEAR).performClick()
        composeRule.onNodeWithTag(ReviewTags.mapFile(path)).assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.MAP_FIELD).performTextInput("let")
        composeRule.onNodeWithText("let x").performClick()
        assertEquals(listOf("zzz", "let"), asked)
        assertEquals(ReviewAction.GoTo(path, "l/$path/0/90"), actions.last())
    }

    /** Held, a file's head offers a comment on the whole file, written once the head is what is selected. */
    @Test
    fun aHeldFileHeadOffersACommentOnTheWholeFile() {
        val actions = mutableListOf<ReviewAction>()
        var state by mutableStateOf(ReviewScreenState(page = page(), selected = 2..3, anchor = anchor))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(
                    state = state,
                    onAction = { action ->
                        actions += action
                        if (action is ReviewAction.Select) {
                            state = state.copy(selected = action.row..action.row, anchor = anchor.copy(start = 0u, end = 0u))
                        }
                    },
                )
            }
        }
        composeRule.onNodeWithTag(ReviewTags.FILE).performTouchInput { longClick() }
        composeRule.onNodeWithTag(ReviewTags.FILE_COMMENT).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf<ReviewAction>(ReviewAction.Select(0)), actions)
        composeRule.onNodeWithTag(ReviewTags.SHEET).assertIsDisplayed()
        composeRule.onNode(hasText("Comment on the File") and hasAnyAncestor(hasTestTag(ReviewTags.SHEET))).assertIsDisplayed()
    }

    /** The words in the sheet stay while the page's rows move under it. */
    @Test
    fun theSheetKeepsItsWordsAsThePageMoves() {
        val actions = mutableListOf<ReviewAction>()
        var state by mutableStateOf(ReviewScreenState(page = page(), selected = 2..3, anchor = anchor))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = { actions += it })
            }
        }
        composeRule.onNodeWithTag(ReviewTags.COMMENT_ON).performClick()
        composeRule.onNodeWithTag(ReviewTags.NOTE).performTextInput("Name it.")

        // A snapshot lands with a row above the selection: its rows move down one.
        val moved = page().let { it.copy(rows = listOf(it.rows[0], line(9, LineKind.CONTEXT)) + it.rows.drop(1)) }
        state = state.copy(page = moved, selected = 3..4)
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ReviewTags.NOTE).assertTextContains("Name it.")
        composeRule.onNodeWithTag(ReviewTags.ADD).performClick()
        assertEquals(ReviewAction.Comment("Name it."), actions.last())
        assertTrue("nothing was selected again", actions.none { it is ReviewAction.Select })
    }

    /**
     * The activity made again (a turn of the phone) starts the runtime's
     * selection afresh: the saved sheet selects its lines again, with its
     * words, once the page holds them, and closes on a page that does not.
     */
    @Test
    fun theSheetComesBackOverItsLinesAfterTheActivityIsMadeAgain() {
        val actions = mutableListOf<ReviewAction>()
        var state by mutableStateOf(ReviewScreenState(page = page(), selected = 2..3, anchor = anchor))
        val restoration = StateRestorationTester(composeRule)
        restoration.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = { actions += it })
            }
        }
        composeRule.onNodeWithTag(ReviewTags.COMMENT_ON).performClick()
        composeRule.onNodeWithTag(ReviewTags.NOTE).performTextInput("Name it.")

        // Made again, the runtime's session holds no selection and no page yet.
        state = ReviewScreenState(page = page(header = null).copy(rows = emptyList()))
        restoration.emulateSavedInstanceStateRestore()
        composeRule.onNodeWithTag(ReviewTags.SHEET).assertDoesNotExist()
        actions.clear()

        // The page arrives: the sheet's lines are selected again, and it shows.
        state = ReviewScreenState(page = page())
        composeRule.waitForIdle()
        assertEquals(listOf(ReviewAction.Select(2), ReviewAction.Extend(3)), actions)
        state = state.copy(selected = 2..3, anchor = anchor)
        composeRule.waitForIdle()
        composeRule.onNode(hasText("Comment on 2 lines") and hasAnyAncestor(hasTestTag(ReviewTags.SHEET))).assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.NOTE).assertTextContains("Name it.")
        composeRule.onNodeWithTag(ReviewTags.ADD).performClick()
        assertEquals(ReviewAction.Comment("Name it."), actions.last())
    }

    @Test
    fun theSheetClosesWhenItsLinesAreGoneAfterTheActivityIsMadeAgain() {
        val actions = mutableListOf<ReviewAction>()
        var state by mutableStateOf(ReviewScreenState(page = page(), selected = 2..3, anchor = anchor))
        val restoration = StateRestorationTester(composeRule)
        restoration.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = { actions += it })
            }
        }
        composeRule.onNodeWithTag(ReviewTags.COMMENT_ON).performClick()
        composeRule.onNodeWithTag(ReviewTags.NOTE).performTextInput("Name it.")

        // The page that arrives no longer holds the lines.
        val without = page().let { it.copy(rows = it.rows.filter { row -> row.of !is ReviewRowOf.Line }) }
        state = ReviewScreenState(page = without)
        restoration.emulateSavedInstanceStateRestore()
        composeRule.waitForIdle()
        assertTrue(actions.none { it is ReviewAction.Select })

        // Selecting again later does not bring back a sheet that adds nothing.
        state = ReviewScreenState(page = page(), selected = 2..3, anchor = anchor)
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ReviewTags.SHEET).assertDoesNotExist()
    }

    /**
     * A file's head pinned at the top is drawn over the lines scrolled under
     * it: a hold on it opens its menu and selects none of them.
     */
    @Test
    fun aHoldOnAPinnedHeadSelectsNoLineBeneathIt() {
        val actions = mutableListOf<ReviewAction>()
        val long = page().let { it.copy(rows = listOf(it.rows[0]) + (1..80).map { number -> line(number) }) }
        show(ReviewScreenState(page = long), actions)
        composeRule.onNode(hasScrollToIndexAction()).performScrollToIndex(30)
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ReviewTags.FILE).performTouchInput { longClick() }
        composeRule.waitForIdle()
        assertTrue("selected $actions", actions.none { it is ReviewAction.Select })
        composeRule.onNodeWithTag(ReviewTags.FILE_COMMENT).assertIsDisplayed()
    }

    /** Diff lines are drawn at text height and the rest at full targets; a line is read as one element. */
    @Test
    fun aLineIsReadWithItsNumberAndChange() {
        show(ReviewScreenState(page = page()), mutableListOf())
        composeRule.onNodeWithTag(ReviewTags.line("l/$path/0/10")).assertIsDisplayed()
        composeRule.onNodeWithText("let x = 10;").assertIsDisplayed()
    }

    @Test
    fun theDraftsLeadBackToTheMessageThatSendsThem() {
        val actions = mutableListOf<ReviewAction>()
        show(ReviewScreenState(page = page()), actions)
        composeRule.onNodeWithText("1 comment").assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.DONE).performClick()
        assertEquals(ReviewAction.WriteMessage, actions.last())
    }

    @Test
    fun discardingDraftsAndStartingOverAreAskedOfTheReview() {
        val actions = mutableListOf<ReviewAction>()
        show(ReviewScreenState(page = page()), actions)
        composeRule.onNodeWithTag(ReviewTags.MORE).performClick()
        composeRule.onNodeWithTag(ReviewTags.DISCARD).performClick()
        assertEquals(ReviewAction.DiscardDrafts, actions.last())

        composeRule.onNodeWithTag(ReviewTags.MORE).performClick()
        composeRule.onNodeWithTag(ReviewTags.START_OVER).performClick()
        assertEquals(ReviewAction.StartOver, actions.last())

        composeRule.onNodeWithTag(ReviewTags.MORE).performClick()
        composeRule.onNodeWithTag(ReviewTags.REFRESH).performClick()
        assertEquals(ReviewAction.Refresh, actions.last())
    }

    @Test
    fun whatTheReviewAsksIsDrawnAndAnswered() {
        val actions = mutableListOf<ReviewAction>()
        show(ReviewScreenState(page = page(), asking = ReviewAsking.Discard(comments = 1)), actions)
        composeRule.onNodeWithTag(ReviewTags.DISCARD_CONFIRM).performClick()
        assertEquals(ReviewAction.Answer(true), actions.last())
    }

    @Test
    fun aStaleSnapshotOffersRefreshAndTheViewsSwitch() {
        val actions = mutableListOf<ReviewAction>()
        val views = listOf(ReviewViewTab(ReviewView.ALL, 1u), ReviewViewTab(ReviewView.SINCE_LAST, 1u))
        show(
            ReviewScreenState(page = page(banners = listOf(ReviewBanner.ChangedSinceYouStarted), header = header(views = views))),
            actions,
        )
        composeRule.onNodeWithTag(ReviewTags.BANNER_ACTION).performClick()
        assertEquals(ReviewAction.Refresh, actions.last())
        composeRule.onNodeWithTag("${ReviewTags.VIEWS}.SinceLast").performClick()
        assertEquals(ReviewAction.Show(ReviewView.SINCE_LAST), actions.last())
    }

    @Test
    fun aSentRoundShowsItsCommentsOrTheTextTheAgentRead() {
        val sent = SentReviewRef(reviewId = ByteKey.of(1), round = 2u, inputId = ByteKey.of(7))
        var opened = false
        var round by mutableStateOf<ReviewPage?>(page().copy(rows = page().rows.map { row ->
            val of = row.of
            if (of is ReviewRowOf.Comment) row.copy(of = ReviewRowOf.Comment(of.v1.copy(state = ReviewCommentState.Sent(3u)))) else row
        }))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewRoundContent(
                    sent = sent, text = "src/lib.rs, line 11: Say why.", asked = true, round = round,
                    onOpenReview = { opened = true }, onClose = {},
                )
            }
        }
        composeRule.onNodeWithText("Round 3").assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.ROUND_COMMENT).assertIsDisplayed().assertHasNoClickAction()
        composeRule.onNodeWithTag(ReviewTags.ROUND_OPEN).performClick()
        assertTrue(opened)

        round = null
        composeRule.onNodeWithText("Round 2").assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.ROUND_GONE).assertIsDisplayed()
        composeRule.onNodeWithTag(ReviewTags.ROUND_TEXT).assertIsDisplayed()
    }
}
