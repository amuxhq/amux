package sh.amux.features

import sh.amux.uiview.ReviewLines
import sh.amux.uiview.ReviewFound
import sh.amux.uiview.ReviewCodeLine
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.SideEffect
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.Animatable
import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import sh.amux.wire.ByteKey

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uiview.ReviewAnchor
import sh.amux.uiview.ReviewBanner
import sh.amux.uiview.ReviewCommentRow
import sh.amux.uiview.ReviewEmpty
import sh.amux.uiview.ReviewFileHead
import sh.amux.uiview.ReviewHeader
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.ReviewRow
import sh.amux.uiview.ReviewRowOf
import sh.amux.uiview.ReviewView
import sh.amux.uiview.RowState
import sh.amux.words.ChatWords
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/** What the review page draws: the page as the runtime handed it last, and the person's selection on it. */
@Immutable
data class ReviewScreenState(
    val page: ReviewPage,
    /** The rows selected, first to last, by index into the page's rows. */
    val selected: IntRange? = null,
    /** Where a comment on the selection goes; null for a selection with no line or across files. */
    val anchor: ReviewAnchor? = null,
    /** Why the last act came to nothing, when the page does not say it itself. */
    val notice: String? = null,
    val closed: Boolean = false,
) {
    val canComment: Boolean
        get() = anchor != null && !closed

    fun isSelected(row: Int): Boolean = selected?.contains(row) == true
}

/** What the person does on the review page. */
sealed interface ReviewAction {
    data object Back : ReviewAction

    /** Back to the chat to write the message that sends the drafts. */
    data object WriteMessage : ReviewAction

    /** A new snapshot even with drafts waiting, which a plain open would leave on theirs. */
    data object Refresh : ReviewAction

    /** Opens the review again: tries a snapshot that failed once more. */
    data object Reopen : ReviewAction
    data object DiscardDrafts : ReviewAction
    data object StartOver : ReviewAction
    data class Show(val view: ReviewView) : ReviewAction
    data class Fold(val path: String, val folded: Boolean) : ReviewAction
    data class MarkRead(val path: String, val read: Boolean) : ReviewAction

    /** Closes the breaks opened in a file again. */
    data class OnlyChanges(val path: String) : ReviewAction

    /** The whole file as the agent has it, at [line] of it. */
    data class OpenFile(val path: String, val line: Int?) : ReviewAction
    data class ToggleComment(val id: ByteKey) : ReviewAction

    /** Lines hidden in a file's break. */
    data class ShowLines(val path: String, val lines: ReviewLines) : ReviewAction
    data class Select(val row: Int) : ReviewAction
    data class Extend(val row: Int) : ReviewAction
    data object ClearSelection : ReviewAction

    /** A draft on the selection; the page sends it only while [ReviewScreenState.canComment]. */
    data class Comment(val text: String) : ReviewAction
    data class Reword(val id: ByteKey, val text: String) : ReviewAction
    data class Delete(val id: ByteKey) : ReviewAction
    /** Prioritize streaming bodies for files currently in or near the viewport. */
    data class Prioritize(val paths: List<String>) : ReviewAction
}

/** A line of a file the review opens on, as from the same line of the whole file. */
@Immutable
data class ReviewPlace(val path: String, val line: Int?)

/** Where the page is on its way to: a file's head, or the row with [key] or of [line] in it. */
private data class Goal(val path: String, val key: String? = null, val line: Int? = null)

private val GoalSaver = listSaver<Goal?, String>(
    save = { goal -> goal?.let { listOf(it.path, it.key.orEmpty(), it.line?.toString().orEmpty()) } ?: emptyList() },
    restore = { if (it.isEmpty()) null else Goal(it[0], it[1].ifEmpty { null }, it[2].toIntOrNull()) },
)

/** What the person is asked to confirm before it happens. */
private enum class Asking { DiscardDrafts, StartOver }

/**
 * The agent's review, read and commented on with a thumb.
 *
 * Every row is the shared page's, drawn where the page puts it: a file's
 * head, which stays pinned while its file is read, names the function being
 * read, folds the file and marks it read; its lines, with the words a line
 * changed marked; breaks that open more of the file around a change; and the
 * person's comments under the lines they are on, or under the file's head.
 * Nothing is worked out again here.
 *
 * The list in the bar opens the map: every file by its folder with the
 * functions and types changed in it, each a way there, and a search of the
 * changes.
 *
 * A tap on a line selects it, a tap on another line of the same file
 * stretches the selection to it, and holding a line then dragging draws one;
 * a file's head is held for a comment on the whole file. The page's foot then
 * offers the comment, which is written in a sheet while the lines stay in
 * sight above it. Tapping a comment edits or deletes it. Drafts wait on the
 * agent's computer and show as a chip in the chat's composer, which sends
 * them with the next message.
 */
