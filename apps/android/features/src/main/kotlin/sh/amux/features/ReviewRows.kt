package sh.amux.features

import androidx.compose.foundation.border
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.IconButton
import sh.amux.appcore.FileStatus
import sh.amux.appcore.ReviewBreak
import sh.amux.appcore.ReviewLines
import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxColors
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uiformat.LineKind
import sh.amux.uiformat.TokenKind
import sh.amux.appcore.ReviewBanner
import sh.amux.appcore.ReviewCodeLine
import sh.amux.appcore.ReviewCommentAt
import sh.amux.appcore.ReviewCommentRow
import sh.amux.appcore.ReviewCommentState
import sh.amux.appcore.ReviewFileHead
import sh.amux.appcore.RowState
import sh.amux.words.ChatWords

// The review page's rows, each drawn from one of the shared page's rows as
// handed: the page and a sent review's round draw the same ones.

/** Test tags of the review page and its round. */
object ReviewTags {
    const val SCREEN: String = "review"
    const val BACK: String = "review.back"
    const val SUMMARY: String = "review.summary"
    const val FILES: String = "review.files"
    const val MORE: String = "review.more"
    const val REFRESH: String = "review.refresh"
    const val DISCARD: String = "review.discard"
    const val DISCARD_CONFIRM: String = "review.discard.confirm"
    const val START_OVER: String = "review.startOver"
    const val START_OVER_CONFIRM: String = "review.startOver.confirm"
    const val DELETE_CONFIRM: String = "review.delete.confirm"
    const val VIEWS: String = "review.views"
    const val BANNER: String = "review.banner"
    const val BANNER_ACTION: String = "review.banner.action"
    const val EMPTY: String = "review.empty"
    const val FILE: String = "review.file"
    const val FILE_COMMENT: String = "review.file.comment"
    const val FILE_FOLD: String = "review.file.fold"
    const val COMMENT: String = "review.comment"
    const val FILE_OPEN: String = "review.file.open"
    const val READ: String = "review.file.read"
    const val ONLY_CHANGES: String = "review.file.onlyChanges"
    const val BREAK: String = "review.break"
    const val BREAK_UP: String = "review.break.up"
    const val BREAK_DOWN: String = "review.break.down"
    const val BREAK_WHOLE: String = "review.break.whole"
    const val MAP: String = "review.map"
    const val MAP_ROWS: String = "review.map.rows"
    const val MAP_FIELD: String = "review.map.field"
    const val MAP_CLEAR: String = "review.map.clear"
    const val MAP_NOTHING: String = "review.map.nothing"
    const val LOADING: String = "review.loading"
    const val NO_LINES: String = "review.noLines"
    const val NOTICE: String = "review.notice"
    const val DONE: String = "review.done"
    const val DESELECT: String = "review.deselect"
    const val SELECTED: String = "review.selected"
    const val DRAFTS: String = "review.drafts"
    const val COMMENT_ON: String = "review.commentOn"
    const val SHEET: String = "review.sheet"
    const val NOTE: String = "review.note"
    const val ADD: String = "review.add"
    const val SAVE: String = "review.save"
    const val DELETE: String = "review.delete"
    const val CANCEL: String = "review.cancel"
    const val ROUND: String = "review.round"
    const val ROUND_DONE: String = "review.round.done"
    const val ROUND_FILE: String = "review.round.file"
    const val ROUND_COMMENT: String = "review.round.comment"
    const val ROUND_GONE: String = "review.round.gone"
    const val ROUND_TEXT: String = "review.round.text"
    const val ROUND_OPEN: String = "review.round.open"

    /** One tag per line, its row's key, so each line can be reached on its own, as TalkBack reaches it. */
    fun line(key: String): String = "review.line.$key"

    fun mapFile(path: String): String = "review.map.$path"
    fun mapOutline(path: String): String = "review.map.outline.$path"
    fun mapDefinition(name: String): String = "review.map.definition.$name"
}

