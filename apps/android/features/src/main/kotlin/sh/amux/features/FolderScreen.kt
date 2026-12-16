package sh.amux.features

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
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
import sh.amux.appcore.FilesProblem
import sh.amux.appcore.FolderPage
import sh.amux.appcore.FolderRow
import sh.amux.appcore.FolderRowOf
import sh.amux.words.ChatWords
import sh.amux.words.FilesWords

/** What the page of a folder draws. */
@Immutable
data class FolderScreenState(
    /** The device it is on. */
    val device: String,
    /** Null until the device has said where the folder is. */
    val page: FolderPage? = null,
    /** The branch an agent's repository is on, said at its top. */
    val branch: String? = null,
    /** Why the device could not say where the folder is. */
    val problem: FilesProblem? = null,
    /** A new agent can start in its folders: it was opened from a device rather than an agent. */
    val startsAgents: Boolean = false,
)

/** What the person does on the page of a folder. */
sealed interface FolderAction {
    data object Back : FolderAction
    data object Search : FolderAction
    data object Refresh : FolderAction
    data class OpenFolder(val path: String) : FolderAction
    data class OpenFile(val path: String) : FolderAction
    data class NewAgentHere(val path: String) : FolderAction
}

/** Room a list leaves for the pill floating over its end. */
internal val FinderRoom = ThumbTarget.MinSize + Space.xl

/**
 * One folder of an agent's files or of a device: a row for each thing in it,
 * in the order its device's person would find them in, the path to it above
 * and the way to search it at the foot.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderScreen(
    state: FolderScreenState,
    onAction: (FolderAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val page = state.page
    val listState = rememberLazyListState()
    val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
    var moreOpen by remember { mutableStateOf(false) }
    val top = page != null && page.crumbs.size < 2
    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(FilesTags.FOLDER),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                AmuxTopBar(
                    title = page?.let { FilesWords.folder(it.name) } ?: FilesWords.FILES,
                    subtitle = listOfNotNull(state.branch.takeIf { top && page?.repository == true }, state.device)
                        .joinToString(" · "),
                    scrolled = scrolled,
                    onNavigate = { onAction(FolderAction.Back) },
                    navigationModifier = Modifier.testTag(FilesTags.BACK),
                    below = page?.let { { FileCrumbs(crumbs = it.crumbs, onOpen = { path -> onAction(FolderAction.OpenFolder(path)) }) } },
                ) {
                    Box {
                        IconButton(onClick = { moreOpen = true }, modifier = Modifier.testTag(FilesTags.MORE)) {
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
                            if (state.startsAgents && page != null) {
                                FilesMenuItem(FilesWords.NEW_AGENT_HERE, AmuxIcon.NewAgent, FilesTags.NEW_AGENT) {
                                    moreOpen = false
                                    onAction(FolderAction.NewAgentHere(page.path))
                                }
                            }
                            FilesMenuItem(FilesWords.REFRESH, AmuxIcon.RefreshCw, FilesTags.REFRESH) {
                                moreOpen = false
                                onAction(FolderAction.Refresh)
                            }
                        }
                    }
                }
            },
        ) { innerPadding ->
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding),
            ) {
                // The indicator goes as the finger lifts: the rows themselves
                // move once the device has answered.
                PullToRefreshBox(
                    isRefreshing = false,
                    onRefresh = { onAction(FolderAction.Refresh) },
                    modifier = Modifier.fillMaxSize(),
                ) {
                    LazyColumn(
                        state = listState,
                        contentPadding = PaddingValues(bottom = FinderRoom + navigationBarHeight()),
                        modifier = Modifier
                            .fillMaxSize()
                            .testTag(FilesTags.ROWS),
                    ) {
                        if (page == null) {
                            item {
                                val problem = state.problem
                                if (problem == null) {
                                    FilesWaiting(stringResource(R.string.files_reading_folder))
                                } else {
                                    FilesProblemNote(problem, state.device, folder = true, onTryAgain = { onAction(FolderAction.Refresh) })
                                }
                            }
                        } else {
                            items(page.rows, key = { "${it.of::class.simpleName}/${it.path}" }, contentType = { it.of::class }) { row ->
                                FolderRowView(row = row, state = state, onAction = onAction)
                            }
                        }
                    }
                }
                if (page != null) {
                    FinderPill(
                        words = FilesWords.search(page.repository),
                        onClick = { onAction(FolderAction.Search) },
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .padding(horizontal = Space.margin)
                            .padding(bottom = Space.s + navigationBarHeight())
                            .testTag(FilesTags.FINDER),
                    )
                }
            }
        }
    }
}

/** The system's navigation bar, which a page's list runs under. */
@Composable
internal fun navigationBarHeight() = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()

