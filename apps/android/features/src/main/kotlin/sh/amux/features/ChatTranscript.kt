package sh.amux.features

import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import sh.amux.wire.ByteKey

import sh.amux.design.IconSize
import sh.amux.design.AmuxShapes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.thumbTarget
import sh.amux.wire.BlobRef
import sh.amux.uiview.GroupState
import sh.amux.uiview.Lands
import sh.amux.uiview.Offline
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.Placement
import sh.amux.uiview.Reach
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.words.ChatWords
import androidx.compose.runtime.CompositionLocalProvider
import sh.amux.uistate.ExitCause
import sh.amux.uistate.PhaseView
import sh.amux.words.RailJoin

/** Per-key cell snapshot observed by a single item in the chat transcript. */
@Immutable
data class ChatRowCellUi(
    val id: String,
    val row: Row? = null,
    val revision: Int = 0,
    val attachmentRevision: Int = 0,
    val openedAgent: OpenedAgent? = null,
    val groupState: GroupState? = null,
)

/**
 * Composable shape key for [LazyColumn] slot recycling so scrolling reuses
 * matching subcompositions (`Prompt`, `Folded`, `Prose`, etc.) instead of
 * tearing down incompatible trees.
 */
enum class ChatRowContentType {
    GroupOpen,
    GroupClosed,
    Folded,
    FoldedKept,
    Under,
    Prompt,
    Prose,
    ProseClosing,
    Other,
}

internal fun chatRowContentType(row: Row?): ChatRowContentType? {
    row ?: return null
    val group = row.group
    if (group != null && row.id == group.first) {
        return if (group.open) ChatRowContentType.GroupOpen else ChatRowContentType.GroupClosed
    }
    return when (val placement = row.placement) {
        is Placement.Folded -> if (placement.kept) ChatRowContentType.FoldedKept else ChatRowContentType.Folded
        is Placement.Under -> ChatRowContentType.Under
        Placement.Kept -> ChatRowContentType.Other
        Placement.Own -> when (row.kind) {
            is RowKind.Prompt -> ChatRowContentType.Prompt
            is RowKind.Prose -> if (row.closing != null) ChatRowContentType.ProseClosing else ChatRowContentType.Prose
            else -> ChatRowContentType.Other
        }
    }
}

/**
 * Per-row data source read lazily by [ChatScreen]'s transcript `LazyColumn`.
 *
 * Implementations backed by a live `ChatModel` observe only that row's cell
 * state inside [observeCell] so updating one row recomposes only that cell.
 */
@Stable
interface ChatRowSource {
    @Composable
    fun observeCell(id: String): ChatRowCellUi

    /** Cached row for [id], used for `LazyColumn` `contentType` reuse. */
    fun peekRow(id: String): Row? = null

    /** The row drawn above [id], for inter-row spacing without observing it. */
    fun rowAbove(id: String): Row? = null

    /** The row drawn below [id], for whether the rail runs on. */
    fun rowBelow(id: String): Row?
    fun imageBytes(blob: BlobRef): ByteArray?

    /**
     * The revision of row [id] as it changes, read outside composition by
     * whatever follows it (the transcript keeping its newest row in view
     * while a reply streams in) so a token does not recompose the screen.
     */
    fun revisions(id: String): Flow<Int>
}

/**
 * In-memory [ChatRowSource] over a static list of feed rows (each drawn, in
 * order, placed as the shared feed places it), convenient for Robolectric UI
 * tests and headless storybook fixtures.
 */
class StaticChatRowSource(
    rows: List<Row>,
    private val openedAgents: Map<ByteKey, OpenedAgent> = emptyMap(),
    private val groupStates: Map<String, GroupState> = emptyMap(),
    private val images: Map<ByteKey, ByteArray> = emptyMap(),
) : ChatRowSource {
    private val ordered: List<Row> = rows
    private val byId: Map<String, Row> = rows.associateBy { it.id }
    private val indexById: Map<String, Int> = rows.mapIndexed { index, row -> row.id to index }.toMap()

    @Composable
    override fun observeCell(id: String): ChatRowCellUi {
        val row = byId[id]
        return ChatRowCellUi(
            id = id,
            row = row,
            openedAgent = row?.opens?.let { openedAgents[it] },
            groupState = row?.group?.let { groupStates[it.first] },
        )
    }

    override fun peekRow(id: String): Row? = byId[id]

    override fun rowAbove(id: String): Row? = indexById[id]?.let { ordered.getOrNull(it - 1) }

    override fun rowBelow(id: String): Row? = indexById[id]?.let { ordered.getOrNull(it + 1) }

    override fun imageBytes(blob: BlobRef): ByteArray? = images[blob.hash]

    override fun revisions(id: String): Flow<Int> = flowOf(0)
}

