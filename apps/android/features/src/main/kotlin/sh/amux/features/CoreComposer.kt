package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.time.Instant
import sh.amux.appcore.Act
import sh.amux.appcore.Lands
import sh.amux.appcore.ComposerAct
import sh.amux.appcore.ComposerView
import sh.amux.appcore.Dictation
import sh.amux.appcore.MessageAct
import sh.amux.appcore.Offer
import sh.amux.appcore.OfferView
import sh.amux.appcore.Picked
import sh.amux.appcore.SendOrStop
import sh.amux.appcore.Tool
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.design.spillTarget
import sh.amux.uistate.Composer
import sh.amux.appcore.Reach
import sh.amux.appcore.Underway
import sh.amux.wire.RouteKind
import sh.amux.wire.ByteKey
import sh.amux.words.ChatNotices
import sh.amux.words.ChatWords
import sh.amux.words.signInDetail

/** What only the app around the chat can do for its composer. */
class ComposerPlatform(
    /** Has the person pick photos or files, and hands over what they picked. */
    val pick: (AttachChoice, picked: (List<Picked>) -> Unit) -> Unit = { _, _ -> },
    /** The system's settings for this app, where the microphone is allowed again. */
    val dictationSettings: () -> Unit = {},
)

/**
 * Where the person writes to the chat's agent, as the core has it: what the
 * core has to say, the messages waiting for the agent's turn and those on
 * their way, the commands what is written matches, and the field with its
 * files, the agent's settings, dictation and the one button. Every control
 * presses one of the core's offers.
 */
@Composable
internal fun CoreComposer(
    chat: ChatMirror,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    open: (Tool) -> Unit,
    blob: (ByteKey) -> ByteArray?,
    platform: ComposerPlatform,
) {
    val composer = chat.composer.value
    val card = chat.agent.value.card
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = Space.m, end = Space.m, top = Space.xs, bottom = Space.s + Space.xxs)
            .testTag(ChatComposerTags.ROOT),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        composer.notice?.let { notice ->
            // Every notice is something that did not happen, so it reads in
            // the failure ink rather than the accent kept for asks.
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = ChatNotices.notice(notice, card?.providerName),
                    style = AmuxTheme.typography.detail,
                    color = colors.removed,
                    modifier = Modifier.weight(1f).padding(horizontal = 6.dp).testTag(ChatComposerTags.NOTICE),
                )
                AmuxEdgeIconButton(
                    icon = AmuxIcon.X,
                    contentDescription = stringResource(R.string.chat_composer_dismiss),
                    onClick = { press(composer.putAwayNotice) },
                )
            }
        }
        val mode = composer.mode
        // A sign-in problem stands above a composer that still sends:
        // sending is how someone who signed in elsewhere tries again.
        composer.signIn?.takeIf { mode !is Composer.Native && mode != Composer.Ended }?.let { signIn ->
            NoticeCard(
                title = ChatWords.needsSignIn(signIn.providerName),
                detail = ChatWords.signInDetail(signIn, host = card?.host.orEmpty()),
                tag = ChatComposerTags.SIGN_IN_NOTICE,
            )
        }
        Waiting(composer, card?.host.orEmpty(), press)
        if (mode !is Composer.Native && composer.commands.isNotEmpty()) {
            SlashMatchesPopup(
                commands = composer.commands.map { it.command },
                onPick = { press(composer.commands[it].pick) },
            )
        }
        when {
            mode is Composer.Native -> NativeSubagentComposerCard(
                stop = mode.stop,
                provider = card?.providerName,
                exited = card?.exitCause,
                onStop = { press(composer.stop) },
            )
            // Its program cannot reopen the conversation: there is nowhere
            // to type, only what says so.
            composer.field == null -> if (mode == Composer.Ended) {
                Text(
                    text = ChatWords.endedForGood(card?.providerName.orEmpty()),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = Space.l, vertical = Space.m + Space.xxs)
                        .testTag(ChatComposerTags.ENDED),
                )
            }
            else -> Writing(chat, composer, press, act, open, blob, platform)
        }
    }
}

