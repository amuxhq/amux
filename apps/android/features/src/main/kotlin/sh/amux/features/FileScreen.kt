package sh.amux.features

import sh.amux.uiformat.FoundPlace
import sh.amux.uiformat.FoundInFile
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxChrome
import androidx.compose.ui.text.SpanStyle
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.foundation.layout.imePadding
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uiformat.CodeScope
import sh.amux.appcore.FileBody
import sh.amux.uiformat.FileLink
import sh.amux.appcore.FileMarks
import sh.amux.appcore.FilePage
import sh.amux.appcore.FilesProblem
import sh.amux.uiformat.HighlightedCode
import sh.amux.uiformat.Markdown
import sh.amux.appcore.MarkedLines
import sh.amux.words.ChatWords
import sh.amux.words.FilesWords
import sh.amux.words.OpenableLink

/** Test tags of the page of a file. */
object FileTags {
    const val SCREEN: String = "file"
    const val BACK: String = "file.back"
    const val SUBTITLE: String = "file.subtitle"
    const val TRY_AGAIN: String = "file.tryAgain"
    const val NOTE: String = "file.note"
    const val TOGGLE: String = "file.toggle"
    const val PREVIEW: String = "file.toggle.preview"
    const val SOURCE: String = "file.toggle.source"
    const val REVIEW: String = "file.review"
    const val MORE: String = "file.more"
    const val REFRESH: String = "file.refresh"
    const val FIND: String = "file.find"
    const val FIND_FIELD: String = "file.find.field"
    const val FIND_CLOSE: String = "file.find.close"
    const val FIND_COUNT: String = "file.find.count"
    const val FIND_NEXT: String = "file.find.next"
    const val FIND_PREVIOUS: String = "file.find.previous"
    const val SHARE: String = "file.share"
    const val LINES: String = "file.lines"
    const val PAGE: String = "file.page"
    const val PICTURE: String = "file.picture"
    const val SAID: String = "file.said"
    const val PICKED: String = "file.picked"
    const val UNPICK: String = "file.unpick"
    const val ADD: String = "file.add"

    fun line(number: Int): String = "file.line.$number"
    fun number(number: Int): String = "file.number.$number"
}

/** What can be done with lines picked in a file. */
enum class FilePick {
    /** They are named in the next message to the agent. */
    Message,

    /** Their text is copied: there is no agent to write to. */
    Copy,
}

/** What the page of a file draws: the file as far as it has been read. */
@Immutable
data class FileScreenState(
    /** What was opened, which the page goes by until the file is read. */
    val link: FileLink,
    /** The device it is on. */
    val device: String,
    val page: FilePage? = null,
    /** Where it differs from what the agent started on. */
    val marks: FileMarks? = null,
    /** Why the last read failed; with a [page], the page is the one read before it. */
    val problem: FilesProblem? = null,
    /** Why the whole file could not be fetched to be shared. */
    val unshared: FilesProblem? = null,
    val pick: FilePick = FilePick.Message,
    /** The lines of [link] stand out: they were asked for, not only where reading goes on. */
    val marksLink: Boolean = true,
    /** The file's text can be searched. */
    val canFind: Boolean = false,
    /** The search of the file's text, while one is open. */
    val find: FileFindUi? = null,
)

/** A search of a file's text: the words, and where they are once that is known. */
@Immutable
data class FileFindUi(val words: String, val found: FoundInFile?)

/** What the person does on the page of a file. */
sealed interface FileAction {
    data object Back : FileAction

    /** Reads the file off its device once more, after a failure or to see it as it is now. */
    data object Refresh : FileAction
    data class OpenFolder(val path: String) : FileAction

    /** The whole file, however little of it is drawn. */
    data class Share(val page: FilePage) : FileAction

    /** The agent's change to this file, at [line]. */
    data class Review(val page: FilePage, val line: Int?) : FileAction
    data class AddToMessage(val page: FilePage, val lines: IntRange) : FileAction
    data class Copy(val text: String) : FileAction
    data class OpenLink(val link: OpenableLink) : FileAction