@Composable
private fun FolderRowView(row: FolderRow, state: FolderScreenState, onAction: (FolderAction) -> Unit) {
    when (val of = row.of) {
        is FolderRowOf.File -> EntryRow(row, state, folder = false) { onAction(FolderAction.OpenFile(row.path)) }
        is FolderRowOf.Folder -> EntryRow(row, state, folder = true, onNewAgent = { onAction(FolderAction.NewAgentHere(row.path)) }) {
            onAction(FolderAction.OpenFolder(row.path))
        }
        FolderRowOf.Other -> EntryRow(row, state, folder = false, onOpen = null)
        FolderRowOf.Loading -> FilesWaiting(stringResource(R.string.files_reading_folder))
        FolderRowOf.Empty -> RowNote(FilesWords.EMPTY, Modifier.testTag(FilesTags.EMPTY))
        FolderRowOf.Cut -> RowNote(FilesWords.CUT)
        is FolderRowOf.Problem -> FilesProblemNote(
            of.problem, state.device, folder = true, onTryAgain = { onAction(FolderAction.Refresh) },
        )
    }
}

@Composable
private fun RowNote(words: String, modifier: Modifier = Modifier) = Text(
    text = words,
    style = AmuxTheme.typography.body,
    color = AmuxTheme.colors.inkMuted,
    modifier = modifier.padding(horizontal = Space.margin, vertical = Space.l),
)

/** Where a row's name starts, which the rule under it starts at too. */
private val NameInset = Space.margin + IconSize.Row + Space.m

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun EntryRow(
    row: FolderRow,
    state: FolderScreenState,
    folder: Boolean,
    onNewAgent: (() -> Unit)? = null,
    onOpen: (() -> Unit)?,
) {
    val colors = AmuxTheme.colors
    val ink = if (row.ignored) colors.inkFaint else colors.ink
    val startsAgents = onNewAgent.takeIf { state.startsAgents }
    val changed = row.changed
    val changedInside = stringResource(R.string.files_changed_inside)
    val largeText = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    var menuOpen by remember { mutableStateOf(false) }
    Box {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .combinedClickable(
                    enabled = onOpen != null,
                    role = Role.Button,
                    onLongClickLabel = FilesWords.NEW_AGENT_HERE.takeIf { startsAgents != null },
                    onLongClick = if (startsAgents != null) ({ menuOpen = true }) else null,
                    onClick = { onOpen?.invoke() },
                )
                .heightIn(min = 48.dp)
                .padding(horizontal = Space.margin, vertical = Space.s)
                .testTag(FilesTags.row(row.name)),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Icon(
                icon = if (row.repository) AmuxIcon.FolderGit2 else fileIcon(row.name, folder),
                contentDescription = null,
                tint = if (row.ignored) colors.inkFaint else colors.inkMuted,
                modifier = Modifier.size(IconSize.Row),
            )
            Text(
                text = row.name,
                style = AmuxTheme.typography.body,
                color = ink,
                // A long name's end tells it apart as often as its start does.
                maxLines = if (largeText) 3 else 1,
                overflow = if (largeText) TextOverflow.Ellipsis else TextOverflow.MiddleEllipsis,
                modifier = Modifier.weight(1f),
            )
            if (changed != null) {
                val spoken = ChatWords.counts(added = changed.added.toInt(), removed = changed.removed.toInt())
                DiffDeltaCounts(
                    added = changed.added.toInt(),
                    removed = changed.removed.toInt(),
                    style = AmuxTheme.typography.detail,
                    modifier = Modifier.semantics { contentDescription = spoken },
                )
            }
            if (row.changedInside) {
                Canvas(Modifier.size(5.dp).semantics { contentDescription = changedInside }) { drawCircle(colors.inkMuted) }
            }
            if (folder) AmuxDisclosureChevron()
        }
        AmuxInsetHairline(leadingInset = NameInset, modifier = Modifier.align(Alignment.BottomStart))
        if (startsAgents != null) {
            DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }, containerColor = colors.raised) {
                FilesMenuItem(FilesWords.NEW_AGENT_HERE, AmuxIcon.NewAgent, FilesTags.NEW_AGENT) {
                    menuOpen = false
                    startsAgents()
                }
            }
        }
    }
}
