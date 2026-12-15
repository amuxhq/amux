package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.appcore.FolderChoice
import sh.amux.words.FilesWords

/** The room a folder's mark takes, whether it is a repository's tile or a plain folder. */
private val MarkSize = 30.dp

/**
 * The page a new agent's folder is chosen on: the repositories kept on its
 * device and where agents started lately, its other folders to walk from
 * home, and one field that takes part of a name or a whole path.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun NewAgentFolderPage(
    state: NewAgentScreenState,
    onAction: (NewAgentAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val device = state.selectedHost?.name ?: stringResource(R.string.new_agent_host_fallback)
    val choices = state.choices
    val searching = state.folderWords.isNotBlank()
    val inside = choices?.inside
    val walking = !searching && inside != null
    val listState = rememberLazyListState()
    val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
    // Back goes up a folder while walking, and off the page from the folders
    // it opened with.
    val back = {
        onAction(if (walking) NewAgentAction.WalkTo(choices.above) else NewAgentAction.SetBrowsing(false))
    }
    val take = { folder: FolderChoice -> onAction(NewAgentAction.ChooseDirectory(folder.path, folder.inRepository)) }
    BackHandler(onBack = back)
    AmuxGround(modifier = modifier.fillMaxSize().testTag(NewAgentTags.FOLDERS)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                AmuxTopBar(
                    title = if (walking) FilesWords.folder(inside.name) else stringResource(R.string.new_agent_folder_label),
                    subtitle = device,
                    scrolled = scrolled,
                    onNavigate = back,
                    navigationModifier = Modifier.testTag(NewAgentTags.FOLDERS_BACK),
                )
            },
            bottomBar = {
                Column(modifier = Modifier.navigationBarsPadding().imePadding()) {
                    val taken = choices?.take
                    if (taken != null) {
                        AmuxActionButton(
                            label = FilesWords.use(FilesWords.folder(taken.name.joinToString("") { it.text })),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { take(taken) },
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .padding(top = Space.s)
                                .testTag(NewAgentTags.FOLDER_USE),
                        )
                    }
                    FinderField(
                        words = state.folderWords,
                        placeholder = stringResource(R.string.new_agent_folder_search),
                        onType = { onAction(NewAgentAction.SearchFolders(it)) },
                        focusOnOpen = false,
                        fieldTag = NewAgentTags.FOLDER_SEARCH,
                        closeTag = NewAgentTags.FOLDER_SEARCH_CLEAR,
                        onDone = taken?.let { folder -> { take(folder) } },
                        onClose = if (searching) ({ onAction(NewAgentAction.SearchFolders("")) }) else null,
                    )
                }
            },
        ) { innerPadding ->
            LazyColumn(
                state = listState,
                contentPadding = PaddingValues(bottom = Space.l),
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .testTag(NewAgentTags.FOLDER_ROWS),
            ) {
                val problem = choices?.problem
                val missing = choices?.missing
                when {
                    problem != null -> item {
                        FilesProblemNote(
                            problem, device, folder = true,
                            onTryAgain = { onAction(NewAgentAction.SearchFolders(state.folderWords)) },
                        )
                    }
                    missing != null -> item { FolderNote(FilesWords.noFolder(device, missing)) }
                    choices == null || choices.loading && choices.folders.isEmpty() && choices.recent.isEmpty() ->
                        item { FilesWaiting(stringResource(R.string.files_reading_folder)) }
                    searching || walking -> {
                        folders(choices.folders, state, onAction, opens = inside != null, onTake = take)
                        if (choices.folders.isEmpty()) {
                            item {
                                // A path typed in full, or a folder with none in
                                // it, can be taken as it is.
                                if (inside == null) FolderNote(FilesWords.NO_FOLDER_MATCHES)
                                else if (walking) FolderNote(stringResource(R.string.new_agent_folder_none_inside))
                            }
                        }
                    }
                    else -> {
                        if (choices.folders.isNotEmpty()) {
                            header("kept") { stringResource(R.string.new_agent_browse_section_repositories) }
                            folders(choices.folders, state, onAction, opens = false, onTake = take)
                        }
                        if (choices.recent.isNotEmpty()) {
                            header("recent") { stringResource(R.string.new_agent_browse_section_recent) }
                            folders(choices.recent, state, onAction, opens = false, onTake = take)
                        }
                        item(key = "browse") {
                            BrowseRow(
                                label = FilesWords.browse(device),
                                first = choices.folders.isEmpty() && choices.recent.isEmpty(),
                                onClick = { onAction(NewAgentAction.WalkTo("~")) },
                            )
                        }
                    }
                }
            }
        }
    }
}

internal fun LazyListScope.header(key: String, title: @Composable () -> String) =
    item(key = "header/$key") { AmuxSectionHeader(title = title(), modifier = Modifier.padding(top = Space.m)) }

private fun LazyListScope.folders(
    folders: List<FolderChoice>,
    state: NewAgentScreenState,
    onAction: (NewAgentAction) -> Unit,
    opens: Boolean,
    onTake: (FolderChoice) -> Unit,
) = items(folders, key = { it.path }) { folder ->
    FolderChoiceRow(
        folder = folder,
        chosen = folder.path == state.directory,
        kept = state.isPinned(folder.path),
        recent = state.recent.any { it.path == folder.path },
        onClick = { if (folder.takes) onTake(folder) else onAction(NewAgentAction.WalkTo(folder.path)) },
        onOpen = if (opens && folder.takes) ({ onAction(NewAgentAction.WalkTo(folder.path)) }) else null,
        onAction = onAction,
        // Below the folder being looked in, where a row is says nothing new.
        showsPlace = !opens,
    )
}

@Composable
internal fun FolderNote(words: String) = Text(
    text = words,
    style = AmuxTheme.typography.body,
    color = AmuxTheme.colors.inkMuted,
    modifier = Modifier
        .padding(horizontal = Space.margin, vertical = Space.l)
        .testTag(NewAgentTags.FOLDER_NOTE),
)

@Composable
internal fun BrowseRow(label: String, first: Boolean, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = if (first) Space.s else Space.l)
            .combinedClickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 56.dp)
            .padding(horizontal = Space.margin, vertical = Space.s)
            .testTag(NewAgentTags.FOLDER_BROWSE),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        FolderMark(null)
        Text(
            text = label,
            style = AmuxTheme.typography.body,
            color = AmuxTheme.colors.ink,
            modifier = Modifier.weight(1f),
        )
        AmuxDisclosureChevron()
    }
}

@Composable
private fun FolderMark(folder: FolderChoice?) = Box(Modifier.size(MarkSize), contentAlignment = Alignment.Center) {
    if (folder?.mark != null) {
        RepositoryTile(folder.mark, size = MarkSize)
    } else {
        Icon(
            icon = AmuxIcon.Folder,
            contentDescription = null,
            tint = AmuxTheme.colors.inkMuted,
            modifier = Modifier.size(IconSize.Row),
        )
    }
}

/**
 * A folder to start in, taken by a tap, or to look inside. Held, it opens
 * what else can be done with one that was used: kept among the device's
 * repositories or not, and off its recent folders.
 */