    /** A file this one links to, its path read from this one's folder. */
    data class OpenFile(val link: FileLink) : FileAction

    /** Opens a search of the file's text, types in it, or closes it. */
    data object Find : FileAction
    data class FindTyped(val words: String) : FileAction
    data object FindClose : FileAction
}

/** Lines kept above the one a page opens on, so it is read in its place. */
private const val LINES_ABOVE = 6

private val PickedSaver = listSaver<IntRange?, Int>(
    save = { it?.let { lines -> listOf(lines.first, lines.last) } ?: emptyList() },
    restore = { if (it.isEmpty()) null else it[0]..it[1] },
)

/**
 * A file as it was when it was read off its device: its name, the folders to
 * it, and what it holds.
 *
 * Code is numbered and coloured, its long lines wrapped, and opens on the
 * lines that were asked for. Pressing a line's number picks it and pressing
 * another stretches that to it, for the next message to name them; the text
 * itself is selected as text is. Lines the agent changed have a bar by them.
 * Prose is drawn as a reply is, or as its source. Only the rows on screen are
 * laid out, whichever way the file is drawn.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FileScreen(
    state: FileScreenState,
    onAction: (FileAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val page = state.page
    // Prose opens drawn, even from a link to a line: the line is marked in
    // its source.
    var source by rememberSaveable { mutableStateOf(false) }
    var picked by rememberSaveable(stateSaver = PickedSaver) { mutableStateOf<IntRange?>(null) }
    val text = when (val body = page?.body) {
        is FileBody.Text -> body.text
        is FileBody.Prose -> body.markdown.source
        is FileBody.Image, FileBody.Other, null -> ""
    }
    val lines = remember(text) { FileLines(text) }
    val prose = page?.body as? FileBody.Prose
    val rowsBefore = if (prose != null) 1 else 0
    // Where the reader is in the source and on the page, each kept while the
    // other is shown.
    val pageState = rememberLazyListState()
    val linesState = if (page == null) {
        rememberLazyListState()
    } else {
        rememberLazyListState(
            initialFirstVisibleItemIndex = page.line
                ?.let { (lines.rowOf(it.toInt()) + rowsBefore - LINES_ABOVE).coerceAtLeast(0) } ?: 0,
        )
    }
    // A search is of the source, so prose shows its source while one is open.
    val find = state.find
    val drawsLines = text.isNotEmpty() && (prose == null || source || find != null)
    val places = find?.found?.places.orEmpty()
    var at by remember(find?.found) { mutableIntStateOf(0) }
    val current = places.getOrNull(at)
    val hits = remember(find?.found) { places.groupBy { it.line.toInt() } }
    // Each match stepped to is brought into view, with lines above it.
    LaunchedEffect(current) {
        val place = current ?: return@LaunchedEffect
        linesState.scrollToItem((lines.rowOf(place.line.toInt()) + rowsBefore - LINES_ABOVE).coerceAtLeast(0))
    }
    BackHandler(enabled = find != null) { onAction(FileAction.FindClose) }
    val top by remember(lines, linesState, rowsBefore) {
        derivedStateOf {
            val row = linesState.firstVisibleItemIndex - rowsBefore
            if (row in 0 until lines.rowCount) lines.line(row) else null
        }
    }
    val scrolled by remember(linesState, pageState, drawsLines) {
        derivedStateOf { (if (drawsLines) linesState else pageState).canScrollBackward }
    }

    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(FileTags.SCREEN),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = AmuxTheme.colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                FileTopBar(
                    state = state,
                    scrolled = scrolled,
                    reading = { if (drawsLines) top else null },
                    reviewLine = { picked?.first ?: if (drawsLines) top else null },
                    onAction = onAction,
                )
            },
        ) { innerPadding ->
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding),
            ) {
                // The indicator goes as the finger lifts; the file changes
                // under the reader once it has been read again.
                PullToRefreshBox(
                    isRefreshing = false,
                    onRefresh = { onAction(FileAction.Refresh) },
                    modifier = Modifier.fillMaxSize(),
                ) {
                    if (page == null) {
                        FileNotRead(state = state, onAction = onAction)
                    } else {
                        val toggle: (LazyListScope.() -> Unit)? = if (prose != null && text.isNotEmpty()) {
                            { item(key = "toggle") { ProseToggle(source = source, onShowSource = { source = it }) } }
                        } else {
                            null
                        }
                        Column(modifier = Modifier.fillMaxSize()) {
                            FileNotes(state = state, page = page)
                            when (val body = page.body) {
                                is FileBody.Image -> FilePicture(page = page, bytes = body.bytes, modifier = Modifier.weight(1f))
                                FileBody.Other -> FileWithoutPreview(page = page)
                                is FileBody.Text, is FileBody.Prose -> when {
                                    text.isEmpty() -> FileSaid(words = stringResource(R.string.file_empty))
                                    drawsLines -> FileSource(
                                        state = state,
                                        page = page,
                                        text = text,
                                        lines = lines,
                                        listState = linesState,
                                        before = toggle,
                                        picked = picked,
                                        onPick = { picked = it },
                                        hits = hits,
                                        current = current,
                                        modifier = Modifier.weight(1f),
                                    )
                                    else -> FileProse(
                                        markdown = (body as FileBody.Prose).markdown,
                                        listState = pageState,
                                        before = toggle,
                                        onAction = onAction,
                                        modifier = Modifier.weight(1f),
                                    )
                                }
                            }
                        }
                    }
                }
                if (page != null && find != null) {
                    FileFindBar(
                        find = find,
                        at = at,
                        onStep = { by -> if (places.isNotEmpty()) at = Math.floorMod(at + by, places.size) },
                        onAction = onAction,
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .imePadding()
                            .padding(bottom = navigationBarHeight()),
                    )
                }
                val bar = picked
                if (page != null && drawsLines && bar != null && find == null) {
                    CodePickBar(
                        words = FilesWords.lines(bar),
                        action = if (state.pick == FilePick.Message) FilesWords.ADD_TO_MESSAGE else FilesWords.COPY,
                        onClear = { picked = null },
                        onAct = {
                            onAction(
                                if (state.pick == FilePick.Message) {
                                    FileAction.AddToMessage(page, bar)
                                } else {
                                    FileAction.Copy(lines.text(bar))
                                },
                            )
                            picked = null
                        },
                        clearLabel = stringResource(R.string.action_clear),
                        clearTag = FileTags.UNPICK,
                        actTag = FileTags.ADD,
                        wordsTag = FileTags.PICKED,
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .padding(horizontal = Space.margin)
                            .padding(bottom = Space.s + navigationBarHeight()),
                    )
                }
            }
        }
    }
}

/** The innermost part of the code [line] is in: `fn open`. */
internal fun List<CodeScope>.at(line: Int): String? =
    lastOrNull { it.line.toInt() <= line }?.labels?.lastOrNull()