@Composable
fun ReviewScreen(
    state: ReviewScreenState,
    onAction: (ReviewAction) -> Unit,
    modifier: Modifier = Modifier,
    /** Where the page opens, when not at its top. */
    place: ReviewPlace? = null,
    /** Searches the changes by file, function and line. */
    find: suspend (String) -> ReviewFound? = { null },
) {
    val colors = AmuxTheme.colors
    val page = state.page
    val header = page.header
    val currentState by rememberUpdatedState(state)
    val currentAction by rememberUpdatedState(onAction)

    var writing by rememberSaveable { mutableStateOf(false) }
    var editing by remember { mutableStateOf<ReviewCommentRow?>(null) }
    // The words in the sheet, held apart from the selection: the page's rows
    // move under the sheet as snapshots land, and the words stay.
    var note by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue()) }
    // The ends of the selection being written about, by row key. The
    // selection itself is the runtime's, which starts afresh when the
    // activity is made again (a turn of the phone); the sheet, saved, comes
    // back over the same lines once the page does.
    var writingFrom by rememberSaveable { mutableStateOf<String?>(null) }
    var writingTo by rememberSaveable { mutableStateOf<String?>(null) }
    var asking by remember { mutableStateOf<Asking?>(null) }
    val listState = rememberLazyListState()
    val density = LocalDensity.current
    var mapOpen by rememberSaveable { mutableStateOf(false) }
    var goal by rememberSaveable(stateSaver = GoalSaver) {
        mutableStateOf(place?.let { Goal(it.path, line = it.line) })
    }
    // Where a whole file was opened from. The page opens anew on the way back
    // from it, with none of its files' lines there yet to scroll to.
    var leftAt by rememberSaveable(stateSaver = GoalSaver) { mutableStateOf(null) }
    LaunchedEffect(Unit) {
        leftAt?.let { goal = it }
        leftAt = null
    }
    val opening = remember { ReviewOpening() }

    val sections = remember(page.rows) { ReviewSectionIndex(page.rows) }
    val selection = remember { ReviewSelectionHolder() }
    selection.selected = state.selected
    selection.anchor = state.anchor
    // The file being read is the one whose rows the list's top shows.
    val reading by remember(sections) {
        derivedStateOf { sections.fileAt(listState.firstVisibleItemIndex) }
    }

    // A finger on the page has it: nothing on its way moves it any more.
    LaunchedEffect(listState) {
        listState.interactionSource.interactions.collect {
            if (it is DragInteraction.Start) {
                goal = null
                opening.hold = null
            }
        }
    }
    // Lines opened out of a break push the rest of the file along, except for
    // the code the person was reading beside the break. Placed before the new
    // rows are laid out, so it never moves in between.
    SideEffect { opening.place(page.rows, sections, listState) }
    LaunchedEffect(page.rows) { opening.fade(page.rows) }

    // A file come to from outside that has not changed since the last review
    // is among all the changes.
    var coming by rememberSaveable { mutableStateOf(place?.path) }
    LaunchedEffect(page.header != null) {
        val path = coming ?: return@LaunchedEffect
        val header = page.header ?: return@LaunchedEffect
        coming = null
        val changed = sections.section(path)?.head?.changedSinceLast == true
        if (header.view == ReviewView.SINCE_LAST && !changed) currentAction(ReviewAction.Show(ReviewView.ALL))
    }

    val headHeight = with(density) { HeadHeight.roundToPx() }
    LaunchedEffect(goal, page.rows) {
        val to = goal ?: return@LaunchedEffect
        opening.hold = null
        val section = sections.section(to.path) ?: return@LaunchedEffect
        // Ahead of the files on the way to it.
        if (to.path in page.toFetch) currentAction(ReviewAction.Prioritize(listOf(to.path)))
        if (to.key == null && to.line == null) {
            listState.scrollToItem(section.listStartIndex)
            goal = null
            return@LaunchedEffect
        }
        if (section.head.folded) {
            currentAction(ReviewAction.Fold(to.path, folded = false))
            return@LaunchedEffect
        }
        val row = if (to.key != null) sections.rowOfKey(section, to.key) else sections.rowOfLine(section, to.line ?: 0)
        if (row != null) {
            listState.scrollToItem(row + 1, -headHeight)
            goal = null
        } else {
            // Its lines are on their way; the head says so under it.
            listState.scrollToItem(section.listStartIndex)
        }
    }

    // Prioritize streaming unfetched files that enter the viewport while scrolling.
    LaunchedEffect(listState, sections, page.toFetch) {
        if (page.toFetch.isEmpty()) return@LaunchedEffect
        val wanted = page.toFetch.toHashSet()
        snapshotFlow { listState.firstVisibleItemIndex }.collect { firstIdx ->
            val paths = sections.visiblePathsFrom(firstIdx, count = 5).filter { it in wanted }
            if (paths.isNotEmpty()) {
                currentAction(ReviewAction.Prioritize(paths))
            }
        }
    }

    BackHandler(enabled = mapOpen) { mapOpen = false }
    BackHandler(enabled = !mapOpen && state.selected != null && !writing && editing == null) {
        onAction(ReviewAction.ClearSelection)
    }

    fun write(on: IntRange) {
        writingFrom = page.rows.getOrNull(on.first)?.key
        writingTo = page.rows.getOrNull(on.last)?.key
        note = TextFieldValue()
        writing = true
    }

    fun closeSheet() {
        writing = false
        editing = null
        writingFrom = null
        writingTo = null
        note = TextFieldValue()
    }

    // The sheet writes on its rows only while they are what is selected. They
    // are not when the comment is on a whole file, started from its head, or
    // when the sheet came back without the runtime's selection: its rows are
    // selected once the page holds them, and a page that no longer does
    // closes the sheet rather than leave it adding nothing.
    val selectedFrom = state.selected?.let { page.rows.getOrNull(it.first)?.key }
    val selectedTo = state.selected?.let { page.rows.getOrNull(it.last)?.key }
    val writingOnSelection = writing && selectedFrom != null && selectedFrom == writingFrom && selectedTo == writingTo
    LaunchedEffect(writing, writingFrom, writingTo, selectedFrom, selectedTo, page.rows, header == null) {
        if (!writing || writingOnSelection || header == null) return@LaunchedEffect
        val from = writingFrom?.let { key -> page.rows.indexOfFirst { it.key == key } }?.takeIf { it >= 0 }
        val to = writingTo?.let { key -> page.rows.indexOfFirst { it.key == key } }?.takeIf { it >= 0 }
        if (from == null || to == null) {
            closeSheet()
            return@LaunchedEffect
        }
        currentAction(ReviewAction.Select(from))
        if (to != from) currentAction(ReviewAction.Extend(to))
    }

    // Marked read, a file is done with: the next one not read comes up under the bar.
    fun markRead(path: String, read: Boolean) {
        onAction(ReviewAction.MarkRead(path, read))
        if (read) sections.nextUnread(path)?.let { goal = Goal(it) }
    }

    if (mapOpen && header != null) {
        ReviewMapScreen(
            header = header,
            heads = sections.heads,
            reading = reading,
            find = find,
            onGoTo = { path, key ->
                goal = Goal(path, key)
                mapOpen = false
            },
            onClose = { mapOpen = false },
            modifier = modifier,
        )
        return
    }

    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(ReviewTags.SCREEN),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                val scrolled by remember {
                    derivedStateOf {
                        // With no notice and one view, nothing stands over the first file, and the list starts on it.
                        val first = listState.firstVisibleItemIndex == 1 && listState.firstVisibleItemScrollOffset == 0
                        listState.canScrollBackward && !first
                    }
                }
                ReviewTopBar(
                    header = header,
                    scrolled = scrolled,
                    onBack = { onAction(ReviewAction.Back) },
                    onMap = { mapOpen = true },
                    onRefresh = { onAction(ReviewAction.Refresh) },
                    onDiscard = { asking = Asking.DiscardDrafts },
                    onStartOver = { asking = Asking.StartOver },
                )
            },
        ) { innerPadding ->
            // The foot stands under the list rather than over it, so nothing
            // it offers sits on a line a finger means to reach.
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding),
            ) {
                Box(modifier = Modifier.weight(1f)) {
                    if (header == null && page.banners.isEmpty()) {
                        ReviewWaiting(text = ChatWords.REVIEW_OPENING)
                    } else {
                        // Pulling the page down takes a new snapshot, as Refresh
                        // does. The indicator goes as the finger lifts rather than
                        // spinning, as nothing in the app spins: the page's own
                        // rows move when the snapshot lands.
                        PullToRefreshBox(
                            isRefreshing = false,
                            onRefresh = { onAction(ReviewAction.Refresh) },
                            modifier = Modifier.fillMaxSize(),
                        ) {
                            ReviewList(
                                page = page,
                                sections = sections,
                                selection = selection,
                                listState = listState,
                                opening = opening,
                                contentPadding = PaddingValues(bottom = Space.l),
                                onAction = { action ->
                                    if (action is ReviewAction.OpenFile) leftAt = Goal(action.path, line = action.line)
                                    onAction(action)
                                },
                                onMarkRead = ::markRead,
                                onCommentOnFile = { index -> write(index..index) },
                                onEdit = { comment ->
                                    note = TextFieldValue(comment.text, selection = TextRange(comment.text.length))
                                    editing = comment
                                },
                            )
                        }
                    }
                }
                ReviewFoot(
                    state = state,
                    selectionWords = state.selected?.let { selectedWords(state, it) },
                    onAction = onAction,
                    onWrite = { state.selected?.let(::write) },
                )
            }
        }
    }

    // The lines being written about stay in sight above the sheet.
    val writingAbout = editing?.let { "c/" + hex(it.id) }
        ?: writingTo.takeIf { writing }
    LaunchedEffect(writing, editing?.id, writingTo) {
        val key = writingAbout ?: return@LaunchedEffect
        val index = sections.listIndexOfRowKey(key) ?: return@LaunchedEffect
        listState.scrollToItem(index)
        listState.scrollBy(-listState.layoutInfo.viewportSize.height * 0.3f)
    }

    val edited = editing
    if (edited != null) {
        ReviewCommentSheet(
            title = ChatWords.reviewCommentState(edited.state),
            note = note,
            onNoteChange = { note = it },
            editing = true,
            onDismiss = ::closeSheet,
            onAct = { text ->
                currentAction(ReviewAction.Reword(edited.id, text))
                closeSheet()
            },
            onDelete = {
                currentAction(ReviewAction.Delete(edited.id))
                closeSheet()
            },
        )
    } else if (writingOnSelection) {
        ReviewCommentSheet(
            title = commentWords(state, state.selected),
            note = note,
            onNoteChange = { note = it },
            editing = false,
            onDismiss = ::closeSheet,
            onAct = { text ->
                // Written only while the selection still holds lines: the
                // page may have moved under the sheet.
                if (text.isNotBlank() && currentState.canComment) {
                    currentAction(ReviewAction.Comment(text))
                    closeSheet()
                }
            },
        )
    }

    when (asking) {
        Asking.DiscardDrafts -> ReviewConfirm(
            question = ChatWords.discardDrafts(header?.drafts?.toInt() ?: 0),
            detail = ChatWords.DISCARD_DRAFTS_DETAIL,
            confirm = stringResource(R.string.review_discard_drafts),
            confirmTag = ReviewTags.DISCARD_CONFIRM,
            onConfirm = {
                asking = null
                onAction(ReviewAction.DiscardDrafts)
            },
            onDismiss = { asking = null },
        )
        Asking.StartOver -> ReviewConfirm(
            question = ChatWords.START_OVER_QUESTION,
            detail = ChatWords.START_OVER_DETAIL,
            confirm = stringResource(R.string.review_start_over),
            confirmTag = ReviewTags.START_OVER_CONFIRM,
            onConfirm = {
                asking = null
                onAction(ReviewAction.StartOver)
            },
            onDismiss = { asking = null },
        )
        null -> Unit
    }
}

