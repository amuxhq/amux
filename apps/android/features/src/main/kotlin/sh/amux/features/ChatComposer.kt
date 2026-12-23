package sh.amux.features

import androidx.compose.runtime.mutableIntStateOf
import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.compose.ui.focus.focusRequester

import androidx.compose.ui.focus.FocusRequester

import sh.amux.wire.ByteKey

import androidx.compose.foundation.layout.width
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ripple
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.stateDescription
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.appcore.FleetCard
import sh.amux.appcore.TaskMark
import sh.amux.appcore.TasksView
import sh.amux.design.IconSize
import sh.amux.design.AmuxShapes
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.ui.graphics.Color
import sh.amux.uiformat.draftRuns
import sh.amux.design.AmuxFonts
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.text.TextRange
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.isSpecified
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxTheme
import sh.amux.design.Motion
import sh.amux.design.Space
import sh.amux.design.thumbTarget
import sh.amux.design.ThumbTarget
import sh.amux.design.spillTarget
import androidx.compose.foundation.layout.heightIn
import sh.amux.uistate.Activity
import sh.amux.uiformat.AttachmentView
import sh.amux.appcore.CommandMatch
import sh.amux.appcore.CommandView
import sh.amux.uistate.Composer
import sh.amux.appcore.SessionComposer
import sh.amux.appcore.ControlsSummary
import sh.amux.uistate.ExitCause
import sh.amux.appcore.GroupState
import sh.amux.uistate.JobStop
import sh.amux.uistate.PhaseView
import sh.amux.appcore.QueuedRow
import sh.amux.appcore.Reach
import sh.amux.uistate.Refusal
import sh.amux.uistate.RefusalReason
import sh.amux.appcore.RefusedPrompt
import sh.amux.wire.RouteKind
import sh.amux.appcore.SentPrompt
import sh.amux.appcore.SignInView
import sh.amux.appcore.Underway
import sh.amux.words.ChatNotices
import sh.amux.words.ChatWords
import sh.amux.words.EMPTY_GROUP_STATE
import sh.amux.words.nativeRunner
import sh.amux.words.nativeTakesNoMessages
import sh.amux.words.signInDetail
import sh.amux.appcore.ReviewChip
import sh.amux.appvalues.Draft
import sh.amux.words.EMPTY_DRAFT
import sh.amux.words.isBlank
import androidx.compose.foundation.border
import androidx.compose.material3.TextButton
import androidx.compose.material3.AlertDialog

/**
 * What the composer's `+` attach menu offers.
 */
enum class AttachChoice {
    Photo,
    File,
}

/**
 * Local test tags for [ChatComposer].
 */
object ChatComposerTags {
    const val ROOT: String = "chat.composer"
    const val DICTATION_SETTINGS: String = "chat.dictationSettings"
    const val ACTIVITY: String = "chat.activity"
    const val EXITED_HEAD: String = "chat.exited"
    const val ENDED: String = "chat.ended"
    const val SIGN_IN_NOTICE: String = "chat.foot.sign-in"
    const val START_UNKNOWN: String = "chat.foot.start-unknown"
    const val NOTICE: String = "chat.notice"
    const val DOCK: String = "chat.dock"
    const val SLASH_POPUP: String = "chat.slash.popup"
    const val ATTACHMENTS_ROW: String = "chat.attachments"
    const val ATTACHING: String = "chat.attaching"
    const val REVIEW_CHIP: String = "chat.review.chip"
    const val REVIEW_DISCARD: String = "chat.review.discard"
    const val REVIEW_DISCARD_CONFIRM: String = "chat.review.discard.confirm"
    const val MODEL_CHIP: String = "chat.model"
    const val ATTACH_BUTTON: String = "chat.attach"
    const val ATTACH_MENU_PHOTO: String = "chat.attach.photo"
    const val ATTACH_MENU_FILE: String = "chat.attach.file"
    const val INPUT_FIELD: String = "chat.field"
    const val DICTATE_BUTTON: String = "chat.dictate"
    const val INTERRUPT_BUTTON: String = "chat.stop"
    const val SEND_BUTTON: String = "chat.send"
    const val NATIVE_COMPOSER: String = "chat.native"
    const val NATIVE_STOP: String = "chat.native.stop"
    const val NATIVE_STOP_CONFIRM: String = "chat.native.stop.confirm"
    const val NATIVE_STOPPING: String = "chat.native.stopping"
    const val NATIVE_REFUSED: String = "chat.native.refused"

    fun task(index: Int): String = "chat.tasks.$index"
    fun queuedRow(index: Int): String = "chat.queued.$index"
    fun queuedSendNow(index: Int): String = "chat.queued.$index.sendNow"
    fun queuedWithdraw(index: Int): String = "chat.queued.$index.withdraw"
    fun underwayRow(index: Int): String = "chat.underway.$index"
    fun underwayResend(index: Int): String = "chat.underway.$index.resend"
    fun underwayDiscard(index: Int): String = "chat.underway.$index.discard"
    fun refusedRow(index: Int): String = "chat.refused.$index"
    fun refusedDismiss(index: Int): String = "chat.refused.$index.dismiss"
    fun slashMatch(name: String): String = "chat.slash.$name"
}

/**
 * Pure UI state rendered by [ChatComposer].
 */
