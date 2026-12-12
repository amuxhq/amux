package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.appvalues.Directory
import sh.amux.appvalues.Draft
import sh.amux.appvalues.HostProvider
import sh.amux.appvalues.HostView
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxPanel
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.design.backdrop
import sh.amux.uiview.HostGroup
import sh.amux.uiview.NewAgentPick
import sh.amux.uiview.SettingsView
import sh.amux.wire.AgentNameProblem
import sh.amux.wire.ByteKey
import sh.amux.words.ChatWords
import sh.amux.words.EMPTY_DRAFT
import sh.amux.words.PlaceNames
import sh.amux.words.likelyFolders

/** Semantic test tags for [NewAgentScreen] and its picker / browser sheets. */
object NewAgentTags {
    const val SCREEN: String = "new-agent"
    const val BACK: String = "new-agent.back"
    const val NO_HOSTS: String = "new-agent.no-hosts"
    const val HOST_ROW: String = "new-agent.host"
    const val OLDER_MODELS: String = "new-agent.older-models"
    const val HOST_SHEET: String = "new-agent.host.sheet"
    const val PROVIDER_ROW: String = "new-agent.provider"
    const val DIRECTORY_ROW: String = "new-agent.directory"
    const val DIRECTORY_UNAVAILABLE: String = "new-agent.directory.unavailable"
    const val BROWSE_SHEET: String = "new-agent.browsing"
    const val BROWSE_DONE: String = "new-agent.browsing.done"
    const val BROWSE_SEARCH: String = "new-agent.browsing.search"
    const val BROWSE_SEARCH_CLEAR: String = "new-agent.browsing.search.clear"
    const val BROWSE_EMPTY: String = "new-agent.browsing.empty"
    const val BROWSE_READING: String = "new-agent.browsing.reading"
    const val BROWSE_UNAVAILABLE: String = "new-agent.browsing.unavailable"
    const val BROWSE_TYPED: String = "new-agent.typed"
    const val BROWSE_TYPED_USE: String = "new-agent.typed.use"
    const val MODEL_ROW: String = "new-agent.model"
    const val EFFORT_ROW: String = "new-agent.effort"
    const val PERMISSION_ROW: String = "new-agent.permission"
    const val MODE_ROW: String = "new-agent.mode"
    const val PICKER_SHEET: String = "new-agent.picker.sheet"
    const val WORKTREE_ROW: String = "new-agent.worktree"
    const val WORKTREE_SWITCH: String = "new-agent.worktree.switch"
    const val NAME_FIELD: String = "new-agent.name"
    const val NAME_ERROR: String = "new-agent.name.error"
    const val MESSAGE_FIELD: String = "new-agent.message"
    const val MESSAGE_ATTACH: String = "new-agent.message.attach"
    const val MESSAGE_ATTACH_PHOTO: String = "new-agent.message.attach.photo"
    const val MESSAGE_ATTACH_FILE: String = "new-agent.message.attach.file"
    const val MESSAGE_REFUSAL: String = "new-agent.message.refusal"
    const val OFFER_ASKING: String = "new-agent.offer.asking"
    const val OFFER_UNAVAILABLE: String = "new-agent.offer.unavailable"
    const val OFFER_OWN: String = "new-agent.offer.own"
    const val AGENTS_ASKING: String = "new-agent.agents.asking"
    const val SIGNED_OUT_WARNING: String = "new-agent.signed-out"
    const val FAILURE: String = "new-agent.refusal"
    const val START_BUTTON: String = "new-agent.start"

    fun hostOption(name: String): String = "new-agent.host.$name"
    /** An agent's choice in the Agent list, by the id its host lists it by. */
    fun providerChip(provider: String): String = "new-agent.provider.$provider"
    const val FOLDER_REMOVE = "new-agent.remove"
    fun recentChip(name: String): String = "new-agent.recent.$name"
    fun browseDirectory(name: String): String = "new-agent.repository.$name"
    fun browsePin(name: String): String = "new-agent.pin.$name"
    fun pickerOption(value: String): String = "new-agent.picker.$value"
}

/** Listing status displayed on [NewAgentScreen] and its folder browser. */
enum class NewAgentListingUi {
    None,
    Asking,
    Ready,
    Unavailable,
}

/** Provider catalogue fetch state displayed on [NewAgentScreen]. */
enum class NewAgentOfferUi {
    Asking,
    Offered,

    /**
     * Offered, with no models listed yet, as for an agent that names its
     * models only once a conversation has started there.
     */
    OwnModel,
    Unavailable,
}

/** Pure immutable UI state rendered by [NewAgentScreen]. */
@Immutable
data class NewAgentScreenState(
    val hosts: List<HostView> = emptyList(),
    val selectedHostId: ByteKey? = null,
    /** The chosen agent's id; null while the host lists none. */
    val provider: String? = null,
    /** The agents the chosen host offers, named as it names them. */
    val availableProviders: List<HostProvider> = emptyList(),
    val offer: NewAgentOfferUi = NewAgentOfferUi.Asking,
    val settings: SettingsView? = null,
    val listing: NewAgentListingUi = NewAgentListingUi.None,
    val repositories: List<Directory> = emptyList(),
    val recent: List<Directory> = emptyList(),
    val history: List<Directory> = emptyList(),
    val directory: String = "",
    val query: String = "",
    val typedPath: String = "",
    val browsing: Boolean = false,
    val newWorktree: Boolean = false,
    val name: String = "",
    val nameProblem: AgentNameProblem? = null,
    val starting: Boolean = false,
    val failure: String? = null,
    /** The agent's first message, delivered to its chat once it runs. */
    val message: Draft = EMPTY_DRAFT,
    /** How many of the message field's edits [message] answers. */
    val messageEdits: Int = 0,
    /** The bytes of the message's files, by hash, for its pictures' chips. */
    val files: Map<ByteKey, ByteArray> = emptyMap(),
    /** Why the last file picked for the message was not attached. */
    val refusal: String? = null,
) {
    val selectedHost: HostView?
        get() = selectedHostId?.let { id -> hosts.firstOrNull { it.hostId == id } }

    val searching: Boolean
        get() = query.trim().isNotEmpty()

    val found: List<Directory>
        get() {
            val wanted = query.trim().lowercase()
            if (wanted.isEmpty()) return emptyList()
            return (repositories + recent + history).filter { dir ->
                dir.name.lowercase().contains(wanted) || dir.path.lowercase().contains(wanted)
            }
        }

    val likely: List<Directory>
        get() = likelyFolders(recent, repositories)

    /** The chosen agent as the host lists it. */
    val chosenAgent: HostProvider?
        get() = availableProviders.firstOrNull { it.provider == provider }

    val providerSignedIn: Boolean?
        get() = chosenAgent?.signedIn

    fun isPinned(path: String): Boolean = repositories.any { it.path == path }

    val ready: Boolean
        get() {
            val hostId = selectedHostId ?: return false
            val host = hosts.firstOrNull { it.hostId == hostId }
            if (host != null && !host.isOnline) return false
            return provider != null && directory.isNotEmpty() && nameProblem == null && !starting
        }
}

