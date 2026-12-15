package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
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
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.appcore.Act
import sh.amux.appcore.AnswerOffer
import sh.amux.appcore.AskField
import sh.amux.appcore.AsksAct
import sh.amux.appcore.AsksView
import sh.amux.appcore.ChatId
import sh.amux.appcore.FormEntry
import sh.amux.appcore.FormFieldView
import sh.amux.appcore.GivenView
import sh.amux.appcore.NoteView
import sh.amux.appcore.Offer
import sh.amux.appcore.QuestionOffers
import sh.amux.appcore.QuestionsView
import sh.amux.appcore.ReplyView
import sh.amux.appcore.SwitchView
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxPanel
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.design.backdrop
import sh.amux.design.thumbTarget
import sh.amux.appcore.AskBody
import sh.amux.appcore.AskCard
import sh.amux.appcore.AskMode
import sh.amux.appcore.CardState
import sh.amux.appcore.Choice
import sh.amux.appcore.ChoiceOutcome
import sh.amux.appcore.FormField
import sh.amux.appcore.FormFieldKind
import sh.amux.uiformat.InlineRun
import sh.amux.appcore.OptionView
import sh.amux.appcore.QuestionAnswerSummary
import sh.amux.appcore.QuestionView
import sh.amux.words.ChatWords

/**
 * The ask the agent waits on, in the composer's place, as the core has it:
 * what it wants, and every answer the core offers to it. Each button
 * presses one of those offers and each field hands its words to the core,
 * which keeps them while the ask is open. [stop] stops the turn, the only
 * way past an ask this build cannot read.
 */
@Composable
internal fun CoreAsk(
    chat: ChatId,
    asks: AsksView,
    stop: Offer,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    modifier: Modifier = Modifier,
) {
    val card = asks.card
    val colors = AmuxTheme.colors
    val typed = { field: AskField -> { words: sh.amux.appcore.Words, rev: ULong -> act(Act.Asks(chat, AsksAct.Typed(card.key, field, words, rev))) } }
    // The way out of the step the person is in, as the screen's own back.
    BackHandler(enabled = asks.back.act != null) { press(asks.back) }
    AmuxPanel(
        modifier = modifier.fillMaxWidth().testTag(AskReviewTags.ASK_CARD),
        shape = RoundedCornerShape(AmuxTheme.metrics.floatRadius),
        color = colors.raised,
        borderColor = colors.hairline,
    ) {
        if (card.state is CardState.Sending) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.l, vertical = Space.m)
                    .testTag(AskReviewTags.ASK_SENDING),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Icon(
                    icon = AmuxIcon.CircleArrowUp,
                    contentDescription = null,
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Control),
                )
                Text(
                    text = stringResource(R.string.ask_sending, ChatWords.headline(card)),
                    style = AmuxTheme.typography.detail,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
            return@AmuxPanel
        }
        Column(
            modifier = Modifier.fillMaxWidth().padding(Space.l),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            AskCardHeader(card = card, onInterrupt = { press(stop) }, interrupts = stop.act != null)
            AskStateBanner(
                state = card.state,
                onResend = { press(asks.resend) },
                onDiscard = { press(asks.discard) },
            )
            if (card.state is CardState.Open || card.state is CardState.Rejected) {
                key(card.key) {
                    val replying = asks.replying
                    val note = asks.note
                    when {
                        asks.mode == AskMode.REPLY_INSTEAD && replying != null ->
                            ReplyStep(replying, asks.back, typed(AskField.Reply), press)
                        asks.mode == AskMode.DENY_NOTE && note != null ->
                            NoteStep(card, note, asks.back, typed(AskField.Note), press)
                        else -> Answering(asks, stop, press, typed)
                    }
                }
            }
        }
    }
}

/** The choice an answer gives, as the card lists it. */
private fun AskCard.choiceOf(outcome: ChoiceOutcome): Int = choices.indexOfFirst { it.outcome == outcome }

private fun AskCard.choice(outcome: ChoiceOutcome): Choice =
    choices.getOrNull(choiceOf(outcome)) ?: Choice(outcome, primary = false, takesNote = false, refuses = false)