/**
 * A file's head: the fold, its name over the part of the code being read, what
 * it changed, the way to the whole file, and whether it has been read. Pinned
 * at the top while its file is read; a press folds or opens it, and holding it
 * offers a comment on the whole file.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun ReviewFileHeadRow(
    head: ReviewFileHead,
    modifier: Modifier = Modifier,
    selected: Boolean = false,
    /** Its counts are drawn: a round lists files only for their comments. */
    tally: Boolean = true,
    /** Whether it changed since the last round is said: on all changes, not on the view that lists only those. */
    marksSince: Boolean = true,
    /** The function or type being read, while the head is pinned over it. */
    scope: () -> String? = { null },
    act: ReviewHeadActions? = null,
) {
    val colors = AmuxTheme.colors
    val binary = stringResource(R.string.review_binary_file)
    val about = remember(head, tally, marksSince, binary) { fileAbout(head, tally, marksSince, binary) }
    var menuOpen by remember { mutableStateOf(false) }
    val commentLabel = stringResource(R.string.review_comment_on_file)
    val foldLabel = stringResource(if (head.folded) R.string.review_open_file else R.string.review_fold_file)
    val state = stringResource(if (head.folded) R.string.fold_state_folded else R.string.fold_state_open)
    val largeText = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    val comments = if (head.comments > 0u) ChatWords.comments(head.comments.toInt()) else null
    val counts = if (tally) ChatWords.counts(head.added.toInt(), head.removed.toInt()).ifEmpty { null } else null
    val spoken = listOfNotNull(head.path, about, comments, counts).joinToString(", ")
    val selectedBar = colors.accent
    Box(modifier = modifier) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(colors.ground)
                .drawBehind {
                    if (selected) {
                        drawRect(selectedBar.copy(alpha = LIT))
                        edgeBar(selectedBar, width = 3.dp.toPx())
                    }
                }
                .heightIn(min = HeadHeight),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                modifier = Modifier
                    .weight(1f)
                    .then(
                        if (act != null) {
                            Modifier.combinedClickable(
                                role = Role.Button,
                                onClick = act.onFold,
                                onLongClick = { menuOpen = true },
                                onLongClickLabel = commentLabel,
                            )
                        } else {
                            Modifier
                        },
                    )
                    .semantics(mergeDescendants = true) {
                        contentDescription = spoken
                        if (act != null) {
                            stateDescription = state
                            this.selected = selected
                            customActions = listOf(
                                CustomAccessibilityAction(commentLabel) {
                                    act.onComment()
                                    true
                                },
                            )
                        }
                    }
                    .heightIn(min = HeadHeight)
                    .padding(start = Space.s, end = Space.s, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                if (act != null) {
                    Icon(
                        icon = if (head.folded) AmuxIcon.ChevronRight else AmuxIcon.ChevronDown,
                        contentDescription = null,
                        tint = colors.inkFaint,
                        modifier = Modifier.size(IconSize.Inline),
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = head.path.substringAfterLast('/'),
                        style = AmuxTheme.typography.bodyEmphasis,
                        color = if (tally && (head.read || !head.inChange)) colors.inkMuted else colors.ink,
                        maxLines = if (largeText) 3 else 1,
                        overflow = if (largeText) TextOverflow.Ellipsis else TextOverflow.MiddleEllipsis,
                    )
                    HeadDetail(head = head, about = about, scope = scope)
                }
                if (tally) {
                    DiffDeltaCounts(
                        added = head.added.toInt(),
                        removed = head.removed.toInt(),
                        style = AmuxTheme.typography.detail,
                    )
                }
            }
            if (act != null) {
                if (head.opened && !head.folded) {
                    HeadButton(AmuxIcon.FoldVertical, ChatWords.REVIEW_ONLY_CHANGES, ReviewTags.ONLY_CHANGES, act.onOnlyChanges)
                }
                if (head.inChange && head.status != FileStatus.DELETED) {
                    HeadButton(AmuxIcon.FileText, ChatWords.REVIEW_WHOLE_FILE, ReviewTags.FILE_OPEN, act.onOpen)
                }
                if (head.inChange) ReadTick(read = head.read, onRead = act.onRead)
            }
        }
        AmuxHairline(modifier = Modifier.align(Alignment.BottomStart))
        if (act != null) {
            DropdownMenu(
                expanded = menuOpen,
                onDismissRequest = { menuOpen = false },
                containerColor = colors.raised,
            ) {
                FilesMenuItem(commentLabel, AmuxIcon.MessageSquareText, ReviewTags.FILE_COMMENT) {
                    menuOpen = false
                    act.onComment()
                }
                FilesMenuItem(
                    foldLabel,
                    if (head.folded) AmuxIcon.ChevronDown else AmuxIcon.ChevronRight,
                    ReviewTags.FILE_FOLD,
                ) {
                    menuOpen = false
                    act.onFold()
                }
            }
        }
    }
}