@Composable
private fun FileTopBar(
    state: FileScreenState,
    scrolled: Boolean,
    reading: () -> Int?,
    reviewLine: () -> Int?,
    onAction: (FileAction) -> Unit,
) {
    val colors = AmuxTheme.colors
    val page = state.page
    val changed = state.marks?.changed
    var moreOpen by remember { mutableStateOf(false) }
    val review = { page?.let { onAction(FileAction.Review(it, reviewLine())) } ?: Unit }
    AmuxTopBar(
        title = page?.name ?: state.link.path.substringAfterLast('/').substringAfterLast('\\'),
        scrolled = scrolled,
        onNavigate = { onAction(FileAction.Back) },
        navigationModifier = Modifier.testTag(FileTags.BACK),
        subtitleContent = {
            val scope = reading()?.let { line -> page?.scopes?.at(line) }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
                modifier = Modifier
                    .semantics(mergeDescendants = true) {}
                    .testTag(FileTags.SUBTITLE),
            ) {
                if (changed != null) {
                    DiffDeltaCounts(
                        added = changed.added.toInt(),
                        removed = changed.removed.toInt(),
                        style = AmuxTheme.typography.caption,
                    )
                }
                Text(
                    text = scope ?: state.device,
                    style = AmuxTheme.typography.caption,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        },
        below = page?.let { { FileCrumbs(crumbs = it.crumbs, onOpen = { path -> onAction(FileAction.OpenFolder(path)) }) } },
    ) {
        if (page == null) return@AmuxTopBar
        if (changed != null) {
            IconButton(onClick = review, modifier = Modifier.testTag(FileTags.REVIEW)) {
                Icon(AmuxIcon.Review, contentDescription = FilesWords.SHOW_IN_REVIEW, tint = colors.ink)
            }
        }
        Box {
            IconButton(onClick = { moreOpen = true }, modifier = Modifier.testTag(FileTags.MORE)) {
                Icon(AmuxIcon.EllipsisVertical, contentDescription = stringResource(R.string.action_more), tint = colors.ink)
            }
            DropdownMenu(
                expanded = moreOpen,
                onDismissRequest = { moreOpen = false },
                containerColor = colors.raised,
            ) {
                FilesMenuItem(stringResource(R.string.file_share), AmuxIcon.Share, FileTags.SHARE) {
                    moreOpen = false
                    onAction(FileAction.Share(page))
                }
                FilesMenuItem(FilesWords.REFRESH, AmuxIcon.RefreshCw, FileTags.REFRESH) {
                    moreOpen = false
                    onAction(FileAction.Refresh)
                }
                if (state.canFind) {
                    FilesMenuItem(FilesWords.FIND, AmuxIcon.Search, FileTags.FIND) {
                        moreOpen = false
                        onAction(FileAction.Find)
                    }
                }
            }
        }
    }
}

/** Before there is anything of the file to show: it is being read, or why it was not. */
@Composable
private fun FileNotRead(state: FileScreenState, onAction: (FileAction) -> Unit) {
    // Scrolls, so that it can be pulled to be read again.
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState()),
    ) {
        val problem = state.problem
        if (problem == null) {
            FilesWaiting(stringResource(R.string.file_reading))
        } else {
            FilesProblemNote(problem, state.device, folder = false, onTryAgain = { onAction(FileAction.Refresh) })
        }
    }
}