/** Pure actions emitted by [NewAgentScreen]. */
sealed interface NewAgentAction {
    data object Back : NewAgentAction
    data class SelectHost(val hostId: ByteKey) : NewAgentAction
    data class SelectProvider(val provider: String) : NewAgentAction
    data class SetBrowsing(val open: Boolean) : NewAgentAction
    data class ChooseDirectory(val path: String) : NewAgentAction
    data class UpdateQuery(val query: String) : NewAgentAction
    data class UpdateTypedPath(val path: String) : NewAgentAction
    data class PinFolder(val directory: Directory, val pinned: Boolean) : NewAgentAction
    data class RemoveFolder(val directory: Directory) : NewAgentAction
    data class PickSetting(val pick: NewAgentPick) : NewAgentAction
    data class SetNewWorktree(val enabled: Boolean) : NewAgentAction
    data class UpdateName(val name: String) : NewAgentAction
    /** The first message as its field has it after an edit. */
    data class Compose(val message: Draft) : NewAgentAction
    /** Picks a photo or file for the first message, to go at [at], counted as the draft's text counts. */
    data class Attach(val choice: AttachChoice, val at: Int?) : NewAgentAction
    data object Start : NewAgentAction
}

private enum class ActiveNewAgentPicker {
    Host,
    Provider,
    Model,
    Effort,
    Permission,
    Mode,
}