/** What can be done from a file's head. */
internal class ReviewHeadActions(
    val onFold: () -> Unit,
    val onComment: () -> Unit,
    val onOpen: () -> Unit,
    val onOnlyChanges: () -> Unit,
    val onRead: (Boolean) -> Unit,
)

/** The least a file's head takes, which what is jumped to clears. */
internal val HeadHeight = 52.dp

/**
 * Under a file's name: the part of the code being read, or its folder while
 * none is, with how many comments it has and what a reader may want to know
 * before opening it.
 */
@Composable
private fun HeadDetail(head: ReviewFileHead, about: String?, scope: () -> String?) {
    val colors = AmuxTheme.colors
    val reading = scope()
    val words = reading ?: listOfNotNull(head.path.substringBeforeLast('/', "").ifEmpty { null }, about).joinToString(" · ")
    if (words.isEmpty() && head.comments == 0u) return
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
        if (head.comments > 0u) {
            Icon(
                icon = AmuxIcon.MessageSquareText,
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier.size(IconSize.Small),
            )
            Text(text = head.comments.toString(), style = AmuxTheme.typography.caption, color = colors.accent)
        }
        Text(
            text = words,
            style = AmuxTheme.typography.caption,
            color = colors.inkMuted,
            maxLines = 1,
            // A path's last folders and a function's name both come at the end.
            overflow = if (reading == null && about == null) TextOverflow.StartEllipsis else TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun HeadButton(icon: AmuxIcon, label: String, tag: String, onClick: () -> Unit) {
    IconButton(onClick = onClick, modifier = Modifier.testTag(tag)) {
        Icon(icon = icon, contentDescription = label, tint = AmuxTheme.colors.inkMuted, modifier = Modifier.size(IconSize.Row))
    }
}


/** Whether the file has been read: a ring, filled with a check once it has. */
@Composable
private fun ReadTick(read: Boolean, onRead: (Boolean) -> Unit) {
    val colors = AmuxTheme.colors
    val label = if (read) ChatWords.REVIEW_MARK_UNREAD else ChatWords.REVIEW_MARK_READ
    Box(
        modifier = Modifier
            .size(ThumbTarget.MinSize)
            .clip(AmuxShapes.Pill)
            .toggleable(value = read, role = Role.Checkbox, onValueChange = onRead)
            .semantics { contentDescription = label }
            .testTag(ReviewTags.READ),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .size(22.dp)
                .then(
                    if (read) {
                        Modifier.background(colors.ink, CircleShape)
                    } else {
                        Modifier.border(1.5.dp, colors.inkFaint, CircleShape)
                    },
                ),
            contentAlignment = Alignment.Center,
        ) {
            if (read) {
                Icon(AmuxIcon.Check, contentDescription = null, tint = colors.ground, modifier = Modifier.size(IconSize.Small))
            }
        }
    }
}

/**
 * "Renamed from old.rs · Generated · Changed since your last review", or
 * that the file is listed only for its comments.
 */
private fun fileAbout(head: ReviewFileHead, tally: Boolean, marksSince: Boolean, binary: String): String? {
    val parts = mutableListOf<String>()
    head.oldPath?.let { parts += ChatWords.reviewRenamedFrom(it) }
    parts += head.flags.map(ChatWords::reviewFlag)
    if (head.binary) parts += binary
    if (!head.inChange && tally) parts += ChatWords.REVIEW_OUTSIDE_CHANGE
    if (head.changedSinceLast && marksSince) parts += ChatWords.REVIEW_CHANGED_SINCE_LAST
    return parts.takeIf { it.isNotEmpty() }?.joinToString(" · ")
}

/**
 * Lines of the file not shown: where the code beside them sits, and the ways
 * to open them. A short break opens whole from anywhere on it; a long one has
 * an arrow for more of the code on either side, and the whole function when
 * its ends are hidden here.
 */
@Composable
internal fun ReviewBreakRow(
    of: ReviewBreak,
    modifier: Modifier = Modifier,
    /** Null where nothing can be opened, as in a round already sent. */
    onShow: ((ReviewLines) -> Unit)?,
) {
    val colors = AmuxTheme.colors
    val all = of.all.takeIf { onShow != null }
    val whole = of.whole.takeIf { onShow != null }
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(colors.sunken)
            .then(if (all != null) Modifier.clickable(role = Role.Button) { onShow?.invoke(all) } else Modifier)
            .heightIn(min = ThumbTarget.MinSize)
            .testTag(ReviewTags.BREAK),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (of.loading) {
            Box(modifier = Modifier.width(ThumbTarget.MinSize), contentAlignment = Alignment.Center) {
                AmuxStateMark(state = RowState.Working)
            }
        } else if (all != null) {
            Box(modifier = Modifier.width(ThumbTarget.MinSize), contentAlignment = Alignment.Center) {
                Icon(
                    AmuxIcon.UnfoldVertical,
                    contentDescription = null,
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Inline),
                )
            }
        } else if (onShow != null) {
            of.down?.let { BreakArrow(AmuxIcon.ArrowDown, ChatWords.REVIEW_MORE_BELOW, ReviewTags.BREAK_DOWN) { onShow(it) } }
            of.up?.let { BreakArrow(AmuxIcon.ArrowUp, ChatWords.REVIEW_MORE_ABOVE, ReviewTags.BREAK_UP) { onShow(it) } }
        }
        val scoped = of.scope.isNotEmpty()
        val words: @Composable (Modifier) -> Unit = { place ->
            Text(
                text = ChatWords.reviewBreak(of),
                style = if (scoped) AmuxTheme.typography.monoSmall else AmuxTheme.typography.detail,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = place.padding(start = if (onShow == null) Space.margin else 0.dp, end = Space.m),
            )
        }
        val offer: @Composable () -> Unit = {
            when {
                of.loading -> Unit
                all != null -> BreakOffer(ChatWords.reviewShow(of.hidden.toInt()), count = null)
                whole != null -> BreakOffer(
                    ChatWords.reviewWhole(whole.of),
                    count = ChatWords.lines(whole.count.toInt()),
                    modifier = Modifier
                        .clickable(role = Role.Button) { onShow?.invoke(whole.lines) }
                        .testTag(ReviewTags.BREAK_WHOLE),
                )
            }
        }
        if (LocalDensity.current.fontScale >= LARGE_TEXT_SCALE) {
            // Side by side at this size, neither could be read.
            Column(modifier = Modifier.weight(1f).padding(vertical = Space.xs)) {
                if (all == null || scoped) words(Modifier.padding(start = Space.margin))
                offer()
            }
        } else {
            // A break that opens whole says how much it is by what it offers.
            if (all == null || scoped) words(Modifier.weight(1f)) else Spacer(Modifier.weight(1f))
            offer()
        }
    }
}