/** What the reader should know of the page under it: how it compares with the file, where it is not the whole of it. */
@Composable
private fun FileNotes(state: FileScreenState, page: FilePage) {
    val colors = AmuxTheme.colors
    val notes = listOfNotNull(
        state.problem?.let {
            stringResource(R.string.file_not_read_again, FilesWords.problem(it, device = state.device, folder = false))
        },
        state.unshared?.let {
            stringResource(R.string.file_not_shared, FilesWords.problem(it, device = state.device, folder = false))
        },
        if (page.cut && page.body !is FileBody.Other) {
            stringResource(R.string.file_cut, ChatWords.bytes(page.size.toLong()))
        } else {
            null
        },
    )
    if (notes.isEmpty()) return
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.sunken)
            .padding(horizontal = Space.margin, vertical = Space.s)
            .testTag(FileTags.NOTE),
    ) {
        notes.forEach { Text(text = it, style = AmuxTheme.typography.detail, color = colors.inkMuted) }
    }
}

@Composable
private fun ProseToggle(source: Boolean, onShowSource: (Boolean) -> Unit) {
    val preview = stringResource(R.string.file_preview)
    val written = stringResource(R.string.file_source)
    AmuxSegmentedChoice(
        options = listOf(false, true),
        selected = source,
        label = { if (it) written else preview },
        onSelect = onShowSource,
        tag = { if (it) FileTags.SOURCE else FileTags.PREVIEW },
        modifier = Modifier
            .padding(horizontal = Space.margin)
            .testTag(FileTags.TOGGLE),
    )
}

/** Keeps the last row clear of what floats over the foot of the page. */
@Composable
private fun bodyPadding(floating: Boolean = false): PaddingValues =
    PaddingValues(bottom = (if (floating) FinderRoom + Space.s else Space.l) + navigationBarHeight())