/**
 * Full-screen New Agent form with sticky bottom Start bar, host/provider
 * selection, folder browser sheet, M3 bottom-sheet setting pickers, worktree
 * switch, live name validation, and large-text stacking.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewAgentScreen(
    state: NewAgentScreenState,
    onAction: (NewAgentAction) -> Unit,
    modifier: Modifier = Modifier,
    pastesAsAttachment: (String) -> Boolean = { false },
) {
    val colors = AmuxTheme.colors
    val fontScale = LocalDensity.current.fontScale
    val isLargeText = fontScale >= 1.3f
    var activePicker by remember { mutableStateOf<ActiveNewAgentPicker?>(null) }
    val scroll = rememberScrollState()

    val hostName = state.selectedHost?.name ?: stringResource(R.string.new_agent_host_fallback)
    val providerTitle = state.chosenAgent?.name ?: stringResource(R.string.new_agent_provider_choose)

    AmuxGround(
        modifier = modifier.testTag(NewAgentTags.SCREEN),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                AmuxTopBar(
                    title = stringResource(R.string.new_agent_title),
                    scrolled = scroll.canScrollBackward,
                    onNavigate = { onAction(NewAgentAction.Back) },
                    navigationModifier = Modifier.testTag(NewAgentTags.BACK),
                )
            },
            bottomBar = {
                NewAgentStartBar(
                    hostName = state.selectedHost?.name,
                    starting = state.starting,
                    ready = state.ready,
                    failure = state.failure,
                    onStart = { onAction(NewAgentAction.Start) },
                )
            },
        ) { innerPadding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .verticalScroll(scroll)
                    .padding(top = Space.s, bottom = Space.xl),
                verticalArrangement = Arrangement.spacedBy(Space.l),
            ) {
                // The message comes first, what it runs on after it, as the
                // chat's composer is where a person starts.
                NewAgentMessage(
                    state = state,
                    onAction = onAction,
                    pastesAsAttachment = pastesAsAttachment,
                )

                // Where: host + directory + quick recent chips
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    AmuxSectionHeader(title = stringResource(R.string.new_agent_section_where))
                    if (state.hosts.isEmpty()) {
                        Text(
                            text = stringResource(R.string.new_agent_no_hosts),
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .testTag(NewAgentTags.NO_HOSTS),
                        )
                    } else {
                        val canPickHost = state.hosts.size > 1 || state.selectedHost == null
                        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                            NewAgentFieldRow(
                                label = stringResource(R.string.new_agent_host_label),
                                value = state.selectedHost?.name
                                    ?: stringResource(R.string.new_agent_host_choose),
                                monoValue = false,
                                isLargeText = isLargeText,
                                showChevron = canPickHost,
                                enabled = canPickHost,
                                onClick = { activePicker = ActiveNewAgentPicker.Host },
                                // Read by what is chosen, as the other clients
                                // report it; unchosen reads empty.
                                modifier = Modifier
                                    .semantics { reportedValue = state.selectedHost?.name.orEmpty() }
                                    .testTag(NewAgentTags.HOST_ROW),
                            )
                            AmuxInsetHairline()
                            val hasDirectory = state.directory.isNotEmpty()
                            NewAgentFieldRow(
                                label = stringResource(R.string.new_agent_directory_label),
                                value = if (hasDirectory) {
                                    PlaceNames.path(state.directory)
                                } else {
                                    stringResource(R.string.new_agent_directory_choose)
                                },
                                monoValue = hasDirectory,
                                isLargeText = isLargeText,
                                showChevron = true,
                                enabled = state.selectedHostId != null,
                                onClick = { onAction(NewAgentAction.SetBrowsing(true)) },
                                modifier = Modifier
                                    .semantics { reportedValue = state.directory }
                                    .testTag(NewAgentTags.DIRECTORY_ROW),
                            )
                        }

                        val chips = remember(state.likely, state.directory) {
                            state.likely.filter { it.path != state.directory }.take(4)
                        }
                        if (chips.isNotEmpty()) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .horizontalScroll(rememberScrollState())
                                    .padding(horizontal = Space.margin),
                                horizontalArrangement = Arrangement.spacedBy(Space.s),
                            ) {
                                for (dir in chips) {
                                    val chipSpoken = stringResource(R.string.new_agent_recent_spoken, dir.name)
                                    FolderHold(
                                        pinned = state.isPinned(dir.path),
                                        onClick = { onAction(NewAgentAction.ChooseDirectory(dir.path)) },
                                        onUnpin = { onAction(NewAgentAction.PinFolder(dir, pinned = false)) },
                                        onRemove = { onAction(NewAgentAction.RemoveFolder(dir)) },
                                    ) { held ->
                                        Box(
                                            modifier = Modifier
                                                .minimumInteractiveComponentSize()
                                                .height(FilterChipDefaults.Height)
                                                .clip(FilterChipDefaults.shape)
                                                .background(colors.sunken)
                                                .border(AmuxTheme.metrics.hairline, colors.hairline, FilterChipDefaults.shape)
                                                .then(held)
                                                .semantics { contentDescription = chipSpoken }
                                                .testTag(NewAgentTags.recentChip(dir.name))
                                                .padding(horizontal = Space.l),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Text(
                                                text = dir.name,
                                                style = AmuxTheme.typography.monoSmall,
                                                color = colors.ink,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if (state.listing == NewAgentListingUi.Unavailable) {
                        Text(
                            text = stringResource(R.string.new_agent_directory_unavailable, hostName),
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .testTag(NewAgentTags.DIRECTORY_UNAVAILABLE),
                        )
                    }
                }

                // Agent: which agent, then what it offers here, then the worktree.
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    AmuxSectionHeader(title = stringResource(R.string.new_agent_section_agent))
                    AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                        // A row that opens a list rather than a chip for each:
                        // a host offers as many agents as its person set up,
                        // and the list says which one is not signed in there.
                        NewAgentFieldRow(
                            label = stringResource(R.string.new_agent_provider_label),
                            value = providerTitle,
                            monoValue = false,
                            isLargeText = isLargeText,
                            showChevron = true,
                            enabled = true,
                            onClick = { activePicker = ActiveNewAgentPicker.Provider },
                            mark = state.chosenAgent?.provider,
                            // The provider's id, as the other clients report it.
                            modifier = Modifier
                                .semantics { reportedValue = state.provider.orEmpty() }
                                .testTag(NewAgentTags.PROVIDER_ROW),
                        )
                        var hasPrecedingRow = true
                        AmuxInsetHairline()
                        val settings = state.settings
                        if (state.offer == NewAgentOfferUi.Offered && settings != null) {
                            val unnamed = stringResource(R.string.new_agent_unnamed_value)
                            if (settings.models.isNotEmpty()) {
                                val currentModel = settings.models.firstOrNull { it.current }?.displayName ?: unnamed
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_model_label),
                                    value = currentModel,
                                    monoValue = false,
                                    isLargeText = isLargeText,
                                    showChevron = true,
                                    enabled = true,
                                    onClick = { activePicker = ActiveNewAgentPicker.Model },
                                    modifier = Modifier.testTag(NewAgentTags.MODEL_ROW),
                                )
                                hasPrecedingRow = true
                            }
                            if (settings.changeable.effort && settings.efforts.isNotEmpty()) {
                                if (hasPrecedingRow) AmuxInsetHairline()
                                val currentEffort = settings.efforts.firstOrNull { it.current }?.let { ChatWords.effort(it.value) } ?: unnamed
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_effort_label),
                                    value = currentEffort,
                                    monoValue = false,
                                    isLargeText = isLargeText,
                                    showChevron = true,
                                    enabled = true,
                                    onClick = { activePicker = ActiveNewAgentPicker.Effort },
                                    modifier = Modifier.testTag(NewAgentTags.EFFORT_ROW),
                                )
                                hasPrecedingRow = true
                            }
                            if (settings.changeable.permission && settings.permissions.isNotEmpty()) {
                                if (hasPrecedingRow) AmuxInsetHairline()
                                val currentPerm = settings.permissions.firstOrNull { it.current }
                                val permLabel = currentPerm?.let(ChatWords::permission) ?: unnamed
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_permission_label),
                                    value = permLabel,
                                    monoValue = false,
                                    isLargeText = isLargeText,
                                    showChevron = true,
                                    enabled = true,
                                    warnValue = currentPerm?.neverAsks == true,
                                    onClick = { activePicker = ActiveNewAgentPicker.Permission },
                                    modifier = Modifier.testTag(NewAgentTags.PERMISSION_ROW),
                                )
                                hasPrecedingRow = true
                            }
                            if (settings.changeable.mode && settings.modes.isNotEmpty()) {
                                if (hasPrecedingRow) AmuxInsetHairline()
                                val currentMode = settings.modes.firstOrNull { it.current }
                                    ?.let(ChatWords::mode) ?: stringResource(R.string.new_agent_own_mode)
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_mode_label),
                                    value = currentMode,
                                    monoValue = false,
                                    isLargeText = isLargeText,
                                    showChevron = true,
                                    enabled = true,
                                    onClick = { activePicker = ActiveNewAgentPicker.Mode },
                                    modifier = Modifier.testTag(NewAgentTags.MODE_ROW),
                                )
                                hasPrecedingRow = true
                            }
                        }

                        if (hasPrecedingRow) AmuxInsetHairline()
                        WorktreeToggleRow(
                            checked = state.newWorktree,
                            isLargeText = isLargeText,
                            onCheckedChange = { onAction(NewAgentAction.SetNewWorktree(it)) },
                        )
                    }

                    val chosenAgent = state.chosenAgent
                    if (chosenAgent != null && chosenAgent.signedIn == false) {
                        // In the agent's own words for what to do, on the
                        // device where it keeps its credential.
                        Text(
                            text = stringResource(
                                R.string.new_agent_provider_signed_out,
                                chosenAgent.name,
                                hostName,
                            ) + " " + ChatWords.signInStepsThere(chosenAgent.signInHint),
                            style = AmuxTheme.typography.detail,
                            color = colors.accent,
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .testTag(NewAgentTags.SIGNED_OUT_WARNING),
                        )
                    }

                    if (state.selectedHostId != null && chosenAgent == null) {
                        Text(
                            text = stringResource(R.string.new_agent_agents_asking, hostName),
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .testTag(NewAgentTags.AGENTS_ASKING),
                        )
                    } else if (state.selectedHostId != null) {
                        when (state.offer) {
                            NewAgentOfferUi.Offered -> Unit
                            NewAgentOfferUi.OwnModel -> {
                                Text(
                                    text = stringResource(R.string.new_agent_offer_own, providerTitle),
                                    style = AmuxTheme.typography.detail,
                                    color = colors.inkMuted,
                                    modifier = Modifier
                                        .padding(horizontal = Space.margin)
                                        .testTag(NewAgentTags.OFFER_OWN),
                                )
                            }
                            NewAgentOfferUi.Asking -> {
                                Text(
                                    text = stringResource(
                                        R.string.new_agent_offer_asking,
                                        hostName,
                                        providerTitle,
                                    ),
                                    style = AmuxTheme.typography.detail,
                                    color = colors.inkMuted,
                                    modifier = Modifier
                                        .padding(horizontal = Space.margin)
                                        .testTag(NewAgentTags.OFFER_ASKING),
                                )
                            }
                            NewAgentOfferUi.Unavailable -> {
                                Text(
                                    text = stringResource(
                                        R.string.new_agent_offer_unavailable,
                                        hostName,
                                        providerTitle,
                                    ),
                                    style = AmuxTheme.typography.detail,
                                    color = colors.inkMuted,
                                    modifier = Modifier
                                        .padding(horizontal = Space.margin)
                                        .testTag(NewAgentTags.OFFER_UNAVAILABLE),
                                )
                            }
                        }
                    }
                }

                // Name section with live validation error
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    AmuxSectionHeader(title = stringResource(R.string.new_agent_section_name))
                    val nameLabel = stringResource(R.string.new_agent_name_label)
                    AmuxField(
                        value = state.name,
                        onValueChange = { onAction(NewAgentAction.UpdateName(it)) },
                        isError = state.nameProblem != null,
                        placeholder = stringResource(R.string.new_agent_name_placeholder),
                        textStyle = AmuxTheme.typography.mono,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = Space.margin)
                            .semantics { contentDescription = nameLabel }
                            .testTag(NewAgentTags.NAME_FIELD),
                    )
                    val problem = state.nameProblem
                    if (problem != null) {
                        Text(
                            text = ChatWords.nameProblem(problem),
                            style = AmuxTheme.typography.detail,
                            color = colors.removed,
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .testTag(NewAgentTags.NAME_ERROR),
                        )
                    }
                }

            }
        }
    }

    // Folder browsing modal sheet
    if (state.browsing) {
        AmuxSheet(
            onDismissRequest = { onAction(NewAgentAction.SetBrowsing(false)) },
        ) {
            NewAgentDirectoriesContent(
                state = state,
                onAction = onAction,
            )
        }
    }

    // Host / Model / Effort / Permission / Mode picker sheets
    val picker = activePicker
    if (picker != null) {
        AmuxSheet(
            onDismissRequest = { activePicker = null },
        ) {
            when (picker) {
                ActiveNewAgentPicker.Host -> {
                    HostPickerSheetContent(
                        hosts = state.hosts,
                        selectedHostId = state.selectedHostId,
                        onSelect = { hostId ->
                            activePicker = null
                            onAction(NewAgentAction.SelectHost(hostId))
                        },
                        onDismiss = { activePicker = null },
                    )
                }
                ActiveNewAgentPicker.Provider -> {
                    val notSignedIn = stringResource(R.string.new_agent_provider_not_signed_in, hostName)
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_provider_label),
                        options = state.availableProviders.map { offered ->
                            PickerOptionUi(
                                value = offered.provider,
                                title = offered.name,
                                detail = if (offered.signedIn == false) notSignedIn else "",
                                current = offered.provider == state.provider,
                                warn = false,
                                enabled = true,
                            )
                        },
                        onSelect = { value ->
                            activePicker = null
                            onAction(NewAgentAction.SelectProvider(value))
                        },
                        onDismiss = { activePicker = null },
                        tagOf = NewAgentTags::providerChip,
                    )
                }
                ActiveNewAgentPicker.Model -> {
                    val models = state.settings?.models.orEmpty()
                    val defaultModel = stringResource(R.string.chat_settings_default_model)
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_model_label),
                        options = models.map { model ->
                            PickerOptionUi(
                                value = model.value,
                                title = model.displayName,
                                detail = model.description,
                                current = model.current,
                                warn = false,
                                enabled = true,
                                badge = if (model.default) defaultModel else null,
                                older = model.older,
                            )
                        },
                        onSelect = { value ->
                            activePicker = null
                            onAction(NewAgentAction.PickSetting(NewAgentPick.Model(value)))
                        },
                        onDismiss = { activePicker = null },
                    )
                }
                ActiveNewAgentPicker.Effort -> {
                    val efforts = state.settings?.efforts.orEmpty()
                    val defaultLabel = stringResource(R.string.new_agent_effort_default)
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_effort_label),
                        options = efforts.map { effort ->
                            PickerOptionUi(
                                value = effort.value,
                                title = ChatWords.effort(effort.value),
                                detail = if (effort.default) defaultLabel else "",
                                current = effort.current,
                                warn = false,
                                enabled = true,
                            )
                        },
                        onSelect = { value ->
                            activePicker = null
                            onAction(NewAgentAction.PickSetting(NewAgentPick.Effort(value)))
                        },
                        onDismiss = { activePicker = null },
                    )
                }
                ActiveNewAgentPicker.Permission -> {
                    val permissions = state.settings?.permissions.orEmpty().filter { it.settable || it.current }
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_permission_label),
                        options = permissions.map { perm ->
                            PickerOptionUi(
                                value = perm.value,
                                title = ChatWords.permission(perm),
                                detail = ChatWords.permissionDetail(perm),
                                current = perm.current,
                                warn = perm.neverAsks,
                                enabled = perm.settable,
                            )
                        },
                        onSelect = { value ->
                            activePicker = null
                            onAction(NewAgentAction.PickSetting(NewAgentPick.Permission(value)))
                        },
                        onDismiss = { activePicker = null },
                    )
                }
                ActiveNewAgentPicker.Mode -> {
                    val modes = state.settings?.modes.orEmpty().filter { !it.unlisted || it.current }
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_mode_label),
                        options = modes.map { mode ->
                            PickerOptionUi(
                                value = mode.value,
                                title = ChatWords.mode(mode),
                                detail = "",
                                current = mode.current,
                                warn = false,
                                enabled = !mode.unlisted,
                            )
                        },
                        onSelect = { value ->
                            activePicker = null
                            onAction(NewAgentAction.PickSetting(NewAgentPick.Mode(value)))
                        },
                        onDismiss = { activePicker = null },
                    )
                }
            }
        }
    }
}

@Composable
private fun NewAgentStartBar(
    hostName: String?,
    starting: Boolean,
    ready: Boolean,
    failure: String?,
    onStart: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val label = when {
        starting -> stringResource(R.string.new_agent_starting)
        !hostName.isNullOrEmpty() -> stringResource(R.string.new_agent_start_on, hostName)
        else -> stringResource(R.string.new_agent_start_button)
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.ground)
            .windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)),
    ) {
        AmuxHairline(color = colors.hairline.copy(alpha = 0.6f))
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.margin, vertical = Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            if (!failure.isNullOrEmpty()) {
                Text(
                    text = failure,
                    style = AmuxTheme.typography.detail,
                    color = colors.removed,
                    modifier = Modifier.testTag(NewAgentTags.FAILURE),
                )
            }
            AmuxActionButton(
                label = label,
                kind = ActionButtonKind.Primary,
                fillWidth = true,
                enabled = ready,
                onClick = onStart,
                modifier = Modifier.testTag(NewAgentTags.START_BUTTON),
            )
        }
    }
}

@Composable
private fun NewAgentFieldRow(
    label: String,
    value: String,
    monoValue: Boolean,
    isLargeText: Boolean,
    showChevron: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    warnValue: Boolean = false,
    /** The provider whose mark leads the value, where the value names one. */
    mark: String? = null,
) {
    val colors = AmuxTheme.colors
    val shownMark = mark?.takeIf(ProviderMarks::has)
    val valueStyle = if (monoValue) AmuxTheme.typography.monoSmall else AmuxTheme.typography.body
    val valueColor = when {
        warnValue -> colors.removed
        !enabled -> colors.inkFaint
        else -> colors.inkMuted
    }
    val rowModifier = modifier
        .fillMaxWidth()
        .heightIn(min = ThumbTarget.MinSize)
        .let {
            if (enabled) it.clickable(role = Role.Button, onClick = onClick) else it
        }
        .padding(horizontal = Space.l, vertical = Space.m)

    if (isLargeText) {
        Row(
            modifier = rowModifier,
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(Space.xxs),
            ) {
                Text(
                    text = label,
                    style = AmuxTheme.typography.body,
                    color = if (enabled) colors.ink else colors.inkMuted,
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (shownMark != null) ProviderMark(shownMark, value, size = 15.dp, ink = colors.inkMuted)
                    Text(
                        text = value,
                        style = valueStyle,
                        color = valueColor,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            if (showChevron) {
                AmuxDisclosureChevron()
            }
        }
    } else {
        Row(
            modifier = rowModifier,
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Text(
                text = label,
                style = AmuxTheme.typography.body,
                color = if (enabled) colors.ink else colors.inkMuted,
                maxLines = 1,
            )
            Row(
                modifier = Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End),
            ) {
                if (shownMark != null) ProviderMark(shownMark, value, size = 15.dp, ink = colors.inkMuted)
                Text(
                    text = value,
                    style = valueStyle,
                    color = valueColor,
                    textAlign = TextAlign.End,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
            }
            if (showChevron) {
                AmuxDisclosureChevron()
            }
        }
    }
}

@Composable
private fun WorktreeToggleRow(
    checked: Boolean,
    isLargeText: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    val colors = AmuxTheme.colors
    val title = stringResource(R.string.new_agent_worktree_title)
    val detail = stringResource(R.string.new_agent_worktree_detail)
    if (isLargeText) {
        // At large text the switch goes under its words, where there is room
        // for it; the whole block is still the one control.
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .toggleable(value = checked, role = Role.Switch, onValueChange = onCheckedChange)
                .padding(horizontal = Space.l, vertical = Space.m)
                .testTag(NewAgentTags.WORKTREE_ROW),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text(
                text = title,
                style = AmuxTheme.typography.body,
                color = colors.ink,
            )
            Text(
                text = detail,
                style = AmuxTheme.typography.detail,
                color = colors.inkMuted,
            )
            Switch(
                checked = checked,
                onCheckedChange = null,
                colors = amuxSwitchColors(),
                modifier = Modifier.testTag(NewAgentTags.WORKTREE_SWITCH),
            )
        }
    } else {
        AmuxSwitchRow(
            checked = checked,
            onCheckedChange = onCheckedChange,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = ThumbTarget.MinSize)
                .testTag(NewAgentTags.WORKTREE_ROW),
            switchModifier = Modifier.testTag(NewAgentTags.WORKTREE_SWITCH),
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(Space.xxs),
            ) {
                Text(
                    text = title,
                    style = AmuxTheme.typography.body,
                    color = colors.ink,
                )
                Text(
                    text = detail,
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
            }
        }
    }
}

