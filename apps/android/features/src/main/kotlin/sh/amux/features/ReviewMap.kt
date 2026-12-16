package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import sh.amux.design.AmuxColors
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uiformat.FoundRun
import sh.amux.appcore.ReviewFileHead
import sh.amux.appcore.ReviewFound
import sh.amux.appcore.ReviewFoundDefinition
import sh.amux.appcore.ReviewHeader
import sh.amux.appcore.ReviewOutlineEntry
import sh.amux.words.ChatWords
import sh.amux.words.FilesWords

/**
 * The change laid out whole: its files under the folders they are in, each
 * opening to the functions and types changed in it, and any of them a way to
 * its place in the review. The field at the foot searches files, functions
 * and changed lines together.
 */
@Composable
fun ReviewMapScreen(
    header: ReviewHeader,
    heads: List<ReviewFileHead>,
    /** The file being read, which the map opens on. */
    reading: String?,
    find: suspend (String) -> ReviewFound?,
    onGoTo: (path: String, key: String?) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    var words by rememberSaveable { mutableStateOf("") }
    var found by remember { mutableStateOf<ReviewFound?>(null) }
    LaunchedEffect(words) { found = if (words.isBlank()) null else find(words) }
    // Whose functions are listed: the file being read, until the person opens others.
    var open by remember { mutableStateOf(setOfNotNull(reading)) }
    val folders = remember(heads) { heads.groupBy { it.path.substringBeforeLast('/', "") }.toList() }
    val listState = rememberLazyListState(
        initialFirstVisibleItemIndex = remember {
            var at = 0
            for ((_, files) in folders) {
                val index = files.indexOfFirst { it.path == reading }
                // Its folder's name stays in sight over it.
                if (index >= 0) return@remember (at + index - 1).coerceAtLeast(0)
                at += files.size + 1
            }
            0
        },
    )
    val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(ReviewTags.MAP),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                AmuxTopBar(
                    title = ChatWords.REVIEW_MAP,
                    subtitle = ChatWords.reviewMap(header),
                    scrolled = scrolled,
                    onNavigate = onClose,
                    navigationModifier = Modifier.testTag(ReviewTags.BACK),
                )
            },
        ) { innerPadding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .navigationBarsPadding()
                    .imePadding(),
            ) {
                LazyColumn(
                    state = listState,
                    contentPadding = PaddingValues(bottom = Space.l),
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .testTag(ReviewTags.MAP_ROWS),
                ) {
                    val results = found
                    if (results != null) {
                        found(results, onGoTo)
                    } else {
                        for ((folder, files) in folders) {
                            item(key = "folder/$folder", contentType = "folder") { FolderName(folder) }
                            for (file in files) {
                                item(key = "file/${file.path}", contentType = "file") {
                                    MapFile(
                                        head = file,
                                        current = file.path == reading,
                                        open = file.path in open,
                                        onOpen = { open = if (file.path in open) open - file.path else open + file.path },
                                        onGoTo = { onGoTo(file.path, null) },
                                    )
                                }
                                if (file.path in open) {
                                    itemsIndexed(
                                        file.outline,
                                        key = { index, _ -> "outline/${file.path}/$index" },
                                        contentType = { _, _ -> "outline" },
                                    ) { _, entry -> MapDefinition(entry) { onGoTo(file.path, entry.target) } }
                                }
                            }
                        }
                    }
                }
                FinderField(
                    words = words,
                    placeholder = ChatWords.REVIEW_SEARCH,
                    onType = { words = it },
                    focusOnOpen = false,
                    fieldTag = ReviewTags.MAP_FIELD,
                    closeTag = ReviewTags.MAP_CLEAR,
                    onClose = if (words.isEmpty()) null else ({ words = "" }),
                )
            }
        }
    }
}

@Composable
private fun FolderName(folder: String) {
    if (folder.isEmpty()) {
        Spacer(Modifier.heightIn(min = Space.s))
        return
    }
    Text(
        text = folder,
        style = AmuxTheme.typography.detail,
        color = AmuxTheme.colors.inkMuted,
        maxLines = if (LocalDensity.current.fontScale >= LARGE_TEXT_SCALE) 3 else 1,
        overflow = TextOverflow.StartEllipsis,
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = Space.margin, end = Space.margin, top = Space.l, bottom = Space.xs),
    )
}

@Composable
private fun MapFile(
    head: ReviewFileHead,
    current: Boolean,
    open: Boolean,
    onOpen: () -> Unit,
    onGoTo: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val largeText = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    val spoken = listOfNotNull(
        head.path,
        ChatWords.counts(head.added.toInt(), head.removed.toInt()).ifEmpty { null },
        if (head.comments > 0u) ChatWords.comments(head.comments.toInt()) else null,
    ).joinToString(", ")
    val read = stringResource(R.string.review_read)
    val outline = stringResource(if (open) R.string.review_hide_outline else R.string.review_show_outline)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.s)
            .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
            .background(if (current) colors.sunken else Color.Transparent),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (head.outline.isEmpty()) {
            Spacer(Modifier.width(MapInset))
        } else {
            Box(
                modifier = Modifier
                    .size(ThumbTarget.MinSize)
                    .clickable(role = Role.Button, onClick = onOpen)
                    .semantics { contentDescription = outline }
                    .testTag(ReviewTags.mapOutline(head.path)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    if (open) AmuxIcon.ChevronDown else AmuxIcon.ChevronRight,
                    contentDescription = null,
                    tint = colors.inkFaint,
                    modifier = Modifier.size(IconSize.Inline),
                )
            }
        }
        Row(
            modifier = Modifier
                .weight(1f)
                .clickable(role = Role.Button, onClick = onGoTo)
                .semantics(mergeDescendants = true) {
                    contentDescription = spoken
                    selected = current
                    if (head.read) stateDescription = read
                }
                .heightIn(min = ThumbTarget.MinSize)
                .padding(end = Space.s, top = Space.xs, bottom = Space.xs)
                .testTag(ReviewTags.mapFile(head.path)),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Row(
                modifier = Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Text(
                    text = head.path.substringAfterLast('/'),
                    style = AmuxTheme.typography.body,
                    color = if (head.read || !head.inChange) colors.inkMuted else colors.ink,
                    maxLines = if (largeText) 3 else 1,
                    overflow = if (largeText) TextOverflow.Ellipsis else TextOverflow.MiddleEllipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (head.read) {
                    Icon(AmuxIcon.Check, contentDescription = null, tint = colors.inkMuted, modifier = Modifier.size(IconSize.Small))
                }
                if (head.comments > 0u) {
                    Icon(
                        AmuxIcon.MessageSquareText,
                        contentDescription = null,
                        tint = colors.accent,
                        modifier = Modifier.size(IconSize.Small),
                    )
                }
            }
            DiffDeltaCounts(added = head.added.toInt(), removed = head.removed.toInt(), style = AmuxTheme.typography.detail)
        }
    }
}

