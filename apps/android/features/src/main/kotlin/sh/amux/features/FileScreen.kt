package sh.amux.features

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Article
import androidx.compose.material.icons.outlined.Code
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uiview.FileBody
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.HighlightedCode
import sh.amux.uiview.Markdown
import sh.amux.uiview.RowState
import sh.amux.uiview.linkInFile
import sh.amux.words.ChatWords
import sh.amux.words.OpenableLink

/** Test tags of the page of a file an agent named. */
object FileTags {
    const val SCREEN: String = "file"
    const val BACK: String = "file.back"
    const val PATH: String = "file.path"
    const val READING: String = "file.reading"
    const val FAILED: String = "file.failed"
    const val TRY_AGAIN: String = "file.tryAgain"
    const val NOTE: String = "file.note"
    const val TOGGLE: String = "file.toggle"
    const val MORE: String = "file.more"
    const val READ_AGAIN: String = "file.readAgain"
    const val SHARE: String = "file.share"
    const val LINES: String = "file.lines"
    const val PAGE: String = "file.page"
    const val PICTURE: String = "file.picture"
    const val SAID: String = "file.said"

    fun line(number: Int): String = "file.line.$number"
}

/** What the page of a file draws: the file as far as it has been read. */
@Immutable
data class FileScreenState(
    /** What the agent named, which the page goes by until the file is read. */
    val link: FileLink,
    val page: FilePage? = null,
    val reading: Boolean = false,
    /** Why the last read failed; with a [page], the page is the one read before it. */
    val failure: String? = null,
)

/** What the person does on the page of a file. */
sealed interface FileAction {
    data object Back : FileAction

    /** Reads the file off the agent's computer once more, after a failure or to see it as it is now. */
    data object ReadAgain : FileAction
    data class Share(val page: FilePage) : FileAction
    data class OpenLink(val link: OpenableLink) : FileAction

    /** A file this one links to, its path read from this one's folder. */
    data class OpenFile(val link: FileLink) : FileAction
}

/** Lines of the file kept above the one the agent named, so it is read in its place. */
private const val LINES_ABOVE = 3

/**
 * The longest text whose colours are asked for. They cross the bridge as
 * several numbers for every word, so those of a file of megabytes would take
 * many times the file in memory; past this it is data more than code.
 */
private const val COLOURED_CHARS = 1_000_000

/**
 * A file an agent named, as it was when it was read off the agent's
 * computer: its name and whole path over what it holds.
 *
 * Code is numbered and coloured, its long lines wrapped, and opens on the
 * lines the agent named, which are tinted. Prose is drawn as a reply is, or
 * as its source, which it opens as when a line was named, a line of prose
 * being one of its source. Only the rows on screen are laid out, whichever
 * way the file is drawn.
 */