/** What the agent asks, with its answers under it. */
@Composable
private fun ColumnScope.Answering(
    asks: AsksView,
    stop: Offer,
    press: (Offer) -> Unit,
    typed: (AskField) -> (sh.amux.appcore.Words, ULong) -> Unit,
) {
    val card = asks.card
    val body = card.body
    val questions = asks.questions
    if (body is AskBody.Question && questions != null) {
        Questions(body.v1, questions, asks.reply, press, typed)
        return
    }
    // The ask's own words scroll over its buttons, which stay. A plan's words
    // are in the chat, so it has none here unless other answers are listed,
    // and an empty column would still take its share of the card's spacing.
    val others = asks.switch == null && asks.others.isNotEmpty()
    if (body !is AskBody.Plan || others) Column(
        modifier = Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        when (body) {
            is AskBody.Command, is AskBody.Edit, is AskBody.Tool -> PermissionSubject(card)
            is AskBody.Form -> {
                if (body.message.isNotEmpty()) AskWhyText(text = body.message)
                body.fields.zip(asks.form).forEachIndexed { at, (field, view) ->
                    FormFieldEntry(field, view, typed(AskField.Form(at.toUInt())), press)
                }
            }
            is AskBody.Link -> {
                if (body.message.isNotEmpty()) AskWhyText(text = body.message)
                AskSubjectBox(text = body.url, maxLines = 3)
                asks.link?.onlyOn?.let { AskWhyText(text = stringResource(R.string.ask_link_only_on, it)) }
            }
            is AskBody.Access -> AccessFacts(body)
            AskBody.Unknown -> AskWhyText(text = stringResource(R.string.ask_unknown))
            is AskBody.Plan, is AskBody.Question -> Unit
        }
        // Approving some other way than the main answer, such as a
        // permission's wider scopes. Where a switch chooses between them,
        // only it does.
        if (others) {
            for (other in asks.others) {
                val at = card.choiceOf(other.outcome)
                val row = ChatWords.scopeRow(card.choice(other.outcome))
                AskScopeChoiceRow(
                    title = row.title,
                    detail = row.detail,
                    onClick = { press(other.press) },
                    modifier = Modifier.testTag(AskReviewTags.askChoice(at)),
                )
            }
        }
    }
    asks.switch?.let { Switch(card, it, press) }
    // The only way to approve a plan also changes the permission mode: no
    // switch to offer, so say what Approve will do in its place.
    val approves = asks.main?.outcome as? ChoiceOutcome.ApprovePlan
    if (asks.switch == null && approves != null && approves.mode.isNotEmpty()) {
        Text(
            text = stringResource(R.string.ask_plan_switches, approves.modeName.ifEmpty { approves.mode }),
            style = AmuxTheme.typography.detail,
            color = AmuxTheme.colors.inkMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.testTag(AskReviewTags.ASK_PLAN_SWITCHES),
        )
    }
    val link = asks.link
    if (link != null && !link.opened && link.open.act != null) {
        AmuxActionButton(
            label = stringResource(R.string.ask_link_open),
            kind = ActionButtonKind.Primary,
            fillWidth = true,
            onClick = { press(link.open) },
            modifier = Modifier.testTag(AskReviewTags.ASK_LINK_OPEN),
        )
    }
    if (body == AskBody.Unknown) {
        AmuxActionButton(
            label = stringResource(R.string.ask_interrupt),
            kind = ActionButtonKind.Outline,
            fillWidth = true,
            enabled = stop.act != null,
            onClick = { press(stop) },
            modifier = Modifier.testTag(AskReviewTags.ASK_STOP),
        )
        return
    }
    AskButtonPair(buttons = answers(asks, press))
    ReplyInstead(asks.reply, press)
}