/** Where a file's name starts on the map, less the row's own inset. */
private val MapInset = ThumbTarget.MinSize

@Composable
private fun MapDefinition(entry: ReviewOutlineEntry, onGoTo: () -> Unit) {
    val colors = AmuxTheme.colors
    DefinitionRow(
        words = colors.definition(entry.word, listOf(FoundRun(entry.name, lit = false)), entry.gone),
        added = entry.added.toInt(),
        removed = entry.removed.toInt(),
        modifier = Modifier.testTag(ReviewTags.mapDefinition(entry.name)),
        onClick = onGoTo,
    )
}

/** "fn open", its word quiet beside its name; one the change deleted is struck through. */
private fun AmuxColors.definition(word: String, name: List<FoundRun>, gone: Boolean): AnnotatedString = buildAnnotatedString {
    if (word.isNotEmpty()) withStyle(SpanStyle(color = inkMuted)) { append("$word ") }
    withStyle(SpanStyle(textDecoration = if (gone) TextDecoration.LineThrough else null)) { append(foundText(name)) }
}

@Composable
private fun DefinitionRow(
    words: AnnotatedString,
    added: Int,
    removed: Int,
    modifier: Modifier = Modifier,
    place: String? = null,
    onClick: () -> Unit,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = ThumbTarget.MinSize)
            .padding(start = if (place == null) Space.s + MapInset else Space.margin, end = Space.margin, top = Space.xs, bottom = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = words,
                style = AmuxTheme.typography.detail,
                color = colors.ink,
                maxLines = if (LocalDensity.current.fontScale >= LARGE_TEXT_SCALE) 3 else 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (place != null) {
                Text(
                    text = place,
                    style = AmuxTheme.typography.caption,
                    color = colors.inkFaint,
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                )
            }
        }
        DiffDeltaCounts(added = added, removed = removed, style = AmuxTheme.typography.detail)
    }
}

private fun LazyListScope.found(found: ReviewFound, onGoTo: (String, String?) -> Unit) {
    if (found.files.isEmpty() && found.definitions.isEmpty() && found.lines.isEmpty()) {
        item(key = "nothing") {
            Text(
                text = ChatWords.REVIEW_NOTHING_FOUND,
                style = AmuxTheme.typography.body,
                color = AmuxTheme.colors.inkMuted,
                modifier = Modifier
                    .padding(horizontal = Space.margin, vertical = Space.l)
                    .testTag(ReviewTags.MAP_NOTHING),
            )
        }
        return
    }
    if (found.files.isNotEmpty()) {
        header(ChatWords.REVIEW_FOUND_FILES)
        items(found.files, key = { "found/${it.path}" }) { file ->
            DefinitionRow(
                words = AmuxTheme.colors.foundText(file.name),
                place = file.folder.joinToString("") { it.text },
                added = file.added.toInt(),
                removed = file.removed.toInt(),
                modifier = Modifier.testTag(ReviewTags.mapFile(file.path)),
                onClick = { onGoTo(file.path, null) },
            )
        }
    }
    if (found.definitions.isNotEmpty()) {
        header(ChatWords.REVIEW_FOUND_DEFINITIONS)
        items(found.definitions.size, key = { "definition/$it" }) { index ->
            FoundDefinition(found.definitions[index], onGoTo)
        }
    }
    if (found.lines.isNotEmpty()) {
        header(ChatWords.REVIEW_FOUND_LINES, count = FilesWords.count(found.count.toInt(), more = false))
        var last: String? = null
        found.lines.forEachIndexed { index, line ->
            if (line.path != last) {
                item(key = "in/${line.path}/$index") { FolderName(line.path) }
                last = line.path
            }
            item(key = "line/$index", contentType = "line") {
                val colors = AmuxTheme.colors
                FoundLineRow(
                    number = null,
                    runs = line.text,
                    modifier = Modifier.background(if (line.added) colors.addedTint else colors.removedTint),
                    onClick = { onGoTo(line.path, line.target) },
                )
            }
        }
    }
}

@Composable
private fun FoundDefinition(of: ReviewFoundDefinition, onGoTo: (String, String?) -> Unit) = DefinitionRow(
    words = AmuxTheme.colors.definition(of.word, of.name, of.gone),
    place = of.path,
    added = of.added.toInt(),
    removed = of.removed.toInt(),
    modifier = Modifier.testTag(ReviewTags.mapDefinition(of.name.joinToString("") { it.text })),
    onClick = { onGoTo(of.path, of.target) },
)