/**
 * Pure Compose body of the folder browser sheet. Exposed directly for headless
 * storybook and Robolectric tests alongside [NewAgentScreen].
 */
@Composable
fun NewAgentDirectoriesContent(
    state: NewAgentScreenState,
    onAction: (NewAgentAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(AmuxTheme.backdrop)
            .verticalScroll(rememberScrollState())
            .padding(bottom = Space.xl)
            .testTag(NewAgentTags.BROWSE_SHEET),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        AmuxSheetHeader(title = stringResource(R.string.new_agent_browse_title)) {
            TextButton(
                onClick = { onAction(NewAgentAction.SetBrowsing(false)) },
                modifier = Modifier.testTag(NewAgentTags.BROWSE_DONE),
            ) {
                Text(
                    text = stringResource(R.string.new_agent_browse_done),
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = colors.accent,
                )
            }
        }

        if (state.listing != NewAgentListingUi.Unavailable) {
            AmuxField(
                value = state.query,
                onValueChange = { onAction(NewAgentAction.UpdateQuery(it)) },
                placeholder = stringResource(R.string.new_agent_browse_search_placeholder),
                leadingIcon = {
                    Icon(
                        icon = AmuxIcon.Search,
                        contentDescription = null,
                        tint = colors.inkMuted,
                    )
                },
                trailingIcon = if (state.query.isNotEmpty()) {
                    {
                        val clearLabel = stringResource(R.string.new_agent_browse_search_clear)
                        IconButton(
                            onClick = { onAction(NewAgentAction.UpdateQuery("")) },
                            modifier = Modifier.testTag(NewAgentTags.BROWSE_SEARCH_CLEAR),
                        ) {
                            Icon(
                                icon = AmuxIcon.X,
                                contentDescription = clearLabel,
                                tint = colors.inkMuted,
                                modifier = Modifier.size(IconSize.Control),
                            )
                        }
                    }
                } else {
                    null
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.margin)
                    .testTag(NewAgentTags.BROWSE_SEARCH),
            )
        }

        // Directory sections
        if (state.searching) {
            if (state.found.isNotEmpty()) {
                DirectorySection(
                    title = stringResource(R.string.new_agent_browse_section_found),
                    directories = state.found,
                    selectedPath = state.directory,
                    isRecent = false,
                    isPinned = state::isPinned,
                    onChoose = { dir ->
                        onAction(NewAgentAction.ChooseDirectory(dir.path))
                        onAction(NewAgentAction.SetBrowsing(false))
                    },
                    onTogglePin = { dir, pin -> onAction(NewAgentAction.PinFolder(dir, pin)) },
                    onRemove = { dir -> onAction(NewAgentAction.RemoveFolder(dir)) },
                )
            } else if (state.listing != NewAgentListingUi.Asking) {
                Text(
                    text = stringResource(R.string.new_agent_browse_no_matches),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                    modifier = Modifier
                        .padding(horizontal = Space.margin)
                        .testTag(NewAgentTags.BROWSE_EMPTY),
                )
            }
        } else {
            if (state.repositories.isNotEmpty()) {
                DirectorySection(
                    title = stringResource(R.string.new_agent_browse_section_repositories),
                    directories = state.repositories,
                    selectedPath = state.directory,
                    isRecent = false,
                    isPinned = state::isPinned,
                    onChoose = { dir ->
                        onAction(NewAgentAction.ChooseDirectory(dir.path))
                        onAction(NewAgentAction.SetBrowsing(false))
                    },
                    onTogglePin = { dir, pin -> onAction(NewAgentAction.PinFolder(dir, pin)) },
                    onRemove = { dir -> onAction(NewAgentAction.RemoveFolder(dir)) },
                )
            }
            if (state.recent.isNotEmpty()) {
                DirectorySection(
                    title = stringResource(R.string.new_agent_browse_section_recent),
                    directories = state.recent,
                    selectedPath = state.directory,
                    isRecent = true,
                    isPinned = state::isPinned,
                    onChoose = { dir ->
                        onAction(NewAgentAction.ChooseDirectory(dir.path))
                        onAction(NewAgentAction.SetBrowsing(false))
                    },
                    onTogglePin = { dir, pin -> onAction(NewAgentAction.PinFolder(dir, pin)) },
                    onRemove = { dir -> onAction(NewAgentAction.RemoveFolder(dir)) },
                )
            }
            if (state.history.isNotEmpty()) {
                DirectorySection(
                    title = stringResource(R.string.new_agent_browse_section_history),
                    directories = state.history,
                    selectedPath = state.directory,
                    isRecent = true,
                    isPinned = state::isPinned,
                    onChoose = { dir ->
                        onAction(NewAgentAction.ChooseDirectory(dir.path))
                        onAction(NewAgentAction.SetBrowsing(false))
                    },
                    onTogglePin = { dir, pin -> onAction(NewAgentAction.PinFolder(dir, pin)) },
                    onRemove = { dir -> onAction(NewAgentAction.RemoveFolder(dir)) },
                )
            }
            if (state.listing == NewAgentListingUi.Ready &&
                state.repositories.isEmpty() &&
                state.recent.isEmpty() &&
                state.history.isEmpty()
            ) {
                Text(
                    text = stringResource(R.string.new_agent_browse_empty),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                    modifier = Modifier
                        .padding(horizontal = Space.margin)
                        .testTag(NewAgentTags.BROWSE_EMPTY),
                )
            }
        }

        when (state.listing) {
            NewAgentListingUi.Asking -> {
                Text(
                    text = stringResource(R.string.new_agent_browse_reading),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                    modifier = Modifier
                        .padding(horizontal = Space.margin)
                        .testTag(NewAgentTags.BROWSE_READING),
                )
            }
            NewAgentListingUi.Unavailable -> {
                Text(
                    text = stringResource(R.string.new_agent_browse_unavailable),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                    modifier = Modifier
                        .padding(horizontal = Space.margin)
                        .testTag(NewAgentTags.BROWSE_UNAVAILABLE),
                )
            }
            NewAgentListingUi.None, NewAgentListingUi.Ready -> Unit
        }

        // Typed custom path entry
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            AmuxSectionHeader(title = stringResource(R.string.new_agent_browse_section_typed))
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.margin),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                AmuxField(
                    value = state.typedPath,
                    onValueChange = { onAction(NewAgentAction.UpdateTypedPath(it)) },
                    placeholder = stringResource(R.string.new_agent_browse_typed_placeholder),
                    textStyle = AmuxTheme.typography.mono,
                    modifier = Modifier
                        .weight(1f)
                        .testTag(NewAgentTags.BROWSE_TYPED),
                )
                val trimmedTyped = state.typedPath.trim()
                val useSpoken = stringResource(R.string.new_agent_browse_typed_use_spoken)
                AmuxActionButton(
                    label = stringResource(R.string.new_agent_browse_typed_use),
                    kind = ActionButtonKind.Outline,
                    enabled = trimmedTyped.isNotEmpty(),
                    onClick = {
                        if (trimmedTyped.isNotEmpty()) {
                            onAction(NewAgentAction.ChooseDirectory(trimmedTyped))
                            onAction(NewAgentAction.SetBrowsing(false))
                        }
                    },
                    modifier = Modifier
                        .semantics { contentDescription = useSpoken }
                        .testTag(NewAgentTags.BROWSE_TYPED_USE),
                )
            }
        }
    }
}

