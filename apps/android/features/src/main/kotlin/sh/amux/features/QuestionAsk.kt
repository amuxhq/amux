package sh.amux.features

import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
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
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.design.backdrop
import sh.amux.design.thumbTarget
import sh.amux.appcore.AskDraft
import sh.amux.appcore.AskEvent
import sh.amux.appcore.AskMode
import sh.amux.appcore.AskViewState
import sh.amux.uiformat.InlineRun
import sh.amux.appcore.OptionView
import sh.amux.appcore.QuestionAnswerSummary
import sh.amux.appcore.QuestionView
import sh.amux.appcore.StepAdvance

@Composable
internal fun QuestionAskSection(
    cardKey: String,
    questions: List<QuestionView>,
    draft: AskDraft,
    view: AskViewState,
    dispatch: (AskEvent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val qView = view.questions ?: return
    val count = questions.size
    val replying = view.mode == AskMode.REPLY_INSTEAD
    val reviewing = qView.reviewing
    val step = qView.step

    BackHandler(enabled = replying || reviewing || step > 0u) {
        dispatch(AskEvent.StepBack)
    }

    val colors = AmuxTheme.colors
    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        if (replying) {
            val replyTitle = stringResource(R.string.ask_question_reply_title)
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = replyTitle,
                    style = AmuxTheme.typography.caption,
                    color = colors.inkMuted,
                    modifier = Modifier.weight(1f),
                )
                TextButton(
                    onClick = { dispatch(AskEvent.CloseReply) },
                    modifier = Modifier.testTag(AskReviewTags.ASK_REPLY_BACK),
                ) {
                    Text(
                        text = stringResource(R.string.action_back),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                    )
                }
            }
            AmuxField(
                value = draft.reply,
                onValueChange = { dispatch(AskEvent.SetReply(it)) },
                singleLine = false,
                minLines = 2,
                maxLines = 5,
                modifier = Modifier
                    .fillMaxWidth()
                    .semantics { contentDescription = replyTitle }
                    .testTag(AskReviewTags.ASK_REPLY_INPUT),
            )
            AmuxActionButton(
                label = stringResource(R.string.ask_question_reply_send),
                kind = ActionButtonKind.Primary,
                fillWidth = true,
                enabled = view.canSendReply,
                onClick = { dispatch(AskEvent.SendReply) },
                modifier = Modifier.testTag(AskReviewTags.ASK_REPLY_SEND),
            )
        } else {
            if (qView.showSteps) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(Space.xs),
                ) {
                    questions.forEachIndexed { index, q ->
                        val title = q.header.ifEmpty {
                            stringResource(R.string.ask_question_step_number, index + 1)
                        }
                        val stepState = qView.steps.getOrNull(index)
                        QuestionStepChip(
                            title = title,
                            current = !reviewing && step == index.toUInt(),
                            done = stepState?.decided == true,
                            onClick = { dispatch(AskEvent.GoToStep(index.toUInt())) },
                            modifier = Modifier.testTag(AskReviewTags.askStep(index)),
                        )
                    }
                    QuestionStepChip(
                        title = stringResource(R.string.ask_question_review_step),
                        current = reviewing,
                        done = false,
                        onClick = { dispatch(AskEvent.GoToReview) },
                        modifier = Modifier.testTag(AskReviewTags.ASK_STEP_REVIEW),
                    )
                }
            }

            if (reviewing) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f, fill = false)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    questions.forEachIndexed { index, q ->
                        val stepState = qView.steps.getOrNull(index)
                        val summary = summaryText(stepState?.summary ?: QuestionAnswerSummary.Unanswered)
                        val question = rememberInlineWords(q.questionRuns, workingNote = true)
                        val heading = if (q.header.isEmpty()) question else AnnotatedString("${q.header} · ") + question
                        val noteText = draft.questions.getOrNull(index)?.note?.trim().orEmpty()
                        val decided = stepState?.decided == true
                        val answered = stepState?.answered == true
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
                                .background(colors.sunken)
                                .clickable(role = Role.Button) {
                                    dispatch(AskEvent.GoToStep(index.toUInt()))
                                }
                                .heightIn(min = ThumbTarget.MinSize)
                                .padding(horizontal = Space.m, vertical = Space.s)
                                // Whether this step is done, as the other
                                // clients report it; the summary says it aloud.
                                .semantics {
                                    reportedValue = when {
                                        answered -> "answered"
                                        decided -> "skipped"
                                        else -> "open"
                                    }
                                }
                                .testTag(AskReviewTags.askReview(index)),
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
                                text = summary,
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
                }

                AmuxActionButton(
                    label = stringResource(R.string.ask_question_send_answers),
                    kind = ActionButtonKind.Primary,
                    fillWidth = true,
                    enabled = qView.canSendAll,
                    onClick = { dispatch(AskEvent.SubmitQuestions) },
                    modifier = Modifier.testTag(AskReviewTags.ASK_SEND),
                )
            } else if (step.toInt() in questions.indices) {
                val index = step
                val indexInt = index.toInt()
                val currentQuestion = questions[indexInt]
                val stepState = qView.steps.getOrNull(indexInt)
                val item = draft.questions.getOrNull(indexInt)
                val pickedSet = item?.picked?.toSet().orEmpty()
                val bodyScrollState = key(cardKey, index) { rememberScrollState() }

                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f, fill = false)
                        .verticalScroll(bodyScrollState),
                    verticalArrangement = Arrangement.spacedBy(Space.m),
                ) {
                    SelectionContainer {
                        Text(
                            text = rememberInlineWords(currentQuestion.questionRuns),
                            style = AmuxTheme.typography.body,
                            color = colors.ink,
                            modifier = Modifier.testTag(AskReviewTags.ASK_QUESTION),
                        )
                    }

                    val previewOptionIndex = stepState?.previewOption?.toInt()
                    if (previewOptionIndex != null && previewOptionIndex in currentQuestion.options.indices) {
                        val option = currentQuestion.options[previewOptionIndex]
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .testTag(AskReviewTags.ASK_PREVIEW),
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

                    Column(
                        modifier = Modifier.fillMaxWidth(),
                        verticalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        currentQuestion.options.forEachIndexed { position, option ->
                            val isSelected = position.toUInt() in pickedSet
                            QuestionOptionRow(
                                option = option,
                                multi = currentQuestion.multiSelect,
                                isSelected = isSelected,
                                onClick = {
                                    dispatch(
                                        AskEvent.ToggleOption(
                                            question = index,
                                            option = position.toUInt(),
                                            autoAdvance = true,
                                            advance = StepAdvance.SEQUENTIAL,
                                        ),
                                    )
                                },
                                modifier = Modifier.testTag(AskReviewTags.askOption(position)),
                            )
                        }

                        if (currentQuestion.allowOther) {
                            val otherValue = item?.other
                            if (otherValue != null) {
                                val otherLabel = stringResource(R.string.ask_question_something_else)
                                AmuxField(
                                    value = otherValue,
                                    onValueChange = { typed ->
                                        dispatch(AskEvent.SetOther(question = index, text = typed))
                                    },
                                    placeholder = otherLabel,
                                    visualTransformation = if (currentQuestion.secret) {
                                        PasswordVisualTransformation()
                                    } else {
                                        VisualTransformation.None
                                    },
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .semantics { contentDescription = otherLabel }
                                        .testTag(AskReviewTags.ASK_OTHER_INPUT),
                                )
                            } else {
                                QuestionOptionRow(
                                    option = stringResource(R.string.ask_question_something_else_ellipsis).let { label ->
                                        // The app's own words, which hold no markup.
                                        OptionView(
                                            label = label,
                                            description = "",
                                            preview = "",
                                            recommended = false,
                                            labelRuns = listOf(
                                                InlineRun(
                                                    text = label,
                                                    strong = false,
                                                    emphasis = false,
                                                    strikethrough = false,
                                                    code = false,
                                                ),
                                            ),
                                            descriptionRuns = emptyList(),
                                        )
                                    },
                                    multi = currentQuestion.multiSelect,
                                    isSelected = false,
                                    quiet = true,
                                    onClick = { dispatch(AskEvent.OpenOther(question = index)) },
                                    modifier = Modifier.testTag(AskReviewTags.ASK_OPTION_OTHER),
                                )
                            }
                        }
                    }

                    if (item?.noteOpen == true) {
                        val notePlaceholder = stringResource(R.string.ask_question_note_placeholder)
                        AmuxField(
                            value = item.note,
                            onValueChange = { typed ->
                                dispatch(AskEvent.SetQuestionNote(question = index, text = typed))
                            },
                            placeholder = notePlaceholder,
                            singleLine = false,
                            minLines = 1,
                            maxLines = 4,
                            modifier = Modifier
                                .fillMaxWidth()
                                .semantics { contentDescription = notePlaceholder }
                                .testTag(AskReviewTags.askQuestionNote(indexInt)),
                        )
                    } else {
                        TextButton(
                            onClick = { dispatch(AskEvent.OpenQuestionNote(question = index)) },
                            // Clear of the buttons below, so the two
                            // targets don't overlap.
                            modifier = Modifier
                                .padding(bottom = Space.s)
                                .testTag(AskReviewTags.askAddNote(indexInt)),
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

                val isTypingOther = item?.other != null
                val selectedCount = pickedSet.size
                val singleQuestion = count == 1
                val nextLabel = when {
                    currentQuestion.multiSelect && selectedCount > 0 -> stringResource(
                        if (singleQuestion) R.string.ask_question_send_selected else R.string.ask_question_next_selected,
                        selectedCount,
                    )
                    singleQuestion -> stringResource(R.string.ask_question_send)
                    else -> stringResource(R.string.ask_question_next)
                }

                AskButtonPair(
                    primary = if (!qView.tapAnswers || isTypingOther) {
                        {
                            AmuxActionButton(
                                label = nextLabel,
                                kind = ActionButtonKind.Primary,
                                fillWidth = true,
                                enabled = stepState?.canAdvance == true,
                                onClick = {
                                    dispatch(
                                        AskEvent.AdvanceQuestion(
                                            question = index,
                                            allowEmptyMulti = false,
                                            advance = StepAdvance.SEQUENTIAL,
                                        ),
                                    )
                                },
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
                            onClick = {
                                dispatch(
                                    AskEvent.SkipQuestion(
                                        question = index,
                                        advance = StepAdvance.SEQUENTIAL,
                                    ),
                                )
                            },
                            modifier = Modifier.testTag(AskReviewTags.ASK_SKIP),
                        )
                    },
                )
            }

            TextButton(
                onClick = { dispatch(AskEvent.OpenReply) },
                modifier = Modifier.testTag(AskReviewTags.ASK_REPLY_LINK),
                contentPadding = PaddingValues(horizontal = Space.xs, vertical = Space.xs),
            ) {
                Text(
                    text = stringResource(R.string.ask_question_reply_instead),
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = colors.ink,
                )
            }
        }
    }
}

@Composable
internal fun summaryText(summary: QuestionAnswerSummary): String = when (summary) {
    QuestionAnswerSummary.Unanswered -> stringResource(R.string.ask_question_not_answered)
    QuestionAnswerSummary.Skipped -> stringResource(R.string.ask_question_skipped)
    QuestionAnswerSummary.SecretAnswered -> stringResource(R.string.ask_question_answered_hidden)
    is QuestionAnswerSummary.Answered -> {
        val parts = summary.labels.toMutableList()
        if (!summary.other.isNullOrBlank()) {
            parts += "\u201C${summary.other}\u201D"
        }
        parts.joinToString(", ")
    }
}

@Composable
internal fun QuestionStepChip(
    title: String,
    current: Boolean,
    done: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    // The step being answered is filled with the interactive tint, like a
    // chosen chip, rather than an ink slab that outshouts the question.
    val container = if (current) colors.accentFill else AmuxTheme.backdrop
    val content = when {
        current -> colors.onAccent
        done -> colors.ink
        else -> colors.inkMuted
    }
    Surface(
        modifier = modifier
            .thumbTarget()
            .clip(AmuxShapes.Pill)
            .clickable(role = Role.Tab, onClick = onClick)
            .semantics { selected = current },
        shape = AmuxShapes.Pill,
        color = container,
        contentColor = content,
        border = if (current) null else BorderStroke(AmuxTheme.metrics.hairline, colors.hairline),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = Space.m, vertical = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.xs),
        ) {
            if (done && !current) {
                Icon(
                    icon = AmuxIcon.Check,
                    contentDescription = null,
                    tint = content,
                    modifier = Modifier.size(IconSize.Small),
                )
            }
            Text(
                text = title,
                style = AmuxTheme.typography.caption,
                color = content,
                maxLines = 1,
            )
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun QuestionOptionRow(
    option: OptionView,
    multi: Boolean,
    isSelected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    quiet: Boolean = false,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val indicatorShape = RoundedCornerShape(if (multi) 5.dp else 9.dp)
    val rowShape = RoundedCornerShape(AmuxTheme.metrics.controlRadius)
    val labelPlain = option.labelRuns.plainText()
    val hasDetail = option.description != option.label && option.descriptionRuns.plainText().isNotEmpty()
    val labelStyle = if (quiet) typography.body else typography.bodyEmphasis
    // The row is the one control, so TalkBack reads its words and whether it
    // is chosen as one stop.
    val choose = if (multi) {
        Modifier.toggleable(value = isSelected, role = Role.Checkbox, onValueChange = { onClick() })
    } else {
        Modifier.selectable(selected = isSelected, role = Role.RadioButton, onClick = onClick)
    }

    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(rowShape)
            .background(colors.sunken)
            .then(
                if (isSelected) Modifier.border(1.5.dp, colors.ink, rowShape) else Modifier,
            )
            .then(choose)
            // Picked or not, read the same for a radio and a checkbox; the
            // option by its own words, without its detail.
            .semantics {
                reportedLabel = labelPlain
                if (isSelected) reportedValue = "selected"
            }
            .heightIn(min = ThumbTarget.MinSize)
            .padding(horizontal = Space.m + Space.xxs, vertical = 11.dp),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        // The box sits on the label's first line, not the middle of a
        // label and detail that run to several lines.
        val firstLine = with(LocalDensity.current) { labelStyle.lineHeight.toDp() }
        Box(
            modifier = Modifier.height(firstLine),
            contentAlignment = Alignment.Center,
        ) {
            Box(
                modifier = Modifier
                    .size(18.dp)
                    .clip(indicatorShape)
                    .background(if (isSelected) colors.ink else Color.Transparent)
                    .border(
                        width = 1.5.dp,
                        color = if (isSelected) colors.ink else colors.inkFaint,
                        shape = indicatorShape,
                    ),
                contentAlignment = Alignment.Center,
            ) {
                if (isSelected) {
                    Icon(
                        icon = AmuxIcon.Check,
                        contentDescription = null,
                        tint = colors.raised,
                        modifier = Modifier.size(12.dp),
                    )
                }
            }
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(Space.xxs),
        ) {
            // The tag beside the label while both fit, under it when they
            // do not; neither is broken mid-word.
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = rememberInlineWords(option.labelRuns, workingNote = quiet),
                    style = labelStyle,
                    color = if (quiet) colors.inkMuted else colors.ink,
                )
                if (option.recommended) {
                    Text(
                        text = stringResource(R.string.ask_question_recommended).uppercase(),
                        style = typography.sectionTitle,
                        color = colors.inkMuted,
                        maxLines = 1,
                        modifier = Modifier
                            .border(AmuxTheme.metrics.hairline, colors.hairline, RoundedCornerShape(5.dp))
                            .padding(horizontal = 5.dp, vertical = Space.xxs),
                    )
                }
            }
            if (hasDetail) {
                Text(
                    text = rememberInlineWords(option.descriptionRuns, workingNote = true),
                    style = typography.detail,
                    color = colors.inkMuted,
                )
            }
        }
    }
}