/** The expected answer first, then the ways to turn it down. */
private fun answers(asks: AsksView, press: (Offer) -> Unit): List<@Composable () -> Unit> = buildList {
    val card = asks.card
    asks.main?.let { main ->
        add {
            val (label, tag) = when (card.body) {
                is AskBody.Plan -> stringResource(R.string.ask_plan_approve) to AskReviewTags.ASK_PLAN_APPROVE
                is AskBody.Access -> stringResource(R.string.ask_access_grant) to AskReviewTags.ASK_GRANT
                is AskBody.Form -> stringResource(R.string.ask_form_submit) to AskReviewTags.ASK_SUBMIT
                else -> ChatWords.button(card.choice(main.outcome)) to AskReviewTags.askChoice(card.choiceOf(main.outcome))
            }
            // A link's Done leads only once the link has been opened.
            val opened = asks.link?.opened ?: true
            AmuxActionButton(
                label = label,
                kind = if (opened) ActionButtonKind.Primary else ActionButtonKind.Outline,
                fillWidth = true,
                enabled = main.press.act != null,
                onClick = { press(main.press) },
                modifier = Modifier.testTag(tag),
            )
        }
    }
    if (asks.refuse.act != null) {
        add {
            AmuxActionButton(
                label = stringResource(R.string.ask_deny_ellipsis),
                kind = ActionButtonKind.Outline,
                fillWidth = true,
                onClick = { press(asks.refuse) },
                modifier = Modifier.testTag(AskReviewTags.ASK_DENY),
            )
        }
    } else {
        for (refusal in asks.refusals) {
            add { Answer(card, refusal, ActionButtonKind.Outline, press) }
        }
    }
}

@Composable
private fun Answer(card: AskCard, answer: AnswerOffer, kind: ActionButtonKind, press: (Offer) -> Unit) {
    AmuxActionButton(
        label = ChatWords.button(card.choice(answer.outcome)),
        kind = kind,
        fillWidth = true,
        enabled = answer.press.act != null,
        onClick = { press(answer.press) },
        modifier = Modifier.testTag(AskReviewTags.askChoice(card.choiceOf(answer.outcome))),
    )
}

/** What an approval does besides, which the person may turn on or off. */
@Composable
private fun Switch(card: AskCard, switch: SwitchView, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    if (card.body is AskBody.Access) {
        // How long a grant lasts: this turn, or the session.
        val howLong = stringResource(R.string.ask_access_how_long)
        AmuxSegmentedChoice(
            options = listOf(false, true),
            selected = switch.on,
            label = { session ->
                stringResource(if (session) R.string.ask_access_this_session else R.string.ask_access_this_turn)
            },
            onSelect = { session -> if (session != switch.on) press(switch.turn) },
            tag = { session -> if (session) AskReviewTags.ASK_GRANT_SESSION else AskReviewTags.ASK_GRANT_TURN },
            enabled = switch.turn.act != null,
            modifier = Modifier.semantics { contentDescription = howLong },
        )
        return
    }
    // One stop for TalkBack: the switch's words and its state.
    AmuxSwitchRow(
        checked = switch.on,
        onCheckedChange = { press(switch.turn) },
        enabled = switch.turn.act != null,
        modifier = Modifier.fillMaxWidth().testTag(AskReviewTags.ASK_PLAN_SWITCH),
        contentPadding = PaddingValues(vertical = Space.xs),
        colors = amuxSwitchColors(),
        spacing = Space.s,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = ChatWords.planSwitch(card.choice(switch.with)),
                style = AmuxTheme.typography.body,
                color = colors.ink,
            )
            Text(
                text = stringResource(R.string.ask_plan_as_work_starts),
                style = AmuxTheme.typography.monoSmall,
                color = colors.inkMuted,
            )
        }
    }
}

@Composable
private fun ReplyInstead(reply: Offer, press: (Offer) -> Unit) {
    if (reply.act == null) return
    TextButton(
        onClick = { press(reply) },
        modifier = Modifier.testTag(AskReviewTags.ASK_REPLY_LINK),
        contentPadding = PaddingValues(horizontal = Space.xs, vertical = Space.xs),
    ) {
        Text(
            text = stringResource(R.string.ask_question_reply_instead),
            style = AmuxTheme.typography.bodyEmphasis,
            color = AmuxTheme.colors.ink,
        )
    }
}

/** A step's title with its way back. */
@Composable
private fun StepHead(title: String?, back: Offer, backTag: String, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        if (title != null) {
            Text(
                text = title,
                style = AmuxTheme.typography.caption,
                color = colors.inkMuted,
                modifier = Modifier.weight(1f),
            )
        } else {
            Spacer(modifier = Modifier.weight(1f))
        }
        TextButton(onClick = { press(back) }, modifier = Modifier.testTag(backTag)) {
            Text(
                text = stringResource(R.string.action_back),
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
            )
        }
    }
}