@Immutable
data class ChatComposerState(
    val composer: SessionComposer,
    /** The draft: its words with each attachment where it was put among them. */
    val message: Draft = EMPTY_DRAFT,
    /** How many of the composer's edits the model had taken when it wrote [message]. */
    val draftEdits: Int = 0,
    /** The bytes of the draft's pictures this phone holds, by hash, for their chips. */
    val images: Map<ByteKey, ByteArray> = emptyMap(),
    /** Bumped each time a reply quoting the chat lands in the draft: the field takes the keyboard, caret at the end. */
    val replied: Int = 0,
    /** The page was opened to write the message, so the field takes the keyboard as it appears. */
    val writing: Boolean = false,
    val host: String = "",
    val reach: Reach = Reach.Online(RouteKind.DIRECT),
    val connecting: Boolean = false,
    val phase: PhaseView = PhaseView.Idle,
    /** The agent's program as its host names it ("Claude", "OpenCode"); null when not known. */
    val provider: String? = null,
    /** The agent's program by its provider id ("claude"), for its mark; null when not known. */
    val providerId: String? = null,
    val settled: Boolean = false,
    val canSend: Boolean = true,
    val canResume: Boolean = true,
    val activitySubject: String? = null,
    val liveSubagents: GroupState = EMPTY_GROUP_STATE,
    val signIn: SignInView? = null,
    /** Nobody knows whether this new agent started. */
    val startUnknown: Boolean = false,
    val queued: List<QueuedRow> = emptyList(),
    val underway: List<SentPrompt> = emptyList(),
    val refused: List<RefusedPrompt> = emptyList(),
    val slashMatches: List<CommandMatch> = emptyList(),
    val uploadingCount: Int = 0,
    /** The review's drafts the next message sends, while the agent's review holds any. */
    val reviewChip: ReviewChip? = null,
    val controls: ControlsSummary? = null,
    val settingsAvailable: Boolean = true,
    val usageLimitMessage: String? = null,
    val dictationEnabled: Boolean = false,
    val dictationActive: Boolean = false,
    val dictationSentence: String? = null,
    val dictationDenied: Boolean = false,
) {
    val hasDraft: Boolean
        get() = !message.isBlank

    /**
     * A message is the draft or the review's chip alone, which goes with or
     * without words, so either one sends rather than interrupts.
     */
    val hasMessage: Boolean
        get() = hasDraft || reviewChip != null

    val isWorking: Boolean
        get() = phase is PhaseView.Working
}

/**
 * Callbacks emitted by [ChatComposer] without coupling to runtime or platform pickers.
 */
@Immutable
data class ChatComposerCallbacks(
    val onDraftChange: (Draft) -> Unit = {},
    /** Whether the shared layer takes words pasted into the field as an attachment rather than as words. */
    val pastesAsAttachment: (String) -> Boolean = { false },
    val onSend: () -> Unit = {},
    val onResume: () -> Unit = {},
    val onInterrupt: () -> Unit = {},
    /** Picks a photo or file to put in the draft at the caret, counted as the draft's text counts, or after everything. */
    val onAttach: (AttachChoice, at: Int?) -> Unit = { _, _ -> },
    /** Opens the review page from the composer's review chip. */
    val onOpenReview: () -> Unit = {},
    /** Discards the review's drafts, once the person confirmed it from the chip. */
    val onDiscardReviewDrafts: () -> Unit = {},
    val onPickCommand: (CommandMatch) -> Unit = {},
    val onSendNow: (QueuedRow) -> Unit = {},
    val onWithdraw: (QueuedRow) -> Unit = {},
    val onResend: (inputId: ByteKey) -> Unit = {},
    val onDiscard: (inputId: ByteKey) -> Unit = {},
    val onDismissRefused: (inputId: ByteKey) -> Unit = {},
    val onStopNative: (key: String) -> Unit = {},
    val onOpenSettings: () -> Unit = {},
    val onToggleDictation: () -> Unit = {},
    val onOpenDictationSettings: () -> Unit = {},
)

private const val MAX_SLASH_POPUP_ITEMS = 5

/**
 * Floating Android-native composer dock built on [AmuxChrome], designed to sit
 * above `Modifier.imePadding()`.
 */
@Composable
fun ChatComposer(
    state: ChatComposerState,
    callbacks: ChatComposerCallbacks = ChatComposerCallbacks(),
    modifier: Modifier = Modifier,
) {
    val nativeMode = state.composer.mode as? Composer.Native
    val ended = state.composer.mode == Composer.Ended

    Column(
        modifier = modifier
            .fillMaxWidth()
            .testTag(ChatComposerTags.ROOT),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        // A sign-in problem stands above a composer that still sends:
        // sending is how someone who signed in elsewhere tries again. A
        // provider subagent takes no messages, so it has no notice, nor
        // has an agent nothing resumes.
        if (state.signIn != null && nativeMode == null && !ended) {
            val signIn = state.signIn
            NoticeCard(
                title = remember(signIn.providerName) { ChatWords.needsSignIn(signIn.providerName) },
                detail = remember(signIn, state.host) { ChatWords.signInDetail(signIn, host = state.host) },
                tag = ChatComposerTags.SIGN_IN_NOTICE,
            )
        }

        if (state.startUnknown) {
            NoticeCard(
                title = ChatWords.START_UNKNOWN,
                detail = remember(state.host) { ChatWords.startUnknownDetail(state.host) },
                tag = ChatComposerTags.START_UNKNOWN,
            )
        }

        ChatDockCard(state = state, callbacks = callbacks)

        if (nativeMode == null && state.slashMatches.isNotEmpty()) {
            val matches = state.slashMatches.take(MAX_SLASH_POPUP_ITEMS)
            SlashMatchesPopup(
                commands = matches.map { it.command },
                onPick = { callbacks.onPickCommand(matches[it]) },
            )
        }

        if (nativeMode != null) {
            NativeSubagentComposerCard(
                stop = nativeMode.stop,
                provider = state.provider,
                exited = (state.phase as? PhaseView.Exited)?.cause,
                onStop = callbacks.onStopNative,
            )
        } else if (ended) {
            // Its program cannot reopen the conversation: there is nowhere
            // to type, only what says so.
            val words = remember(state.provider) { ChatWords.endedForGood(state.provider.orEmpty()) }
            Text(
                text = words,
                style = AmuxTheme.typography.detail,
                color = AmuxTheme.colors.inkMuted,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.l, vertical = Space.m + Space.xxs)
                    .testTag(ChatComposerTags.ENDED),
            )
        } else {
            StandardComposerCard(
                state = state,
                callbacks = callbacks,
            )
        }
    }
}