@Composable
private fun FileProse(
    markdown: Markdown,
    listState: LazyListState,
    before: (LazyListScope.() -> Unit)?,
    onAction: (FileAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val currentAction by rememberUpdatedState(onAction)
    val openFile: (FileLink) -> Unit = remember { { link -> currentAction(FileAction.OpenFile(link)) } }
    val openLink: (OpenableLink) -> Unit = remember { { link -> currentAction(FileAction.OpenLink(link)) } }
    val density = LocalDensity.current
    val size = LocalCodeSize.current.sp
    CompositionLocalProvider(LocalOpenFile provides openFile) {
        LazyColumn(
            state = listState,
            contentPadding = bodyPadding(),
            verticalArrangement = Arrangement.spacedBy(Space.m),
            modifier = modifier
                .fillMaxWidth()
                .codePinch(listState)
                .testTag(FileTags.PAGE),
        ) {
            before?.invoke(this)
            // A block to a row, as a long document is far more than a reply.
            items(markdown.blocks) { block ->
                // All of its text goes by the size code is drawn at.
                CompositionLocalProvider(
                    LocalDensity provides Density(density.density, density.fontScale * size / CodeSize.DEFAULT),
                ) {
                    Box(modifier = Modifier.padding(horizontal = Space.margin)) {
                        MarkdownView(
                            markdown = remember(block) { Markdown(source = "", blocks = listOf(block)) },
                            onOpenLink = openLink,
                        )
                    }
                }
            }
        }
    }
}

/** What the agent did at one line: it added it, or removed lines before it. */
internal enum class LineMark { Added, RemovedBefore }

/** How [line] differs from what the agent started on. [marks] are in the order of the file. */
internal fun lineMark(marks: List<MarkedLines>, line: Int): LineMark? {
    val at = marks.binarySearch { mark ->
        val start = mark.start.toInt()
        when {
            line < start -> 1
            line >= start + mark.count.toInt().coerceAtLeast(1) -> -1
            else -> 0
        }
    }
    val mark = marks.getOrNull(at) ?: return null
    return if (mark.count == 0u) LineMark.RemovedBefore else LineMark.Added
}

@Composable
private fun FileSource(
    state: FileScreenState,
    page: FilePage,
    text: String,
    lines: FileLines,
    listState: LazyListState,
    before: (LazyListScope.() -> Unit)?,
    picked: IntRange?,
    onPick: (IntRange?) -> Unit,
    hits: Map<Int, List<FoundPlace>>,
    current: FoundPlace?,
    modifier: Modifier = Modifier,
) {
    val styles = rememberCodeStyles(digits = lines.lineCount.toString().length)
    val colours = rememberHighlighted(CodeHighlighting.Request.File(path = page.path, text = text))
    val marks = state.marks?.lines.orEmpty()
    // The lines asked for stand out until the person picks their own.
    val lit = picked ?: page.line?.takeIf { state.marksLink }?.let { first -> first.toInt()..(page.lastLine ?: first).toInt() }
    val currentPicked by rememberUpdatedState(picked)
    val pick: (Int) -> Unit = remember(onPick) { { line -> onPick(stretched(currentPicked, line)) } }
    SelectionContainer(modifier = modifier) {
        LazyColumn(
            state = listState,
            contentPadding = bodyPadding(floating = picked != null),
            modifier = Modifier
                .fillMaxSize()
                .codePinch(listState)
                .testTag(FileTags.LINES),
        ) {
            before?.invoke(this)
            items(count = lines.rowCount) { row ->
                val line = lines.line(row)
                FileLineRow(
                    lines = lines,
                    row = row,
                    colours = colours,
                    styles = styles,
                    lit = lit?.contains(line) == true,
                    mark = lineMark(marks, line),
                    onPick = pick,
                    hits = hits[line],
                    current = current?.takeIf { it.line.toInt() == line },
                )
            }
        }
    }
}

/**
 * What pressing [line]'s number leaves picked: the line, or from what was
 * picked before to it. Pressing the only one picked lets it go.
 */
internal fun stretched(picked: IntRange?, line: Int): IntRange? = when {
    picked == null -> line..line
    picked == line..line -> null
    line < picked.first -> line..picked.last
    else -> picked.first..line
}

/** A row of the file's source: its line's number, and its words wrapped beside it. */
@Composable
private fun FileLineRow(
    lines: FileLines,
    row: Int,
    colours: HighlightedCode?,
    styles: CodeStyles,
    lit: Boolean,
    mark: LineMark?,
    onPick: (Int) -> Unit,
    hits: List<FoundPlace>?,
    current: FoundPlace?,
) {
    val colors = AmuxTheme.colors
    val number = lines.line(row)
    val numbered = lines.startsLine(row)
    val words = remember(lines, row) { lines.words(row) }
    val drawn = remember(lines, row, colours, colors) {
        // The colours are by whole lines, so a line over several rows is drawn plain.
        val runs = (if (lines.isWhole(row)) colours else null).runsAt(number - 1, words)
        val spaced = runs.map { it.copy(text = it.text.replace("\t", TAB)) }
        if (spaced.isEmpty()) AnnotatedString(" ") else colors.codeText(spaced)
    }.let { plain ->
        // Matches are marked where the row holds its whole line, which their
        // places are counted along; a tab drawn wider moves what follows it.
        if (hits.isNullOrEmpty() || !lines.isWhole(row)) return@let plain
        AnnotatedString.Builder(plain).apply {
            for (hit in hits) {
                val start = drawnAt(words, hit.start.toInt()).coerceAtMost(plain.length)
                val end = drawnAt(words, hit.end.toInt()).coerceAtMost(plain.length)
                val tint = colors.accent.copy(alpha = if (hit == current) FOUND_HERE else FOUND)
                if (start < end) addStyle(SpanStyle(background = tint), start, end)
            }
        }.toAnnotatedString()
    }
    val spoken = if (numbered) stringResource(R.string.file_line_spoken, number, words) else words
    val pickLabel = stringResource(R.string.file_pick_line)
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .drawBehind {
                if (lit) {
                    drawRect(colors.accent.copy(alpha = LIT))
                    edgeBar(colors.accent, width = 3.dp.toPx())
                }
                if (mark != null) mark(mark, if (mark == LineMark.Added) colors.added else colors.removed, styles.start)
                if (numbered) with(styles) { number(number.toString(), if (lit) colors.ink else colors.inkFaint) }
            }
            .semantics(mergeDescendants = true) {
                contentDescription = spoken
                selected = lit
                if (numbered) onClick(pickLabel) { onPick(number); true }
            }
            .then(if (numbered) Modifier.testTag(FileTags.line(number)) else Modifier),
    ) {
        // Copied words are the file's own: the numbers are drawn, not text.
        BasicText(
            text = drawn,
            style = styles.text(leadOf(words)),
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = styles.start, end = Space.m),
        )
        // Beside the text, so that holding the text selects it.
        Box(modifier = Modifier.matchParentSize(), contentAlignment = Alignment.CenterStart) {
            Box(
                modifier = Modifier
                    .width(maxOf(styles.start, ThumbTarget.MinSize))
                    .fillMaxHeight()
                    .testTag(FileTags.number(number))
                    // Told to a screen reader on the line itself.
                    .pointerInput(number, onPick) { detectTapGestures { onPick(number) } },
            )
        }
    }
}