@Composable
private fun BreakArrow(icon: AmuxIcon, label: String, tag: String, onClick: () -> Unit) {
    IconButton(onClick = onClick, modifier = Modifier.testTag(tag)) {
        Icon(icon, contentDescription = label, tint = AmuxTheme.colors.inkMuted, modifier = Modifier.size(IconSize.Control))
    }
}

/** "Whole function  286 lines", "Show 19 lines". */
@Composable
private fun BreakOffer(words: String, count: String?, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    Row(
        modifier = modifier
            .heightIn(min = ThumbTarget.MinSize)
            .padding(horizontal = Space.margin),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Text(
            text = words,
            style = AmuxTheme.typography.detail.copy(fontWeight = FontWeight.Medium),
            color = colors.ink,
            maxLines = 1,
        )
        if (count != null) {
            Text(text = count, style = AmuxTheme.typography.detail, color = colors.inkMuted, maxLines = 1)
        }
    }
}

/**
 * How a line of a change is drawn: as code is everywhere, with a table of the
 * spans its tokens take, so a screenful of lines shares a few dozen.
 */
@Immutable
internal class ReviewLineStyles(val colors: AmuxColors, val code: CodeStyles) {
    private fun spans(behind: Color) = Array(TokenKind.entries.size) {
        SpanStyle(color = colors.ink(TokenKind.entries[it]), background = behind)
    }

    private val plain = spans(Color.Unspecified)
    private val added = spans(colors.added.copy(alpha = 0.26f))
    private val removed = spans(colors.removed.copy(alpha = 0.24f))

    fun span(kind: TokenKind, changed: Boolean, gone: Boolean): SpanStyle =
        (if (!changed) plain else if (gone) removed else added)[kind.ordinal]
}

