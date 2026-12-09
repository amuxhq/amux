package sh.amux.features

import sh.amux.wire.ByteKey

import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.graphics.Color
import sh.amux.design.ThumbTarget
import androidx.compose.foundation.layout.heightIn
import sh.amux.design.IconSize
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.CallMade
import androidx.compose.material.icons.automirrored.outlined.CallReceived
import androidx.compose.material.icons.automirrored.outlined.HelpOutline
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Block
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.ReportProblem
import androidx.compose.material.icons.outlined.ExpandLess
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.FrontHand
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.SwapHoriz
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.VerifiedUser
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.HorizontalAlignmentLine
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import kotlin.math.max
import kotlin.math.min
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxColors
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxPanel
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uistate.AgentKey
import sh.amux.uiview.AttachmentView
import sh.amux.wire.BlobRef
import sh.amux.uiview.CallPhase
import sh.amux.uiview.DecisionView
import sh.amux.wire.EnvelopeKind
import sh.amux.uiview.FileLink
import sh.amux.uiview.FileRow
import sh.amux.uiview.GroupState
import sh.amux.uiview.NoticeSeverity
import sh.amux.uiview.OpenedAgent
import sh.amux.uiview.Placement
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.uiview.Markdown
import sh.amux.uiview.ProsePart
import sh.amux.wire.SendState
import sh.amux.uiview.AgentStanding
import sh.amux.words.words
import sh.amux.words.ChatWords
import sh.amux.words.OpenableLink
import sh.amux.words.RailJoin
import sh.amux.words.subagentGroupParts

/**
 * Local test tags for [ChatRowView] and its sub-components.
 */
object ChatRowTags {
    fun row(id: String): String = "chat.row.$id"
    fun kind(kind: String): String = "chat.row.kind.$kind"

    const val RUN_HEADER: String = "chat.row.run"
    const val LIVE: String = "chat.live"
    const val DISCLOSURE: String = "chat.row.disclosure"
    const val SUBAGENT_GROUP: String = "chat.row.subagent-group"
    const val SUBAGENT_OPEN_AGENT: String = "chat.row.subagent.open"
    const val SUBAGENT_TOGGLE_ANSWER: String = "chat.row.subagent.expand"
    const val CHILD_OPEN_AGENT: String = "chat.row.child.open"
    const val OPEN_FILE: String = "chat.row.file"
    const val FILE_CHANGE_ITEM: String = "chat.row.file-change.item"
    const val IMAGE_THUMBNAIL: String = "chat.row.image.thumbnail"
    const val ATTACHMENT_CHIP: String = "chat.attachment"
    const val PASTE: String = "chat.row.paste"
    const val PASTE_TOGGLE: String = "chat.row.paste.toggle"
    const val COMMAND_OUTPUT_TRIMMED: String = "chat.row.command.trimmed"
    const val COMMAND_EARLIER_LINES: String = "chat.row.command.earlier"
    const val TURN_LINE: String = "chat.row.turn-line"
    const val EARLIER_WORK: String = "chat.row.earlier-work"
    const val TURN_NOTE: String = "chat.row.turn-detail"
    const val COMPACTION: String = "chat.row.compaction"
    const val BOUNDARY: String = "chat.row.boundary"
    const val ERROR: String = "chat.row.error"
    const val UNRECOGNIZED: String = "chat.row.unrecognized"
}

/**
 * Callbacks emitted by [ChatRowView] without coupling rows to runtime or navigation.
 */
@Immutable
data class ChatRowCallbacks(
    val onToggleExpand: (rowId: String) -> Unit = {},
    val onToggleRun: (rowId: String) -> Unit = {},
    val onToggleGroup: (rowId: String) -> Unit = {},
    val onToggleTurn: (turn: Long) -> Unit = {},
    val onOpenAgent: (AgentKey) -> Unit = {},
    val onOpenImage: (hash: ByteKey, label: String) -> Unit = { _, _ -> },
    val onOpenAttachment: (AttachmentView) -> Unit = {},
    val onOpenLink: (OpenableLink) -> Unit = {},
    /** Opens a file the agent named, or one a step read or changed; null where files do not open. */
    val onOpenFile: ((FileLink) -> Unit)? = null,
    val onCopyCode: (String) -> Unit = {},
    /** Quotes selected words into the composer; null where it takes none. */
    val onReply: ((String) -> Unit)? = null,
)

internal object RowGridMetrics {
    val GlyphCell: Dp = 20.dp
    val GlyphGap: Dp = 10.dp
    val NestedIndent: Dp = GlyphCell + GlyphGap
    /** The gap under a step that the next step joins by the rail, as iOS spaces a run. */
    val InRunBottom: Dp = 10.dp

    /** The gap under the last step of a run. */
    val AfterRunBottom: Dp = 14.dp

    /** The rail's clearance from the glyph above it and the glyph below it. */
    val RailGap: Dp = 2.dp
    val ProseBottom: Dp = 12.dp
    const val THUMBNAIL_SIZE_LIMIT: Long = 16L * 1024L * 1024L
}

/**
 * Renders one row of the chat's feed according to the shared chat
 * vocabulary, placed in its run as [Row.placement] says, with the words a
 * finished turn closes with under it when [Row.closing] carries them.
 *
 * A [pulsing] row is the newest step while the agent is between steps: the
 * working dot breathes on its last line in place of the glyph, with no time
 * counting, where the next step will come.
 */
@Composable
fun ChatRowView(
    row: Row,
    modifier: Modifier = Modifier,
    expanded: Boolean = false,
    pulsing: Boolean = false,
    rail: RailJoin = RailJoin.NONE,
    host: String = "",
    openedAgents: Map<ByteKey, OpenedAgent> = emptyMap(),
    opened: OpenedAgent? = row.opens?.let { openedAgents[it] },
    groupState: GroupState? = null,
    imageBytes: (BlobRef) -> ByteArray? = { null },
    callbacks: ChatRowCallbacks = ChatRowCallbacks(),
    roomAbove: Dp = 0.dp,
) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .testTag(ChatRowTags.row(row.id)),
    ) {
        CompositionLocalProvider(
            LocalRoomAbove provides roomAbove,
            LocalOpenFile provides callbacks.onOpenFile,
            LocalPulsingStep provides pulsing,
        ) {
            PlacedRow(
                row = row,
                expanded = expanded,
                rail = rail,
                host = host,
                opened = opened,
                groupState = groupState,
                imageBytes = imageBytes,
                callbacks = callbacks,
            )
        }
        row.closing?.let { TurnNote(it) }
    }
}