@Composable
internal fun NoticeCard(
    title: String,
    detail: String,
    tag: String,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography

    AmuxChrome(
        modifier = Modifier
            .fillMaxWidth()
            // The notice's title as its name and what to do as its reading,
            // the two parts a person reads apart; TalkBack hears both texts.
            .semantics {
                reportedLabel = title
                reportedValue = detail
            }
            .testTag(tag),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(Space.l),
            horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
            verticalAlignment = Alignment.Top,
        ) {
            Icon(
                icon = AmuxIcon.CircleAlert,
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier
                    .padding(top = Space.xxs)
                    .size(IconSize.Control),
            )
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                Text(
                    text = title,
                    style = typography.bodyEmphasis,
                    color = colors.ink,
                )
                if (detail.isNotEmpty()) {
                    Text(
                        text = detail,
                        style = typography.detail,
                        color = colors.inkMuted,
                    )
                }
            }
        }
    }
}

/**
 * What docks above the composer, in one card with hairlines between its
 * parts: the queued prompts, this phone's prompts not yet in the chat, and
 * the ones refused, each acted on where it was typed. Everything else around
 * the chat is in the overview. The card goes when every part is empty.
 */
@Composable
private fun ChatDockCard(
    state: ChatComposerState,
    callbacks: ChatComposerCallbacks,
) {
    if (state.queued.isEmpty() && state.underway.isEmpty() && state.refused.isEmpty()) {
        return
    }

    AmuxChrome(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(ChatComposerTags.DOCK),
    ) {
        Column(modifier = Modifier.fillMaxWidth()) {
            var shownAny = false
            fun rule(): Boolean {
                val draw = shownAny
                shownAny = true
                return draw
            }

            state.queued.forEachIndexed { index, row ->
                if (rule()) AmuxHairline()
                val preview = remember(row.text) { ChatWords.text(row.text) }
                val stateWord = remember(row) { ChatWords.queued(row) }
                DockTrayRow(
                    text = preview,
                    state = stateWord,
                    warn = false,
                    icon = AmuxIcon.Clock,
                    modifier = Modifier.testTag(ChatComposerTags.queuedRow(index)),
                ) {
                    if (row.canSendNow) {
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.CircleArrowUp,
                            contentDescription = stringResource(R.string.chat_composer_send_now),
                            onClick = { callbacks.onSendNow(row) },
                            modifier = Modifier.testTag(ChatComposerTags.queuedSendNow(index)),
                        )
                    }
                    if (row.canWithdraw) {
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.Pencil,
                            contentDescription = stringResource(R.string.chat_composer_withdraw),
                            onClick = { callbacks.onWithdraw(row) },
                            modifier = Modifier.testTag(ChatComposerTags.queuedWithdraw(index)),
                        )
                    }
                }
            }

            state.underway.forEachIndexed { index, prompt ->
                if (rule()) AmuxHairline()
                val preview = remember(prompt.text) { ChatWords.text(prompt.text) }
                val lost = prompt.underway is Underway.MayNotHaveArrived
                val statusWord = remember(prompt.underway, state.host) {
                    // On its way to the queue, it reads as queued already.
                    ChatWords.underway(prompt.underway, host = state.host) ?: ChatWords.QUEUED
                }
                DockTrayRow(
                    text = preview,
                    state = statusWord,
                    warn = lost,
                    icon = if (lost) AmuxIcon.CircleAlert else AmuxIcon.Clock,
                    modifier = Modifier.testTag(ChatComposerTags.underwayRow(index)),
                ) {
                    if (lost) {
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.RefreshCw,
                            contentDescription = stringResource(R.string.chat_composer_resend),
                            onClick = { callbacks.onResend(prompt.inputId) },
                            modifier = Modifier.testTag(ChatComposerTags.underwayResend(index)),
                        )
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.X,
                            contentDescription = stringResource(R.string.chat_composer_discard),
                            onClick = { callbacks.onDiscard(prompt.inputId) },
                            modifier = Modifier.testTag(ChatComposerTags.underwayDiscard(index)),
                        )
                    }
                }
            }

            state.refused.forEachIndexed { index, prompt ->
                if (rule()) AmuxHairline()
                val reasonText = refusalMessage(prompt.reason)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = DockRowHeight)
                        .padding(horizontal = Space.l, vertical = Space.s)
                        .testTag(ChatComposerTags.refusedRow(index)),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.m),
                ) {
                    Icon(
                        icon = AmuxIcon.CircleAlert,
                        contentDescription = null,
                        tint = AmuxTheme.colors.removed,
                        modifier = Modifier.size(DockGlyph),
                    )
                    Text(
                        text = reasonText,
                        style = AmuxTheme.typography.detail,
                        color = AmuxTheme.colors.removed,
                        modifier = Modifier.weight(1f),
                    )
                    AmuxEdgeIconButton(
                        icon = AmuxIcon.X,
                        contentDescription = stringResource(R.string.chat_composer_dismiss),
                        onClick = { callbacks.onDismissRefused(prompt.inputId) },
                        modifier = Modifier.testTag(ChatComposerTags.refusedDismiss(index)),
                    )
                }
            }
        }
    }
}