// --- The bar ---------------------------------------------------------------

/**
 * "Review" over what it is against and how much of it has been read ("Since
 * main · 2 of 9 read"), then the map of the changes and the menu that
 * refreshes and deletes.
 */
@Composable
private fun ReviewTopBar(
    header: ReviewHeader?,
    scrolled: Boolean,
    onBack: () -> Unit,
    onMap: () -> Unit,
    onRefresh: () -> Unit,
    onDiscard: () -> Unit,
    onStartOver: () -> Unit,
) {
    val colors = AmuxTheme.colors
    var moreOpen by remember { mutableStateOf(false) }
    AmuxTopBar(
        title = stringResource(R.string.review_title),
        scrolled = scrolled,
        onNavigate = onBack,
        navigationModifier = Modifier.testTag(ReviewTags.BACK),
        subtitle = header?.let { subtitle(it) },
        subtitleModifier = Modifier.testTag(ReviewTags.SUMMARY),
    ) {
        if (header != null) {
            IconButton(onClick = onMap, modifier = Modifier.testTag(ReviewTags.FILES)) {
                Icon(AmuxIcon.List, contentDescription = ChatWords.REVIEW_MAP, tint = colors.ink)
            }
            Box {
                IconButton(
                    onClick = { moreOpen = true },
                    modifier = Modifier.testTag(ReviewTags.MORE),
                ) {
                    Icon(
                        icon = AmuxIcon.EllipsisVertical,
                        contentDescription = stringResource(R.string.action_more),
                        tint = colors.ink,
                    )
                }
                DropdownMenu(
                    expanded = moreOpen,
                    onDismissRequest = { moreOpen = false },
                    containerColor = colors.raised,
                ) {
                    ReviewMenuItem(
                        label = stringResource(R.string.review_refresh),
                        icon = AmuxIcon.RefreshCw,
                        tag = ReviewTags.REFRESH,
                    ) {
                        moreOpen = false
                        onRefresh()
                    }
                    if (header.discardDrafts) {
                        ReviewMenuItem(
                            label = stringResource(R.string.review_discard_drafts),
                            icon = AmuxIcon.Trash2,
                            tag = ReviewTags.DISCARD,
                            destructive = true,
                        ) {
                            moreOpen = false
                            onDiscard()
                        }
                    }
                    if (header.startOver) {
                        ReviewMenuItem(
                            label = stringResource(R.string.review_start_over),
                            icon = AmuxIcon.RotateCcw,
                            tag = ReviewTags.START_OVER,
                            destructive = true,
                        ) {
                            moreOpen = false
                            onStartOver()
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ReviewMenuItem(
    label: String,
    icon: AmuxIcon,
    tag: String,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val tint = if (destructive) colors.removed else colors.ink
    DropdownMenuItem(
        text = { Text(text = label, color = tint) },
        leadingIcon = { Icon(icon = icon, contentDescription = null, tint = if (destructive) tint else colors.inkMuted) },
        onClick = onClick,
        modifier = Modifier.testTag(tag),
    )
}

/**
 * What the bar says under "Review": what the change is counted against, which
 * the switch between two views already names, and how much of it is read.
 */
private fun subtitle(header: ReviewHeader): String = listOfNotNull(
    ChatWords.reviewAgainst(header).takeIf { header.views.size < 2 },
    ChatWords.reviewRead(header).takeIf { header.files > 0u },
).joinToString(" · ").ifEmpty { ChatWords.files(header.files.toInt()) }

// --- The page --------------------------------------------------------------

/**
 * Isolated observable selection holder so tapping or dragging selection only
 * recomposes the 1–2 visible rows whose selected flag changed, never
 * re-executing `LazyColumn`'s content DSL across all sections.
 */
@Stable
private class ReviewSelectionHolder {
    var selected by mutableStateOf<IntRange?>(null)
    var anchor by mutableStateOf<ReviewAnchor?>(null)
}

/**
 * Lines being opened out of a break: the code beside it, which stays where it
 * is on screen while they come, and the lines themselves, marked for a moment
 * so the eye finds what is new.
 */
@Stable
private class ReviewOpening {
    /** The row that stays, and where its top is. */
    var hold: Pair<String, Int>? = null
    private var path: String? = null
    private var lines: IntRange = IntRange.EMPTY
    private var laid: List<ReviewRow>? = null
    private val strength = Animatable(0f)

    fun ask(path: String, asked: ReviewLines, sections: ReviewSectionIndex, listState: LazyListState) {
        this.path = path
        lines = asked.start.toInt()..asked.end.toInt()
        hold = listState.layoutInfo.visibleItemsInfo
            .firstOrNull { sections.keyAt(it.index) == asked.hold }
            ?.let { asked.hold to it.offset }
    }

    fun place(rows: List<ReviewRow>, sections: ReviewSectionIndex, listState: LazyListState) {
        if (rows === laid) return
        val first = laid == null
        laid = rows
        val (key, offset) = hold ?: return
        if (first) return
        val index = sections.listIndexOfRowKey(key) ?: return
        listState.requestScrollToItem(index, -offset)
    }

    /** Marks the lines asked for once they are on the page, and lets that fade. */
    suspend fun fade(rows: List<ReviewRow>) {
        val path = path ?: return
        val came = rows.any { row -> (row.of as? ReviewRowOf.Line)?.v1?.let { holds(path, it) } == true }
        if (!came) return
        strength.snapTo(1f)
        this.path = path
        strength.animateTo(0f, tween(durationMillis = 1_400, delayMillis = 300))
        this.path = null
    }

    private fun holds(path: String, line: ReviewCodeLine): Boolean =
        line.extra && line.path == path && line.newLine?.toInt()?.let { it in lines } == true

    /** How strongly [line] is marked as new. */
    fun freshness(line: ReviewCodeLine): Float {
        val now = strength.value
        val path = path ?: return 0f
        return if (now > 0f && holds(path, line)) now else 0f
    }
}

/**
 * Compact O(F) file-section index over a review page's rows.
 *
 * Replaces per-row lists and maps (O(N) allocations per fold/batch) with one
 * entry per file (~120 files), enabling sectioned `LazyColumn` registration
 * (`stickyHeader` + `items(count = ...)`), O(1) file-picker jump lookup, and
 * O(log F) visible-file and section-boundary queries.
 */
@Immutable
internal class ReviewSectionIndex(private val rows: List<ReviewRow>) {
    data class Section(
        val path: String,
        val head: ReviewFileHead,
        /** Index of the `.File` row in [rows]. */
        val headRow: Int,
        /** Index of the first body row in [rows] (headRow + 1). */
        val bodyStartRow: Int,
        /** Number of body rows belonging to this file. */
        val bodyCount: Int,
        /** List index of this section's sticky header inside `LazyColumn` (headRow + 1). */
        val listStartIndex: Int,
    ) {
        val listEndExclusive: Int get() = listStartIndex + 1 + bodyCount
        val rowEndExclusive: Int get() = bodyStartRow + bodyCount
    }

    val leadingBodyCount: Int
    val sections: List<Section>
    val heads: List<ReviewFileHead>
    private val byPath: Map<String, Section>

    /** How many digits the page's line numbers run to. */
    val digits: Int

    /** The columns each row's code is set in with all that is around it, worked out a stretch at a time. */
    private val dedents = IntArray(rows.size) { UNKNOWN }

    init {
        val builtSections = ArrayList<Section>(64)
        val builtHeads = ArrayList<ReviewFileHead>(64)
        val byPath = HashMap<String, Section>(64)
        var highest = 0u
        var firstFile = -1
        var i = 0
        val n = rows.size
        while (i < n) {
            val of = rows[i].of
            if (of is ReviewRowOf.File) {
                if (firstFile < 0) firstFile = i
                var end = i + 1
                while (end < n) {
                    val body = rows[end].of
                    if (body is ReviewRowOf.File) break
                    if (body is ReviewRowOf.Line) highest = maxOf(highest, body.v1.newLine ?: 0u, body.v1.oldLine ?: 0u)
                    end += 1
                }
                val head = of.v1
                val section = Section(
                    path = head.path,
                    head = head,
                    headRow = i,
                    bodyStartRow = i + 1,
                    bodyCount = end - i - 1,
                    listStartIndex = i + 1,
                )
                builtSections.add(section)
                builtHeads.add(head)
                byPath.putIfAbsent(head.path, section)
                i = end
            } else {
                i += 1
            }
        }
        leadingBodyCount = if (firstFile < 0) n else firstFile
        sections = builtSections
        heads = builtHeads
        this.byPath = byPath
        digits = highest.toString().length
    }

    fun rowKey(rowIndex: Int): String {
        val key = rows[rowIndex].key
        return if (key == TOP) "$key#$rowIndex" else key
    }

    fun section(path: String): Section? = byPath[path]

    /** The key of the row at [listIndex] of the list. */
    fun keyAt(listIndex: Int): String? = rowIndexAt(listIndex)?.let { rows[it].key }

    fun rowOfKey(section: Section, key: String): Int? =
        (section.bodyStartRow until section.rowEndExclusive).firstOrNull { rows[it].key == key }

    /** The row of [line] of the file as it is now, or of the next after it that is shown. */
    fun rowOfLine(section: Section, line: Int): Int? {
        var last: Int? = null
        for (row in section.bodyStartRow until section.rowEndExclusive) {
            val number = (rows[row].of as? ReviewRowOf.Line)?.v1?.newLine?.toInt() ?: continue
            last = row
            if (number >= line) return row
        }
        return last
    }

    /** The next file after [path] not read yet. */
    fun nextUnread(path: String): String? {
        val at = heads.indexOfFirst { it.path == path }
        return heads.drop(at + 1).firstOrNull { !it.read && it.inChange }?.path
    }

    /** The line of [section]'s file at the top of what is on screen, as the file is now; none when it starts below. */
    fun lineRead(section: Section, listState: LazyListState): Int? {
        val under = listState.layoutInfo.visibleItemsInfo.firstOrNull { it.index == section.listStartIndex }
            ?.let { it.offset + it.size } ?: 0
        for (item in listState.layoutInfo.visibleItemsInfo) {
            if (item.offset + item.size <= under || item.index !in section.listStartIndex + 1 until section.listEndExclusive) continue
            (rows[item.index - 1].of as? ReviewRowOf.Line)?.v1?.newLine?.let { return it.toInt() }
        }
        return null
    }

    /** The innermost function or type the row at [listIndex] is in, when it is a line of code. */
    fun scopeAt(listIndex: Int): String? {
        val line = (rowIndexAt(listIndex)?.let { rows[it].of } as? ReviewRowOf.Line)?.v1 ?: return null
        val section = sectionIndexForListIndex(listIndex)?.let { sections[it] } ?: return null
        return line.scope?.let { section.head.scopes.getOrNull(it.toInt()) }?.labels?.lastOrNull()
    }

    /**
     * The columns [row]'s code is set in along with everything between the
     * breaks around it, which reading it needs none of.
     */
    fun dedent(row: Int): Int {
        if (dedents[row] != UNKNOWN) return dedents[row]
        fun edge(at: Int) = rows[at].of.let { it is ReviewRowOf.Break || it is ReviewRowOf.File }
        var first = row
        while (first > 0 && !edge(first - 1)) first -= 1
        var last = row
        while (last < rows.lastIndex && !edge(last + 1)) last += 1
        var least = Int.MAX_VALUE
        for (at in first..last) {
            val text = (rows[at].of as? ReviewRowOf.Line)?.v1?.text ?: continue
            if (text.isNotBlank()) least = min(least, leadOf(text))
        }
        if (least == Int.MAX_VALUE) least = 0
        dedents.fill(least, first, last + 1)
        return least
    }

    fun listIndexOfRowKey(key: String): Int? {
        if (key == TOP) return 0
        val idx = rows.indexOfFirst { it.key == key }
        return if (idx >= 0) idx + 1 else null
    }

    /** Maps a `LazyColumn` item index back to its index in [rows], or null for `Above`. */
    fun rowIndexAt(listIndex: Int): Int? {
        val rowIdx = listIndex - 1
        return if (rowIdx in rows.indices) rowIdx else null
    }

    /** True iff [listIndex] is a file's sticky header item. */
    fun isHeadAt(listIndex: Int): Boolean {
        val rowIdx = rowIndexAt(listIndex) ?: return false
        return rows[rowIdx].of is ReviewRowOf.File
    }

    /** O(log F) file path containing `LazyColumn` item [listIndex], or null above the first file. */
    fun fileAt(listIndex: Int): String? {
        val idx = sectionIndexForListIndex(listIndex) ?: return null
        return sections[idx].path
    }

    /** Returns up to [count] file paths starting from the section at [listIndex] (for viewport prioritization). */
    fun visiblePathsFrom(listIndex: Int, count: Int): List<String> {
        if (sections.isEmpty()) return emptyList()
        val start = sectionIndexForListIndex(listIndex) ?: 0
        val end = min(sections.size, start + count)
        val out = ArrayList<String>(end - start)
        for (i in start until end) out.add(sections[i].path)
        return out
    }

    /** O(log F) section index containing row [rowIndex] in [rows]. */
    fun sectionIndexForRow(rowIndex: Int): Int? = sectionIndexForListIndex(rowIndex + 1)

    fun sameFile(one: Int, other: Int): Boolean {
        val a = sectionIndexForRow(one) ?: return false
        val b = sectionIndexForRow(other) ?: return false
        return a == b
    }

    private fun sectionIndexForListIndex(listIndex: Int): Int? {
        if (sections.isEmpty() || listIndex < sections[0].listStartIndex) return null
        var lo = 0
        var hi = sections.lastIndex
        while (lo <= hi) {
            val mid = (lo + hi) ushr 1
            val sec = sections[mid]
            when {
                listIndex < sec.listStartIndex -> hi = mid - 1
                listIndex >= sec.listEndExclusive -> lo = mid + 1
                else -> return mid
            }
        }
        return null
    }

    companion object {
        const val TOP: String = "review.top"
        private const val UNKNOWN = -1
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ReviewList(
    page: ReviewPage,
    sections: ReviewSectionIndex,
    selection: ReviewSelectionHolder,
    listState: LazyListState,
    opening: ReviewOpening,
    contentPadding: PaddingValues,
    onAction: (ReviewAction) -> Unit,
    onMarkRead: (String, Boolean) -> Unit,
    onCommentOnFile: (Int) -> Unit,
    onEdit: (ReviewCommentRow) -> Unit,
) {
    val rows = page.rows
    val styles = rememberReviewLineStyles(digits = sections.digits)
    val addedLabel = stringResource(R.string.review_line_added)
    val removedLabel = stringResource(R.string.review_line_removed)
    val selectLabel = stringResource(R.string.review_select_line)
    val foldedLabel = stringResource(R.string.review_folded)
    val openCommentHint = stringResource(R.string.review_open_comment)
    val editCommentHint = stringResource(R.string.review_edit_comment)
    val loadingLabel = stringResource(R.string.review_loading)
    val marksSince = page.header?.view == ReviewView.ALL

    // What is read is the first line under the pinned head, which names it.
    val reading by remember(sections, listState) {
        derivedStateOf {
            val visible = listState.layoutInfo.visibleItemsInfo
            val head = visible.lastOrNull { sections.isHeadAt(it.index) && it.offset <= 0 } ?: return@derivedStateOf null
            val line = visible.firstOrNull { it.index > head.index && it.offset + it.size > head.offset + head.size }
            // Right under its head the file is at its top, which its folder says more about.
            if (line == null || line.index == head.index + 1 && line.offset >= head.offset + head.size) return@derivedStateOf null
            sections.scopeAt(line.index)?.let { head.index to it }
        }
    }
    val drawing = rememberSelectionDrawing(
        rows = rows,
        sections = sections,
        listState = listState,
        onSelect = { onAction(ReviewAction.Select(it)) },
        onExtend = { onAction(ReviewAction.Extend(it)) },
    )
    LazyColumn(
        state = listState,
        contentPadding = contentPadding,
        modifier = Modifier
            .fillMaxSize()
            .codePinch(listState)
            .then(drawing),
    ) {
        item(key = ReviewSectionIndex.TOP, contentType = "above") {
            ReviewAbove(page = page, onAction = onAction)
        }
        if (sections.leadingBodyCount > 0) {
            items(
                count = sections.leadingBodyCount,
                key = { offset -> sections.rowKey(offset) },
                contentType = { offset -> rows[offset].of::class },
            ) { offset ->
                ReviewBodyRow(
                    row = rows[offset],
                    index = offset,
                    sections = sections,
                    selection = selection,
                    opening = opening,
                    listState = listState,
                    styles = styles,
                    addedLabel = addedLabel,
                    removedLabel = removedLabel,
                    selectLabel = selectLabel,
                    foldedLabel = foldedLabel,
                    openCommentHint = openCommentHint,
                    editCommentHint = editCommentHint,
                    loadingLabel = loadingLabel,
                    onAction = onAction,
                    onEdit = onEdit,
                )
            }
        }
        for (section in sections.sections) {
            stickyHeader(key = sections.rowKey(section.headRow), contentType = "file") {
                val head = section.head
                val selected = selection.selected?.contains(section.headRow) == true
                ReviewFileHeadRow(
                    head = head,
                    selected = selected,
                    marksSince = marksSince,
                    scope = { reading?.takeIf { it.first == section.listStartIndex }?.second },
                    act = ReviewHeadActions(
                        onFold = { onAction(ReviewAction.Fold(head.path, folded = !head.folded)) },
                        onComment = { onCommentOnFile(section.headRow) },
                        onOpen = { onAction(ReviewAction.OpenFile(head.path, sections.lineRead(section, listState))) },
                        onOnlyChanges = { onAction(ReviewAction.OnlyChanges(head.path)) },
                        onRead = { onMarkRead(head.path, it) },
                    ),
                    modifier = Modifier.testTag(ReviewTags.FILE),
                )
            }
            if (section.bodyCount > 0) {
                items(
                    count = section.bodyCount,
                    key = { offset -> sections.rowKey(section.bodyStartRow + offset) },
                    contentType = { offset -> rows[section.bodyStartRow + offset].of::class },
                ) { offset ->
                    val rowIndex = section.bodyStartRow + offset
                    ReviewBodyRow(
                        row = rows[rowIndex],
                        index = rowIndex,
                        sections = sections,
                        selection = selection,
                        opening = opening,
                        listState = listState,
                        styles = styles,
                        addedLabel = addedLabel,
                        removedLabel = removedLabel,
                        selectLabel = selectLabel,
                        foldedLabel = foldedLabel,
                        openCommentHint = openCommentHint,
                        editCommentHint = editCommentHint,
                        loadingLabel = loadingLabel,
                        onAction = onAction,
                        onEdit = onEdit,
                    )
                }
            }
        }
    }
}

/**
 * What stands above the files: the switch between the views, what the page
 * says about itself, and why there is nothing to read.
 */
@Composable
private fun ReviewAbove(page: ReviewPage, onAction: (ReviewAction) -> Unit) {
    val header = page.header
    val showsViews = header != null && header.views.size > 1
    if (!showsViews && page.banners.isEmpty() && page.empty == null) return
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = AmuxTheme.metrics.gutter, vertical = Space.s),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        if (header != null && showsViews) {
            AmuxSegmentedChoice(
                options = header.views.map { it.view },
                selected = header.view,
                label = { ChatWords.reviewView(it) },
                onSelect = { onAction(ReviewAction.Show(it)) },
                tag = {
                    val suffix = when (it) {
                        ReviewView.ALL -> "All"
                        ReviewView.SINCE_LAST -> "SinceLast"
                    }
                    "${ReviewTags.VIEWS}.$suffix"
                },
                modifier = Modifier.testTag(ReviewTags.VIEWS),
            )
        }
        page.banners.forEach { banner ->
            val act: (() -> Unit)? = when (banner) {
                ReviewBanner.ChangedSinceYouStarted, ReviewBanner.ChangedSince -> {
                    { onAction(ReviewAction.Refresh) }
                }
                is ReviewBanner.SnapshotFailed -> {
                    { onAction(ReviewAction.Reopen) }
                }
                else -> null
            }
            ReviewBannerCard(banner = banner, onAct = act)
        }
        page.empty?.let { ReviewEmptyNote(it) }
    }
}

/** Nothing to review at all, or nothing since the last round, with all changes on the switch above. */
@Composable
private fun ReviewEmptyNote(empty: ReviewEmpty) {
    Text(
        text = ChatWords.reviewEmpty(empty),
        style = AmuxTheme.typography.body,
        color = AmuxTheme.colors.inkMuted,
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = Space.m)
            .semantics { stateDescription = empty.name }
            .testTag(ReviewTags.EMPTY),
    )
}

@Composable
private fun ReviewBodyRow(
    row: ReviewRow,
    index: Int,
    sections: ReviewSectionIndex,
    selection: ReviewSelectionHolder,
    opening: ReviewOpening,
    listState: LazyListState,
    styles: ReviewLineStyles,
    addedLabel: String,
    removedLabel: String,
    selectLabel: String,
    foldedLabel: String,
    openCommentHint: String,
    editCommentHint: String,
    loadingLabel: String,
    onAction: (ReviewAction) -> Unit,
    onEdit: (ReviewCommentRow) -> Unit,
) {
    when (val of = row.of) {
        is ReviewRowOf.File -> Unit
        is ReviewRowOf.Comment -> {
            val comment = of.v1
            val hint = if (comment.folded) openCommentHint else editCommentHint
            ReviewCommentCard(
                comment = comment,
                modifier = Modifier
                    .clickable(role = Role.Button, onClickLabel = hint) {
                        if (comment.folded) onAction(ReviewAction.ToggleComment(comment.id)) else onEdit(comment)
                    }
                    .semantics(mergeDescendants = true) { stateDescription = commentValue(comment, foldedLabel) }
                    .testTag(ReviewTags.COMMENT),
            )
        }
        is ReviewRowOf.Line -> {
            val selected = selection.selected?.contains(index) == true
            ReviewCodeLineRow(
                line = of.v1,
                selected = selected,
                styles = styles,
                dedent = sections.dedent(index),
                fresh = { opening.freshness(of.v1) },
                addedLabel = addedLabel,
                removedLabel = removedLabel,
                modifier = Modifier
                    .clickable(
                        interactionSource = null,
                        indication = null,
                        onClickLabel = selectLabel,
                    ) { tap(selection, sections, index, onAction) }
                    .semantics {
                        customActions = listOf(
                            CustomAccessibilityAction(selectLabel) {
                                tap(selection, sections, index, onAction)
                                true
                            },
                        )
                        stateDescription = listOfNotNull(
                            "commented".takeIf { of.v1.commented },
                            "selected".takeIf { selected },
                        ).joinToString(" ")
                    }
                    .testTag(ReviewTags.line(row.key)),
            )
        }
        is ReviewRowOf.Break -> ReviewBreakRow(
            of = of.v1,
            onShow = { lines ->
                opening.ask(of.v1.path, lines, sections, listState)
                onAction(ReviewAction.ShowLines(of.v1.path, lines))
            },
        )
        is ReviewRowOf.Loading -> ReviewNote(
            text = loadingLabel,
            loading = true,
            modifier = Modifier.testTag(ReviewTags.LOADING),
        )
        is ReviewRowOf.NoLines -> ReviewNote(
            text = ChatWords.reviewNoLines(of.why),
            modifier = Modifier.testTag(ReviewTags.NO_LINES),
        )
    }
}

/** A tap on a line: it stretches a selection begun in its file to it, and otherwise selects it alone. */
private fun tap(
    selection: ReviewSelectionHolder,
    sections: ReviewSectionIndex,
    index: Int,
    onAction: (ReviewAction) -> Unit,
) {
    val selected = selection.selected
    if (selected != null && selection.anchor != null && sections.sameFile(selected.first, index)) {
        if (selected == index..index) {
            onAction(ReviewAction.ClearSelection)
        } else {
            onAction(ReviewAction.Extend(index))
        }
    } else {
        onAction(ReviewAction.Select(index))
    }
}

/** "Comment on 3 lines", "Comment on the File", or why nothing can be written on what is selected. */
@Composable
private fun commentWords(state: ReviewScreenState, selected: IntRange): String {
    val anchor = state.anchor ?: return ChatWords.REVIEW_ONE_FILE
    if (anchor.start == 0u) return stringResource(R.string.review_comment_on_file)
    val lines = selected.count { state.page.rows.getOrNull(it)?.of is ReviewRowOf.Line }
    return ChatWords.commentOn(max(lines, 1))
}

/** "3 lines", the file, or why nothing can be written on what is selected. */
@Composable
private fun selectedWords(state: ReviewScreenState, selected: IntRange): String {
    val anchor = state.anchor ?: return ChatWords.REVIEW_ONE_FILE
    if (anchor.start == 0u) return stringResource(R.string.review_whole_file)
    return ChatWords.lines(max(selected.count { state.page.rows.getOrNull(it)?.of is ReviewRowOf.Line }, 1))
}

/** A comment's id as the page's row key spells it. */
internal fun hex(bytes: ByteKey): String = bytes.toString()

// --- Drawing a selection ---------------------------------------------------

/** How deep the band at each edge is where the list runs under a held finger. */
private val EdgeBand = 56.dp

/** How fast the list runs with the finger at or past the edge, in dp a second: a screenful in about half a second. */
private const val FASTEST = 1400f

/** How fast it runs as the finger enters the band. */
private const val SLOWEST = 120f

/**
 * A hold on the review's lines that then follows the finger, the way text is
 * selected: the list scrolls under a finger that moves first, and once the
 * hold is up the finger draws instead. The selection follows the finger
 * through the lines of the file it began in, and the list runs under a finger
 * held at its top or bottom edge.
 *
 * The hold is watched before the list sees the touch, so that once it is up
 * the movement is taken from the list rather than scrolling it; until then
 * nothing is taken, and a swipe that moves first scrolls. A hold that finds
 * no line under it takes nothing either, so a file head's own hold still
 * opens its menu.
 */
@Composable
private fun rememberSelectionDrawing(
    rows: List<ReviewRow>,
    sections: ReviewSectionIndex,
    listState: LazyListState,
    onSelect: (Int) -> Unit,
    onExtend: (Int) -> Unit,
): Modifier {
    val haptics = LocalHapticFeedback.current
    val density = LocalDensity.current
    val holdMillis = LocalViewConfiguration.current.longPressTimeoutMillis
    val slop = LocalViewConfiguration.current.touchSlop
    val scope = rememberCoroutineScope()
    val currentRows by rememberUpdatedState(rows)
    val currentSections by rememberUpdatedState(sections)
    val select by rememberUpdatedState(onSelect)
    val extend by rememberUpdatedState(onExtend)

    return Modifier.pointerInput(listState) {
        val edge = with(density) { EdgeBand.toPx() }
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            // Held still for the hold's length, or this is a swipe or a tap.
            val held = withTimeoutOrNull(holdMillis) {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    val change = event.changes.firstOrNull { it.id == down.id } ?: return@withTimeoutOrNull false
                    if (!change.pressed) return@withTimeoutOrNull false
                    if (abs(change.position.y - down.position.y) > slop || abs(change.position.x - down.position.x) > slop) {
                        return@withTimeoutOrNull false
                    }
                }
                @Suppress("UNREACHABLE_CODE")
                false
            } == null
            if (!held) return@awaitEachGesture

            val start = lineAt(down.position.y, listState, currentSections, currentRows, within = null)
                ?: return@awaitEachGesture
            val file = fileOf(start, currentRows)
            var reached = start
            select(start)
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)

            var finger = down.position.y
            var running: Job? = null
            fun reach(y: Float) {
                val line = lineAt(y, listState, currentSections, currentRows, within = file) ?: return
                if (line != reached) {
                    reached = line
                    extend(line)
                }
            }
            fun speed(): Float {
                val bottom = listState.layoutInfo.viewportSize.height.toFloat()
                return edgeSpeed(finger, top = 0f, bottom = bottom, edge = edge, density = density.density)
            }
            fun run() {
                if (running?.isActive == true) return
                running = scope.launch {
                    var last = withFrameNanosCompat()
                    while (isActive) {
                        val now = withFrameNanosCompat()
                        val seconds = (now - last) / 1_000_000_000f
                        last = now
                        val pace = speed()
                        if (pace == 0f) break
                        val moved = listState.scrollBy(pace * seconds)
                        if (moved == 0f) break
                        reach(finger)
                    }
                }
            }
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val change: PointerInputChange = event.changes.firstOrNull { it.id == down.id } ?: break
                change.consume()
                if (!change.pressed) break
                finger = change.position.y
                reach(finger)
                if (speed() != 0f) run()
            }
            running?.cancel()
        }
    }
}

private suspend fun withFrameNanosCompat(): Long = androidx.compose.runtime.withFrameNanos { it }

/**
 * Pixels a second the list runs with the finger at [y] between a visible
 * [top] and [bottom]: up as a negative, nothing away from the edges, and
 * faster the deeper into an edge's band.
 */
internal fun edgeSpeed(y: Float, top: Float, bottom: Float, edge: Float, density: Float): Float {
    if (bottom - top <= edge * 2) return 0f
    fun pace(depth: Float): Float {
        val reach = min(1f, depth / edge)
        return (SLOWEST + (FASTEST - SLOWEST) * reach * reach) * density
    }
    return when {
        y < top + edge -> -pace(top + edge - y)
        y > bottom - edge -> pace(y - (bottom - edge))
        else -> 0f
    }
}

/** The rows from a row's file head to the next head. */
internal fun fileOf(row: Int, rows: List<ReviewRow>): IntRange {
    val start = (row downTo 0).firstOrNull { rows[it].of is ReviewRowOf.File } ?: 0
    val end = ((row + 1)..rows.lastIndex).firstOrNull { rows[it].of is ReviewRowOf.File } ?: rows.size
    return start until end
}

/**
 * The line under a height in the list. Within a file, a finger past the
 * file's first or last drawn line holds at it, and one over a comment or a
 * hunk's band holds where it was.
 *
 * A file's head pinned at the top is drawn over the lines scrolled beneath
 * it, which are out of reach: a hold on the head is the head's own, and
 * starts no selection; a finger drawing a selection up over it holds at the
 * first line showing under it.
 */
private fun lineAt(
    y: Float,
    listState: LazyListState,
    sections: ReviewSectionIndex,
    rows: List<ReviewRow>,
    within: IntRange?,
): Int? {
    val visible = listState.layoutInfo.visibleItemsInfo
    val head = visible.firstOrNull { item ->
        sections.isHeadAt(item.index) &&
            y >= item.offset && y < item.offset + item.size
    }
    if (head != null) {
        if (within == null) return null
        return lineAt((head.offset + head.size).toFloat(), listState, sections, rows, within)
    }
    val lines = visible.mapNotNull { item ->
        val rowIdx = sections.rowIndexAt(item.index) ?: return@mapNotNull null
        if (rows.getOrNull(rowIdx)?.of !is ReviewRowOf.Line) return@mapNotNull null
        Triple(rowIdx, item.offset.toFloat(), (item.offset + item.size).toFloat())
    }
    val under = lines.firstOrNull { (_, top, bottom) -> y >= top && y < bottom }?.first
    if (under != null && (within == null || under in within)) return under
    if (within == null) return null
    val inFile = lines.filter { it.first in within }
    val first = inFile.minByOrNull { it.first }
    if (first != null && y < first.second) return first.first
    val last = inFile.maxByOrNull { it.first }
    if (last != null && y >= last.third) return last.first
    return null
}

// --- The foot --------------------------------------------------------------

@Composable
private fun ReviewFoot(
    state: ReviewScreenState,
    selectionWords: String?,
    onAction: (ReviewAction) -> Unit,
    onWrite: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val drafts = state.page.header?.drafts?.toInt() ?: 0
    Column(
        modifier = modifier
            .fillMaxWidth()
            .windowInsetsPadding(WindowInsets.navigationBars)
            .padding(bottom = Space.s),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        state.notice?.let { notice ->
            Text(
                text = notice,
                style = AmuxTheme.typography.detail,
                color = colors.removed,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = AmuxTheme.metrics.gutter + 6.dp)
                    .testTag(ReviewTags.NOTICE),
            )
        }
        if (state.selected != null && selectionWords != null) {
            CodePickBar(
                words = selectionWords,
                action = ChatWords.REVIEW_COMMENT,
                enabled = state.canComment,
                onClear = { onAction(ReviewAction.ClearSelection) },
                onAct = onWrite,
                clearLabel = stringResource(R.string.action_clear),
                clearTag = ReviewTags.DESELECT,
                actTag = ReviewTags.COMMENT_ON,
                wordsTag = ReviewTags.SELECTED,
                modifier = Modifier.padding(horizontal = AmuxTheme.metrics.gutter),
            )
        } else if (drafts > 0) {
            CodePickBar(
                words = ChatWords.comments(drafts),
                action = ChatWords.REVIEW_WRITE_MESSAGE,
                onAct = { onAction(ReviewAction.WriteMessage) },
                actTag = ReviewTags.DONE,
                wordsTag = ReviewTags.DRAFTS,
                modifier = Modifier.padding(horizontal = AmuxTheme.metrics.gutter),
            )
        }
    }
}

// --- Writing a comment -----------------------------------------------------

/**
 * A comment being written or edited, in a sheet under the lines it is about.
 * Editing adds the way to delete it. The sheet keeps its own words, so typing
 * redraws the sheet and not the page under it.
 */
@Composable
private fun ReviewCommentSheet(
    title: String,
    note: TextFieldValue,
    onNoteChange: (TextFieldValue) -> Unit,
    editing: Boolean,
    onDismiss: () -> Unit,
    onAct: (String) -> Unit,
    onDelete: () -> Unit = {},
) {
    AmuxSheet(onDismissRequest = onDismiss) {
        ReviewCommentSheetContent(
            title = title,
            note = note,
            onNoteChange = onNoteChange,
            editing = editing,
            onDismiss = onDismiss,
            onAct = onAct,
            onDelete = onDelete,
        )
    }
}

/**
 * What the comment sheet holds: what the comment is on, its words, and Add
 * Comment, or for one being edited Save and Delete. Drawn on its own where
 * the sheet's window cannot be, as a story pictures it.
 */
@Composable
fun ReviewCommentSheetContent(
    title: String,
    note: TextFieldValue,
    onNoteChange: (TextFieldValue) -> Unit,
    editing: Boolean,
    onDismiss: () -> Unit,
    onAct: (String) -> Unit,
    onDelete: () -> Unit = {},
    focusOnOpen: Boolean = true,
) {
    val colors = AmuxTheme.colors
    val focus = remember { FocusRequester() }
    val blank = note.text.isBlank()
    val label = stringResource(R.string.review_comment_field)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = Space.l)
            .testTag(ReviewTags.SHEET),
    ) {
        AmuxSheetHeader(
            title = title,
            onClose = onDismiss,
            closeLabel = stringResource(R.string.action_cancel),
            closeModifier = Modifier.testTag(ReviewTags.CANCEL),
        )
        AmuxField(
            value = note,
            onValueChange = onNoteChange,
            placeholder = label,
            singleLine = false,
            minLines = 2,
            maxLines = 6,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            modifier = Modifier
                .padding(horizontal = Space.margin)
                .fillMaxWidth()
                .focusRequester(focus)
                .semantics { contentDescription = label }
                .testTag(ReviewTags.NOTE),
        )
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = Space.margin - Space.s, end = Space.margin, top = Space.m),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (editing) {
                TextButton(
                    onClick = onDelete,
                    modifier = Modifier.testTag(ReviewTags.DELETE),
                ) {
                    Text(
                        text = stringResource(R.string.review_delete),
                        style = AmuxTheme.typography.body,
                        color = colors.removed,
                    )
                }
            }
            Spacer(modifier = Modifier.weight(1f))
            AmuxActionButton(
                label = stringResource(if (editing) R.string.review_save else R.string.review_add_comment),
                kind = ActionButtonKind.Primary,
                enabled = !blank,
                onClick = { if (!blank) onAct(note.text.trim()) },
                modifier = Modifier.testTag(if (editing) ReviewTags.SAVE else ReviewTags.ADD),
            )
        }
    }
    if (focusOnOpen) LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
}