@Composable
fun FileScreen(
    state: FileScreenState,
    onAction: (FileAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val page = state.page
    // What the person chose; until they do, the page decides.
    var sourceChosen by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val source = sourceChosen ?: (page?.line != null)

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
                    source = source,
                    onShowSource = { sourceChosen = it },
                    onAction = onAction,
                )
            },
        ) { innerPadding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding),
            ) {
                if (page == null) {
                    FileNotRead(state = state, onAction = onAction)
                } else {
                    FileNotes(state = state, page = page)
                    FileBodyView(
                        page = page,
                        source = source,
                        onAction = onAction,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun FileTopBar(
    state: FileScreenState,
    source: Boolean,
    onShowSource: (Boolean) -> Unit,
    onAction: (FileAction) -> Unit,
) {
    val colors = AmuxTheme.colors
    val page = state.page
    val path = page?.path ?: state.link.path
    var moreOpen by remember { mutableStateOf(false) }
    AmuxTopBar(
        title = page?.name ?: path.substringAfterLast('/').substringAfterLast('\\'),
        onNavigate = { onAction(FileAction.Back) },
        navigationModifier = Modifier.testTag(FileTags.BACK),
        // The whole path, however many lines it takes: which of two files of
        // one name this is can be anywhere in it.
        subtitleContent = {
            Text(
                text = path,
                style = AmuxTheme.typography.caption,
                color = colors.inkMuted,
                modifier = Modifier.testTag(FileTags.PATH),
            )
        },
    ) {
        if (page == null) return@AmuxTopBar
        if (page.body is FileBody.Prose) {
            IconButton(
                onClick = { onShowSource(!source) },
                modifier = Modifier.testTag(FileTags.TOGGLE),
            ) {
                Icon(
                    imageVector = if (source) Icons.AutoMirrored.Outlined.Article else Icons.Outlined.Code,
                    contentDescription = stringResource(if (source) R.string.file_show_page else R.string.file_show_source),
                    tint = colors.ink,
                )
            }
        }
        Box {
            IconButton(
                onClick = { moreOpen = true },
                modifier = Modifier.testTag(FileTags.MORE),
            ) {
                Icon(
                    imageVector = Icons.Outlined.MoreVert,
                    contentDescription = stringResource(R.string.action_more),
                    tint = colors.ink,
                )
            }
            DropdownMenu(
                expanded = moreOpen,
                onDismissRequest = { moreOpen = false },
                containerColor = colors.raised,
            ) {
                FileMenuItem(
                    label = stringResource(R.string.file_read_again),
                    icon = Icons.Outlined.Refresh,
                    tag = FileTags.READ_AGAIN,
                ) {
                    moreOpen = false
                    onAction(FileAction.ReadAgain)
                }
                // The phone holds nothing of a file it cannot draw, and of
                // one that was cut only what it shows.
                if (page.body !is FileBody.Other) {
                    FileMenuItem(
                        label = stringResource(if (page.cut) R.string.file_share_start else R.string.file_share),
                        icon = Icons.Outlined.Share,
                        tag = FileTags.SHARE,
                    ) {
                        moreOpen = false
                        onAction(FileAction.Share(page))
                    }
                }
            }
        }
    }
}

@Composable
private fun FileMenuItem(label: String, icon: ImageVector, tag: String, onClick: () -> Unit) {
    val colors = AmuxTheme.colors
    DropdownMenuItem(
        text = { Text(text = label, color = colors.ink) },
        leadingIcon = { Icon(imageVector = icon, contentDescription = null, tint = colors.inkMuted) },
        onClick = onClick,
        modifier = Modifier.testTag(tag),
    )
}

/** Before there is anything of the file to show: it is being read, or why it was not. */
@Composable
private fun FileNotRead(state: FileScreenState, onAction: (FileAction) -> Unit) {
    val colors = AmuxTheme.colors
    val failure = state.failure
    if (failure == null) {
        Row(
            modifier = Modifier
                .padding(start = Space.margin, end = Space.margin, top = Space.l)
                .semantics(mergeDescendants = true) {}
                .testTag(FileTags.READING),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
        ) {
            AmuxStateMark(state = RowState.Working)
            Text(
                text = stringResource(R.string.file_reading),
                style = AmuxTheme.typography.bodyEmphasis,
                color = colors.ink,
            )
        }
        return
    }
    Column(
        modifier = Modifier.padding(start = Space.margin, end = Space.margin, top = Space.l),
        verticalArrangement = Arrangement.spacedBy(Space.l),
    ) {
        Text(
            text = failure,
            style = AmuxTheme.typography.body,
            color = colors.removed,
            modifier = Modifier.testTag(FileTags.FAILED),
        )
        AmuxActionButton(
            label = stringResource(R.string.file_try_again),
            kind = ActionButtonKind.Outline,
            onClick = { onAction(FileAction.ReadAgain) },
            modifier = Modifier.testTag(FileTags.TRY_AGAIN),
        )
    }
}

/** What the reader should know of the page under it: how it compares with the file, where it is not the whole of it. */
@Composable
private fun FileNotes(state: FileScreenState, page: FilePage) {
    val colors = AmuxTheme.colors
    val failure = state.failure
    val again = when {
        state.reading -> stringResource(R.string.file_reading_again) to colors.inkMuted
        failure != null -> stringResource(R.string.file_not_read_again, failure) to colors.removed
        else -> null
    }
    val cut = if (page.cut && page.body !is FileBody.Other) {
        stringResource(R.string.file_cut, ChatWords.bytes(page.size.toLong())) to colors.inkMuted
    } else {
        null
    }
    val notes = listOfNotNull(again, cut)
    if (notes.isEmpty()) return
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.sunken)
            .padding(horizontal = Space.margin, vertical = Space.s)
            .testTag(FileTags.NOTE),
    ) {
        notes.forEach { (words, ink) ->
            Text(text = words, style = AmuxTheme.typography.detail, color = ink)
        }
    }
}

@Composable
private fun FileBodyView(
    page: FilePage,
    source: Boolean,
    onAction: (FileAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    // Where the reader is in the source and on the page, each kept while the
    // other is shown, and both while a file this one links to is.
    val text = when (val body = page.body) {
        is FileBody.Text -> body.text
        is FileBody.Prose -> body.markdown.source
        is FileBody.Image, FileBody.Other -> ""
    }
    val lines = remember(text) { FileLines(text) }
    val linesState = rememberLazyListState(
        initialFirstVisibleItemIndex = page.line?.let { (lines.rowOf(it.toInt()) - LINES_ABOVE).coerceAtLeast(0) } ?: 0,
    )
    val pageState = rememberLazyListState()

    when (val body = page.body) {
        is FileBody.Image -> FilePicture(page = page, bytes = body.bytes, modifier = modifier)
        FileBody.Other -> FileWithoutPreview(page = page, modifier = modifier)
        is FileBody.Text, is FileBody.Prose -> when {
            text.isEmpty() -> FileSaid(words = stringResource(R.string.file_empty), modifier = modifier)
            body is FileBody.Prose && !source -> FileProse(
                path = page.path,
                markdown = body.markdown,
                listState = pageState,
                onAction = onAction,
                modifier = modifier,
            )
            else -> FileSource(
                page = page,
                text = text,
                lines = lines,
                listState = linesState,
                modifier = modifier,
            )
        }
    }
}

/** Keeps the last row clear of the system's navigation bar, which the page draws under. */
@Composable
private fun bodyPadding(horizontal: Dp, top: Dp): PaddingValues = PaddingValues(
    start = horizontal,
    end = horizontal,
    top = top,
    bottom = Space.l + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding(),
)

@Composable
private fun FileProse(
    path: String,
    markdown: Markdown,
    listState: LazyListState,
    onAction: (FileAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val currentAction by rememberUpdatedState(onAction)
    val openFile: (FileLink) -> Unit = remember(path) {
        { link -> currentAction(FileAction.OpenFile(linkInFile(path = path, link = link))) }
    }
    val openLink: (OpenableLink) -> Unit = remember { { link -> currentAction(FileAction.OpenLink(link)) } }
    CompositionLocalProvider(LocalOpenFile provides openFile) {
        LazyColumn(
            state = listState,
            contentPadding = bodyPadding(horizontal = Space.margin, top = Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.m),
            modifier = modifier
                .fillMaxWidth()
                .testTag(FileTags.PAGE),
        ) {
            // A block to a row, as a long document is far more than a reply.
            items(markdown.blocks) { block ->
                MarkdownView(
                    markdown = remember(block) { Markdown(source = "", blocks = listOf(block)) },
                    onOpenLink = openLink,
                )
            }
        }
    }
}

@Composable
private fun FileSource(
    page: FilePage,
    text: String,
    lines: FileLines,
    listState: LazyListState,
    modifier: Modifier = Modifier,
) {
    val style = AmuxTheme.typography.monoSmall
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val numberWidth = remember(lines.lineCount, style, density) {
        with(density) { measurer.measure(lines.lineCount.toString(), style = style).size.width.toDp() }
    }
    val colours = if (text.length <= COLOURED_CHARS) {
        rememberHighlighted(CodeHighlighting.Request.File(path = page.path, text = text))
    } else {
        null
    }
    val named = page.line?.let { first -> first.toInt()..(page.lastLine ?: first).toInt() }
    SelectionContainer(modifier = modifier) {
        LazyColumn(
            state = listState,
            contentPadding = bodyPadding(horizontal = 0.dp, top = Space.xs),
            modifier = Modifier
                .fillMaxSize()
                .testTag(FileTags.LINES),
        ) {
            items(count = lines.rowCount) { row ->
                FileLineRow(
                    lines = lines,
                    row = row,
                    colours = colours,
                    named = named?.contains(lines.line(row)) == true,
                    numberWidth = numberWidth,
                )
            }
        }
    }
}

/** A row of the file's source: its line's number, and its words wrapped beside it. */
@Composable
private fun FileLineRow(
    lines: FileLines,
    row: Int,
    colours: HighlightedCode?,
    named: Boolean,
    numberWidth: Dp,
) {
    val colors = AmuxTheme.colors
    val style = AmuxTheme.typography.monoSmall
    val number = lines.line(row)
    val numbered = lines.startsLine(row)
    val words = remember(lines, row) { lines.words(row) }
    val drawn = remember(lines, row, colours, colors) {
        // The colours are by whole lines, so a line over several rows is drawn plain.
        val runs = (if (lines.isWhole(row)) colours else null).runsAt(number - 1, words)
        // The platform draws a tab barely wider than a letter.
        val spaced = runs.map { it.copy(text = it.text.replace("\t", "    ")) }
        if (spaced.isEmpty()) AnnotatedString(" ") else colors.codeText(spaced)
    }
    val spoken = if (numbered) stringResource(R.string.file_line_spoken, number, words) else words
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(if (named) colors.accent.copy(alpha = 0.18f) else Color.Transparent)
            .semantics(mergeDescendants = true) { contentDescription = spoken }
            .padding(start = Space.s, end = Space.m, top = 1.dp, bottom = 1.dp)
            .then(if (numbered) Modifier.testTag(FileTags.line(number)) else Modifier),
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        // Copied words are the file's own, without its numbers.
        DisableSelection {
            Text(
                text = if (numbered) number.toString() else "",
                style = style,
                color = if (named) colors.ink else colors.inkFaint,
                maxLines = 1,
                softWrap = false,
                textAlign = TextAlign.End,
                modifier = Modifier.width(numberWidth),
            )
        }
        Text(text = drawn, style = style, color = colors.ink, modifier = Modifier.weight(1f))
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
                .padding(bodyPadding(horizontal = Space.l, top = Space.l)),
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