/** A prompt on one line after its glyph, its state under it, and its acts as glyphs at the row's end. */
@Composable
internal fun DockTrayRow(
    text: String,
    state: String,
    warn: Boolean,
    icon: AmuxIcon,
    modifier: Modifier = Modifier,
    actions: @Composable () -> Unit,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = DockRowHeight)
            // The prompt and how it waits, read apart from the buttons
            // beside them; TalkBack hears both in the column below.
            .semantics {
                reportedLabel = text
                reportedValue = state
            }
            .padding(horizontal = Space.l, vertical = Space.s),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Icon(
            icon = icon,
            contentDescription = null,
            tint = if (warn) colors.accent else colors.inkMuted,
            modifier = Modifier.size(DockGlyph),
        )
        Column(
            modifier = Modifier
                .weight(1f)
                .semantics(mergeDescendants = true) {},
            verticalArrangement = Arrangement.spacedBy(Space.xxs),
        ) {
            Text(
                text = text,
                style = typography.body,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = state,
                style = typography.caption,
                color = if (warn) colors.accent else colors.inkFaint,
                maxLines = 2,
            )
        }
        // Two glyphs side by side keep their 48 dp targets apart.
        Row(
            horizontalArrangement = Arrangement.spacedBy(AmuxEdgeSpill * 2),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            actions()
        }
    }
}

/** The dock's rows: a head or background row, and a prompt row with its state under it. */
internal val DockRowHeight = 52.dp

/** The column the dock's leading glyphs sit in. */
internal val DockGlyph = 18.dp

/** "Not sent · why", in the words every refusal in the chat uses. */
@Composable
private fun refusalMessage(refusal: Refusal): String =
    stringResource(R.string.chat_composer_refused_prefix, ChatNotices.refusal(refusal))