@Composable
internal fun ChatTranscriptList(
    state: ChatScreenState,
    rowSource: ChatRowSource,
    listState: LazyListState,
    callbacks: ChatRowCallbacks,
    onRetryPaging: () -> Unit,
    clearance: Dp = 0.dp,
) {
    val colors = AmuxTheme.colors
    val pagingMessage: String? = when (val paging = state.paging) {
        ChatPagingUi.Idle -> null
        ChatPagingUi.Fetching -> stringResource(R.string.chat_paging_loading)
        ChatPagingUi.Unreachable -> stringResource(R.string.chat_paging_unreachable, state.subject.host)
        is ChatPagingUi.Failed -> paging.reason
    }
    val canRetryPaging = state.paging is ChatPagingUi.Failed || state.paging is ChatPagingUi.Unreachable

    val emptyNotice: Pair<String, String>? = if (state.empty && state.frame?.caughtUp != true) {
        if (!state.subject.reachable && !state.subject.connecting) {
            val awayText = when (val reach = state.subject.reach) {
                is Reach.Offline -> when (reach.v1) {
                    Offline.REVOKED -> stringResource(R.string.chat_away_revoked, state.subject.host)
                    Offline.SIGNED_OUT -> stringResource(R.string.chat_away_signed_out, state.subject.host)
                    Offline.PLAIN -> stringResource(R.string.chat_away_plain, state.subject.host)
                }
                Reach.Away -> stringResource(R.string.chat_away_free, state.subject.host)
                is Reach.Online -> stringResource(R.string.chat_away_plain, state.subject.host)
            }
            ChatScreenTags.AWAY to awayText
        } else if (state.loadingHint) {
            ChatScreenTags.LOADING to stringResource(R.string.chat_loading_from_host, state.subject.host)
        } else {
            null
        }
    } else if (state.empty && state.frame?.underway.orEmpty().none { it.lands == Lands.FEED }) {
        // Read from its host and still empty: nothing has been said yet. A
        // message on its way to the feed, as a new agent's first one is
        // while its pictures upload, has been said, so the chat is not empty.
        ChatScreenTags.EMPTY to stringResource(R.string.chat_empty)
    } else {
        null
    }

    // The row the shared rule names carries the live mark: timed on the
    // step at work or the open thinking, untimed on the newest step between
    // steps. Any other activity, or why the agent failed, stands at the
    // feed's end.
    val activity = state.frame?.composer?.activity
    val live = state.live
    val ended = (state.frame?.phase as? PhaseView.Exited)?.cause
        ?.takeIf { activity == null && it is ExitCause.Failed }
        ?.let { ChatWords.exited(it) }

    LazyColumn(
        state = listState,
        modifier = Modifier
            .fillMaxSize()
            // The list ends above a control floating over its foot, so no
            // row is read through it: it keeps the rows on screen where
            // they are, since the list holds its place by its top.
            .padding(bottom = clearance)
            .testTag(ChatScreenTags.FEED),
        contentPadding = PaddingValues(
            horizontal = Space.margin,
            vertical = Space.m,
        ),
    ) {
        if (pagingMessage != null) {
            item(key = "chat-paging-notice") {
                TranscriptNoticeRow(
                    text = pagingMessage,
                    tag = ChatScreenTags.PAGING,
                    onRetry = if (canRetryPaging) onRetryPaging else null,
                )
            }
        }

        if (emptyNotice != null) {
            item(key = "chat-empty-notice") {
                TranscriptNoticeRow(
                    text = emptyNotice.second,
                    tag = emptyNotice.first,
                )
            }
        }

        itemsIndexed(
            items = state.keys,
            key = { _, id -> id },
            contentType = { _, id -> chatRowContentType(rowSource.peekRow(id)) },
        ) { index, rowId ->
            val carries = live?.takeIf { it.row == rowId }
            CompositionLocalProvider(LocalLiveStep provides activity?.takeIf { carries?.timed == true }) {
                ChatTranscriptRowItem(
                rowId = rowId,
                pulsing = carries?.timed == false,
                previousKey = state.keys.getOrNull(index - 1),
                nextKey = state.keys.getOrNull(index + 1),
                expanded = rowId in state.expanded,
                host = state.subject.host,
                openedAgents = state.openedAgents,
                groupStates = state.groupStates,
                    rowSource = rowSource,
                    callbacks = callbacks,
                )
            }
        }

        itemsIndexed(
            items = state.landingInFeed,
            key = { index, prompt -> "landing:$index:${prompt.inputId}" },
        ) { index, prompt ->
            val stateText = remember(prompt.underway, state.subject.host) {
                ChatWords.underway(prompt.underway, host = state.subject.host)
            }
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag(ChatScreenTags.landing(index)),
                horizontalAlignment = Alignment.End,
            ) {
                CompositionLocalProvider(LocalOpenFile provides callbacks.onOpenFile) {
                    PromptBubbleRow(
                        parts = prompt.text,
                        steered = false,
                        // A prompt still landing has no row to keep its
                        // pastes open; they show their start until it lands.
                        expanded = false,
                        onToggleExpand = null,
                        // A prompt still landing has no row to say its image's
                        // bytes arrived, so each new chat state lets the image
                        // look again; one already decoded comes from the cache.
                        imageBytes = remember(rowSource, state) { { blob: BlobRef -> rowSource.imageBytes(blob) } },
                        onOpenImage = callbacks.onOpenImage,
                        onOpenAttachment = callbacks.onOpenAttachment,
                        onOpenLink = callbacks.onOpenLink,
                        onCopyCode = callbacks.onCopyCode,
                    )
                }
                if (stateText != null) {
                    Text(
                        text = stateText,
                        style = AmuxTheme.typography.caption,
                        color = colors.inkFaint,
                        modifier = Modifier.padding(bottom = Space.s),
                    )
                }
            }
        }

        if ((activity != null && live == null) || ended != null) {
            item(key = "chat-feed-end", contentType = "feed-end") {
                FeedEndLine(
                    activity = activity?.takeIf { live == null },
                    ended = ended,
                    subagents = state.liveSubagents,
                )
            }
        }
    }
}