/**
 * A folder that is chosen by a tap and, held, opens its one other act: off
 * the host's recent folders, or out of its repositories where it is kept
 * there. [content] puts the modifier it is given on what is pressed.
 */
@Composable
private fun FolderHold(
    pinned: Boolean,
    onClick: () -> Unit,
    onUnpin: () -> Unit,
    onRemove: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable (Modifier) -> Unit,
) {
    val colors = AmuxTheme.colors
    var open by remember { mutableStateOf(false) }
    val act = if (pinned) onUnpin else onRemove
    val label = stringResource(
        if (pinned) R.string.new_agent_browse_pin_remove else R.string.new_agent_recent_remove,
    )
    Box(modifier = modifier) {
        content(
            Modifier
                .combinedClickable(
                    role = Role.Button,
                    onClick = onClick,
                    onLongClick = { open = true },
                    onLongClickLabel = stringResource(R.string.action_more),
                )
                .semantics {
                    customActions = listOf(
                        CustomAccessibilityAction(label) {
                            act()
                            true
                        },
                    )
                },
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = colors.raised) {
            DropdownMenuItem(
                text = { Text(text = label, color = colors.ink) },
                leadingIcon = {
                    Icon(
                        icon = if (pinned) AmuxIcon.PinOff else AmuxIcon.X,
                        contentDescription = null,
                        tint = colors.inkMuted,
                    )
                },
                onClick = {
                    open = false
                    act()
                },
                modifier = Modifier.testTag(NewAgentTags.FOLDER_REMOVE),
            )
        }
    }
}