@Composable
internal fun SlashMatchesPopup(
    commands: List<CommandView>,
    onPick: (Int) -> Unit,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography

    AmuxChrome(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(ChatComposerTags.SLASH_POPUP),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = Space.xs),
        ) {
            commands.forEachIndexed { index, command ->
                if (index > 0) AmuxHairline(color = colors.hairline.copy(alpha = 0.5f))
                val spoken = remember(command) { ChatWords.command(command) }
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = ThumbTarget.MinSize)
                        .clickable(role = Role.Button, onClick = { onPick(index) })
                        .semantics { contentDescription = spoken }
                        .padding(horizontal = Space.l, vertical = Space.s)
                        .testTag(ChatComposerTags.slashMatch(command.name)),
                    verticalArrangement = Arrangement.spacedBy(Space.xxs),
                ) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = command.sigil + command.name,
                            style = typography.mono,
                            color = colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (command.argumentHint.isNotEmpty()) {
                            Text(
                                text = command.argumentHint,
                                style = typography.monoSmall,
                                color = colors.inkFaint,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    if (command.description.isNotEmpty()) {
                        Text(
                            text = command.description,
                            style = typography.detail,
                            color = colors.inkMuted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StandardComposerCard(
    state: ChatComposerState,
    callbacks: ChatComposerCallbacks,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    var attachMenuOpen by remember { mutableStateOf(false) }

    val placeholder = remember(
        state.composer.mode,
        state.host,
        state.reach,
        state.connecting,
        state.isWorking,
        state.usageLimitMessage,
    ) {
        ChatWords.placeholder(
            composer = state.composer.mode,
            host = state.host,
            reach = state.reach,
            connecting = state.connecting,
            working = state.isWorking,
            limit = state.usageLimitMessage,
        )
    }

    val controlsChip = remember(state.controls) {
        state.controls?.let(ChatWords::chip)
    }

    // At the largest text sizes the model's words get a row of their own:
    // beside the buttons there is room for only a few letters.
    val chipOwnRow = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE

    AmuxChrome(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = Space.l, end = Space.l, top = Space.m + Space.xxs, bottom = Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
        ) {
            if (!state.dictationSentence.isNullOrEmpty()) {
                // The message field's touch area grows up from its text, so
                // the Settings button keeps clear of it and grows up instead.
                Column(
                    modifier = Modifier.padding(bottom = if (state.dictationDenied) Space.l else 0.dp),
                    verticalArrangement = Arrangement.spacedBy(Space.xxs),
                ) {
                    Text(
                        text = state.dictationSentence,
                        style = typography.caption,
                        color = colors.inkMuted,
                    )
                    // Refused once, Android stops asking; only its settings
                    // can allow the microphone again.
                    if (state.dictationDenied) {
                        Box(
                            modifier = Modifier
                                .spillTarget(spill = Alignment.Bottom)
                                .clickable(role = Role.Button, onClick = callbacks.onOpenDictationSettings)
                                .testTag(ChatComposerTags.DICTATION_SETTINGS),
                        ) {
                            Text(
                                text = stringResource(R.string.chat_composer_dictation_settings),
                                style = typography.caption,
                                color = colors.accent,
                            )
                        }
                    }
                }
            }

            if (state.uploadingCount > 0 || state.reviewChip != null) {
                // The field's touch area grows up from its text's foot to
                // reach 48 dp; with the review's chip above, that room is
                // kept clear so the chip's target and the field's do not
                // overlap. A little is spared for a line drawn tighter than
                // its line height.
                val lineHeight = typography.body.lineHeight
                val clearance = if (lineHeight.isSpecified) {
                    val line = with(LocalDensity.current) { lineHeight.toDp() }
                    (ThumbTarget.MinSize - line - (Space.s + Space.xxs) + Space.xs).coerceAtLeast(0.dp)
                } else {
                    0.dp
                }
                FlowRow(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(bottom = clearance)
                        .testTag(ChatComposerTags.ATTACHMENTS_ROW),
                    horizontalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
                    verticalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
                ) {
                    if (state.uploadingCount > 0) {
                        Text(
                            text = stringResource(R.string.chat_composer_attaching),
                            style = typography.caption,
                            color = colors.inkFaint,
                            modifier = Modifier
                                .align(Alignment.CenterVertically)
                                .testTag(ChatComposerTags.ATTACHING),
                        )
                    }
                    // The review goes after the message, so its chip stands
                    // apart from the draft's own attachments, in the field.
                    state.reviewChip?.let { chip ->
                        ReviewChipView(
                            chip = chip,
                            onOpen = callbacks.onOpenReview,
                            onDiscard = callbacks.onDiscardReviewDrafts,
                            modifier = Modifier.align(Alignment.CenterVertically),
                        )
                    }
                }
            }

            val field = rememberDraftField(
                message = state.message,
                draftEdits = state.draftEdits,
                pastesAsAttachment = callbacks.pastesAsAttachment,
                onDraftChange = callbacks.onDraftChange,
            )
            val focus = remember { FocusRequester() }
            // Kept while another page is over the chat, so a page opened to
            // write raises the keyboard once, not each time it is come back to.
            var seenReplies by rememberSaveable { mutableIntStateOf(if (state.writing) -1 else state.replied) }
            LaunchedEffect(state.replied) {
                val more = state.replied > seenReplies
                seenReplies = state.replied
                if (!more) return@LaunchedEffect
                field.state.edit { selection = TextRange(length) }
                focus.requestFocus()
            }
            val markdown = remember(colors) { DraftMarkdown(faint = colors.inkFaint, muted = colors.inkMuted) }
            // The field is drawn its text's height, so the card does not
            // grow around a one-line draft; its touch area still reaches
            // 48 dp, growing up into the card's padding only, since the
            // controls' targets sit close below it.
            DraftTextField(
                field = field,
                images = state.images::get,
                placeholder = placeholder,
                style = typography.body.copy(color = colors.ink),
                outputTransformation = markdown,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = Space.xxs)
                    .spillTarget(spill = Alignment.Bottom)
                    .focusRequester(focus)
                    .semantics { contentDescription = placeholder }
                    .testTag(ChatComposerTags.INPUT_FIELD),
            )
            val caret = { field.state.selection.max }

            val warnsPermission = state.controls?.permission?.neverAsks == true
            if (chipOwnRow && controlsChip != null) {
                ModelChip(
                    chip = controlsChip,
                    warnsPermission = warnsPermission,
                    provider = state.providerId,
                    providerName = state.provider.orEmpty(),
                    enabled = state.settingsAvailable,
                    wraps = true,
                    onClick = callbacks.onOpenSettings,
                )
            }

            // Laid out by what is drawn: every control the same height, one
            // gap between their edges, each one's target reaching out past
            // its shape to 48 dp. The gap is what two targets need side by
            // side without overlapping, so a press between two discs is
            // never shared.
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(ComposerGap),
            ) {
                Box {
                    val attachLabel = stringResource(R.string.chat_composer_attach)
                    // The disc's edge sits on the card's text column; its
                    // 48 dp target spills into the card's padding.
                    AmuxEdgeTarget(
                        footprint = ComposerDisc,
                        onClick = { attachMenuOpen = !attachMenuOpen },
                        contentDescription = attachLabel,
                        modifier = Modifier.testTag(ChatComposerTags.ATTACH_BUTTON),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(ComposerDisc)
                                .clip(CircleShape)
                                .background(colors.sunken),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                icon = AmuxIcon.Plus,
                                contentDescription = null,
                                tint = colors.ink,
                                modifier = Modifier.size(IconSize.Control),
                            )
                        }
                    }

                    DropdownMenu(
                        expanded = attachMenuOpen,
                        onDismissRequest = { attachMenuOpen = false },
                    ) {
                        DropdownMenuItem(
                            text = { Text(text = stringResource(R.string.chat_composer_attach_photo)) },
                            leadingIcon = {
                                Icon(
                                    icon = AmuxIcon.Image,
                                    contentDescription = null,
                                    tint = colors.ink,
                                )
                            },
                            onClick = {
                                attachMenuOpen = false
                                callbacks.onAttach(AttachChoice.Photo, caret())
                            },
                            modifier = Modifier.testTag(ChatComposerTags.ATTACH_MENU_PHOTO),
                        )
                        DropdownMenuItem(
                            text = { Text(text = stringResource(R.string.chat_composer_attach_file)) },
                            leadingIcon = {
                                Icon(
                                    icon = AmuxIcon.FileText,
                                    contentDescription = null,
                                    tint = colors.ink,
                                )
                            },
                            onClick = {
                                attachMenuOpen = false
                                callbacks.onAttach(AttachChoice.File, caret())
                            },
                            modifier = Modifier.testTag(ChatComposerTags.ATTACH_MENU_FILE),
                        )
                    }
                }

                // The chip may take all the room between the plus and the
                // controls at the end, and shortens only when that runs out.
                Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                    if (!chipOwnRow && controlsChip != null) {
                        ModelChip(
                            chip = controlsChip,
                            warnsPermission = warnsPermission,
                            provider = state.providerId,
                            providerName = state.provider.orEmpty(),
                            enabled = state.settingsAvailable,
                            wraps = false,
                            onClick = callbacks.onOpenSettings,
                        )
                    }
                }

                if (state.dictationEnabled) {
                    val dictateLabel = stringResource(
                        if (state.dictationActive) {
                            R.string.chat_composer_stop_dictation
                        } else {
                            R.string.chat_composer_dictate
                        },
                    )
                    AmuxEdgeTarget(
                        footprint = ComposerDisc,
                        onClick = callbacks.onToggleDictation,
                        contentDescription = dictateLabel,
                        modifier = Modifier.testTag(ChatComposerTags.DICTATE_BUTTON),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(ComposerDisc)
                                .clip(CircleShape)
                                .background(colors.sunken),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                icon = if (state.dictationActive) AmuxIcon.Stop else AmuxIcon.Mic,
                                contentDescription = null,
                                tint = if (state.dictationActive) colors.accent else colors.ink,
                                modifier = Modifier.size(IconSize.Control),
                            )
                        }
                    }
                }

                ComposerPrimaryControl(
                    state = state,
                    callbacks = callbacks,
                )
            }
        }
    }
}