@Composable
private fun PlacedRow(
    row: Row,
    expanded: Boolean,
    rail: RailJoin,
    host: String,
    opened: OpenedAgent?,
    groupState: GroupState?,
    imageBytes: (BlobRef) -> ByteArray?,
    callbacks: ChatRowCallbacks,
) {
    val group = row.group
    if (group != null && row.id == group.first) {
        if (group.open) {
            Column(modifier = Modifier.fillMaxWidth()) {
                SubagentGroupLine(
                    row = row,
                    group = group,
                    groupState = groupState,
                    rail = RailJoin(continues = true),
                    onToggleGroup = { callbacks.onToggleGroup(row.id) },
                )
                UnderTheLineAbove {
                    ChatRowKindView(
                        row = row,
                        host = host,
                        expanded = expanded,
                        rail = rail,
                        opened = opened,
                        unresolvedFailure = false,
                        imageBytes = imageBytes,
                        callbacks = callbacks,
                    )
                }
            }
        } else {
            SubagentGroupLine(
                row = row,
                group = group,
                groupState = groupState,
                rail = rail,
                onToggleGroup = { callbacks.onToggleGroup(row.id) },
                stepHidden = true,
            )
        }
    } else {
        when (val placement = row.placement) {
            Placement.Own -> {
                ChatRowKindView(
                    row = row,
                    host = host,
                    expanded = expanded,
                    rail = rail,
                    opened = opened,
                    unresolvedFailure = false,
                    imageBytes = imageBytes,
                    callbacks = callbacks,
                )
            }
            is Placement.Under -> {
                Column(modifier = Modifier.fillMaxWidth()) {
                    RunHeaderLine(
                        words = if (placement.clauses.isNotEmpty()) {
                            ChatWords.run(placement.clauses)
                        } else {
                            ChatWords.run(row.run, counts = placement.counts)
                        },
                        open = placement.open,
                        rail = RailJoin(continues = true),
                        onToggleRun = { callbacks.onToggleRun(row.id) },
                    )
                    UnderTheLineAbove {
                        ChatRowKindView(
                            row = row,
                            host = host,
                            expanded = expanded,
                            rail = rail,
                            opened = opened,
                            unresolvedFailure = false,
                            imageBytes = imageBytes,
                            callbacks = callbacks,
                        )
                    }
                }
            }
            is Placement.Folded -> {
                Column(modifier = Modifier.fillMaxWidth()) {
                    RunHeaderLine(
                        words = if (placement.clauses.isNotEmpty()) {
                            ChatWords.run(placement.clauses)
                        } else {
                            ChatWords.run(row.run, counts = placement.counts)
                        },
                        open = false,
                        rail = if (placement.kept) RailJoin(continues = true) else rail,
                        onToggleRun = { callbacks.onToggleRun(row.id) },
                        stepHidden = !placement.kept,
                    )
                    // The run's newest step failed and nothing fixed it: it
                    // stays in view under the line, where it ran.
                    if (placement.kept) {
                        UnderTheLineAbove {
                            ChatRowKindView(
                                row = row,
                                host = host,
                                expanded = expanded,
                                rail = rail,
                                opened = opened,
                                unresolvedFailure = true,
                                imageBytes = imageBytes,
                                callbacks = callbacks,
                            )
                        }
                    }
                }
            }
            Placement.Kept -> {
                ChatRowKindView(
                    row = row,
                    host = host,
                    expanded = expanded,
                    rail = rail,
                    opened = opened,
                    unresolvedFailure = true,
                    imageBytes = imageBytes,
                    callbacks = callbacks,
                )
            }
        }
    }
}

/** A row drawn under a line of its own item, whose target that line is. */
@Composable
private fun UnderTheLineAbove(content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalRoomAbove provides 0.dp, content = content)
}