/** Words written on the ask, which the core keeps. */
@Composable
private fun AskWriting(
    given: GivenView,
    typed: (sh.amux.appcore.Words, ULong) -> Unit,
    label: String,
    tag: String,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    lines: IntRange = 1..1,
    secret: Boolean = false,
    isError: Boolean = false,
) {
    val field = rememberCoreField(given = { given }, typed = typed)
    AmuxField(
        value = field.value,
        onValueChange = field::edited,
        placeholder = placeholder ?: label,
        singleLine = lines.last == 1,
        minLines = lines.first,
        maxLines = lines.last,
        isError = isError,
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        modifier = modifier
            .fillMaxWidth()
            .semantics { contentDescription = label }
            .testTag(tag),
    )
}

/** Turning it down, with the note that goes with the refusal where one may. */
@Composable
private fun NoteStep(
    card: AskCard,
    note: NoteView,
    back: Offer,
    typed: (sh.amux.appcore.Words, ULong) -> Unit,
    press: (Offer) -> Unit,
) {
    val heading = stringResource(
        if (note.required) R.string.ask_note_what_should_change else R.string.ask_note_why_optional,
    )
    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        StepHead(title = heading.takeIf { note.field != null }, back = back, backTag = AskReviewTags.ASK_NOTE_BACK, press = press)
        note.field?.let { given ->
            AskWriting(
                given = given,
                typed = typed,
                label = heading,
                placeholder = stringResource(R.string.ask_note_placeholder),
                lines = 2..5,
                tag = AskReviewTags.ASK_NOTE,
            )
        }
        val refusals = listOf(note.send) + note.others
        AskButtonPair(
            buttons = refusals.map { refusal ->
                @Composable {
                    AmuxActionButton(
                        label = ChatWords.choice(card.choice(refusal.outcome).copy(takesNote = false)),
                        kind = if (refusal == note.send) ActionButtonKind.Primary else ActionButtonKind.Outline,
                        fillWidth = true,
                        enabled = refusal.press.act != null,
                        onClick = { press(refusal.press) },
                        modifier = Modifier.testTag(AskReviewTags.askChoice(card.choiceOf(refusal.outcome))),
                    )
                }
            },
        )
    }
}

/** The person's own words in place of an answer. */
@Composable
private fun ReplyStep(
    reply: ReplyView,
    back: Offer,
    typed: (sh.amux.appcore.Words, ULong) -> Unit,
    press: (Offer) -> Unit,
) {
    val title = stringResource(R.string.ask_question_reply_title)
    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.m)) {
        StepHead(title = title, back = back, backTag = AskReviewTags.ASK_REPLY_BACK, press = press)
        AskWriting(given = reply.field, typed = typed, label = title, lines = 2..5, tag = AskReviewTags.ASK_REPLY_INPUT)
        AmuxActionButton(
            label = stringResource(R.string.ask_question_reply_send),
            kind = ActionButtonKind.Primary,
            fillWidth = true,
            enabled = reply.send.act != null,
            onClick = { press(reply.send) },
            modifier = Modifier.testTag(AskReviewTags.ASK_REPLY_SEND),
        )
    }
}