@Composable
private fun ReviewConfirm(
    question: String,
    detail: String,
    confirm: String,
    confirmTag: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = AmuxTheme.colors
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        titleContentColor = colors.ink,
        textContentColor = colors.inkMuted,
        title = { Text(text = question, style = AmuxTheme.typography.bodyEmphasis) },
        text = { Text(text = detail, style = AmuxTheme.typography.detail, color = colors.inkMuted) },
        confirmButton = {
            TextButton(onClick = onConfirm, modifier = Modifier.testTag(confirmTag)) {
                Text(text = confirm, style = AmuxTheme.typography.bodyEmphasis, color = colors.removed)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(
                    text = stringResource(R.string.action_cancel),
                    style = AmuxTheme.typography.body,
                    color = colors.inkMuted,
                )
            }
        },
    )
}

/** Something on its way, with nothing yet to draw: the review opening, or its chat. */
@Composable
internal fun ReviewWaiting(text: String, modifier: Modifier = Modifier) {
    Row(
        modifier = modifier
            .padding(start = Space.margin, end = Space.margin, top = Space.l)
            .semantics(mergeDescendants = true) {}
            .testTag(ReviewTags.SCREEN + ".waiting"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
    ) {
        AmuxStateMark(state = RowState.Working)
        Text(text = text, style = AmuxTheme.typography.bodyEmphasis, color = AmuxTheme.colors.ink)
    }
}

/**
 * The review page before its chat is open: "Review" over the chat being
 * read, or why it could not be.
 */
@Composable
fun ReviewPlaceholderScreen(
    failure: String?,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(ReviewTags.SCREEN),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                AmuxTopBar(
                    title = stringResource(R.string.review_title),
                    onNavigate = onBack,
                    navigationModifier = Modifier.testTag(ReviewTags.BACK),
                )
            },
        ) { innerPadding ->
            Box(modifier = Modifier.padding(innerPadding)) {
                if (failure == null) {
                    ReviewWaiting(text = stringResource(R.string.review_reading_changes))
                } else {
                    Text(
                        text = failure,
                        style = AmuxTheme.typography.detail,
                        color = colors.removed,
                        modifier = Modifier.padding(start = Space.margin, end = Space.margin, top = Space.l),
                    )
                }
            }
        }
    }
}