@Composable
private fun DirectorySection(
    title: String,
    directories: List<Directory>,
    selectedPath: String,
    isRecent: Boolean,
    isPinned: (String) -> Boolean,
    onChoose: (Directory) -> Unit,
    onTogglePin: (Directory, Boolean) -> Unit,
    onRemove: (Directory) -> Unit,
) {
    val colors = AmuxTheme.colors
    Column(modifier = Modifier.fillMaxWidth()) {
        AmuxSectionHeader(title = title)
        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
            directories.forEachIndexed { index, dir ->
                if (index > 0) AmuxInsetHairline()
                val pinned = isPinned(dir.path)
                val chosen = selectedPath == dir.path
                val pinDesc = stringResource(
                    if (pinned) R.string.new_agent_browse_pin_remove else R.string.new_agent_browse_pin_add,
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    FolderHold(
                        pinned = pinned,
                        onClick = { onChoose(dir) },
                        onUnpin = { onTogglePin(dir, false) },
                        onRemove = { onRemove(dir) },
                        modifier = Modifier.weight(1f),
                    ) { held ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = ThumbTarget.MinSize)
                                .then(held)
                                .padding(start = Space.l, end = Space.s, top = Space.s, bottom = Space.s)
                                .semantics {
                                    contentDescription = dir.path
                                    selected = chosen
                                }
                                .testTag(NewAgentTags.browseDirectory(dir.name)),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.m),
                        ) {
                            Icon(
                                icon = if (isRecent) AmuxIcon.Clock else AmuxIcon.Folder,
                                contentDescription = null,
                                tint = colors.inkFaint,
                                modifier = Modifier.size(IconSize.Control),
                            )
                            Column(
                                modifier = Modifier.weight(1f),
                                verticalArrangement = Arrangement.spacedBy(Space.xxs),
                            ) {
                                Text(
                                    text = dir.name,
                                    style = AmuxTheme.typography.identifier,
                                    color = colors.ink,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    text = PlaceNames.path(dir.path),
                                    style = AmuxTheme.typography.monoSmall,
                                    color = colors.inkFaint,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            if (chosen) {
                                AmuxCheckMark()
                            }
                        }
                    }
                    IconButton(
                        onClick = { onTogglePin(dir, !pinned) },
                        modifier = Modifier.testTag(NewAgentTags.browsePin(dir.name)),
                    ) {
                        Icon(
                            icon = if (pinned) AmuxIcon.Pin else AmuxIcon.Pin,
                            contentDescription = pinDesc,
                            tint = if (pinned) colors.accent else colors.inkFaint,
                            modifier = Modifier.size(IconSize.Control),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun HostPickerSheetContent(
    hosts: List<HostView>,
    selectedHostId: ByteKey?,
    onSelect: (ByteKey) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(AmuxTheme.backdrop)
            .verticalScroll(rememberScrollState())
            .padding(bottom = Space.xl)
            .testTag(NewAgentTags.HOST_SHEET),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        PickerSheetHeader(
            title = stringResource(R.string.new_agent_host_sheet_title),
            onDismiss = onDismiss,
        )
        AmuxPanel(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.margin),
        ) {
            Column(modifier = Modifier.fillMaxWidth().selectableGroup()) {
                hosts.forEachIndexed { index, host ->
                    if (index > 0) AmuxHairline()
                    val selected = host.hostId == selectedHostId
                    val subtitle = hostPickerSubtitle(host)
                    AmuxRadioRow(
                        title = host.name,
                        detail = subtitle,
                        selected = selected,
                        warn = false,
                        enabled = host.isOnline,
                        onClick = { if (host.isOnline) onSelect(host.hostId) },
                        modifier = Modifier.testTag(NewAgentTags.hostOption(host.name)),
                    )
                }
            }
        }
    }
}

@Immutable
private data class PickerOptionUi(
    val value: String,
    val title: String,
    val detail: String,
    val current: Boolean,
    val warn: Boolean,
    val enabled: Boolean,
    /// A quiet word beside the title: "Default".
    val badge: String? = null,
    /// Listed under "Older models", opened in place.
    val older: Boolean = false,
)

@Composable
private fun ChoicePickerSheetContent(
    title: String,
    options: List<PickerOptionUi>,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit,
    tagOf: (String) -> String = NewAgentTags::pickerOption,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(AmuxTheme.backdrop)
            .verticalScroll(rememberScrollState())
            .padding(bottom = Space.xl)
            .testTag(NewAgentTags.PICKER_SHEET),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        PickerSheetHeader(title = title, onDismiss = onDismiss)
        AmuxPanel(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.margin),
        ) {
            val row: @Composable (PickerOptionUi) -> Unit = { option ->
                AmuxRadioRow(
                    title = option.title,
                    detail = option.detail,
                    badge = option.badge,
                    selected = option.current,
                    warn = option.warn,
                    enabled = option.enabled,
                    onClick = { if (option.enabled) onSelect(option.value) },
                    modifier = Modifier.testTag(tagOf(option.value)),
                )
            }
            val older = options.filter { it.older }
            var showOlder by rememberSaveable { mutableStateOf(false) }
            Column(modifier = Modifier.fillMaxWidth().selectableGroup()) {
                options.filterNot { it.older }.forEachIndexed { index, option ->
                    if (index > 0) AmuxHairline()
                    row(option)
                }
                if (older.isNotEmpty()) {
                    AmuxHairline()
                    OlderModelsRow(
                        shown = showOlder,
                        onClick = { showOlder = !showOlder },
                        tag = NewAgentTags.OLDER_MODELS,
                    )
                    if (showOlder) {
                        older.forEach { option ->
                            AmuxHairline()
                            row(option)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PickerSheetHeader(
    title: String,
    onDismiss: () -> Unit,
) {
    AmuxSheetHeader(title = title, onClose = onDismiss)
}

@Composable
private fun hostPickerSubtitle(host: HostView): String = when (host.group) {
    HostGroup.AWAY -> stringResource(R.string.new_agent_host_away)
    HostGroup.CONNECTING -> stringResource(R.string.new_agent_host_connecting)
    HostGroup.OFFLINE -> stringResource(R.string.new_agent_host_offline)
    HostGroup.THIS_DEVICE, HostGroup.LOCAL, HostGroup.DIRECT, HostGroup.SSH, HostGroup.RELAYED, HostGroup.ONLINE -> {
        val route = when (host.group) {
            HostGroup.LOCAL -> stringResource(R.string.new_agent_host_local)
            HostGroup.DIRECT -> stringResource(R.string.new_agent_host_direct)
            HostGroup.SSH -> stringResource(R.string.new_agent_host_ssh)
            HostGroup.RELAYED -> stringResource(R.string.new_agent_host_relayed)
            else -> null
        }
        listOfNotNull(host.platform?.label, route).joinToString(" · ")
    }
}

/**
 * The agent's first message, written as in its chat's composer: words with
 * photos and files among them where they were put, the `+` putting one at
 * the caret. It waits here until the agent runs, then goes to its chat.
 */
@Composable
private fun NewAgentMessage(
    state: NewAgentScreenState,
    onAction: (NewAgentAction) -> Unit,
    pastesAsAttachment: (String) -> Boolean,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    var menuOpen by remember { mutableStateOf(false) }
    val field = rememberDraftField(
        message = state.message,
        draftEdits = state.messageEdits,
        pastesAsAttachment = pastesAsAttachment,
        onDraftChange = { onAction(NewAgentAction.Compose(it)) },
    )
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        AmuxSectionHeader(title = stringResource(R.string.new_agent_section_message))
        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
            Column(modifier = Modifier.fillMaxWidth()) {
                val placeholder = stringResource(R.string.new_agent_message_placeholder)
                DraftTextField(
                    field = field,
                    images = state.files,
                    placeholder = placeholder,
                    style = typography.body.copy(color = colors.ink),
                    outputTransformation = null,
                    minLines = 3,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = Space.l, end = Space.l, top = Space.m)
                        .semantics { contentDescription = placeholder }
                        .testTag(NewAgentTags.MESSAGE_FIELD),
                )
                Box(modifier = Modifier.padding(start = Space.xs, bottom = Space.xxs)) {
                    val attachLabel = stringResource(R.string.chat_composer_attach)
                    IconButton(
                        onClick = { menuOpen = true },
                        modifier = Modifier
                            .semantics { contentDescription = attachLabel }
                            .testTag(NewAgentTags.MESSAGE_ATTACH),
                    ) {
                        Icon(
                            icon = AmuxIcon.Plus,
                            contentDescription = null,
                            tint = colors.ink,
                            modifier = Modifier.size(IconSize.Control),
                        )
                    }
                    DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                        DropdownMenuItem(
                            text = { Text(text = stringResource(R.string.chat_composer_attach_photo)) },
                            leadingIcon = { Icon(icon = AmuxIcon.Image, contentDescription = null, tint = colors.ink) },
                            onClick = {
                                menuOpen = false
                                onAction(NewAgentAction.Attach(AttachChoice.Photo, field.state.selection.max))
                            },
                            modifier = Modifier.testTag(NewAgentTags.MESSAGE_ATTACH_PHOTO),
                        )
                        DropdownMenuItem(
                            text = { Text(text = stringResource(R.string.chat_composer_attach_file)) },
                            leadingIcon = { Icon(icon = AmuxIcon.FileText, contentDescription = null, tint = colors.ink) },
                            onClick = {
                                menuOpen = false
                                onAction(NewAgentAction.Attach(AttachChoice.File, field.state.selection.max))
                            },
                            modifier = Modifier.testTag(NewAgentTags.MESSAGE_ATTACH_FILE),
                        )
                    }
                }
            }
        }
        val refusal = state.refusal
        if (refusal != null) {
            Text(
                text = refusal,
                style = typography.detail,
                color = colors.removed,
                modifier = Modifier
                    .padding(horizontal = Space.margin)
                    .testTag(NewAgentTags.MESSAGE_REFUSAL),
            )
        }
    }
}
