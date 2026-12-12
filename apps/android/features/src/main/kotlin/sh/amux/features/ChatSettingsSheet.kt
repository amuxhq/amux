package sh.amux.features

import sh.amux.design.backdrop
import sh.amux.design.ThumbTarget
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.AmuxPanel
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uiview.CommandView
import sh.amux.uiview.ContextView
import sh.amux.uiview.EffortChoice
import sh.amux.uiview.ModeChoice
import sh.amux.uiview.ModelChoice
import sh.amux.uiview.PermissionChoice
import sh.amux.uiview.SettingChange
import sh.amux.uiview.SettingsView
import sh.amux.words.ChatWords

/** Pure UI state rendered by [ChatSettingsSheetContent] and [ChatSettingsModalSheet]. */
@Immutable
data class ChatSettingsState(
    val settings: SettingsView,
    /** The agent's program as its host names it, for the permissions heading. */
    val provider: String? = null,
    val context: ContextView? = null,
)

/**
 * M3 [ModalBottomSheet] presenting chat model, effort, permission, mode,
 * context usage, and available slash commands.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatSettingsModalSheet(
    state: ChatSettingsState,
    onChange: (SettingChange) -> Unit,
    onDismiss: () -> Unit,
    onSelectCommand: ((CommandView) -> Unit)? = null,
) {
    val colors = AmuxTheme.colors
    AmuxSheet(
        onDismissRequest = onDismiss,
    ) {
        ChatSettingsSheetContent(
            state = state,
            onChange = onChange,
            onDismiss = onDismiss,
            onSelectCommand = onSelectCommand,
        )
    }
}

/**
 * Pure Compose body of the chat settings sheet. Exposed directly for headless
 * storybook and Robolectric tests.
 */
@Composable
fun ChatSettingsSheetContent(
    state: ChatSettingsState,
    onChange: (SettingChange) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    onSelectCommand: ((CommandView) -> Unit)? = null,
) {
    val colors = AmuxTheme.colors
    val view = state.settings
    val shownModes = if (view.changeable.mode) {
        view.modes.filter { !it.unlisted || it.current }
    } else {
        view.modes.filter { it.current }
    }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(AmuxTheme.backdrop)
            .verticalScroll(rememberScrollState())
            .padding(bottom = Space.xl)
            .testTag(AskReviewTags.CHAT_SETTINGS_SHEET),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        AmuxSheetHeader(
            title = stringResource(R.string.chat_settings_title),
            onClose = onDismiss,
            closeModifier = Modifier.testTag(AskReviewTags.CHAT_SETTINGS_CLOSE),
        )

        // Models
        if (view.models.isNotEmpty()) {
            ModelsSection(
                models = view.models,
                changeable = view.changeable.model,
                onPick = { onChange(SettingChange.Model(it)) },
            )
        }

        // Efforts
        if (view.efforts.isNotEmpty()) {
            EffortsSection(
                efforts = view.efforts,
                changeable = view.changeable.effort,
                onPick = { onChange(SettingChange.Effort(it)) },
            )
        }

        // Permissions
        if (view.permissions.isNotEmpty()) {
            PermissionsSection(
                permissions = view.permissions,
                provider = state.provider,
                changeable = view.changeable.permission,
                onPick = { onChange(SettingChange.Permission(it)) },
            )
        }

        // Modes (Codex default / plan)
        if (shownModes.isNotEmpty()) {
            ModesSection(
                modes = shownModes,
                changeable = view.changeable.mode,
                onPick = { onChange(SettingChange.Mode(it)) },
            )
        }

        // Context meter
        val context = state.context
        if (context != null) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag(AskReviewTags.CHAT_SETTINGS_CONTEXT),
            ) {
                AmuxSectionHeader(
                    title = stringResource(R.string.chat_settings_section_context),
                    trailing = ChatWords.contextLeft(context),
                )
                AmuxPanel(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = Space.margin),
                    // How full the context is reads in ink: it is information,
                    // and the accent is kept for what needs the person.
                    borderColor = colors.hairline,
                ) {
                    ContextMeterBlock(
                        context = context,
                        modifier = Modifier.padding(Space.m),
                    )
                }
            }
        }

        // Available slash commands
        if (view.commands.isNotEmpty()) {
            CommandsSection(
                commands = view.commands,
                onSelect = onSelectCommand,
            )
        }
    }
}