/** The questions, one after another, then all the answers before they go. */
@Composable
private fun ColumnScope.Questions(
    asked: List<QuestionView>,
    questions: QuestionsView,
    reply: Offer,
    press: (Offer) -> Unit,
    typed: (AskField) -> (sh.amux.appcore.Words, ULong) -> Unit,
) {
    val reviewing = questions.reviewing
    val step = questions.step.toInt()
    if (asked.size > 1) {
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(Space.xs),
        ) {
            asked.zip(questions.each).forEachIndexed { at, (question, offers) ->
                QuestionStepChip(
                    title = question.header.ifEmpty { stringResource(R.string.ask_question_step_number, at + 1) },
                    current = !reviewing && step == at,
                    done = offers.summary != QuestionAnswerSummary.Unanswered,
                    onClick = { press(offers.go) },
                    modifier = Modifier.testTag(AskReviewTags.askStep(at)),
                )
            }
            if (questions.review.act != null) {
                QuestionStepChip(
                    title = stringResource(R.string.ask_question_review_step),
                    current = reviewing,
                    done = false,
                    onClick = { press(questions.review) },
                    modifier = Modifier.testTag(AskReviewTags.ASK_STEP_REVIEW),
                )
            }
        }
    }
    if (reviewing) {
        Column(
            modifier = Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            asked.zip(questions.each).forEachIndexed { at, (question, offers) ->
                AnswerSummary(question, offers, press, Modifier.testTag(AskReviewTags.askReview(at)))
            }
        }
        AmuxActionButton(
            label = stringResource(R.string.ask_question_send_answers),
            kind = ActionButtonKind.Primary,
            fillWidth = true,
            enabled = questions.send.act != null,
            onClick = { press(questions.send) },
            modifier = Modifier.testTag(AskReviewTags.ASK_SEND),
        )
    } else {
        val question = asked.getOrNull(step)
        val offers = questions.each.getOrNull(step)
        if (question != null && offers != null) {
            key(step) {
                Question(question, offers, step.toUInt(), press, typed)
            }
            val picked = offers.options.count { it.picked }
            val nextLabel = when {
                question.multiSelect && picked > 0 -> stringResource(
                    if (asked.size == 1) R.string.ask_question_send_selected else R.string.ask_question_next_selected,
                    picked,
                )
                asked.size == 1 -> stringResource(R.string.ask_question_send)
                else -> stringResource(R.string.ask_question_next)
            }
            AskButtonPair(
                primary = if (!questions.pickingAnswers || offers.other != null) {
                    {
                        AmuxActionButton(
                            label = nextLabel,
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            enabled = offers.next.act != null,
                            onClick = { press(offers.next) },
                            modifier = Modifier.testTag(AskReviewTags.ASK_NEXT),
                        )
                    }
                } else {
                    null
                },
                secondary = {
                    AmuxActionButton(
                        label = stringResource(R.string.ask_question_skip),
                        kind = ActionButtonKind.Outline,
                        fillWidth = true,
                        enabled = offers.skip.act != null,
                        onClick = { press(offers.skip) },
                        modifier = Modifier.testTag(AskReviewTags.ASK_SKIP),
                    )
                },
            )
        }
    }
    ReplyInstead(reply, press)
}

/** One question in front: its options to pick, room for another answer and for a note. */
@Composable
private fun ColumnScope.Question(
    question: QuestionView,
    offers: QuestionOffers,
    at: UInt,
    press: (Offer) -> Unit,
    typed: (AskField) -> (sh.amux.appcore.Words, ULong) -> Unit,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        SelectionContainer {
            Text(
                text = rememberInlineWords(question.questionRuns),
                style = AmuxTheme.typography.body,
                color = colors.ink,
                modifier = Modifier.testTag(AskReviewTags.ASK_QUESTION),
            )
        }
        offers.preview?.toInt()?.let { question.options.getOrNull(it) }?.let { option ->
            Column(
                modifier = Modifier.fillMaxWidth().testTag(AskReviewTags.ASK_PREVIEW),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                Text(
                    text = rememberInlineWords(option.labelRuns, workingNote = true),
                    style = AmuxTheme.typography.caption,
                    color = colors.inkMuted,
                )
                AskSubjectBox(text = option.preview, maxLines = 8)
            }
        }
        Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            question.options.zip(offers.options).forEachIndexed { position, (option, offer) ->
                QuestionOptionRow(
                    option = option,
                    multi = question.multiSelect,
                    isSelected = offer.picked,
                    onClick = { press(offer.pick) },
                    modifier = Modifier.testTag(AskReviewTags.askOption(position)),
                )
            }
            val other = offers.other
            if (other != null) {
                AskWriting(
                    given = other,
                    typed = typed(AskField.Other(at)),
                    label = stringResource(R.string.ask_question_something_else),
                    secret = question.secret,
                    tag = AskReviewTags.ASK_OTHER_INPUT,
                )
            } else if (offers.somethingElse.act != null) {
                val label = stringResource(R.string.ask_question_something_else_ellipsis)
                QuestionOptionRow(
                    // The app's own words, which hold no markup.
                    option = OptionView(
                        label = label,
                        description = "",
                        preview = "",
                        recommended = false,
                        labelRuns = listOf(
                            InlineRun(text = label, strong = false, emphasis = false, strikethrough = false, code = false),
                        ),
                        descriptionRuns = emptyList(),
                    ),
                    multi = question.multiSelect,
                    isSelected = false,
                    quiet = true,
                    onClick = { press(offers.somethingElse) },
                    modifier = Modifier.testTag(AskReviewTags.ASK_OPTION_OTHER),
                )
            }
        }
        val note = offers.note
        if (note != null) {
            AskWriting(
                given = note,
                typed = typed(AskField.QuestionNote(at)),
                label = stringResource(R.string.ask_question_note_placeholder),
                lines = 1..4,
                tag = AskReviewTags.askQuestionNote(at.toInt()),
            )
        } else if (offers.addNote.act != null) {
            TextButton(
                onClick = { press(offers.addNote) },
                // Clear of the buttons below, so the two targets don't overlap.
                modifier = Modifier.padding(bottom = Space.s).testTag(AskReviewTags.askAddNote(at.toInt())),
                contentPadding = PaddingValues(horizontal = Space.xs, vertical = Space.xs),
            ) {
                Text(
                    text = stringResource(R.string.ask_question_add_note),
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = colors.ink,
                )
            }
        }
    }
}