/** How a change's lines are drawn, with room for line numbers of [digits]. */
@Composable
internal fun rememberReviewLineStyles(digits: Int): ReviewLineStyles {
    val colors = AmuxTheme.colors
    val code = rememberCodeStyles(digits)
    return remember(colors, code) { ReviewLineStyles(colors, code) }
}

/**
 * One line of code: its number and its text in the colours of its tokens on
 * the change's green or red, with the words an edited line changed marked more
 * strongly. A removed line is numbered as a line of the commit compared
 * against, every other as the snapshot's. What does not fit wraps under the
 * line's own indentation, less the [dedent] columns all the code around it is
 * set in.
 *
 * A diff reads as a listing, one line under the next, so each line is drawn
 * its text's height rather than grown to a 48 dp target: it is as wide as
 * the screen, and a hunk grown line by line would spread over pages.
 */
@Composable
internal fun ReviewCodeLineRow(
    line: ReviewCodeLine,
    modifier: Modifier = Modifier,
    selected: Boolean = false,
    styles: ReviewLineStyles,
    dedent: Int = 0,
    addedLabel: String? = null,
    removedLabel: String? = null,
    /** How strongly the line is marked as just opened, read as it is drawn. */
    fresh: () -> Float = { 0f },
) {
    val colors = AmuxTheme.colors
    val words = remember(line, styles, dedent) { codeWords(line, styles, dedent) }
    val lead = remember(line, dedent) { leadOf(line.text) - dedent }
    val added = addedLabel ?: stringResource(R.string.review_line_added)
    val removed = removedLabel ?: stringResource(R.string.review_line_removed)
    val spoken = remember(line, added, removed) { spokenLine(line, added, removed) }
    val tint = when {
        selected -> colors.accent.copy(alpha = LIT)
        line.kind == LineKind.ADDED -> colors.addedTint
        line.kind == LineKind.REMOVED -> colors.removedTint
        else -> Color.Transparent
    }
    val numberInk = when (line.kind) {
        LineKind.ADDED -> colors.added
        LineKind.REMOVED -> colors.removed
        LineKind.CONTEXT -> colors.inkFaint
    }
    val number = (line.newLine ?: line.oldLine)?.toString()

    // One text a line: its tint, bar and number are drawn behind it.
    BasicText(
        text = words,
        style = styles.code.text(lead.coerceAtLeast(0)),
        modifier = modifier
            .fillMaxWidth()
            .drawBehind {
                if (tint != Color.Transparent) drawRect(tint)
                val opened = fresh()
                if (opened > 0f) drawRect(colors.ink.copy(alpha = FRESH * opened))
                if (selected) {
                    edgeBar(colors.accent, width = 3.dp.toPx())
                } else if (line.commented) {
                    edgeBar(colors.accent.copy(alpha = 0.6f), width = 2.dp.toPx())
                }
                if (number != null) with(styles.code) { number(number, numberInk) }
            }
            // Read whole, a line at a time; whether it is selected is said
            // where a line can be selected, which a sent round's cannot.
            .semantics { contentDescription = spoken }
            .padding(start = styles.code.start, end = Space.m),
    )
}

/** How strongly lines just opened out of a break are marked before that fades. */
private const val FRESH = 0.08f

/**
 * The runs in their token colours, without the first [dedent] columns of
 * blanks; a changed run sits on a stronger tint of its side's colour.
 */
private fun codeWords(line: ReviewCodeLine, styles: ReviewLineStyles, dedent: Int): AnnotatedString {
    val text = line.text
    var from = 0
    var columns = 0
    while (columns < dedent && from < text.length && (text[from] == ' ' || text[from] == '\t')) {
        columns += if (text[from] == '\t') TAB.length else 1
        from += 1
    }
    if (from >= text.length) return AnnotatedString(" ")
    val removed = line.kind == LineKind.REMOVED
    val ascii = text.all { it.code < 0x80 }
    val lead = text.indexOfFirst { it != ' ' && it != '\t' }.let { if (it < 0) text.length else it }
    return buildAnnotatedString {
        // Blanks a line cannot be broken after: a name too long for the rest
        // of the row would otherwise leave the indentation a row of its own.
        fun piece(start: Int, end: Int): String {
            val first = maxOf(start, from)
            val blanks = text.substring(first, end.coerceIn(first, maxOf(first, lead)))
            return blanks.replace("\t", TAB).replace(' ', '\u00A0') + text.substring(first + blanks.length, end).replace("\t", TAB)
        }
        var at = 0
        for (run in line.runs) {
            val length = run.len.toInt()
            if (length <= 0 || at >= text.length) continue
            val end = if (ascii) (at + length).coerceAtMost(text.length) else text.afterBytes(at, length)
            if (end > from) {
                if (run.changed || !run.kind.takesInk) {
                    withStyle(styles.span(run.kind, run.changed, removed)) { append(piece(at, end)) }
                } else {
                    append(piece(at, end))
                }
            }
            at = end
        }
        if (at < text.length) append(piece(at, text.length))
    }
}

