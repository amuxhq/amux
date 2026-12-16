package sh.amux.features

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import sh.amux.appcore.OptionView
import sh.amux.appcore.QuestionAnswerSummary
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.design.backdrop
import sh.amux.design.thumbTarget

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