@Composable
private fun ChatTranscriptRowItem(
    rowId: String,
    pulsing: Boolean,
    previousKey: String?,
    nextKey: String?,
    expanded: Boolean,
    host: String,
    openedAgents: Map<ByteKey, OpenedAgent>,
    groupStates: Map<String, GroupState>,
    rowSource: ChatRowSource,
    callbacks: ChatRowCallbacks,
) {
    val cell = rowSource.observeCell(rowId)
    val row = cell.row ?: return

    val rowBelow = rowSource.rowBelow(row.id)
    val rail = remember(row, cell.revision, nextKey, rowBelow?.id, rowBelow?.kind, rowBelow?.run) {
        RailJoin.of(row, next = rowBelow)
    }
    // Under a message or a prompt, the gap that ends it answers no tap, so
    // a short row's target may reach up into it rather than push it apart.
    val above = if (previousKey != null) rowSource.rowAbove(row.id) else null
    val roomAbove = when (above?.kind) {
        is RowKind.Prose, is RowKind.Prompt -> RowGridMetrics.ProseBottom
        else -> 0.dp
    }
    val opened = cell.openedAgent ?: row.opens?.let { openedAgents[it] }
    val groupState = cell.groupState ?: row.group?.let { groupStates[it.first] }

    ChatRowView(
        row = row,
        expanded = expanded,
        rail = rail,
        host = host,
        openedAgents = openedAgents,
        opened = opened,
        groupState = groupState,
        pulsing = pulsing,
        roomAbove = roomAbove,
        // A new reader each time the cell's bytes land, so an image waiting
        // on them looks again; the bytes themselves are read outside
        // composition, by the image that draws them.
        imageBytes = remember(rowSource, cell.attachmentRevision) {
            { blob: BlobRef -> rowSource.imageBytes(blob) }
        },
        callbacks = callbacks,
    )
}

@Composable
private fun TranscriptNoticeRow(
    text: String,
    tag: String,
    onRetry: (() -> Unit)? = null,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = Space.l)
            .testTag(tag),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        Text(
            text = text,
            style = AmuxTheme.typography.detail,
            color = AmuxTheme.colors.inkMuted,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
        if (onRetry != null) {
            TextButton(
                onClick = onRetry,
                modifier = Modifier.testTag(ChatScreenTags.PAGING_RETRY),
            ) {
                Text(
                    text = stringResource(R.string.action_retry),
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = AmuxTheme.colors.ink,
                )
            }
        }
    }
}

@Composable
internal fun NewActivityPill(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val label = stringResource(R.string.chat_new_activity)
    AmuxChrome(
        modifier = modifier
            .thumbTarget()
            .clip(AmuxShapes.Pill)
            .clickable(role = Role.Button, onClick = onClick)
            .testTag(ChatScreenTags.NEW_ACTIVITY),
        shape = AmuxShapes.Pill,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
        ) {
            Icon(
                icon = AmuxIcon.ArrowDown,
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier.size(IconSize.Inline),
            )
            Text(
                text = label,
                style = AmuxTheme.typography.bodyEmphasis,
                color = colors.ink,
            )
        }
    }
}

private val JumpSize: Dp = 48.dp

/** The room under the list a control floating over its foot takes: the jump to the newest row, with a gap either side. */
internal val FloatingClearance: Dp = JumpSize + Space.s * 2

@Composable
internal fun JumpToNewestButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val label = stringResource(R.string.chat_go_to_newest)
    AmuxChrome(
        modifier = modifier
            .size(JumpSize)
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label }
            .testTag(ChatScreenTags.TO_NEWEST),
        shape = CircleShape,
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon(
                icon = AmuxIcon.ArrowDown,
                contentDescription = null,
                tint = colors.ink,
                modifier = Modifier.size(IconSize.Row),
            )
        }
    }
}
