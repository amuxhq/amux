package sh.amux.features

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.appcore.FilesFound
import sh.amux.appcore.FoundFile
import sh.amux.uiformat.FoundRun
import sh.amux.appcore.FoundText
import sh.amux.words.ChatWords
import sh.amux.words.FilesWords

/** What the search over an agent's or a device's files draws. */
@Immutable
data class FilesSearchState(
    val device: String,
    /** What is in the field. */
    val words: String,
    /** A repository's names and text are found in all of it; elsewhere the folder's rows are narrowed. */
    val repository: Boolean = true,
    val found: FilesFound? = null,
)

/** What the person does in the search. */
sealed interface FilesSearchAction {
    data object Close : FilesSearchAction
    data class Type(val words: String) : FilesSearchAction
    data class OpenFolder(val path: String) : FilesSearchAction
    data class OpenFile(val path: String, val line: UInt? = null) : FilesSearchAction

    /** Every line found in one file, rather than its first few. */
    data class ShowAll(val path: String) : FilesSearchAction
}

/**
 * A search of files by name and by what they hold. The field stands at the
 * foot over the keyboard, where the thumb that opened it is, and what is
 * found above it, the nearest name first. Before anything is typed it lists
 * what the agent changed and what was opened lately.
 */
@Composable
fun FilesSearchScreen(
    state: FilesSearchState,
    onAction: (FilesSearchAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val listState = rememberLazyListState()
    // A search typed on starts from its nearest again; one returned to stays where it was read.
    var listed by rememberSaveable { mutableStateOf(state.words) }
    LaunchedEffect(state.words) {
        if (state.words != listed) {
            listed = state.words
            listState.scrollToItem(0)
        }
    }
    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(FilesTags.SEARCH),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .navigationBarsPadding()
                .imePadding(),
        ) {
            LazyColumn(
                state = listState,
                contentPadding = PaddingValues(bottom = Space.l),
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .testTag(FilesTags.ROWS),
            ) {
                found(state, onAction)
            }
            FinderField(
                words = state.words,
                placeholder = FilesWords.search(state.repository),
                onType = { onAction(FilesSearchAction.Type(it)) },
                onClose = { onAction(FilesSearchAction.Close) },
            )
        }
    }
}

private fun LazyListScope.found(state: FilesSearchState, onAction: (FilesSearchAction) -> Unit) {
    val found = state.found ?: return
    val typed = found.words.isNotBlank()
    val problem = found.problem
    if (problem != null) {
        item(key = "problem") { FilesProblemNote(problem, state.device, folder = true) }
    }
    if (found.files.isNotEmpty()) {
        header(
            title = if (typed) FilesWords.FILES else FilesWords.CHANGED,
            count = FilesWords.count(found.filesTotal.toInt(), found.filesMore)
                .takeIf { typed && (found.filesMore || found.filesTotal.toInt() > found.files.size) },
        )
        items(found.files, key = { "name/${it.path}" }, contentType = { "name" }) { FoundNameRow(it, onAction) }
    }
    if (!typed && found.lately.isNotEmpty()) {
        header(title = FilesWords.LATELY)
        items(found.lately, key = { "lately/${it.path}" }, contentType = { "name" }) { FoundNameRow(it, onAction) }
    }
    if (found.text.isNotEmpty()) {
        header(title = FilesWords.IN_FILES, count = FilesWords.count(found.linesTotal.toInt(), found.linesMore))
        for (file in found.text) {
            item(key = "text/${file.path}", contentType = "file") { FoundFileHead(file) }
            items(file.lines, key = { "text/${file.path}:${it.line}" }, contentType = { "line" }) { line ->
                FoundLineRow(
                    number = line.line.toInt(),
                    runs = line.runs,
                    modifier = Modifier.testTag(FilesTags.foundLine(file.path, line.line.toInt())),
                    onClick = { onAction(FilesSearchAction.OpenFile(file.path, line.line)) },
                )
            }
            if (file.more > 0u) {
                item(key = "more/${file.path}", contentType = "more") {
                    MoreFoundRow(FilesWords.moreFound(file.more.toInt()), Modifier.testTag(FilesTags.foundMore(file.path))) {
                        onAction(FilesSearchAction.ShowAll(file.path))
                    }
                }
            }
        }
    }
    if (found.searching) {
        item(key = "searching") { FilesWaiting(stringResource(R.string.files_searching), Modifier.semantics { heading() }) }
    } else if (typed && problem == null && found.files.isEmpty() && found.text.isEmpty()) {
        item(key = "nothing") {
            Text(
                text = FilesWords.NOTHING,
                style = AmuxTheme.typography.body,
                color = AmuxTheme.colors.inkMuted,
                modifier = Modifier
                    .padding(horizontal = Space.margin, vertical = Space.l)
                    .semantics { heading() }
                    .testTag(FilesTags.NOTHING),
            )
        }
    }
}

/** A heading over what was found, with how many there are. */
internal fun LazyListScope.header(title: String, count: String? = null) {
    item(key = "header/$title", contentType = "header") {
        val colors = AmuxTheme.colors
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.margin)
                .padding(top = Space.l, bottom = Space.s)
                .semantics(mergeDescendants = true) { heading() },
        ) {
            Text(text = title, style = AmuxTheme.typography.detail, color = colors.inkMuted, modifier = Modifier.weight(1f))
            if (count != null) Text(text = count, style = AmuxTheme.typography.detail, color = colors.inkFaint)
        }
    }
}