/**
 * The messages the agent holds until its turn ends, and this phone's on
 * their way, each acted on where it was typed. The card goes when both are
 * empty.
 */
@Composable
private fun Waiting(composer: ComposerView, host: String, press: (Offer) -> Unit) {
    val queue = composer.queue
    val underway = composer.underway.filter { it.prompt.lands == Lands.QUEUE || it.discard !is OfferView.Hidden }
    if (queue.isEmpty() && underway.isEmpty()) return
    AmuxChrome(modifier = Modifier.fillMaxWidth().testTag(ChatComposerTags.DOCK)) {
        Column(modifier = Modifier.fillMaxWidth()) {
            queue.forEachIndexed { index, queued ->
                if (index > 0) AmuxHairline()
                DockTrayRow(
                    text = ChatWords.line(queued.row.text),
                    state = ChatWords.queued(queued.row),
                    warn = false,
                    icon = AmuxIcon.Clock,
                    modifier = Modifier.testTag(ChatComposerTags.queuedRow(index)),
                ) {
                    if (queued.sendNow !is OfferView.Hidden) {
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.CircleArrowUp,
                            contentDescription = stringResource(R.string.chat_composer_send_now),
                            onClick = { press(queued.sendNow) },
                            modifier = Modifier.testTag(ChatComposerTags.queuedSendNow(index)),
                        )
                    }
                    if (queued.withdraw !is OfferView.Hidden) {
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.Pencil,
                            contentDescription = stringResource(R.string.chat_composer_withdraw),
                            onClick = { press(queued.withdraw) },
                            modifier = Modifier.testTag(ChatComposerTags.queuedWithdraw(index)),
                        )
                    }
                }
            }
            underway.forEachIndexed { index, going ->
                if (index > 0 || queue.isNotEmpty()) AmuxHairline()
                val prompt = going.prompt
                val lost = prompt.underway is Underway.MayNotHaveArrived
                DockTrayRow(
                    text = ChatWords.line(prompt.text),
                    // On its way to the queue, it reads as queued already.
                    state = ChatWords.underway(prompt.underway, host = host) ?: ChatWords.QUEUED,
                    warn = lost,
                    icon = if (lost) AmuxIcon.CircleAlert else AmuxIcon.Clock,
                    modifier = Modifier.testTag(ChatComposerTags.underwayRow(index)),
                ) {
                    if (going.resend !is OfferView.Hidden) {
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.RefreshCw,
                            contentDescription = stringResource(R.string.chat_composer_resend),
                            onClick = { press(going.resend) },
                            modifier = Modifier.testTag(ChatComposerTags.underwayResend(index)),
                        )
                    }
                    if (going.discard !is OfferView.Hidden) {
                        AmuxEdgeIconButton(
                            icon = AmuxIcon.X,
                            contentDescription = stringResource(R.string.chat_composer_discard),
                            onClick = { press(going.discard) },
                            modifier = Modifier.testTag(ChatComposerTags.underwayDiscard(index)),
                        )
                    }
                }
            }
        }
    }
}

/** What the field says while nothing is written in it. */
internal fun messageHint(chat: ChatMirror): String {
    val composer = chat.composer.value
    val card = chat.agent.value.card
    return ChatWords.placeholder(
        composer = composer.mode,
        host = card?.host.orEmpty(),
        reach = card?.hostReach ?: Reach.Online(RouteKind.DIRECT),
        working = composer.button !is SendOrStop.Send,
        // The clock is read only while a limit is reached, the one time the
        // placeholder counts down.
        limit = composer.limit?.let { ChatWords.limitReached(it, now = Instant.now()) },
    )
}