@Composable
private fun ModelsSection(
    models: List<ModelChoice>,
    changeable: Boolean,
    onPick: (String) -> Unit,
) {
    val colors = AmuxTheme.colors
    Column(modifier = Modifier.fillMaxWidth()) {
        AmuxSectionHeader(title = stringResource(R.string.chat_settings_section_model))
        if (changeable) {
            AmuxPanel(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.margin),
            ) {
                // The newest model of each line up front; the older
                // versions a provider still serves under a row that opens
                // them in place.
                val newest = models.filterNot { it.older }
                val older = models.filter { it.older }
                var showOlder by rememberSaveable { mutableStateOf(false) }
                Column(modifier = Modifier.fillMaxWidth().selectableGroup()) {
                    newest.forEachIndexed { index, choice ->
                        if (index > 0) AmuxHairline()
                        ModelRow(choice, onPick)
                    }
                    if (older.isNotEmpty()) {
                        AmuxHairline()
                        OlderModelsRow(shown = showOlder, onClick = { showOlder = !showOlder })
                        if (showOlder) {
                            older.forEach { choice ->
                                AmuxHairline()
                                ModelRow(choice, onPick)
                            }
                        }
                    }
                }
            }
        } else {
            val current = models.firstOrNull { it.current }
            if (current != null) {
                Text(
                    text = current.displayName,
                    style = AmuxTheme.typography.mono,
                    color = colors.ink,
                    modifier = Modifier
                        .padding(horizontal = Space.margin)
                        .testTag(AskReviewTags.chatSettingsModel(current.value)),
                )
            }
        }
    }
}

@Composable
private fun ModelRow(choice: ModelChoice, onPick: (String) -> Unit) {
    val detail = if (choice.unlisted) {
        stringResource(R.string.chat_settings_reported_by_agent)
    } else {
        choice.description
    }
    AmuxRadioRow(
        title = choice.displayName,
        detail = detail,
        badge = if (choice.default) stringResource(R.string.chat_settings_default_model) else null,
        selected = choice.current,
        warn = false,
        enabled = true,
        onClick = { if (!choice.current) onPick(choice.value) },
        modifier = Modifier
            .testTag(AskReviewTags.chatSettingsModel(choice.value))
            .reportedCurrent(choice.current),
    )
}

/// The row that opens and closes the older models in place, here and in a
/// new agent's model picker.
@Composable
internal fun OlderModelsRow(
    shown: Boolean,
    onClick: () -> Unit,
    tag: String = AskReviewTags.CHAT_SETTINGS_OLDER_MODELS,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = ThumbTarget.MinSize)
            .padding(horizontal = Space.s, vertical = Space.s)
            .testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        Icon(
            icon = if (shown) AmuxIcon.ChevronDown else AmuxIcon.ChevronRight,
            contentDescription = null,
            tint = colors.inkMuted,
            modifier = Modifier.size(IconSize.Control),
        )
        Text(
            text = stringResource(R.string.chat_settings_older_models),
            style = AmuxTheme.typography.body,
            color = colors.inkMuted,
        )
    }
}

@Composable
private fun EffortsSection(
    efforts: List<EffortChoice>,
    changeable: Boolean,
    onPick: (String) -> Unit,
) {
    val colors = AmuxTheme.colors
    val picksEffort = changeable && efforts.size > 1
    val defaultEffort = efforts.firstOrNull { it.default }

    Column(modifier = Modifier.fillMaxWidth()) {
        AmuxSectionHeader(
            title = stringResource(R.string.chat_settings_section_effort),
            trailing = if (picksEffort && defaultEffort != null) {
                stringResource(R.string.chat_settings_default_effort, ChatWords.effort(defaultEffort.value))
            } else {
                null
            },
        )
        if (picksEffort) {
            AmuxSegmentedChoice(
                options = efforts,
                selected = efforts.firstOrNull { it.current },
                label = { ChatWords.effort(it.value) },
                onSelect = { effort -> if (!effort.current) onPick(effort.value) },
                tag = { AskReviewTags.chatSettingsEffort(it.value) },
                modifier = Modifier.padding(horizontal = Space.margin),
            )
        } else {
            val current = efforts.firstOrNull { it.current }
            if (current != null) {
                Text(
                    text = ChatWords.effort(current.value),
                    style = AmuxTheme.typography.mono,
                    color = colors.ink,
                    modifier = Modifier
                        .padding(horizontal = Space.margin)
                        .testTag(AskReviewTags.chatSettingsEffort(current.value)),
                )
            }
        }
    }
}