/**
 * The provider's mark, the model and its effort, then a permission or mode
 * other than the normal one, as one borderless capsule. A permission that stops asking reads in
 * the failure red. A tap opens the agent's settings.
 *
 * Beside the buttons the words stay on one line and shorten at their end;
 * on a row of their own ([wraps]) they wrap whole, in a rounded box, since a
 * capsule's ends would cut into a second line.
 */
@Composable
internal fun ModelChip(
    chip: ChatWords.ControlsChip,
    warnsPermission: Boolean,
    provider: String?,
    providerName: String,
    enabled: Boolean,
    wraps: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val annotated = remember(chip, warnsPermission, colors, wraps) {
        // On a row of its own a no-break space holds each "·" to the word
        // before it, so a wrapped line never starts with one.
        val joint = if (wraps) "\u00A0· " else " · "
        buildAnnotatedString {
            var led = false
            // The model in ink and its effort quieter after a space, as the
            // Mac says them ("Opus 5.5 High").
            if (chip.model.isNotEmpty()) {
                withStyle(SpanStyle(color = colors.ink)) { append(chip.model) }
                led = true
            }
            if (chip.detail.isNotEmpty()) {
                withStyle(SpanStyle(color = colors.inkMuted)) {
                    if (led) append(if (wraps) "\u00A0" else " ")
                    append(chip.detail)
                }
                led = true
            }
            chip.unusual.forEachIndexed { index, word ->
                val isWarning = warnsPermission && index == 0
                withStyle(SpanStyle(color = if (isWarning) colors.removed else colors.ink)) {
                    if (led) append(joint)
                    append(word)
                }
                led = true
            }
        }
    }
    val spoken = remember(chip) {
        (listOf(chip.model, chip.detail) + chip.unusual)
            .filter { it.isNotEmpty() }
            .joinToString(" · ")
    }
    val settingsDescription = stringResource(R.string.chat_composer_settings_named, spoken)
    val shape = if (wraps) RoundedCornerShape(17.dp) else AmuxShapes.Pill
    ComposerTapTarget(
        onClick = onClick,
        enabled = enabled,
        contentDescription = settingsDescription,
        shape = shape,
        modifier = modifier.testTag(ChatComposerTags.MODEL_CHIP),
    ) {
        Row(
            modifier = Modifier
                .heightIn(min = ModelChipHeight)
                .background(colors.sunken, shape)
                .padding(horizontal = 12.dp, vertical = if (wraps) 6.dp else 0.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            // The provider's mark leads, as on the Mac: what the agent is,
            // before what it runs.
            if (provider != null && ProviderMarks.shapes(provider) != null) {
                ProviderMark(provider = provider, name = providerName, size = 13.dp)
            }
            Text(
                text = annotated,
                style = typography.caption,
                maxLines = if (wraps) Int.MAX_VALUE else 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            Icon(
                icon = AmuxIcon.ChevronDown,
                contentDescription = null,
                tint = colors.inkFaint,
                modifier = Modifier.size(IconSize.Small),
            )
        }
    }
}

/**
 * A small drawn control in the composer's button row: it takes only its own
 * room in the row, so the row stays as tall as its discs, while its touch
 * target reaches 48 dp around it. The press ripple draws on the control's
 * own shape rather than the larger target.
 */
@Composable
private fun ComposerTapTarget(
    onClick: () -> Unit,
    enabled: Boolean,
    contentDescription: String?,
    shape: Shape,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    Box(
        modifier = modifier
            .spillTarget()
            .clickable(
                interactionSource = interaction,
                indication = null,
                enabled = enabled,
                role = Role.Button,
                onClick = onClick,
            )
            .then(
                if (contentDescription != null) {
                    Modifier.semantics { this.contentDescription = contentDescription }
                } else {
                    Modifier
                },
            ),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .clip(shape)
                .indication(interaction, ripple()),
        ) {
            content()
        }
    }
}

/** The model chip's drawn height: the discs' beside it. */
private val ModelChipHeight = 34.dp

/** The font scale from which the model chip takes its own row. */
internal const val LARGE_TEXT_SCALE = 1.3f

/** The composer's round attach, send and stop controls, as iOS draws them. */
internal val ComposerDisc = 34.dp

/** The one gap between the footer's drawn controls: a 48 dp target's spill on each side. */
internal val ComposerGap = ThumbTarget.MinSize - ComposerDisc

@Composable
private fun ComposerPrimaryControl(
    state: ChatComposerState,
    callbacks: ChatComposerCallbacks,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography

    when {
        !state.hasMessage && state.isWorking -> {
            val interruptLabel = stringResource(R.string.chat_composer_interrupt)
            AmuxEdgeTarget(
                footprint = ComposerDisc,
                onClick = callbacks.onInterrupt,
                contentDescription = interruptLabel,
                modifier = Modifier.testTag(ChatComposerTags.INTERRUPT_BUTTON),
            ) {
                Box(
                    modifier = Modifier
                        .size(ComposerDisc)
                        .clip(CircleShape)
                        .background(colors.ink),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        icon = AmuxIcon.Stop,
                        contentDescription = null,
                        tint = colors.ground,
                        modifier = Modifier.size(IconSize.Control),
                    )
                }
            }
        }
        else -> {
            // A stopped agent that can be resumed takes the message as any
            // other does: sending it starts the agent again with it.
            val resuming = state.composer.mode is Composer.Resume
            val waiting = state.composer.mode is Composer.Waiting
            val enabled = if (resuming) {
                state.canResume && state.hasDraft
            } else {
                state.canSend && state.hasMessage && !waiting
            }
            val sendLabel = stringResource(
                if (state.isWorking) R.string.chat_composer_queue else R.string.chat_composer_send,
            )
            AmuxEdgeTarget(
                footprint = ComposerDisc,
                onClick = if (resuming) callbacks.onResume else callbacks.onSend,
                contentDescription = sendLabel,
                enabled = enabled,
                modifier = Modifier.testTag(ChatComposerTags.SEND_BUTTON),
            ) {
                Box(
                    modifier = Modifier
                        .size(ComposerDisc)
                        .clip(CircleShape)
                        .background(if (enabled) colors.ink else colors.sunken),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        icon = AmuxIcon.Send,
                        contentDescription = null,
                        tint = if (enabled) colors.ground else colors.inkFaint,
                        modifier = Modifier.size(IconSize.Control),
                    )
                }
            }
        }
    }
}

