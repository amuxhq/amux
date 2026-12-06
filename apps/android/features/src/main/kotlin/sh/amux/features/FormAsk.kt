package sh.amux.features

import androidx.compose.ui.semantics.stateDescription
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.background
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import sh.amux.design.backdrop
import sh.amux.design.ThumbTarget
import androidx.compose.foundation.layout.heightIn
import sh.amux.design.IconSize
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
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
import androidx.compose.ui.text.input.KeyboardType
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.thumbTarget
import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AskEvent
import sh.amux.uiview.AskMode
import sh.amux.uiview.AskViewState
import sh.amux.uiview.FieldProblem
import sh.amux.uiview.FormField
import sh.amux.uiview.FormFieldKind
import sh.amux.uiview.FormValue
import sh.amux.words.ChatWords

@Composable
internal fun FormAskSection(
    card: AskCard,
    form: AskBody.Form,
    draft: AskDraft,
    view: AskViewState,
    dispatch: (AskEvent) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (view.mode == AskMode.DENY_NOTE && view.denyNote != null) {
        NoteStepSection(
            card = card,
            denyView = view.denyNote!!,
            note = draft.note,
            dispatch = dispatch,
        )
        return
    }
    val formView = view.form ?: return
    val shownByField = formView.shownProblems.associateBy { it.field }

    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f, fill = false)
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            if (form.message.isNotEmpty()) {
                AskWhyText(text = form.message)
            }
            form.fields.forEachIndexed { index, field ->
                val currentValue = draft.formValues.getOrElse(index) { field.initial }
                val shownProblem = shownByField[index.toUInt()]?.problem
                FormFieldControl(
                    field = field,
                    value = currentValue,
                    problem = shownProblem,
                    onValueChange = { updated ->
                        dispatch(AskEvent.SetFormValue(field = index.toUInt(), value = updated))
                    },
                )
            }
        }

        val submitIndex = formView.submitChoice
        val declineIndex = formView.declineChoice

        AskButtonPair(
            primary = submitIndex?.let {
                {
                    AmuxActionButton(
                        label = stringResource(R.string.ask_form_submit),
                        kind = ActionButtonKind.Primary,
                        fillWidth = true,
                        enabled = formView.canSubmit,
                        onClick = { dispatch(AskEvent.SubmitForm) },
                        modifier = Modifier.testTag(AskReviewTags.ASK_SUBMIT),
                    )
                }
            },
            secondary = declineIndex?.let { idx ->
                {
                    AmuxActionButton(
                        label = ChatWords.choice(card.choices[idx.toInt()]),
                        kind = ActionButtonKind.Outline,
                        fillWidth = true,
                        onClick = { dispatch(AskEvent.Choose(idx)) },
                        modifier = Modifier.testTag(AskReviewTags.askChoice(idx.toInt())),
                    )
                }
            },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FormFieldControl(
    field: FormField,
    value: FormValue,
    problem: FieldProblem?,
    onValueChange: (FormValue) -> Unit,
) {
    val colors = AmuxTheme.colors
    val fieldLabel = if (field.required) {
        stringResource(R.string.ask_form_required_label, field.title)
    } else {
        field.title
    }

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        when (val kind = field.kind) {
            is FormFieldKind.Text, is FormFieldKind.Number -> {
                Text(
                    text = fieldLabel,
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
                if (field.description.isNotEmpty()) {
                    Text(
                        text = field.description,
                        style = AmuxTheme.typography.caption,
                        color = colors.inkFaint,
                    )
                }
                val text = (value as? FormValue.Text)?.v1.orEmpty()
                AmuxField(
                    value = text,
                    onValueChange = { onValueChange(FormValue.Text(it)) },
                    placeholder = field.title,
                    isError = problem != null,
                    keyboardOptions = KeyboardOptions(
                        keyboardType = if (kind is FormFieldKind.Number && (kind.minimum ?: -1.0) >= 0.0) {
                            KeyboardType.Decimal
                        } else {
                            KeyboardType.Text
                        },
                    ),
                    modifier = Modifier
                        .fillMaxWidth()
                        .semantics { contentDescription = fieldLabel }
                        .testTag(AskReviewTags.askField(field.name)),
                )
            }
            FormFieldKind.Toggle -> {
                val checked = (value as? FormValue.Toggle)?.v1 ?: false
                AmuxSwitchRow(
                    checked = checked,
                    onCheckedChange = { onValueChange(FormValue.Toggle(it)) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
                        // What the field will answer, as the other clients
                        // report it; TalkBack hears the switch's own state.
                        .semantics { reportedValue = checked.toString() }
                        .testTag(AskReviewTags.askField(field.name)),
                    contentPadding = PaddingValues(vertical = Space.xs),
                    colors = amuxSwitchColors(),
                    spacing = Space.s,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = field.title.ifEmpty { field.name },
                            style = AmuxTheme.typography.body,
                            color = colors.ink,
                        )
                        if (field.description.isNotEmpty()) {
                            Text(
                                text = field.description,
                                style = AmuxTheme.typography.caption,
                                color = colors.inkMuted,
                            )
                        }
                    }
                }
            }
            is FormFieldKind.Choice -> {
                var expanded by remember(field.name) { mutableStateOf(false) }
                val chosenIndex = (value as? FormValue.Choice)?.v1
                val chosenLabel = chosenIndex?.let { kind.options.getOrNull(it.toInt()) }
                    ?: stringResource(R.string.ask_form_choose)

                Text(
                    text = fieldLabel,
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
                if (field.description.isNotEmpty()) {
                    Text(
                        text = field.description,
                        style = AmuxTheme.typography.caption,
                        color = colors.inkFaint,
                    )
                }
                // Material's exposed dropdown: the field opens its menu of
                // choices under it, and TalkBack hears it as a drop-down list.
                ExposedDropdownMenuBox(
                    expanded = expanded,
                    onExpandedChange = { expanded = it },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    val fieldShape = RoundedCornerShape(AmuxTheme.metrics.controlRadius)
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable)
                            .thumbTarget()
                            .heightIn(min = AmuxFieldHeight)
                            .clip(fieldShape)
                            // Drawn as the text fields beside it are: the same
                            // fill, edge, height and text inset.
                            .background(AmuxTheme.backdrop)
                            .border(AmuxTheme.metrics.hairline, colors.hairline, fieldShape)
                            .semantics {
                                contentDescription = fieldLabel
                                stateDescription = chosenLabel
                                // Unchosen reads empty, not the prompt to choose.
                                reportedValue = chosenIndex?.let { kind.options.getOrNull(it.toInt()) }.orEmpty()
                            }
                            .padding(horizontal = Space.l, vertical = Space.s)
                            .testTag(AskReviewTags.askField(field.name)),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = chosenLabel,
                            style = AmuxTheme.typography.body,
                            color = if (chosenIndex != null) colors.ink else colors.inkMuted,
                            modifier = Modifier.weight(1f),
                        )
                        Icon(
                            imageVector = if (expanded) Icons.Outlined.KeyboardArrowUp else Icons.Outlined.KeyboardArrowDown,
                            contentDescription = null,
                            tint = colors.inkMuted,
                            modifier = Modifier.size(IconSize.Control),
                        )
                    }
                    ExposedDropdownMenu(
                        expanded = expanded,
                        onDismissRequest = { expanded = false },
                        containerColor = colors.raised,
                    ) {
                        kind.options.forEachIndexed { optionIndex, option ->
                            DropdownMenuItem(
                                text = {
                                    Text(
                                        text = option,
                                        style = AmuxTheme.typography.body,
                                        color = colors.ink,
                                    )
                                },
                                onClick = {
                                    expanded = false
                                    onValueChange(FormValue.Choice(optionIndex.toUInt()))
                                },
                                contentPadding = ExposedDropdownMenuDefaults.ItemContentPadding,
                                modifier = Modifier.testTag(AskReviewTags.askFieldChoice(field.name, optionIndex)),
                            )
                        }
                    }
                }
            }
            is FormFieldKind.Many -> {
                val picked = (value as? FormValue.Many)?.v1.orEmpty().toSet()
                Text(
                    text = fieldLabel,
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
                if (field.description.isNotEmpty()) {
                    Text(
                        text = field.description,
                        style = AmuxTheme.typography.caption,
                        color = colors.inkFaint,
                    )
                }
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        // The options picked, one a line, as the other
                        // clients report them; each checkbox speaks its own.
                        .semantics {
                            reportedValue = kind.options
                                .filterIndexed { optionIndex, _ -> optionIndex.toUInt() in picked }
                                .joinToString("\n")
                        }
                        .testTag(AskReviewTags.askField(field.name)),
                    verticalArrangement = Arrangement.spacedBy(Space.xs),
                ) {
                    kind.options.forEachIndexed { optionIndex, option ->
                        val isChecked = optionIndex.toUInt() in picked
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
                                // The row is the one control, so TalkBack
                                // reads the option and its state as one stop.
                                .toggleable(value = isChecked, role = Role.Checkbox) { checked ->
                                    val optU = optionIndex.toUInt()
                                    val next = if (checked) picked + optU else picked - optU
                                    onValueChange(FormValue.Many(next.sorted()))
                                }
                                .heightIn(min = ThumbTarget.MinSize)
                                .padding(horizontal = Space.xs)
                                .testTag(AskReviewTags.askFieldChoice(field.name, optionIndex)),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s),
                        ) {
                            Checkbox(
                                checked = isChecked,
                                onCheckedChange = null,
                                colors = CheckboxDefaults.colors(
                                    checkedColor = colors.ink,
                                    uncheckedColor = colors.inkMuted,
                                    checkmarkColor = colors.ground,
                                ),
                            )
                            Text(
                                text = option,
                                style = AmuxTheme.typography.body,
                                color = colors.ink,
                            )
                        }
                    }
                }
            }
        }

        if (problem != null) {
            Text(
                text = ChatWords.fieldProblem(problem),
                style = AmuxTheme.typography.detail,
                color = colors.accent,
                modifier = Modifier.testTag(AskReviewTags.askFieldProblem(field.name)),
            )
        }
    }
}