/** The card the message is written in: its files, its words, and the controls under them. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Writing(
    chat: ChatMirror,
    composer: ComposerView,
    offer: (Offer) -> Unit,
    act: (Act) -> Unit,
    open: (Tool) -> Unit,
    blob: (ByteKey) -> ByteArray?,
    platform: ComposerPlatform,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val id = chat.id
    val card = chat.agent.value.card
    val write = { what: MessageAct -> act(Act.Composer(id, ComposerAct.Write(what))) }
    val field = rememberCoreChipField(
        given = { chat.composer.value.field },
        chips = { chat.composer.value.chips },
        typed = { write(MessageAct.Typed(it)) },
        pasted = { text, at -> write(MessageAct.AttachText(text, at)) },
        caretAway = CoreChipField.CaretAway(
            known = { chat.composer.value.caretAway },
            says = { act(Act.Composer(id, ComposerAct.CaretAway(it))) },
        ),
    )
    val caret = { field.state.selection.max.toUInt() }
    // Whatever is pressed is done with all that was written.
    val press = { it: Offer ->
        field.handOver()
        offer(it)
    }
    val placeholder = messageHint(chat)
    val runsOn = chat.card.value?.runsOn
    val controls = runsOn?.controls?.let(ChatWords::chip)
    // At the largest text sizes the model's words get a row of their own:
    // beside the buttons there is room for only a few letters.
    val chipOwnRow = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE
    val chip = @Composable { wraps: Boolean ->
        controls?.let {
            ModelChip(
                chip = it,
                warnsPermission = runsOn.controls.permission?.neverAsks == true,
                provider = card?.provider,
                providerName = card?.providerName.orEmpty(),
                enabled = runsOn.settings.act != null,
                wraps = wraps,
                onClick = { runsOn.settings.act?.let(act) },
            )
        }
    }

    AmuxChrome(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = Space.l, end = Space.l, top = Space.m + Space.xxs, bottom = Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
        ) {
            ChatWords.dictation(composer.dictation)?.let { sentence ->
                Column(
                    modifier = Modifier.padding(bottom = if (composer.dictation == Dictation.DENIED) Space.l else 0.dp),
                    verticalArrangement = Arrangement.spacedBy(Space.xxs),
                ) {
                    Text(text = sentence, style = typography.caption, color = colors.inkMuted)
                    // Refused once, Android stops asking; only its settings
                    // can allow the microphone again.
                    if (composer.dictation == Dictation.DENIED) {
                        Box(
                            modifier = Modifier
                                .spillTarget(spill = Alignment.Bottom)
                                .clickable(role = Role.Button, onClick = platform.dictationSettings)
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
            val attaching = composer.chips.count { it.attaching }
            val comments = composer.comments
            if (attaching > 0 || comments != null) {
                val line = with(LocalDensity.current) { typography.body.lineHeight.toDp() }
                val clearance = (ThumbTarget.MinSize - line - (Space.s + Space.xxs) + Space.xs).coerceAtLeast(0.dp)
                FlowRow(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(bottom = clearance)
                        .testTag(ChatComposerTags.ATTACHMENTS_ROW),
                    horizontalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
                    verticalArrangement = Arrangement.spacedBy(Space.xs + Space.xxs),
                ) {
                    if (attaching > 0) {
                        Text(
                            text = stringResource(R.string.chat_composer_attaching),
                            style = typography.caption,
                            color = colors.inkFaint,
                            modifier = Modifier.align(Alignment.CenterVertically).testTag(ChatComposerTags.ATTACHING),
                        )
                    }
                    comments?.let {
                        ReviewChipView(
                            chip = it,
                            onOpen = { open(Tool.Review) },
                            // The review asks before its drafts go.
                            onDiscard = { chat.review.value?.discard?.let(press) },
                            asks = false,
                            modifier = Modifier.align(Alignment.CenterVertically),
                        )
                    }
                }
            }
            val markdown = remember(colors) { DraftMarkdown(faint = colors.inkFaint, muted = colors.inkMuted) }
            DraftTextField(
                field = field,
                images = blob,
                placeholder = placeholder,
                style = typography.body.copy(color = colors.ink),
                outputTransformation = markdown,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = Space.xxs)
                    .spillTarget(spill = Alignment.Bottom)
                    .semantics { contentDescription = placeholder }
                    .testTag(ChatComposerTags.INPUT_FIELD),
            )
            if (chipOwnRow) chip(true)
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(ComposerGap),
            ) {
                AttachButton(
                    onPick = { choice ->
                        // Where the caret was as they asked, not where it is once they come back.
                        val at = caret()
                        platform.pick(choice) { files -> if (files.isNotEmpty()) write(MessageAct.Attach(files, at)) }
                    },
                )
                // The chip may take all the room between the plus and the
                // controls at the end, and shortens only when that runs out.
                Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                    if (!chipOwnRow) chip(false)
                }
                if (composer.dictate !is OfferView.Hidden) {
                    val listening = composer.dictation == Dictation.STARTING || composer.dictation == Dictation.LISTENING
                    Disc(
                        icon = if (listening) AmuxIcon.Stop else AmuxIcon.Mic,
                        label = stringResource(if (listening) R.string.chat_composer_stop_dictation else R.string.chat_composer_dictate),
                        tint = if (listening) colors.accent else colors.ink,
                        tag = ChatComposerTags.DICTATE_BUTTON,
                        onClick = { press(composer.dictate) },
                    )
                }
                SendOrStopButton(composer.button, press)
            }
        }
    }
}

@Composable
private fun AttachButton(onPick: (AttachChoice) -> Unit) {
    val colors = AmuxTheme.colors
    var open by remember { mutableStateOf(false) }
    Box {
        Disc(
            icon = AmuxIcon.Plus,
            label = stringResource(R.string.chat_composer_attach),
            tint = colors.ink,
            tag = ChatComposerTags.ATTACH_BUTTON,
            onClick = { open = !open },
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for ((choice, icon, label, tag) in listOf(
                Choice(AttachChoice.Photo, AmuxIcon.Image, R.string.chat_composer_attach_photo, ChatComposerTags.ATTACH_MENU_PHOTO),
                Choice(AttachChoice.File, AmuxIcon.FileText, R.string.chat_composer_attach_file, ChatComposerTags.ATTACH_MENU_FILE),
            )) {
                DropdownMenuItem(
                    text = { Text(text = stringResource(label)) },
                    leadingIcon = { Icon(icon = icon, contentDescription = null, tint = colors.ink) },
                    onClick = {
                        open = false
                        onPick(choice)
                    },
                    modifier = Modifier.testTag(tag),
                )
            }
        }
    }
}

private data class Choice(val choice: AttachChoice, val icon: AmuxIcon, val label: Int, val tag: String)

/** A round control of the composer's, its edge on the card's text column. */
@Composable
private fun Disc(icon: AmuxIcon, label: String, tint: Color, tag: String, onClick: () -> Unit) {
    AmuxEdgeTarget(
        footprint = ComposerDisc,
        onClick = onClick,
        contentDescription = label,
        modifier = Modifier.testTag(tag),
    ) {
        Box(
            modifier = Modifier.size(ComposerDisc).clip(CircleShape).background(AmuxTheme.colors.sunken),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon = icon, contentDescription = null, tint = tint, modifier = Modifier.size(IconSize.Control))
        }
    }
}

/** The one button, as the core has it: send, queue for the turn's end, or stop the turn. */
@Composable
private fun SendOrStopButton(button: SendOrStop, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    val (offer, stop, label) = when (button) {
        is SendOrStop.Send -> Triple(button.v1, false, R.string.chat_composer_send)
        is SendOrStop.Queue -> Triple(button.v1, false, R.string.chat_composer_queue)
        is SendOrStop.Stop -> Triple(button.v1, true, R.string.chat_composer_interrupt)
    }
    val enabled = offer.act != null
    AmuxEdgeTarget(
        footprint = ComposerDisc,
        onClick = { press(offer) },
        contentDescription = stringResource(label),
        enabled = enabled,
        modifier = Modifier.testTag(if (stop) ChatComposerTags.INTERRUPT_BUTTON else ChatComposerTags.SEND_BUTTON),
    ) {
        Box(
            modifier = Modifier
                .size(ComposerDisc)
                .clip(CircleShape)
                .background(if (enabled) colors.ink else colors.sunken),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                icon = if (stop) AmuxIcon.Stop else AmuxIcon.Send,
                contentDescription = null,
                tint = if (enabled) colors.ground else colors.inkFaint,
                modifier = Modifier.size(IconSize.Control),
            )
        }
    }
}