/** Where [bytes] of UTF-8 from the character at [from] end. */
private fun String.afterBytes(from: Int, bytes: Int): Int {
    var at = from
    var seen = 0
    while (at < length && seen < bytes) {
        val c = this[at]
        when {
            c.code < 0x80 -> seen += 1
            c.code < 0x800 -> seen += 2
            c.isHighSurrogate() && at + 1 < length -> { seen += 4; at += 1 }
            else -> seen += 3
        }
        at += 1
    }
    return at
}

/** "Line 41, added: let a = 2;" */
private fun spokenLine(line: ReviewCodeLine, added: String, removed: String): String {
    val number = (line.newLine ?: line.oldLine)?.let { ChatWords.reviewLines(it.toInt(), it.toInt()) }
    val kind = when (line.kind) {
        LineKind.ADDED -> added
        LineKind.REMOVED -> removed
        LineKind.CONTEXT -> null
    }
    val head = listOfNotNull(number, kind).joinToString(", ")
    return if (head.isEmpty()) line.text else "$head: ${line.text}"
}

/**
 * A comment where the page placed it: under its lines, under its file's
 * head, or folded when outdated. A draft's bar is the accent, a sent one's
 * muted. One not drawn under its lines shows the code it was written on, as
 * stored with it.
 */
@Composable
internal fun ReviewCommentCard(
    comment: ReviewCommentRow,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val folded = stringResource(R.string.review_folded)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(colors.raised)
            .height(IntrinsicSize.Min)
            .padding(start = AmuxTheme.metrics.gutter, end = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .width(3.dp)
                .fillMaxHeight()
                .background(if (comment.state == ReviewCommentState.Draft) colors.accent else colors.inkMuted),
        )
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(vertical = Space.s),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = commentHeading(comment),
                style = AmuxTheme.typography.caption,
                color = colors.inkMuted,
                maxLines = if (comment.folded) 1 else 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (comment.folded) {
                Text(
                    text = comment.text,
                    style = AmuxTheme.typography.body,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            } else {
                if (comment.snippet.isNotEmpty()) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(6.dp))
                            .background(colors.ground),
                    ) {
                        if (comment.scope.isNotEmpty()) {
                            Text(
                                text = comment.scope.joinToString(" › "),
                                style = AmuxTheme.typography.monoSmall,
                                color = colors.inkFaint,
                                maxLines = 1,
                                overflow = TextOverflow.StartEllipsis,
                                modifier = Modifier.padding(horizontal = 6.dp, vertical = 3.dp),
                            )
                        }
                        val styles = rememberReviewLineStyles(digits = digits(comment.snippet))
                        val dedent = remember(comment.snippet) { dedentOf(comment.snippet) }
                        comment.snippet.forEach { line -> ReviewCodeLineRow(line = line, styles = styles, dedent = dedent) }
                    }
                }
                Text(
                    text = comment.text,
                    style = AmuxTheme.typography.body,
                    color = colors.ink,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (comment.changedNear) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.xs),
                    ) {
                        Icon(
                            icon = AmuxIcon.Info,
                            contentDescription = null,
                            tint = colors.inkMuted,
                            modifier = Modifier.size(IconSize.Small),
                        )
                        Text(
                            text = ChatWords.REVIEW_CHANGED_NEAR,
                            style = AmuxTheme.typography.caption,
                            color = colors.inkMuted,
                        )
                    }
                }
            }
        }
        if (comment.folded) {
            Icon(
                icon = AmuxIcon.ChevronDown,
                contentDescription = folded,
                tint = colors.inkFaint,
                modifier = Modifier
                    .padding(top = 10.dp)
                    .size(IconSize.Small),
            )
        }
    }
}