@Composable
internal fun NativeSubagentComposerCard(
    stop: JobStop,
    provider: String?,
    exited: ExitCause?,
    onStop: (key: String) -> Unit,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val runnerTitle = remember(provider) { ChatWords.nativeRunner(provider) }
    val subtitle = remember(exited) {
        if (exited != null) ChatWords.exited(exited) else ChatWords.nativeTakesNoMessages
    }

    AmuxChrome(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(ChatComposerTags.NATIVE_COMPOSER),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.l, vertical = Space.m + Space.xxs),
            verticalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.m),
            ) {
                Icon(
                    icon = AmuxIcon.GitBranch,
                    contentDescription = null,
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Control),
                )
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(Space.xxs),
                ) {
                    Text(
                        text = runnerTitle,
                        style = typography.bodyEmphasis,
                        color = colors.ink,
                    )
                    Text(
                        text = subtitle,
                        style = typography.detail,
                        color = colors.inkMuted,
                    )
                }
                when (stop) {
                    is JobStop.Offered -> {
                        AmuxActionButton(
                            label = stringResource(R.string.chat_composer_native_stop),
                            kind = ActionButtonKind.Outline,
                            onClick = { onStop(stop.key) },
                            modifier = Modifier.testTag(ChatComposerTags.NATIVE_STOP),
                        )
                    }
                    is JobStop.Refused -> {
                        AmuxActionButton(
                            label = stringResource(R.string.chat_composer_native_stop),
                            kind = ActionButtonKind.Outline,
                            onClick = { onStop(stop.key) },
                            modifier = Modifier.testTag(ChatComposerTags.NATIVE_STOP),
                        )
                    }
                    JobStop.Stopping -> {
                        Text(
                            text = stringResource(R.string.chat_composer_native_stopping),
                            style = typography.detail,
                            color = colors.inkMuted,
                            modifier = Modifier.testTag(ChatComposerTags.NATIVE_STOPPING),
                        )
                    }
                    JobStop.Unavailable -> Unit
                }
            }
            if (stop is JobStop.Refused && stop.error.isNotEmpty()) {
                Text(
                    text = stop.error,
                    style = typography.detail,
                    color = colors.removed,
                    modifier = Modifier.testTag(ChatComposerTags.NATIVE_REFUSED),
                )
            }
        }
    }
}