@Composable
private fun PermissionsSection(
    permissions: List<PermissionChoice>,
    provider: String?,
    changeable: Boolean,
    onPick: (String) -> Unit,
) {
    val colors = AmuxTheme.colors
    val current = permissions.firstOrNull { it.current }

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        AmuxSectionHeader(title = ChatWords.permissionsHeading(provider))
        if (changeable) {
            val pickable = permissions.filter { it.settable || it.current }
            AmuxPanel(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.margin),
            ) {
                Column(modifier = Modifier.fillMaxWidth().selectableGroup()) {
                    pickable.forEachIndexed { index, choice ->
                        if (index > 0) AmuxHairline()
                        AmuxRadioRow(
                            title = ChatWords.permission(choice),
                            detail = ChatWords.permissionDetail(choice),
                            selected = choice.current,
                            warn = choice.neverAsks,
                            enabled = choice.settable,
                            onClick = {
                                if (!choice.current && choice.settable) {
                                    onPick(choice.value)
                                }
                            },
                            modifier = Modifier
                                .testTag(AskReviewTags.chatSettingsPermission(choice.value))
                                .reportedCurrent(choice.current),
                        )
                    }
                }
            }
        } else if (current != null) {
            Text(
                text = ChatWords.permission(current),
                style = AmuxTheme.typography.mono,
                color = colors.ink,
                modifier = Modifier.padding(horizontal = Space.margin),
            )
        }
    }
}

@Composable
private fun ModesSection(
    modes: List<ModeChoice>,
    changeable: Boolean,
    onPick: (String) -> Unit,
) {
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        AmuxSectionHeader(title = stringResource(R.string.chat_settings_section_mode))
        AmuxPanel(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.margin),
        ) {
            Column(modifier = Modifier.fillMaxWidth().selectableGroup()) {
                modes.forEachIndexed { index, choice ->
                    if (index > 0) AmuxHairline()
                    val detail = if (choice.unlisted) {
                        stringResource(R.string.chat_settings_reported_by_agent)
                    } else {
                        ""
                    }
                    AmuxRadioRow(
                        title = ChatWords.mode(choice),
                        detail = detail,
                        selected = choice.current,
                        warn = false,
                        enabled = changeable && !choice.unlisted,
                        onClick = {
                            if (!choice.current && changeable && !choice.unlisted) {
                                onPick(choice.value)
                            }
                        },
                        modifier = Modifier
                            .testTag(AskReviewTags.chatSettingsMode(choice.value))
                            .reportedCurrent(choice.current),
                    )
                }
            }
        }
    }
}

@Composable
private fun CommandsSection(
    commands: List<CommandView>,
    onSelect: ((CommandView) -> Unit)?,
) {
    val colors = AmuxTheme.colors
    Column(modifier = Modifier.fillMaxWidth()) {
        AmuxSectionHeader(
            title = stringResource(R.string.chat_settings_section_commands),
            trailing = commands.size.toString(),
        )
        AmuxPanel(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.margin),
        ) {
            Column(modifier = Modifier.fillMaxWidth()) {
                commands.forEachIndexed { index, cmd ->
                    if (index > 0) AmuxHairline()
                    val invocation = buildString {
                        append(cmd.sigil.ifEmpty { "/" })
                        append(cmd.name)
                        if (cmd.argumentHint.isNotEmpty()) {
                            append(' ')
                            append(cmd.argumentHint)
                        }
                    }
                    val rowModifier = if (onSelect != null) {
                        Modifier
                            .fillMaxWidth()
                            .clickable(role = Role.Button) { onSelect(cmd) }
                            .heightIn(min = ThumbTarget.MinSize)
                    } else {
                        Modifier.fillMaxWidth()
                    }
                    Column(
                        modifier = rowModifier
                            .padding(horizontal = Space.l, vertical = Space.s)
                            .testTag(AskReviewTags.chatSettingsCommand(cmd.name)),
                        verticalArrangement = Arrangement.spacedBy(Space.xxs),
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s),
                        ) {
                            Text(
                                text = invocation,
                                style = AmuxTheme.typography.mono,
                                color = colors.ink,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                            if (cmd.source.isNotEmpty()) {
                                Text(
                                    text = cmd.source,
                                    style = AmuxTheme.typography.caption,
                                    color = colors.inkFaint,
                                )
                            }
                        }
                        if (cmd.description.isNotEmpty()) {
                            Text(
                                text = cmd.description,
                                style = AmuxTheme.typography.detail,
                                color = colors.inkMuted,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** The radio a setting is now on, read as the other clients report it. */
private fun Modifier.reportedCurrent(current: Boolean): Modifier =
    if (current) semantics { reportedValue = "current" } else this