/** A question's answer, among all of them before they go: a way back to it. */
@Composable
private fun AnswerSummary(question: QuestionView, offers: QuestionOffers, press: (Offer) -> Unit, modifier: Modifier) {
    val colors = AmuxTheme.colors
    val words = rememberInlineWords(question.questionRuns, workingNote = true)
    val heading = if (question.header.isEmpty()) words else AnnotatedString("${question.header} · ") + words
    val decided = offers.summary != QuestionAnswerSummary.Unanswered
    val noteText = offers.note?.words?.text?.trim().orEmpty()
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
            .background(colors.sunken)
            .clickable(role = Role.Button) { press(offers.go) }
            .heightIn(min = ThumbTarget.MinSize)
            .padding(horizontal = Space.m, vertical = Space.s)
            // Whether this step is done, as the other clients report it;
            // the summary says it aloud.
            .semantics {
                reportedValue = when (offers.summary) {
                    QuestionAnswerSummary.Unanswered -> "open"
                    QuestionAnswerSummary.Skipped -> "skipped"
                    else -> "answered"
                }
            },
        verticalArrangement = Arrangement.spacedBy(Space.xxs),
    ) {
        Text(
            text = heading,
            style = AmuxTheme.typography.detail,
            color = colors.inkMuted,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            text = summaryText(offers.summary),
            style = AmuxTheme.typography.bodyEmphasis,
            color = if (decided) colors.ink else colors.accent,
        )
        if (noteText.isNotEmpty()) {
            Text(
                text = stringResource(R.string.ask_question_note_prefix, noteText),
                style = AmuxTheme.typography.caption,
                color = colors.inkMuted,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** A form's field, over the schema's field and the core's entry for it. */
@Composable
private fun FormFieldEntry(
    field: FormField,
    view: FormFieldView,
    typed: (sh.amux.appcore.Words, ULong) -> Unit,
    press: (Offer) -> Unit,
) {
    val colors = AmuxTheme.colors
    val label = if (field.required) stringResource(R.string.ask_form_required_label, field.title) else field.title
    val options = when (val kind = field.kind) {
        is FormFieldKind.Choice -> kind.options
        is FormFieldKind.Many -> kind.options
        else -> emptyList()
    }
    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        val entry = view.entry
        if (entry !is FormEntry.Toggle) {
            Text(text = label, style = AmuxTheme.typography.detail, color = colors.inkMuted)
            if (field.description.isNotEmpty()) {
                Text(text = field.description, style = AmuxTheme.typography.caption, color = colors.inkFaint)
            }
        }
        when (entry) {
            is FormEntry.Text -> AskWriting(
                given = entry.v1,
                typed = typed,
                label = label,
                placeholder = field.title,
                isError = view.problem != null,
                tag = AskReviewTags.askField(field.name),
            )
            is FormEntry.Toggle -> AmuxSwitchRow(
                checked = entry.on,
                onCheckedChange = { press(entry.turn) },
                enabled = entry.turn.act != null,
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
                    // What the field will answer, as the other clients
                    // report it; TalkBack hears the switch's own state.
                    .semantics { reportedValue = entry.on.toString() }
                    .testTag(AskReviewTags.askField(field.name)),
                contentPadding = PaddingValues(vertical = Space.xs),
                colors = amuxSwitchColors(),
                spacing = Space.s,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(text = field.title.ifEmpty { field.name }, style = AmuxTheme.typography.body, color = colors.ink)
                    if (field.description.isNotEmpty()) {
                        Text(text = field.description, style = AmuxTheme.typography.caption, color = colors.inkMuted)
                    }
                }
            }
            is FormEntry.OneOf -> OneOf(field, label, options, entry, press)
            is FormEntry.AnyOf -> Column(
                modifier = Modifier
                    .fillMaxWidth()
                    // The options picked, one a line, as the other clients
                    // report them; each checkbox speaks its own.
                    .semantics {
                        reportedValue = options.filterIndexed { at, _ -> entry.options.getOrNull(at)?.picked == true }
                            .joinToString("\n")
                    }
                    .testTag(AskReviewTags.askField(field.name)),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                options.zip(entry.options).forEachIndexed { at, (option, offer) ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
                            // The row is the one control, so TalkBack reads
                            // the option and its state as one stop.
                            .toggleable(value = offer.picked, role = Role.Checkbox, enabled = offer.pick.act != null) {
                                press(offer.pick)
                            }
                            .heightIn(min = ThumbTarget.MinSize)
                            .padding(horizontal = Space.xs)
                            .testTag(AskReviewTags.askFieldChoice(field.name, at)),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Checkbox(
                            checked = offer.picked,
                            onCheckedChange = null,
                            colors = CheckboxDefaults.colors(
                                checkedColor = colors.ink,
                                uncheckedColor = colors.inkMuted,
                                checkmarkColor = colors.ground,
                            ),
                        )
                        Text(text = option, style = AmuxTheme.typography.body, color = colors.ink)
                    }
                }
            }
        }
        view.problem?.let { problem ->
            Text(
                text = ChatWords.fieldProblem(problem),
                style = AmuxTheme.typography.detail,
                color = colors.accent,
                modifier = Modifier.testTag(AskReviewTags.askFieldProblem(field.name)),
            )
        }
    }
}