/** How strongly picked lines are tinted. */
internal const val LIT = 0.14f

/** How strongly the words a search found are tinted, and the one stepped to. */
private const val FOUND = 0.22f
private const val FOUND_HERE = 0.5f

/** Where a place in [words] falls in its drawn text, where each tab is [TAB]. */
private fun drawnAt(words: String, at: Int): Int {
    var tabs = 0
    for (i in 0 until minOf(at, words.length)) if (words[i] == '\t') tabs += 1
    return at + tabs * (TAB.length - 1)
}

/** The search of a file's text over its foot: how many it found, the way between them, and its field. */
@Composable
private fun FileFindBar(
    find: FileFindUi,
    at: Int,
    onStep: (Int) -> Unit,
    onAction: (FileAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val found = find.found
    Column(modifier = modifier.fillMaxWidth()) {
        if (found != null && find.words.isNotEmpty()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.margin),
                horizontalArrangement = Arrangement.End,
            ) {
                AmuxChrome(shape = AmuxShapes.Pill) {
                    Row(modifier = Modifier.padding(start = Space.l), verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            text = if (found.count == 0u) FilesWords.NOTHING else FilesWords.match(at + 1, found.count.toInt()),
                            style = AmuxTheme.typography.caption,
                            color = colors.inkMuted,
                            modifier = Modifier.testTag(FileTags.FIND_COUNT),
                        )
                        val steps = found.places.size > 1
                        IconButton(onClick = { onStep(-1) }, enabled = steps, modifier = Modifier.testTag(FileTags.FIND_PREVIOUS)) {
                            Icon(AmuxIcon.ChevronUp, contentDescription = FilesWords.PREVIOUS_MATCH, tint = colors.ink)
                        }
                        IconButton(onClick = { onStep(1) }, enabled = steps, modifier = Modifier.testTag(FileTags.FIND_NEXT)) {
                            Icon(AmuxIcon.ChevronDown, contentDescription = FilesWords.NEXT_MATCH, tint = colors.ink)
                        }
                    }
                }
            }
        }
        FinderField(
            words = find.words,
            placeholder = FilesWords.FIND_IN_FILE,
            onType = { onAction(FileAction.FindTyped(it)) },
            fieldTag = FileTags.FIND_FIELD,
            closeTag = FileTags.FIND_CLOSE,
            onDone = { onStep(1) },
            onClose = { onAction(FileAction.FindClose) },
        )
    }
}