@Composable
internal fun FolderChoiceRow(
    folder: FolderChoice,
    chosen: Boolean,
    kept: Boolean,
    recent: Boolean,
    showsPlace: Boolean,
    onClick: () -> Unit,
    onOpen: (() -> Unit)?,
    onAction: (NewAgentAction) -> Unit,
) {
    val colors = AmuxTheme.colors
    val name = folder.name.joinToString("") { it.text }
    val largeText = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        FolderHold(
            path = folder.path,
            kept = kept,
            recent = recent,
            enabled = folder.takes,
            onClick = onClick,
            onAction = onAction,
            modifier = Modifier.weight(1f),
        ) { held ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .then(held)
                    .heightIn(min = if (showsPlace) 60.dp else 52.dp)
                    .padding(
                        start = Space.margin,
                        end = if (onOpen == null) Space.margin else Space.xs,
                        top = Space.s,
                        bottom = Space.s,
                    )
                    .semantics { selected = chosen }
                    .testTag(NewAgentTags.browseDirectory(name)),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.m),
            ) {
                FolderMark(folder)
                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                    Text(
                        text = colors.foundText(folder.name),
                        style = AmuxTheme.typography.body,
                        color = colors.ink,
                        maxLines = if (largeText) 3 else 1,
                        overflow = if (largeText) TextOverflow.Ellipsis else TextOverflow.MiddleEllipsis,
                    )
                    if (showsPlace) {
                        Text(
                            text = folder.shown,
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis,
                        )
                    }
                }
                if (chosen) AmuxCheckMark()
                if (!folder.takes) AmuxDisclosureChevron()
            }
        }
        if (onOpen != null) {
            val lookInside = stringResource(R.string.new_agent_folder_look_inside, name)
            Box(
                modifier = Modifier
                    .size(ThumbTarget.MinSize)
                    .clickable(role = Role.Button, onClick = onOpen)
                    .semantics { contentDescription = lookInside }
                    .testTag(NewAgentTags.folderOpen(name)),
                contentAlignment = Alignment.CenterEnd,
            ) {
                // In line with the marks of the folders that can only be looked inside.
                AmuxDisclosureChevron(modifier = Modifier.padding(end = Space.margin))
            }
        }
    }
}

/**
 * A folder that a tap takes and a long press says more about. [content]
 * puts the modifier it is given on what is pressed.
 */
@Composable
internal fun FolderHold(
    path: String,
    kept: Boolean,
    recent: Boolean,
    onClick: () -> Unit,
    onAction: (NewAgentAction) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable (Modifier) -> Unit,
) {
    val colors = AmuxTheme.colors
    var open by remember { mutableStateOf(false) }
    val keep = stringResource(if (kept) R.string.new_agent_browse_pin_remove else R.string.new_agent_browse_pin_add)
    val forget = stringResource(R.string.new_agent_recent_remove)
    val acts = buildList {
        add(Triple(keep, if (kept) AmuxIcon.PinOff else AmuxIcon.Pin, NewAgentAction.PinFolder(path, pinned = !kept)))
        if (recent && !kept) add(Triple(forget, AmuxIcon.X, NewAgentAction.RemoveFolder(path)))
    }
    Box(modifier = modifier) {
        content(
            if (!enabled) {
                Modifier.combinedClickable(role = Role.Button, onClick = onClick)
            } else {
                Modifier
                    .combinedClickable(
                        role = Role.Button,
                        onClick = onClick,
                        onLongClick = { open = true },
                        onLongClickLabel = stringResource(R.string.action_more),
                    )
                    .semantics {
                        customActions = acts.map { (label, _, act) ->
                            CustomAccessibilityAction(label) {
                                onAction(act)
                                true
                            }
                        }
                    }
            },
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = colors.raised) {
            for ((label, icon, act) in acts) {
                FilesMenuItem(
                    label,
                    icon,
                    if (act is NewAgentAction.PinFolder) NewAgentTags.FOLDER_KEEP else NewAgentTags.FOLDER_REMOVE,
                ) {
                    open = false
                    onAction(act)
                }
            }
        }
    }
}