@Composable
private fun FoundNameRow(file: FoundFile, onAction: (FilesSearchAction) -> Unit) {
    val colors = AmuxTheme.colors
    val largeText = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    Box {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button) {
                    onAction(if (file.folder) FilesSearchAction.OpenFolder(file.path) else FilesSearchAction.OpenFile(file.path))
                }
                .heightIn(min = ThumbTarget.MinSize)
                .padding(horizontal = Space.margin, vertical = Space.s)
                .testTag(FilesTags.found(file.path)),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            if (file.folder) {
                Icon(AmuxIcon.Folder, contentDescription = null, tint = colors.inkMuted, modifier = Modifier.size(IconSize.Row))
            }
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = colors.foundText(file.name),
                    style = AmuxTheme.typography.body,
                    color = colors.ink,
                    maxLines = if (largeText) 3 else 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (file.place.isNotEmpty()) {
                    Text(
                        text = colors.foundText(file.place),
                        style = AmuxTheme.typography.caption,
                        color = colors.inkFaint,
                        maxLines = if (largeText) 3 else 1,
                        overflow = if (largeText) TextOverflow.Ellipsis else TextOverflow.MiddleEllipsis,
                    )
                }
            }
            file.changed?.let {
                val spoken = ChatWords.counts(added = it.added.toInt(), removed = it.removed.toInt())
                DiffDeltaCounts(
                    added = it.added.toInt(),
                    removed = it.removed.toInt(),
                    style = AmuxTheme.typography.detail,
                    modifier = Modifier.semantics { contentDescription = spoken },
                )
            }
        }
        AmuxInsetHairline(modifier = Modifier.align(Alignment.BottomStart))
    }
}

/** The file the lines under it were found in, and how many. */
@Composable
private fun FoundFileHead(file: FoundText) {
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.margin)
            .padding(top = Space.m, bottom = Space.xs)
            .semantics(mergeDescendants = true) {},
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Row(
            modifier = Modifier.weight(1f),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text(
                text = file.name,
                style = AmuxTheme.typography.detail,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            Text(
                text = file.place,
                style = AmuxTheme.typography.caption,
                color = colors.inkFaint,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
        }
        Text(
            text = (file.lines.size + file.more.toInt()).toString(),
            style = AmuxTheme.typography.caption,
            color = colors.inkFaint,
        )
    }
}

/** One line of code found, under its number, as much of it as fits. */
@Composable
internal fun FoundLineRow(
    number: Int?,
    runs: List<FoundRun>,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val code = AmuxTheme.typography.mono
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = ThumbTarget.MinSize)
            .padding(horizontal = Space.margin, vertical = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        if (number != null) {
            Text(
                text = number.toString(),
                style = AmuxTheme.typography.monoSmall,
                color = colors.inkFaint,
                textAlign = TextAlign.End,
                maxLines = 1,
                softWrap = false,
                modifier = Modifier.width(Space.xxl * LocalDensity.current.fontScale),
            )
        }
        Text(
            text = colors.foundText(runs),
            style = code,
            color = colors.ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun MoreFoundRow(words: String, modifier: Modifier = Modifier, onClick: () -> Unit) = Text(
    text = words,
    style = AmuxTheme.typography.detail,
    color = AmuxTheme.colors.inkMuted,
    modifier = modifier
        .fillMaxWidth()
        .clickable(role = Role.Button, onClick = onClick)
        .heightIn(min = ThumbTarget.MinSize)
        .padding(start = Space.margin + Space.xxl + Space.m, end = Space.margin, top = Space.m, bottom = Space.m),
)

/** The search's field over the keyboard, with the way out beside it. */
@Composable
internal fun FinderField(
    words: String,
    placeholder: String,
    onType: (String) -> Unit,
    modifier: Modifier = Modifier,
    // With nothing typed the keyboard opens; a search returned to is read first.
    focusOnOpen: Boolean = words.isEmpty(),
    fieldTag: String = FilesTags.FIELD,
    closeTag: String = FilesTags.CLOSE,
    onDone: (() -> Unit)? = null,
    onClose: (() -> Unit)?,
) {
    val colors = AmuxTheme.colors
    val focus = remember { FocusRequester() }
    val keyboard = LocalFocusManager.current
    if (focusOnOpen) LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = Space.margin, vertical = Space.s),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        AmuxChrome(shape = AmuxShapes.Pill, modifier = Modifier.weight(1f)) {
            Row(
                modifier = Modifier
                    .heightIn(min = ThumbTarget.MinSize)
                    .padding(start = Space.l, end = Space.s),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
            ) {
                Icon(AmuxIcon.Search, contentDescription = null, tint = colors.inkMuted, modifier = Modifier.size(IconSize.Control))
                BasicTextField(
                    value = words,
                    onValueChange = onType,
                    singleLine = true,
                    textStyle = AmuxTheme.typography.body.copy(color = colors.ink),
                    cursorBrush = SolidColor(colors.accent),
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.None,
                        autoCorrectEnabled = false,
                        imeAction = ImeAction.Search,
                    ),
                    keyboardActions = KeyboardActions(onSearch = { onDone?.invoke() ?: keyboard.clearFocus() }),
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = ThumbTarget.MinSize)
                        .focusRequester(focus)
                        .semantics { contentDescription = placeholder }
                        .testTag(fieldTag),
                    decorationBox = { field ->
                        Box(contentAlignment = Alignment.CenterStart) {
                            if (words.isEmpty()) {
                                Text(
                                    text = placeholder,
                                    style = AmuxTheme.typography.body,
                                    color = colors.inkMuted,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            field()
                        }
                    },
                )
            }
        }
        if (onClose != null) {
            AmuxChrome(shape = AmuxShapes.Pill) {
                IconButton(onClick = onClose, modifier = Modifier.testTag(closeTag)) {
                    Icon(AmuxIcon.X, contentDescription = stringResource(R.string.action_close), tint = colors.ink)
                }
            }
        }
    }
}