@Composable
private fun ChatRowKindView(
    row: Row,
    expanded: Boolean,
    rail: RailJoin,
    host: String,
    opened: OpenedAgent?,
    unresolvedFailure: Boolean,
    imageBytes: (BlobRef) -> ByteArray?,
    callbacks: ChatRowCallbacks,
) {
    val denialNote = remember(row.decision) {
        val decision = row.decision
        if (decision != null && decision.outcome == DecisionView.DENIED && !decision.note.isNullOrEmpty()) {
            ChatWords.firstLine(decision.note!!)
        } else {
            null
        }
    }

    when (val kind = row.kind) {
        is RowKind.Prompt -> {
            val actions = remember(kind.text, callbacks) {
                MessageActions.of(kind.text, callbacks.onReply, callbacks.onCopyCode)
            }
            CompositionLocalProvider(LocalMessageActions provides actions) {
                PromptBubbleRow(
                    parts = kind.text,
                    steered = kind.steered,
                    expanded = expanded,
                    onToggleExpand = { callbacks.onToggleExpand(row.id) },
                    imageBytes = imageBytes,
                    onOpenImage = callbacks.onOpenImage,
                    onOpenAttachment = callbacks.onOpenAttachment,
                    onOpenLink = callbacks.onOpenLink,
                    onCopyCode = callbacks.onCopyCode,
                )
            }
        }
        is RowKind.Prose -> {
            val actions = remember(kind.text, callbacks) {
                MessageActions.of(kind.text, callbacks.onReply, callbacks.onCopyCode)
            }
            CompositionLocalProvider(LocalMessageActions provides actions) {
                ProseRowView(
                    parts = kind.text,
                    streaming = kind.streaming,
                    workingNote = kind.workingNote,
                    imageBytes = imageBytes,
                    onOpenImage = callbacks.onOpenImage,
                    onOpenAttachment = callbacks.onOpenAttachment,
                    onOpenLink = callbacks.onOpenLink,
                    onCopyCode = callbacks.onCopyCode,
                )
            }
        }
        is RowKind.Thinking -> {
            GridRow(
                kindTag = "thinking",
                glyph = Icons.Outlined.MoreHoriz,
                rail = rail,
                verb = ChatWords.thinking(open = kind.open, durationMs = kind.durationMs),
                quiet = true,
                detail = if (expanded && kind.text.isNotEmpty()) kind.text else null,
                detailMono = false,
                opens = kind.text.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.Explore -> {
            val stateWord = ChatWords.state(kind.state, decided = row.decision != null).orEmpty()
            GridRow(
                kindTag = "explore",
                glyph = callGlyph(kind.state, Icons.Outlined.Search),
                accented = isAccented(row, kind.state),
                failed = kind.state == CallPhase.FAILED,
                unresolvedFailure = unresolvedFailure,
                rail = rail,
                verb = ChatWords.explore(kind.verb),
                subject = kind.subject,
                subjectFile = row.reads,
                meta = RowMeta(ChatWords.meta(listOf(stateWord), row, note = false)),
                quote = denialNote,
                detail = if (expanded && kind.result.isNotEmpty()) kind.result else null,
                opens = kind.result.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.Command -> {
            CommandRowView(
                row = row,
                kind = kind,
                expanded = expanded,
                rail = rail,
                unresolvedFailure = unresolvedFailure,
                denialNote = denialNote,
                onToggleExpand = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.FileChange -> {
            FileChangeRowView(
                row = row,
                files = kind.files,
                state = kind.state,
                rail = rail,
                unresolvedFailure = unresolvedFailure,
                denialNote = denialNote,
            )
        }
        is RowKind.ToolCall -> {
            val verb = ChatWords.verb(
                phase = kind.state,
                row = row,
                wants = stringResource(R.string.chat_row_tool_wants),
                doing = stringResource(R.string.chat_row_tool_using),
                done = stringResource(R.string.chat_row_tool_used),
            )
            val failedWord = if (kind.state == CallPhase.FAILED) stringResource(R.string.chat_row_failed) else ""
            val subject = if (kind.server.isEmpty()) kind.tool else "${kind.server} · ${kind.tool}"
            GridRow(
                kindTag = "tool",
                glyph = callGlyph(kind.state, Icons.Outlined.Build),
                accented = isAccented(row, kind.state),
                failed = kind.state == CallPhase.FAILED,
                unresolvedFailure = unresolvedFailure,
                rail = rail,
                verb = verb,
                subject = subject,
                meta = RowMeta(
                    ChatWords.meta(
                        meta = listOf(kind.fact, failedWord),
                        row = row,
                        verbPhase = kind.state,
                        note = false,
                    ),
                ),
                quote = denialNote,
                detail = if (expanded && kind.result.isNotEmpty()) kind.result else null,
                opens = kind.result.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.Child -> {
            ChildRowView(
                row = row,
                kind = kind,
                expanded = expanded,
                rail = rail,
                opened = opened,
                unresolvedFailure = unresolvedFailure,
                denialNote = denialNote,
                onToggleExpand = { callbacks.onToggleExpand(row.id) },
                onOpenAgent = callbacks.onOpenAgent,
            )
        }
        is RowKind.Subagent -> {
            SubagentRowView(
                row = row,
                kind = kind,
                expanded = expanded,
                rail = rail,
                opened = opened,
                onToggleExpand = { callbacks.onToggleExpand(row.id) },
                onOpenAgent = callbacks.onOpenAgent,
            )
        }
        // The notification that background work ended, often what opens a
        // turn: how the work ended and what it was for, its words opened.
        is RowKind.Task -> {
            // One line, as the terminal says it: "Background task finished:
            // Run the nightly build". Its glyph is the gear the Mac and the
            // iPhone draw as two, Material having no pair.
            val subject = ChatWords.firstLine(kind.description)
            val verb = ChatWords.task(kind.state)
            GridRow(
                kindTag = "task",
                glyph = Icons.Outlined.Settings,
                failed = kind.state == CallPhase.FAILED,
                rail = rail,
                verb = if (subject.isEmpty()) verb else "$verb: $subject",
                meta = RowMeta(
                    kind.exitCode?.takeIf { kind.state == CallPhase.FAILED }
                        ?.let { stringResource(R.string.chat_row_command_exit, it) }
                        .orEmpty(),
                ),
                detail = if (expanded && kind.result.isNotEmpty()) kind.result else null,
                opens = kind.result.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.Background -> {
            val said = ChatWords.described(kind.description)
            val metaText = when {
                said == null && kind.running -> stringResource(R.string.chat_row_running)
                said == null -> stringResource(R.string.chat_row_finished)
                kind.running -> stringResource(R.string.chat_row_in_background_running)
                else -> stringResource(R.string.chat_row_in_background_finished)
            }
            GridRow(
                kindTag = "background",
                glyph = Icons.Outlined.PlayArrow,
                rail = rail,
                verb = said ?: stringResource(R.string.chat_row_in_background),
                subject = if (said == null) ChatWords.firstLine(kind.command) else "",
                meta = RowMeta(metaText),
                note = if (said != null) ChatWords.commandLine(kind.command) else null,
            )
        }
        is RowKind.Image -> {
            val verb = stringResource(
                if (kind.generated) R.string.chat_row_image_generated else R.string.chat_row_image_label,
            )
            val label = kind.path.ifEmpty { kind.image?.name.orEmpty() }
            val metaText = kind.image?.let { ChatWords.bytes(it.size.toLong()) }.orEmpty()
            GridRow(
                kindTag = "image",
                glyph = Icons.Outlined.Image,
                rail = rail,
                verb = verb,
                subject = label,
                meta = RowMeta(metaText),
                below = {
                    val blob = kind.image
                    if (blob != null) {
                        if (blob.size <= RowGridMetrics.THUMBNAIL_SIZE_LIMIT.toULong()) {
                            ImageThumbnailCard(
                                blob = blob,
                                label = label.ifEmpty { blob.name },
                                imageBytes = imageBytes,
                                named = false,
                                onOpen = { callbacks.onOpenImage(blob.hash, label.ifEmpty { blob.name }) },
                                modifier = Modifier.padding(top = Space.xs),
                            )
                        } else {
                            AttachmentChip(
                                view = AttachmentView.Image(blob),
                                onClick = { callbacks.onOpenImage(blob.hash, blob.name) },
                                modifier = Modifier.padding(top = Space.xs),
                            )
                        }
                    } else if (label.isNotEmpty()) {
                        ImagePlaceholderCard(
                            label = label,
                            onOpen = { callbacks.onOpenImage(ByteKey.EMPTY, label) },
                            modifier = Modifier.padding(top = Space.xs),
                        )
                    }
                },
            )
        }
        is RowKind.SlashOutput -> {
            GridRow(
                kindTag = "slash",
                glyph = Icons.Outlined.Terminal,
                rail = rail,
                verb = kind.command,
                subject = kind.args,
                detail = kind.output.ifEmpty { null },
                detailMaxLines = if (expanded) Int.MAX_VALUE else 6,
                opens = kind.output.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.AgentMessage -> {
            val received = kind.to.isEmpty()
            val body = ChatWords.text(kind.text).trim()
            val meta = when {
                kind.kind == EnvelopeKind.FINISHED -> stringResource(R.string.chat_row_finished)
                kind.kind == EnvelopeKind.FAILED -> stringResource(R.string.chat_row_failed)
                kind.sent == SendState.SENDING -> stringResource(R.string.chat_row_sending)
                kind.sent == SendState.REJECTED -> {
                    if (kind.rejection.isNotEmpty()) {
                        stringResource(R.string.chat_row_agent_not_delivered, kind.rejection)
                    } else {
                        stringResource(R.string.chat_row_agent_not_delivered_plain)
                    }
                }
                else -> ""
            }
            GridRow(
                kindTag = "agent-message",
                glyph = if (received) Icons.AutoMirrored.Outlined.CallReceived else Icons.AutoMirrored.Outlined.CallMade,
                failed = kind.sent == SendState.REJECTED,
                rail = rail,
                verb = stringResource(if (received) R.string.chat_row_agent_from else R.string.chat_row_agent_to),
                subject = if (received) kind.from else kind.to,
                meta = RowMeta(meta),
                detail = body.ifEmpty { null },
                detailMono = false,
                detailMaxLines = if (expanded) Int.MAX_VALUE else 1,
                opens = body.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.Ask -> {
            AskRowView(
                ask = kind.v1,
                rail = rail,
                expanded = expanded,
                onToggleExpand = { callbacks.onToggleExpand(row.id) },
                onOpenLink = callbacks.onOpenLink,
                onCopyCode = callbacks.onCopyCode,
            )
        }
        is RowKind.TurnLine -> {
            TurnLineView(line = kind.v1, host = host, onToggle = { callbacks.onToggleTurn(kind.v1.turn.toLong()) })
        }
        is RowKind.EarlierWork -> {
            EarlierWorkView(row = kind, host = host, onToggle = { callbacks.onToggleTurn(kind.turn.toLong()) })
        }
        is RowKind.Compaction -> {
            FeedRuleRow(
                label = ChatWords.compaction(
                    before = kind.tokensBefore?.toLong(),
                    after = kind.tokensAfter?.toLong(),
                    automatic = kind.automatic,
                    idle = kind.idle,
                ),
                tag = ChatRowTags.COMPACTION,
            )
        }
        is RowKind.Error -> {
            ErrorRowCard(
                row = row,
                kind = kind,
                expanded = expanded,
                onToggleExpand = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.ModelSwitch -> {
            GridRow(
                kindTag = "model-switch",
                glyph = Icons.Outlined.SwapHoriz,
                rail = rail,
                verb = stringResource(R.string.chat_row_model_switched),
                subject = kind.to,
                note = kind.reason.ifEmpty { null },
            )
        }
        is RowKind.Boundary -> {
            FeedRuleRow(
                label = ChatWords.boundary(kind.kind, cause = kind.cause),
                tag = ChatRowTags.BOUNDARY,
            )
        }
        is RowKind.AutoReview -> {
            val riskText = if (kind.risk.isEmpty()) "" else stringResource(R.string.chat_row_auto_review_risk, kind.risk)
            GridRow(
                kindTag = "auto-review",
                glyph = Icons.Outlined.VerifiedUser,
                rail = rail,
                verb = ChatWords.autoReview(kind.status, kind.statusWord),
                meta = RowMeta(riskText),
                detail = if (expanded && kind.rationale.isNotEmpty()) kind.rationale else null,
                detailMono = false,
                opens = kind.rationale.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.Notice -> {
            // The agent's own words, in plain ink: a notice names no
            // command or path for the code face a step's subject takes.
            val said = remember(kind) { ChatWords.notice(kind.reason, title = kind.title, text = kind.text) }
            GridRow(
                kindTag = "notice",
                glyph = when (kind.severity) {
                    NoticeSeverity.ERROR -> Icons.Outlined.ErrorOutline
                    NoticeSeverity.WARNING -> Icons.Outlined.ReportProblem
                    NoticeSeverity.INFO -> Icons.Outlined.Info
                },
                failed = kind.severity == NoticeSeverity.ERROR,
                rail = rail,
                verb = said.first,
                detail = said.second.ifEmpty { null },
                detailMono = false,
                detailMaxLines = if (expanded) Int.MAX_VALUE else 3,
                opens = said.second.isNotEmpty(),
                open = expanded,
                onClick = { callbacks.onToggleExpand(row.id) },
            )
        }
        is RowKind.Unrecognized -> {
            GridRow(
                kindTag = "unrecognized",
                glyph = Icons.AutoMirrored.Outlined.HelpOutline,
                rail = rail,
                verb = stringResource(R.string.chat_row_unrecognized),
                subject = kind.what,
                note = if (kind.summary.isEmpty()) null else ChatWords.firstLine(kind.summary),
                modifier = Modifier.testTag(ChatRowTags.UNRECOGNIZED),
            )
        }
        // The feed leaves out a row with nothing to draw.
        RowKind.Hidden -> Unit
    }
}

@Composable
internal fun PromptBubbleRow(
    parts: List<ProsePart>,
    steered: Boolean,
    expanded: Boolean,
    onToggleExpand: (() -> Unit)?,
    imageBytes: (BlobRef) -> ByteArray?,
    onOpenImage: (ByteKey, String) -> Unit,
    onOpenAttachment: (AttachmentView) -> Unit,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val metrics = AmuxTheme.metrics

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = RowGridMetrics.ProseBottom)
            .testTag(ChatRowTags.kind("prompt")),
        horizontalArrangement = Arrangement.End,
    ) {
        Spacer(modifier = Modifier.width(44.dp))
        Column(
            horizontalAlignment = Alignment.End,
            verticalArrangement = Arrangement.spacedBy(Space.xs),
            modifier = Modifier.weight(1f, fill = false),
        ) {
            Surface(
                shape = RoundedCornerShape(metrics.controlRadius + 3.dp),
                color = colors.sunken,
                contentColor = colors.ink,
            ) {
                MessageBody(
                    parts = parts,
                    expanded = expanded,
                    imageBytes = imageBytes,
                    onOpenImage = onOpenImage,
                    onOpenAttachment = onOpenAttachment,
                    onOpenLink = onOpenLink,
                    onCopyCode = onCopyCode,
                    onToggleExpand = onToggleExpand,
                    modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                )
            }
            if (steered) {
                Text(
                    text = stringResource(R.string.chat_row_steered),
                    style = typography.caption,
                    color = colors.inkFaint,
                )
            }
        }
    }
}

@Composable
private fun ProseRowView(
    parts: List<ProsePart>,
    streaming: Boolean,
    workingNote: Boolean,
    imageBytes: (BlobRef) -> ByteArray?,
    onOpenImage: (ByteKey, String) -> Unit,
    onOpenAttachment: (AttachmentView) -> Unit,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
) {
    ProsePartsColumn(
        parts = parts,
        inBubble = false,
        workingNote = workingNote,
        streaming = streaming,
        imageBytes = imageBytes,
        onOpenImage = onOpenImage,
        onOpenAttachment = onOpenAttachment,
        onOpenLink = onOpenLink,
        onCopyCode = onCopyCode,
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = RowGridMetrics.ProseBottom)
            .testTag(ChatRowTags.kind("prose")),
    )
}

@Composable
private fun ProsePartsColumn(
    parts: List<ProsePart>,
    inBubble: Boolean,
    workingNote: Boolean,
    streaming: Boolean,
    imageBytes: (BlobRef) -> ByteArray?,
    onOpenImage: (ByteKey, String) -> Unit,
    onOpenAttachment: (AttachmentView) -> Unit,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val lastTextIndex = parts.indexOfLast { it is ProsePart.Text }
    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        parts.forEachIndexed { index, part ->
            when (part) {
                is ProsePart.Text -> {
                    val isStreamingThis = streaming && index == lastTextIndex
                    if (part.v1.blocks.isNotEmpty() || isStreamingThis) {
                        MarkdownView(
                            markdown = part.v1,
                            workingNote = workingNote,
                            streaming = isStreamingThis,
                            inBubble = inBubble,
                            onOpenLink = onOpenLink,
                            onCopyCode = onCopyCode,
                        )
                    }
                }
                is ProsePart.Attachment -> {
                    // The agent's attachments stand as blocks of their own:
                    // a picture drawn large, anything else as a chip.
                    val view = part.v1
                    val blob = (view as? AttachmentView.Image)?.v1
                    if (blob != null && drawsPicture(blob)) {
                        PictureTile(
                            blob = blob,
                            alone = true,
                            imageBytes = imageBytes,
                            onOpen = { onOpenImage(blob.hash, blob.name) },
                            largest = ProsePicture,
                        )
                    } else {
                        AttachmentChip(
                            view = view,
                            onClick = if (opensAttachment(view)) {
                                { onOpenAttachment(view) }
                            } else {
                                null
                            },
                        )
                    }
                }
            }
        }
        if (streaming && lastTextIndex < 0) {
            MarkdownView(
                markdown = NO_WORDS,
                workingNote = workingNote,
                streaming = true,
                inBubble = inBubble,
            )
        }
    }
}

private val NO_WORDS = Markdown(source = "", blocks = emptyList())

/** The box a picture in the agent's reply keeps its own shape within. */
private val ProsePicture = 280.dp to 220.dp

@Composable
private fun ErrorRowCard(
    row: Row,
    kind: RowKind.Error,
    expanded: Boolean,
    onToggleExpand: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val detailed = kind.errorKind.isNotEmpty() && kind.message.isNotEmpty()
    val title = kind.errorKind.ifEmpty { ChatWords.firstLine(kind.message) }
    val attemptsText = when {
        kind.attempts <= 1u -> ""
        kind.gaveUp -> stringResource(R.string.chat_row_error_gave_up, kind.attempts.toInt())
        else -> stringResource(R.string.chat_row_error_tries, kind.attempts.toInt())
    }
    val tint = if (row.attention) colors.accent else colors.removed
    val cardModifier = if (detailed) {
        Modifier
            .fillMaxWidth()
            .padding(bottom = RowGridMetrics.AfterRunBottom)
            .heightIn(min = ThumbTarget.MinSize)
            .clip(RoundedCornerShape(AmuxTheme.metrics.cardRadius))
            .clickable(role = Role.Button, onClick = onToggleExpand)
            .testTag(ChatRowTags.ERROR)
    } else {
        Modifier
            .fillMaxWidth()
            .padding(bottom = RowGridMetrics.AfterRunBottom)
            .testTag(ChatRowTags.ERROR)
    }

    AmuxPanel(
        modifier = cardModifier,
        borderColor = tint.copy(alpha = 0.45f),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.m, vertical = Space.m),
            horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
            verticalAlignment = Alignment.Top,
        ) {
            Icon(
                imageVector = Icons.Outlined.ErrorOutline,
                contentDescription = null,
                tint = tint,
                modifier = Modifier
                    .padding(top = Space.xxs)
                    .size(IconSize.Control),
            )
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(Space.s),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = title,
                        style = typography.bodyEmphasis,
                        color = tint,
                        modifier = Modifier.weight(1f),
                    )
                    if (attemptsText.isNotEmpty()) {
                        Text(
                            text = attemptsText,
                            style = typography.caption,
                            color = colors.inkFaint,
                        )
                    }
                    if (detailed) {
                        Icon(
                            imageVector = if (expanded) Icons.Outlined.ExpandLess else Icons.Outlined.ExpandMore,
                            contentDescription = stringResource(
                                if (expanded) R.string.chat_row_collapse else R.string.chat_row_expand,
                            ),
                            tint = colors.inkFaint,
                            modifier = Modifier.size(IconSize.Inline),
                        )
                    }
                }
                if (detailed) {
                    SelectionContainer {
                        Text(
                            text = kind.message,
                            style = typography.detail,
                            color = colors.inkMuted,
                            maxLines = if (expanded) Int.MAX_VALUE else 3,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun FeedRuleRow(
    label: String,
    tag: String,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = Space.xs, bottom = RowGridMetrics.AfterRunBottom)
            .testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(RowGridMetrics.GlyphGap),
    ) {
        AmuxHairline(modifier = Modifier.width(RowGridMetrics.GlyphCell))
        Text(
            text = label,
            style = typography.caption,
            color = colors.inkFaint,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        AmuxHairline(modifier = Modifier.weight(1f))
    }
}

internal data class RowMeta(
    val runs: List<Run> = emptyList(),
) {
    enum class Ink { Faint, Added, Removed, Accent }

    data class Run(
        val text: String,
        val ink: Ink,
    )

    constructor(text: String) : this(
        if (text.isEmpty()) emptyList() else listOf(Run(text, Ink.Faint)),
    )

    val isEmpty: Boolean
        get() = runs.isEmpty()

    fun then(text: String): RowMeta {
        if (text.isEmpty()) return this
        if (runs.isEmpty()) return RowMeta(text)
        return RowMeta(runs + Run(" · $text", Ink.Faint))
    }

    fun toAnnotatedString(colors: AmuxColors): AnnotatedString = buildAnnotatedString {
        runs.forEach { run ->
            val color = when (run.ink) {
                Ink.Faint -> colors.inkFaint
                Ink.Added -> colors.added
                Ink.Removed -> colors.removed
                Ink.Accent -> colors.accent
            }
            withStyle(SpanStyle(color = color)) {
                append(run.text)
            }
        }
    }

    companion object {
        fun change(added: Int, removed: Int): RowMeta {
            val parts = mutableListOf<Run>()
            if (added > 0) parts.add(Run("+$added", Ink.Added))
            if (added > 0 && removed > 0) parts.add(Run(" ", Ink.Faint))
            if (removed > 0) parts.add(Run("\u2212$removed", Ink.Removed))
            return RowMeta(parts)
        }

        fun standing(standing: AgentStanding): RowMeta =
            RowMeta(listOf(Run(standing.words, inkFor(standing))))

        fun group(state: GroupState): RowMeta {
            val runs = mutableListOf<Run>()
            ChatWords.subagentGroupParts(state).forEachIndexed { index, part ->
                if (index > 0) runs.add(Run(" · ", Ink.Faint))
                runs.add(Run("${part.count} ${part.standing.words}", inkFor(part.standing)))
            }
            return RowMeta(runs)
        }

        private fun inkFor(standing: AgentStanding): Ink = when (standing) {
            AgentStanding.NEEDS_YOU -> Ink.Accent
            AgentStanding.FAILED -> Ink.Removed
            AgentStanding.RUNNING, AgentStanding.IDLE, AgentStanding.DONE, AgentStanding.STOPPED -> Ink.Faint
        }
    }
}

internal fun callGlyph(phase: CallPhase, defaultGlyph: ImageVector): ImageVector = when (phase) {
    CallPhase.DENIED, CallPhase.ASKING -> Icons.Outlined.FrontHand
    CallPhase.CANCELLED -> Icons.Outlined.Block
    CallPhase.PENDING, CallPhase.RUNNING, CallPhase.SUCCEEDED, CallPhase.FAILED -> defaultGlyph
}

internal fun isAccented(row: Row, phase: CallPhase): Boolean =
    row.attention && phase == CallPhase.ASKING

/**
 * Draws a run's rail: a hairline down the glyph column at the row's outer
 * start edge, from under the row's glyph ([fromGlyph]) or its top, to its
 * bottom, where the next step's glyph cell begins.
 *
 * Apply it before any start padding: drawn after one, the line would be
 * measured from the indented edge and jog sideways off the glyph column.
 */
internal fun Modifier.runRail(
    continues: Boolean,
    fromGlyph: Boolean,
    color: Color,
    width: Dp,
    /** How far below the row's top its glyph cell sits, read as the rail is drawn. */
    glyphTop: () -> Float = { 0f },
): Modifier = if (!continues) {
    this
} else {
    drawBehind {
        // Measured from the row's start edge, which is its right edge when
        // the layout runs right to left.
        val fromStart = RunRail.x.toPx()
        val x = if (layoutDirection == LayoutDirection.Rtl) size.width - fromStart else fromStart
        val top = if (fromGlyph) glyphTop() + RunRail.top.toPx() else 0f
        val bottom = size.height - if (fromGlyph) RowGridMetrics.RailGap.toPx() else 0f
        drawLine(
            color = color,
            start = Offset(x, top),
            end = Offset(x, bottom),
            strokeWidth = width.toPx(),
        )
    }
}

/** Where a run's rail runs, measured from a row's outer top-start corner. */
internal object RunRail {
    /** The glyph column's centre: the same for every step. */
    val x: Dp = RowGridMetrics.GlyphCell / 2

    /** Just under the glyph cell, clear of the glyph drawn in it. */
    val top: Dp = RowGridMetrics.GlyphCell + RowGridMetrics.RailGap
}

@Composable
internal fun GridRow(
    kindTag: String,
    glyph: ImageVector,
    modifier: Modifier = Modifier,
    accented: Boolean = false,
    failed: Boolean = false,
    unresolvedFailure: Boolean = false,
    rail: RailJoin = RailJoin.NONE,
    verb: String = "",
    quiet: Boolean = false,
    subject: String = "",
    subjectMono: Boolean = true,
    subjectEmphasis: Boolean = false,
    /** The file the subject names, which a tap on the subject opens; the rest of the row does what it does. */
    subjectFile: FileLink? = null,
    meta: RowMeta = RowMeta(),
    note: String? = null,
    quote: String? = null,
    output: List<String> = emptyList(),
    outputTrimmed: Boolean = false,
    earlierLines: Int = 0,
    detail: String? = null,
    detailMono: Boolean = true,
    detailMaxLines: Int = Int.MAX_VALUE,
    opens: Boolean = false,
    open: Boolean = false,
    pushes: Boolean = false,
    actionDescription: String? = null,
    onClick: () -> Unit = {},
    /** An agent this line started is at work: its glyph gives way to the working dot. */
    working: Boolean = false,
    /** A head whose step is folded out of sight, which carries the step's life. */
    stepHidden: Boolean = false,
    below: (@Composable () -> Unit)? = null,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val metrics = AmuxTheme.metrics
    // The running step's own line, not a group's or a run's head over it;
    // folded out of sight, the head over it, or nothing on screen would say
    // the agent is at work.
    val head = (kindTag == "subagent-group" || kindTag == "run") && !stepHidden
    val live = if (head) null else LocalLiveStep.current
    // The agent between steps: the dot waits on this one, untimed.
    val pulsing = !head && live == null && LocalPulsingStep.current

    val glyphInk = when {
        unresolvedFailure || failed -> colors.removed
        accented -> colors.accent
        else -> colors.inkFaint
    }
    val verbColor = when {
        unresolvedFailure -> colors.removed
        quiet -> colors.inkMuted
        else -> colors.ink
    }
    val hairlineColor = colors.hairline
    val hairlinePx = metrics.hairline

    val gapBelow = if (rail.continues) RowGridMetrics.InRunBottom else RowGridMetrics.AfterRunBottom
    // The glyph sits on its line's lowercase middle, lower as the reader's
    // text grows, and the rail starts under it wherever that is.
    val glyphTop = remember { mutableFloatStateOf(0f) }
    val railModifier = Modifier
        .fillMaxWidth()
        .runRail(
            continues = rail.continues,
            fromGlyph = true,
            color = hairlineColor,
            width = hairlinePx,
            glyphTop = { glyphTop.floatValue },
        )

    // TalkBack hears a step as one stop: its own words, read in the order
    // they are drawn (what it did, to what, its facts, note and quote), then
    // whatever it shows under them, such as a plan's text or the answers
    // given. No label stands in for those words, since a label would hide
    // the text under it. A step that opens in place says whether it is
    // open, and its tap is named for what it does.
    val clickLabel = actionDescription ?: stringResource(
        if (open) R.string.chat_row_collapse else R.string.chat_row_expand,
    )
    val stateWord = if (opens && !pushes) {
        stringResource(if (open) R.string.state_expanded else R.string.state_collapsed)
    } else {
        null
    }

    // The name takes a tap of its own without being a target of its own: the
    // step stays one stop for TalkBack, which opens the file with an action.
    val openFile = LocalOpenFile.current
    val openSubject: (() -> Unit)? = if (subjectFile != null && openFile != null) {
        { openFile(subjectFile) }
    } else {
        null
    }
    val currentOpenSubject by rememberUpdatedState(openSubject)
    val opensSubject = openSubject != null
    val subjectText = remember(subject, opensSubject) {
        buildAnnotatedString {
            append(subject)
            if (opensSubject) markFile(0, length)
        }
    }
    val subjectTap = if (opensSubject) {
        Modifier
            .pointerInput(Unit) { detectTapGestures { currentOpenSubject?.invoke() } }
            .testTag(ChatRowTags.OPEN_FILE)
    } else {
        Modifier
    }
    val openFileLabel = stringResource(R.string.chat_row_open_file)
    val fileAction: SemanticsPropertyReceiver.() -> Unit = {
        if (opensSubject) {
            customActions = listOf(
                CustomAccessibilityAction(openFileLabel) {
                    currentOpenSubject?.invoke()
                    true
                },
            )
        }
    }

    val roomAbove = LocalRoomAbove.current
    // The rail is drawn on the step's own line, not on the space its target
    // may leave above it, so it starts under the glyph wherever that sits.
    val stepLine: @Composable () -> Unit = {
        Row(
            modifier = railModifier.padding(bottom = gapBelow),
            horizontalArrangement = Arrangement.spacedBy(RowGridMetrics.GlyphGap),
            verticalAlignment = Alignment.Top,
        ) {
            Box(
                modifier = Modifier
                    .size(RowGridMetrics.GlyphCell)
                    .onLowercaseMiddle(this)
                    .onPlaced { glyphTop.floatValue = it.positionInParent().y },
                contentAlignment = Alignment.Center,
            ) {
                if (live != null || pulsing) {
                    // The step running now, or the newest while the agent
                    // gets to its next, for a reader to tell it is at work.
                    WorkingDot(modifier = Modifier.testTag(ChatRowTags.LIVE))
                } else if (working) {
                    WorkingDot()
                } else {
                    Icon(
                        imageVector = if (unresolvedFailure) Icons.Outlined.Close else glyph,
                        contentDescription = null,
                        tint = glyphInk,
                        modifier = Modifier.size(IconSize.Small),
                    )
                }
            }
            Column(
                modifier = Modifier.weight(1f).alignBy(LowercaseMiddle),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(Space.s),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        modifier = Modifier.weight(1f),
                        horizontalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (verb.isNotEmpty()) {
                            Text(
                                text = verb,
                                style = typography.detail,
                                color = verbColor,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.marksLowercaseMiddle(typography.detail),
                            )
                        }
                        if (subject.isNotEmpty()) {
                            val subjectStyle = if (subjectMono) typography.monoSmall else typography.detail
                            FileMarkedText(
                                text = subjectText,
                                style = subjectStyle,
                                color = if (subjectEmphasis || live != null) colors.ink else colors.inkMuted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier
                                    .weight(1f, fill = false)
                                    .then(if (verb.isEmpty()) Modifier.marksLowercaseMiddle(subjectStyle) else Modifier)
                                    .then(subjectTap),
                            )
                        }
                    }
                    if (live != null) {
                        Text(
                            text = liveTime(live),
                            style = typography.caption.copy(fontFeatureSettings = "tnum"),
                            color = colors.inkFaint,
                            maxLines = 1,
                        )
                    } else if (!meta.isEmpty) {
                        Text(
                            text = remember(meta, colors) { meta.toAnnotatedString(colors) },
                            style = typography.caption,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (opens) {
                        Icon(
                            imageVector = when {
                                pushes -> Icons.AutoMirrored.Outlined.KeyboardArrowRight
                                open -> Icons.Outlined.ExpandLess
                                else -> Icons.Outlined.ExpandMore
                            },
                            contentDescription = null,
                            tint = colors.inkFaint,
                            modifier = Modifier.size(IconSize.Small).testTag(ChatRowTags.DISCLOSURE),
                        )
                    }
                }

                if (!note.isNullOrEmpty()) {
                    Text(
                        text = note,
                        style = typography.monoSmall,
                        color = colors.inkFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (!quote.isNullOrEmpty()) {
                    Text(
                        text = stringResource(R.string.chat_row_quoted, quote),
                        style = typography.detail,
                        color = colors.inkMuted,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                // How the step ended: its output's last lines, what came
                // before them counted above them.
                if (output.isNotEmpty() || outputTrimmed || earlierLines > 0) {
                    Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
                        if (outputTrimmed) {
                            Text(
                                text = stringResource(R.string.chat_row_command_trimmed),
                                style = typography.monoSmall,
                                color = colors.inkFaint,
                                modifier = Modifier.testTag(ChatRowTags.COMMAND_OUTPUT_TRIMMED),
                            )
                        }
                        if (earlierLines > 0) {
                            Text(
                                text = if (earlierLines == 1) {
                                    stringResource(R.string.chat_row_command_earlier_one)
                                } else {
                                    stringResource(R.string.chat_row_command_earlier_many, earlierLines)
                                },
                                style = typography.monoSmall,
                                color = colors.inkFaint,
                                modifier = Modifier.testTag(ChatRowTags.COMMAND_EARLIER_LINES),
                            )
                        }
                        output.forEach { line ->
                            Text(
                                text = line,
                                style = typography.monoSmall,
                                color = if (failed) colors.removed else colors.inkMuted,
                            )
                        }
                    }
                }
                if (!detail.isNullOrEmpty()) {
                    SelectionContainer {
                        Text(
                            text = detail,
                            style = if (detailMono) typography.monoSmall else typography.detail,
                            color = if (detailMono) colors.inkMuted else colors.ink,
                            maxLines = detailMaxLines,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                // What a line shows under it is not the running step.
                below?.let {
                    CompositionLocalProvider(LocalLiveStep provides null, LocalPulsingStep provides false) { it() }
                }
            }
        }
    }

    Box(modifier = modifier.fillMaxWidth().testTag(ChatRowTags.kind(kindTag))) {
        if (opens) {
            ReachingTarget(
                roomAbove = roomAbove,
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(Space.s))
                    .clickable(role = Role.Button, onClickLabel = clickLabel, onClick = onClick)
                    .semantics(mergeDescendants = true) {
                        if (stateWord != null) stateDescription = stateWord
                        fileAction()
                    },
                content = stepLine,
            )
        } else {
            Box(modifier = Modifier.fillMaxWidth().semantics(mergeDescendants = true, properties = fileAction)) { stepLine() }
        }
    }
}

/**
 * How far a row's tap target may reach above the row: the space under the
 * row above that nothing there answers a tap in, as under a message. Zero
 * under anything that is a target itself, since two targets may not overlap.
 */
internal val LocalRoomAbove = staticCompositionLocalOf { 0.dp }

/** Where a target's own row starts within the 48 dp the target spans. */
private val TargetRowTop = HorizontalAlignmentLine(::min)

/**
 * A tap target at least [ThumbTarget.MinSize] tall for a row that may be
 * shorter. A one-line step that opens then spaces the chat as any other row
 * does: its target first reaches up into [roomAbove], and only what that
 * leaves short of 48 dp is laid out, above the row, so the gap under the row
 * stays the one every row has. The accessibility audit and TalkBack see the
 * whole target; Compose hit-tests a child drawn past its parent's edge, so a
 * tap in the reach lands here.
 */
@Composable
private fun ReachingTarget(roomAbove: Dp, modifier: Modifier, content: @Composable () -> Unit) {
    Layout(
        content = content,
        modifier = Modifier
            .layout { measurable, constraints ->
                val target = measurable.measure(constraints.copy(minHeight = 0))
                val spare = target[TargetRowTop].takeUnless { it == AlignmentLine.Unspecified } ?: 0
                val reach = min(spare, roomAbove.roundToPx())
                layout(target.width, target.height - reach) { target.place(0, -reach) }
            }
            .then(modifier),
    ) { measurables, constraints ->
        val row = measurables.single().measure(constraints.copy(minHeight = 0))
        val height = max(row.height, ThumbTarget.MinSize.roundToPx())
        val top = height - row.height
        layout(row.width, height, mapOf(TargetRowTop to top)) { row.place(0, top) }
    }
}