/** A bar by a line the agent wrote, or a notch where lines it removed were. */
private fun DrawScope.mark(mark: LineMark, color: Color, start: Dp) {
    val width = 3.dp.toPx()
    val x = start.toPx() - width - Space.xs.toPx()
    when (mark) {
        LineMark.Added -> edgeBar(color, width = width, x = x)
        LineMark.RemovedBefore -> {
            val left = if (layoutDirection == LayoutDirection.Rtl) size.width - x - width else x
            val height = 6.dp.toPx()
            drawRect(color, topLeft = Offset(left, -height / 2), size = Size(width, height))
        }
    }
}

@Composable
private fun FilePicture(page: FilePage, bytes: ByteArray, modifier: Modifier = Modifier) {
    when (val picture = rememberDecodedImage(bytes = bytes, maxPx = rememberScreenMaxPx())) {
        DecodedImage.Pending -> Box(modifier = modifier.fillMaxWidth())
        DecodedImage.Unreadable -> FileWithoutPreview(page = page, modifier = modifier)
        is DecodedImage.Ready -> Box(
            modifier = modifier
                .fillMaxWidth()
                .padding(start = Space.l, end = Space.l, top = Space.l, bottom = Space.l + navigationBarHeight()),
            contentAlignment = Alignment.Center,
        ) {
            Image(
                bitmap = picture.bitmap,
                contentDescription = page.name,
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .fillMaxSize()
                    .testTag(FileTags.PICTURE),
            )
        }
    }
}

@Composable
private fun FileWithoutPreview(page: FilePage, modifier: Modifier = Modifier) {
    FileSaid(
        words = stringResource(R.string.file_no_preview, ChatWords.bytes(page.size.toLong())),
        modifier = modifier,
    )
}

/** The page's own words, where the file has none to draw. */
@Composable
private fun FileSaid(words: String, modifier: Modifier = Modifier) {
    Box(modifier = modifier.fillMaxWidth()) {
        Text(
            text = words,
            style = AmuxTheme.typography.body,
            color = AmuxTheme.colors.inkMuted,
            modifier = Modifier
                .padding(start = Space.margin, end = Space.margin, top = Space.l)
                .testTag(FileTags.SAID),
        )
    }
}