/** One of a form field's options, picked from a menu under it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun OneOf(field: FormField, label: String, options: List<String>, entry: FormEntry.OneOf, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    var expanded by remember(field.name) { mutableStateOf(false) }
    val chosen = entry.options.indexOfFirst { it.picked }.takeIf { it >= 0 }
    val chosenLabel = chosen?.let { options.getOrNull(it) } ?: stringResource(R.string.ask_form_choose)
    val shape = RoundedCornerShape(AmuxTheme.metrics.controlRadius)
    ExposedDropdownMenuBox(
        expanded = expanded,
        onExpandedChange = { expanded = it },
        modifier = Modifier.fillMaxWidth(),
    ) {
        // Drawn as the text fields beside it are: the same fill, edge,
        // height and text inset.
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable)
                .thumbTarget()
                .heightIn(min = AmuxFieldHeight)
                .clip(shape)
                .background(AmuxTheme.backdrop)
                .border(AmuxTheme.metrics.hairline, colors.hairline, shape)
                .semantics {
                    contentDescription = label
                    stateDescription = chosenLabel
                    // Unchosen reads empty, not the prompt to choose.
                    reportedValue = chosen?.let { options.getOrNull(it) }.orEmpty()
                }
                .padding(horizontal = Space.l, vertical = Space.s)
                .testTag(AskReviewTags.askField(field.name)),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = chosenLabel,
                style = AmuxTheme.typography.body,
                color = if (chosen != null) colors.ink else colors.inkMuted,
                modifier = Modifier.weight(1f),
            )
            Icon(
                icon = if (expanded) AmuxIcon.ChevronUp else AmuxIcon.ChevronDown,
                contentDescription = null,
                tint = colors.inkMuted,
                modifier = Modifier.size(IconSize.Control),
            )
        }
        ExposedDropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }, containerColor = colors.raised) {
            options.zip(entry.options).forEachIndexed { at, (option, offer) ->
                DropdownMenuItem(
                    text = { Text(text = option, style = AmuxTheme.typography.body, color = colors.ink) },
                    enabled = offer.pick.act != null,
                    onClick = {
                        expanded = false
                        press(offer.pick)
                    },
                    modifier = Modifier.testTag(AskReviewTags.askFieldChoice(field.name, at)),
                )
            }
        }
    }
}