/** How many digits the numbers of [lines] run to. */
private fun digits(lines: List<ReviewCodeLine>): Int =
    lines.maxOfOrNull { maxOf(it.newLine ?: 0u, it.oldLine ?: 0u) }?.toString()?.length ?: 0

/** The columns every one of [lines] is set in, but for blank ones. */
internal fun dedentOf(lines: List<ReviewCodeLine>): Int =
    lines.filter { it.text.isNotBlank() }.minOfOrNull { leadOf(it.text) } ?: 0

/**
 * "Draft", "Sent in round 2 · The lines changed since", "Draft · On the file · Lines
 * 41–42": its state, and where it sits when not under its lines.
 */
internal fun commentHeading(comment: ReviewCommentRow): String {
    val parts = mutableListOf(ChatWords.reviewCommentState(comment.state))
    ChatWords.reviewCommentAt(comment.at)?.let { parts += it }
    val at = comment.at
    if (at is ReviewCommentAt.Lines && comment.snippet.isNotEmpty()) {
        parts += ChatWords.reviewLines(at.start.toInt(), at.end.toInt())
    }
    return parts.joinToString(" · ")
}

/** What a test or TalkBack reads of a comment: its state, where it sits, and whether it is folded. */
internal fun commentValue(comment: ReviewCommentRow, folded: String): String {
    val parts = mutableListOf(ChatWords.reviewCommentState(comment.state))
    ChatWords.reviewCommentAt(comment.at)?.let { parts += it }
    if (comment.folded) parts += folded
    return parts.joinToString(" · ")
}

/**
 * What the page says about itself above the files, with what can be done
 * about it when anything: a refresh, or trying a snapshot again.
 */
@Composable
internal fun ReviewBannerCard(
    banner: ReviewBanner,
    modifier: Modifier = Modifier,
    onAct: (() -> Unit)? = null,
) {
    val colors = AmuxTheme.colors
    val words = ChatWords.reviewBanner(banner)
    // The banners that say the page is behind the code catch the eye.
    val warns = when (banner) {
        ReviewBanner.ChangedSinceYouStarted, ReviewBanner.ChangedSince,
        ReviewBanner.MergeUnderway, is ReviewBanner.SnapshotFailed,
        -> true
        else -> false
    }
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
            .background(colors.raised)
            .padding(14.dp)
            .testTag(ReviewTags.BANNER),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Icon(
                icon = bannerGlyph(banner),
                contentDescription = null,
                tint = if (warns) colors.ink else colors.inkMuted,
                modifier = Modifier
                    .padding(top = Space.xxs)
                    .size(IconSize.Inline),
            )
            Text(
                text = words,
                style = AmuxTheme.typography.detail,
                color = colors.ink,
                modifier = Modifier.weight(1f),
            )
        }
        val action = ChatWords.reviewBannerAction(banner)
        if (onAct != null && action != null) {
            AmuxActionButton(
                label = action,
                kind = ActionButtonKind.Outline,
                onClick = onAct,
                modifier = Modifier.testTag(ReviewTags.BANNER_ACTION),
            )
        }
    }
}

private fun bannerGlyph(banner: ReviewBanner): AmuxIcon = when (banner) {
    ReviewBanner.ChangedSinceYouStarted, ReviewBanner.ChangedSince -> AmuxIcon.RefreshCw
    is ReviewBanner.MovedDrafts -> AmuxIcon.ArrowDownToLine
    ReviewBanner.MergeUnderway -> AmuxIcon.TriangleAlert
    is ReviewBanner.SnapshotFailed -> AmuxIcon.CircleAlert
    ReviewBanner.Unreachable -> AmuxIcon.Offline
    ReviewBanner.NotARepository, ReviewBanner.RoundGone -> AmuxIcon.Info
}

/** A line saying the file's body is on its way, or why it has no lines. */
@Composable
internal fun ReviewNote(
    text: String,
    modifier: Modifier = Modifier,
    loading: Boolean = false,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = AmuxTheme.metrics.gutter, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        if (loading) AmuxStateMark(state = RowState.Working)
        Text(
            text = text,
            style = AmuxTheme.typography.caption,
            color = colors.inkFaint,
        )
    }
}