/**
 * The review's chip among the draft's attachments while the agent's review
 * holds drafts: "Review \u00B7 3 comments", and when the agent changed code
 * after they were written, that too. A tap opens the review page; its close
 * mark discards the drafts once the person confirms, since there is no
 * sending without them. Accented apart from the files beside it: it is the
 * person's own work, kept on the agent's computer, not something picked.
 */
@Composable
internal fun ReviewChipView(
    chip: ReviewChip,
    onOpen: () -> Unit,
    onDiscard: () -> Unit,
    modifier: Modifier = Modifier,
    asks: Boolean = true,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val words = ChatWords.reviewChip(chip)
    val spoken = if (chip.moved) "$words, ${ChatWords.REVIEW_CHIP_MOVED}" else words
    val openLabel = stringResource(R.string.review_chip_open)
    val discardLabel = stringResource(R.string.review_discard_drafts)
    val large = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    var confirming by remember { mutableStateOf(false) }
    Row(
        modifier = modifier
            .clip(AmuxShapes.Pill)
            .background(colors.accent.copy(alpha = 0.12f))
            .border(AmuxTheme.metrics.hairline, colors.accent.copy(alpha = 0.35f), AmuxShapes.Pill),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier = Modifier
                .heightIn(min = ThumbTarget.MinSize)
                .clickable(role = Role.Button, onClickLabel = openLabel, onClick = onOpen)
                .semantics(mergeDescendants = true) {
                    contentDescription = spoken
                    if (chip.moved) stateDescription = "moved"
                }
                .testTag(ChatComposerTags.REVIEW_CHIP)
                .padding(start = Space.s + Space.xxs, end = Space.xxs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
        ) {
            Icon(
                icon = AmuxIcon.Review,
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier.size(IconSize.Small),
            )
            Column(modifier = Modifier.weight(1f, fill = false)) {
                if (chip.moved && !large) {
                    Text(
                        text = buildAnnotatedString {
                            withStyle(SpanStyle(color = colors.ink)) { append(words) }
                            withStyle(SpanStyle(color = colors.inkFaint)) { append(" \u00B7 ") }
                            withStyle(SpanStyle(color = colors.inkMuted)) { append(ChatWords.REVIEW_CHIP_MOVED) }
                        },
                        style = typography.caption,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                } else {
                    Text(
                        text = words,
                        style = typography.caption,
                        color = colors.ink,
                        maxLines = if (large) 2 else 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (chip.moved) {
                        Text(
                            text = ChatWords.REVIEW_CHIP_MOVED,
                            style = typography.caption,
                            color = colors.inkMuted,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
        IconButton(
            onClick = { if (asks) confirming = true else onDiscard() },
            modifier = Modifier.testTag(ChatComposerTags.REVIEW_DISCARD),
        ) {
            Icon(
                icon = AmuxIcon.X,
                contentDescription = discardLabel,
                tint = colors.inkFaint,
                modifier = Modifier.size(IconSize.Inline),
            )
        }
    }
    if (confirming) {
        AlertDialog(
            onDismissRequest = { confirming = false },
            containerColor = colors.raised,
            titleContentColor = colors.ink,
            textContentColor = colors.inkMuted,
            title = { Text(text = ChatWords.discardDrafts(chip.comments.toInt()), style = typography.bodyEmphasis) },
            text = { Text(text = ChatWords.DISCARD_DRAFTS_DETAIL, style = typography.detail) },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirming = false
                        onDiscard()
                    },
                    modifier = Modifier.testTag(ChatComposerTags.REVIEW_DISCARD_CONFIRM),
                ) {
                    Text(text = discardLabel, style = typography.bodyEmphasis, color = colors.removed)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirming = false }) {
                    Text(text = stringResource(R.string.action_cancel), style = typography.body, color = colors.inkMuted)
                }
            },
        )
    }
}

/**
 * The draft's markdown shown as it will read, as the terminal shows it: a
 * quote's lines muted with their `>` receding, bold, italic and code in
 * their styles with the marks that ask for them kept and receding, styled as
 * the chat draws the same markdown. Only styles: the text, the caret and the
 * draft's length are the typed ones. The runs are the shared reading every
 * client styles its draft from.
 */
internal class DraftMarkdown(private val faint: Color, private val muted: Color) : OutputTransformation {
    override fun TextFieldBuffer.transformOutput() {
        val length = this.length
        for (run in draftRuns(asCharSequence().toString())) {
            val start = run.start.toInt()
            val end = minOf(run.end.toInt(), length)
            if (start >= end) continue
            val ink = run.ink
            addStyle(
                SpanStyle(
                    color = when {
                        ink.mark || ink.rail -> faint
                        ink.code || ink.quote -> muted
                        else -> Color.Unspecified
                    },
                    fontFamily = if (ink.code) AmuxFonts.Mono else null,
                    fontFeatureSettings = if (ink.code) AmuxFonts.MonoFeatures else null,
                    fontSize = if (ink.code) InlineCodeSize else TextUnit.Unspecified,
                    fontWeight = if (ink.bold) FontWeight.SemiBold else null,
                    fontStyle = if (ink.italic) FontStyle.Italic else null,
                ),
                start,
                end,
            )
        }
    }
}
