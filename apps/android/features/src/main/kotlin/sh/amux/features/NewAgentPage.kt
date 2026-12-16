package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import sh.amux.appcore.Act
import sh.amux.appcore.FolderGroupOf
import sh.amux.appcore.FoldersAct
import sh.amux.appcore.FoldersView
import sh.amux.appcore.MessageAct
import sh.amux.appcore.NewAgentAct
import sh.amux.appcore.NewAgentView
import sh.amux.appcore.Offer
import sh.amux.appcore.Offered
import sh.amux.appcore.PlaceRow
import sh.amux.appcore.WhyNot
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.appcore.NewAgentPick
import sh.amux.appcore.Reach
import sh.amux.wire.ByteKey
import sh.amux.words.ChatWords
import sh.amux.words.FilesWords
import sh.amux.words.PlaceNames

/** Which list of choices is open over the page. */
private enum class NewAgentPicker { Device, Agent, Model, Effort, Permission, Mode }

/**
 * Starting an agent as the core has it: the first message, the device, its
 * folder, the agent and its settings, and a name. Every choice is the core's
 * offer; [back] leaves the page.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewAgentPage(
    page: NewAgentView,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    back: (() -> Unit)?,
    modifier: Modifier = Modifier,
    blob: (ByteKey) -> ByteArray? = { null },
    platform: ComposerPlatform = ComposerPlatform(),
) {
    val folders = page.folders
    if (folders != null) {
        NewAgentFolders(page, folders, press, act, modifier)
        return
    }
    val colors = AmuxTheme.colors
    val largeText = LocalDensity.current.fontScale >= 1.3f
    val scroll = rememberScrollState()
    var picker by remember { mutableStateOf<NewAgentPicker?>(null) }
    val newAgent = { it: NewAgentAct -> act(Act.NewAgent(page.profile, it)) }
    val write = { it: MessageAct -> newAgent(NewAgentAct.Write(it)) }
    val device = page.devices.firstOrNull { it.chosen }
    val agent = page.agents.firstOrNull { it.chosen }
    val deviceName = device?.name ?: stringResource(R.string.new_agent_host_fallback)
    val message = rememberCoreChipField(
        given = { page.field },
        chips = { page.chips },
        typed = { words, rev -> write(MessageAct.Typed(words, rev)) },
        pasted = { text, at -> write(MessageAct.AttachText(text, at)) },
    )
    val name = rememberCoreField(given = { page.name }) { words, rev -> newAgent(NewAgentAct.Name(words, rev)) }

    AmuxGround(modifier = modifier.testTag(NewAgentTags.SCREEN)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                AmuxTopBar(
                    title = stringResource(R.string.new_agent_title),
                    scrolled = scroll.canScrollBackward,
                    onNavigate = back,
                    navigationModifier = Modifier.testTag(NewAgentTags.BACK),
                )
            },
            bottomBar = {
                NewAgentStartBar(
                    hostName = device?.name,
                    starting = false,
                    ready = page.start.act != null,
                    failure = page.why?.let { whyNot(it) },
                    onStart = { press(page.start) },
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
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    AmuxSectionHeader(title = stringResource(R.string.new_agent_section_message))
                    var attachMenuOpen by remember { mutableStateOf(false) }
                    AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                        Column(modifier = Modifier.fillMaxWidth()) {
                            val placeholder = stringResource(R.string.new_agent_message_placeholder)
                            DraftTextField(
                                field = message,
                                images = blob,
                                placeholder = placeholder,
                                style = AmuxTheme.typography.body.copy(color = colors.ink),
                                outputTransformation = null,
                                minLines = 3,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(start = Space.l, end = Space.l, top = Space.m)
                                    .semantics { contentDescription = placeholder }
                                    .testTag(NewAgentTags.MESSAGE_FIELD),
                            )
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(start = Space.xs, end = Space.l, bottom = Space.xxs),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(Space.s),
                            ) {
                                Box {
                                    val attachLabel = stringResource(R.string.chat_composer_attach)
                                    IconButton(
                                        onClick = { attachMenuOpen = true },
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
                                    DropdownMenu(expanded = attachMenuOpen, onDismissRequest = { attachMenuOpen = false }) {
                                        DropdownMenuItem(
                                            text = { Text(text = stringResource(R.string.chat_composer_attach_photo)) },
                                            leadingIcon = { Icon(icon = AmuxIcon.Image, contentDescription = null, tint = colors.ink) },
                                            onClick = {
                                                attachMenuOpen = false
                                                val at = message.state.selection.max.toUInt()
                                                platform.pick(AttachChoice.Photo) { files ->
                                                    if (files.isNotEmpty()) write(MessageAct.Attach(files, at))
                                                }
                                            },
                                            modifier = Modifier.testTag(NewAgentTags.MESSAGE_ATTACH_PHOTO),
                                        )
                                        DropdownMenuItem(
                                            text = { Text(text = stringResource(R.string.chat_composer_attach_file)) },
                                            leadingIcon = { Icon(icon = AmuxIcon.FileText, contentDescription = null, tint = colors.ink) },
                                            onClick = {
                                                attachMenuOpen = false
                                                val at = message.state.selection.max.toUInt()
                                                platform.pick(AttachChoice.File) { files ->
                                                    if (files.isNotEmpty()) write(MessageAct.Attach(files, at))
                                                }
                                            },
                                            modifier = Modifier.testTag(NewAgentTags.MESSAGE_ATTACH_FILE),
                                        )
                                    }
                                }
                                if (page.chips.any { it.attaching }) {
                                    Text(
                                        text = stringResource(R.string.chat_composer_attaching),
                                        style = AmuxTheme.typography.caption,
                                        color = colors.inkFaint,
                                        modifier = Modifier.testTag(ChatComposerTags.ATTACHING),
                                    )
                                }
                            }
                        }
                    }
                    page.unattached?.let {
                        Note(notAttached(it.name, it.why), Modifier.testTag(NewAgentTags.MESSAGE_REFUSAL), error = true)
                    }
                }

                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    AmuxSectionHeader(title = stringResource(R.string.new_agent_section_where))
                    if (page.devices.isEmpty()) {
                        Note(stringResource(R.string.new_agent_no_hosts), Modifier.testTag(NewAgentTags.NO_HOSTS))
                    } else {
                        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                            val many = page.devices.size > 1 || device == null
                            NewAgentFieldRow(
                                label = stringResource(R.string.new_agent_host_label),
                                value = device?.name ?: stringResource(R.string.new_agent_host_choose),
                                monoValue = false,
                                isLargeText = largeText,
                                showChevron = many,
                                enabled = many,
                                onClick = { picker = NewAgentPicker.Device },
                                modifier = Modifier
                                    .semantics { reportedValue = device?.name.orEmpty() }
                                    .testTag(NewAgentTags.HOST_ROW),
                            )
                            AmuxInsetHairline()
                            val folder = page.folder
                            NewAgentFieldRow(
                                label = stringResource(R.string.new_agent_folder_label),
                                value = folder?.let { PlaceNames.path(it.path) } ?: stringResource(R.string.new_agent_directory_choose),
                                monoValue = folder != null,
                                isLargeText = largeText,
                                showChevron = true,
                                enabled = page.chooseFolder.act != null,
                                onClick = { press(page.chooseFolder) },
                                modifier = Modifier
                                    .semantics { reportedValue = folder?.path.orEmpty() }
                                    .testTag(NewAgentTags.DIRECTORY_ROW),
                            )
                        }
                    }
                    page.folderNotChanged?.let { Note(whyNot(it), error = true) }
                }

                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    AmuxSectionHeader(title = stringResource(R.string.new_agent_section_agent))
                    AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                        NewAgentFieldRow(
                            label = stringResource(R.string.new_agent_provider_label),
                            value = agent?.name ?: stringResource(R.string.new_agent_provider_choose),
                            monoValue = false,
                            isLargeText = largeText,
                            showChevron = true,
                            enabled = page.agents.isNotEmpty(),
                            onClick = { picker = NewAgentPicker.Agent },
                            mark = agent?.agent,
                            modifier = Modifier
                                .semantics { reportedValue = agent?.agent.orEmpty() }
                                .testTag(NewAgentTags.PROVIDER_ROW),
                        )
                        val settings = agent?.settings
                        val unnamed = stringResource(R.string.new_agent_unnamed_value)
                        if (settings != null) {
                            if (settings.models.isNotEmpty()) {
                                AmuxInsetHairline()
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_model_label),
                                    value = settings.models.firstOrNull { it.current }?.displayName ?: unnamed,
                                    monoValue = false,
                                    isLargeText = largeText,
                                    showChevron = true,
                                    enabled = true,
                                    onClick = { picker = NewAgentPicker.Model },
                                    modifier = Modifier.testTag(NewAgentTags.MODEL_ROW),
                                )
                            }
                            if (settings.changeable.effort && settings.efforts.isNotEmpty()) {
                                AmuxInsetHairline()
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_effort_label),
                                    value = settings.efforts.firstOrNull { it.current }?.let { ChatWords.effort(it.value) } ?: unnamed,
                                    monoValue = false,
                                    isLargeText = largeText,
                                    showChevron = true,
                                    enabled = true,
                                    onClick = { picker = NewAgentPicker.Effort },
                                    modifier = Modifier.testTag(NewAgentTags.EFFORT_ROW),
                                )
                            }
                            if (settings.changeable.permission && settings.permissions.isNotEmpty()) {
                                AmuxInsetHairline()
                                val current = settings.permissions.firstOrNull { it.current }
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_permission_label),
                                    value = current?.let(ChatWords::permission) ?: unnamed,
                                    monoValue = false,
                                    isLargeText = largeText,
                                    showChevron = true,
                                    enabled = true,
                                    warnValue = current?.neverAsks == true,
                                    onClick = { picker = NewAgentPicker.Permission },
                                    modifier = Modifier.testTag(NewAgentTags.PERMISSION_ROW),
                                )
                            }
                            if (settings.changeable.mode && settings.modes.isNotEmpty()) {
                                AmuxInsetHairline()
                                NewAgentFieldRow(
                                    label = stringResource(R.string.new_agent_mode_label),
                                    value = settings.modes.firstOrNull { it.current }?.let(ChatWords::mode)
                                        ?: stringResource(R.string.new_agent_own_mode),
                                    monoValue = false,
                                    isLargeText = largeText,
                                    showChevron = true,
                                    enabled = true,
                                    onClick = { picker = NewAgentPicker.Mode },
                                    modifier = Modifier.testTag(NewAgentTags.MODE_ROW),
                                )
                            }
                        }
                        page.newWorkspace?.let { on ->
                            AmuxInsetHairline()
                            WorktreeToggleRow(
                                checked = on,
                                isLargeText = largeText,
                                onCheckedChange = { newAgent(NewAgentAct.NewWorkspace(it)) },
                            )
                        }
                    }
                    if (agent?.signedOut != null) {
                        Note(
                            stringResource(R.string.new_agent_provider_signed_out, agent.name, deviceName) + " " +
                                ChatWords.signInStepsThere(agent.signedOut.orEmpty()),
                            Modifier.testTag(NewAgentTags.SIGNED_OUT_WARNING),
                        )
                    }
                    when {
                        device != null && page.agents.isEmpty() ->
                            Note(stringResource(R.string.new_agent_agents_asking, deviceName), Modifier.testTag(NewAgentTags.AGENTS_ASKING))
                        agent?.offered == Offered.ASKING ->
                            Note(stringResource(R.string.new_agent_offer_asking, deviceName, agent.name), Modifier.testTag(NewAgentTags.OFFER_ASKING))
                        agent?.offered == Offered.UNAVAILABLE ->
                            Note(stringResource(R.string.new_agent_offer_unavailable, deviceName, agent.name), Modifier.testTag(NewAgentTags.OFFER_UNAVAILABLE))
                    }
                    page.gaveWay?.let { Note(stringResource(R.string.new_agent_gave_way, it, deviceName)) }
                }

                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    AmuxSectionHeader(title = stringResource(R.string.new_agent_section_name))
                    AmuxField(
                        value = name.value,
                        onValueChange = name::edited,
                        isError = page.nameProblem != null,
                        placeholder = stringResource(R.string.new_agent_name_placeholder),
                        textStyle = AmuxTheme.typography.mono,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = Space.margin)
                            .testTag(NewAgentTags.NAME_FIELD),
                    )
                    page.nameProblem?.let { Note(ChatWords.nameProblem(it), Modifier.testTag(NewAgentTags.NAME_ERROR), error = true) }
                }
            }
        }
    }

    picker?.let { open ->
        val close = { picker = null }
        val settings = agent?.settings
        val pick = { it: NewAgentPick ->
            close()
            agent?.let { chosen -> newAgent(NewAgentAct.Pick(chosen.agent, it)) }
        }
        AmuxSheet(onDismissRequest = close) {
            when (open) {
                NewAgentPicker.Device -> ChoicePickerSheetContent(
                    title = stringResource(R.string.new_agent_host_sheet_title),
                    options = page.devices.mapIndexed { index, it ->
                        PickerOptionUi(
                            value = index.toString(),
                            title = it.name,
                            detail = if (it.reach is Reach.Online || it.here) "" else stringResource(R.string.new_agent_device_away),
                            current = it.chosen,
                            warn = false,
                            enabled = it.pick.act != null,
                        )
                    },
                    onSelect = { value ->
                        close()
                        page.devices.getOrNull(value.toInt())?.let { press(it.pick) }
                    },
                    onDismiss = close,
                    tagOf = { value -> NewAgentTags.hostOption(page.devices[value.toInt()].name) },
                )
                NewAgentPicker.Agent -> {
                    val notSignedIn = stringResource(R.string.new_agent_provider_not_signed_in, deviceName)
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_provider_label),
                        options = page.agents.map {
                            PickerOptionUi(
                                value = it.agent,
                                title = it.name,
                                detail = if (it.signedOut != null) notSignedIn else "",
                                current = it.chosen,
                                warn = false,
                                enabled = it.pick.act != null,
                            )
                        },
                        onSelect = { value ->
                            close()
                            page.agents.firstOrNull { it.agent == value }?.let { press(it.pick) }
                        },
                        onDismiss = close,
                        tagOf = NewAgentTags::providerChip,
                    )
                }
                NewAgentPicker.Model -> {
                    val defaultModel = stringResource(R.string.chat_settings_default_model)
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_model_label),
                        options = settings?.models.orEmpty().map {
                            PickerOptionUi(
                                value = it.value,
                                title = it.displayName,
                                detail = it.description,
                                current = it.current,
                                warn = false,
                                enabled = true,
                                badge = if (it.default) defaultModel else null,
                                older = it.older,
                            )
                        },
                        onSelect = { pick(NewAgentPick.Model(it)) },
                        onDismiss = close,
                    )
                }
                NewAgentPicker.Effort -> {
                    val defaultLabel = stringResource(R.string.new_agent_effort_default)
                    ChoicePickerSheetContent(
                        title = stringResource(R.string.new_agent_effort_label),
                        options = settings?.efforts.orEmpty().map {
                            PickerOptionUi(
                                value = it.value,
                                title = ChatWords.effort(it.value),
                                detail = if (it.default) defaultLabel else "",
                                current = it.current,
                                warn = false,
                                enabled = true,
                            )
                        },
                        onSelect = { pick(NewAgentPick.Effort(it)) },
                        onDismiss = close,
                    )
                }
                NewAgentPicker.Permission -> ChoicePickerSheetContent(
                    title = stringResource(R.string.new_agent_permission_label),
                    options = settings?.permissions.orEmpty().filter { it.settable || it.current }.map {
                        PickerOptionUi(
                            value = it.value,
                            title = ChatWords.permission(it),
                            detail = ChatWords.permissionDetail(it),
                            current = it.current,
                            warn = it.neverAsks,
                            enabled = it.settable,
                        )
                    },
                    onSelect = { pick(NewAgentPick.Permission(it)) },
                    onDismiss = close,
                )
                NewAgentPicker.Mode -> ChoicePickerSheetContent(
                    title = stringResource(R.string.new_agent_mode_label),
                    options = settings?.modes.orEmpty().filter { !it.unlisted || it.current }.map {
                        PickerOptionUi(
                            value = it.value,
                            title = ChatWords.mode(it),
                            detail = "",
                            current = it.current,
                            warn = false,
                            enabled = !it.unlisted,
                        )
                    },
                    onSelect = { pick(NewAgentPick.Mode(it)) },
                    onDismiss = close,
                )
            }
        }
    }
}

@Composable
private fun Note(words: String, modifier: Modifier = Modifier, error: Boolean = false) = Text(
    text = words,
    style = AmuxTheme.typography.detail,
    color = if (error) AmuxTheme.colors.removed else AmuxTheme.colors.inkMuted,
    modifier = modifier.padding(horizontal = Space.margin),
)

/**
 * The folder a new agent starts in, chosen from the core's lists: the folders
 * used lately and the repositories kept, what the words found, or what is in
 * the folder being looked in.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun NewAgentFolders(
    page: NewAgentView,
    folders: FoldersView,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    modifier: Modifier,
) {
    val colors = AmuxTheme.colors
    val choose = { it: FoldersAct -> act(Act.NewAgent(page.profile, NewAgentAct.Folders(it))) }
    val device = page.devices.firstOrNull { it.chosen }?.name ?: stringResource(R.string.new_agent_host_fallback)
    val inside = folders.inside
    val listState = rememberLazyListState()
    val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
    val back = { if (inside != null && folders.up.act != null) press(folders.up) else choose(FoldersAct.Close) }
    val words = rememberCoreField(given = { folders.words }) { typed, rev -> choose(FoldersAct.Typed(typed, rev)) }
    BackHandler(onBack = back)
    AmuxGround(modifier = modifier.fillMaxSize().testTag(NewAgentTags.FOLDERS)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                AmuxTopBar(
                    title = inside?.let { FilesWords.folder(it.name) } ?: stringResource(R.string.new_agent_folder_label),
                    subtitle = device,
                    scrolled = scrolled,
                    onNavigate = back,
                    navigationModifier = Modifier.testTag(NewAgentTags.FOLDERS_BACK),
                )
            },
            bottomBar = {
                Column(modifier = Modifier.navigationBarsPadding().imePadding()) {
                    folders.take?.let { taken ->
                        AmuxActionButton(
                            label = FilesWords.use(FilesWords.folder(taken.folder.name.joinToString("") { it.text })),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { press(taken.take) },
                            modifier = Modifier
                                .padding(horizontal = Space.margin)
                                .padding(top = Space.s)
                                .testTag(NewAgentTags.FOLDER_USE),
                        )
                    }
                    AmuxField(
                        value = words.value,
                        onValueChange = words::edited,
                        placeholder = stringResource(R.string.new_agent_folder_search),
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = Space.margin, vertical = Space.s)
                            .testTag(NewAgentTags.FOLDER_SEARCH),
                    )
                }
            },
        ) { innerPadding ->
            LazyColumn(
                state = listState,
                contentPadding = PaddingValues(bottom = Space.l),
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .testTag(NewAgentTags.FOLDER_ROWS),
            ) {
                val problem = folders.problem
                val missing = folders.missing
                when {
                    problem != null -> item {
                        FilesProblemNote(problem, device, folder = true, onTryAgain = { press(folders.askAgain) })
                    }
                    missing != null -> item { FolderNote(FilesWords.noFolder(device, missing)) }
                    folders.loading && folders.groups.all { it.rows.isEmpty() } ->
                        item { FilesWaiting(stringResource(R.string.files_reading_folder)) }
                    else -> {
                        for (group in folders.groups) {
                            if (group.rows.isEmpty()) continue
                            when (group.of) {
                                FolderGroupOf.Kept -> header("kept") { stringResource(R.string.new_agent_browse_section_repositories) }
                                FolderGroupOf.Lately, FolderGroupOf.LatelyEverywhere ->
                                    header("recent") { stringResource(R.string.new_agent_browse_section_recent) }
                                is FolderGroupOf.Found, FolderGroupOf.Inside -> Unit
                            }
                            placeRows(group.rows, keyed = group.of.toString(), press = press, opens = group.of == FolderGroupOf.Inside)
                        }
                        if (inside != null && folders.groups.all { it.rows.isEmpty() }) {
                            item { FolderNote(stringResource(R.string.new_agent_folder_none_inside)) }
                        }
                        if (folders.browse.act != null) {
                            item(key = "browse") {
                                BrowseRow(
                                    label = FilesWords.browse(device),
                                    first = folders.groups.all { it.rows.isEmpty() },
                                    onClick = { press(folders.browse) },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun LazyListScope.placeRows(rows: List<PlaceRow>, keyed: String, press: (Offer) -> Unit, opens: Boolean) =
    items(rows, key = { "$keyed/${it.folder.path}" }) { row ->
        FolderChoiceRow(
            folder = row.folder,
            chosen = row.chosen,
            kept = row.letGo.act != null,
            recent = row.remove.act != null,
            showsPlace = !opens,
            onClick = { press(row.press) },
            onOpen = if (opens && row.folder.takes) ({ press(row.lookIn) }) else null,
            // A held row's menu keeps or lets go of it, and takes it off the list.
            onAction = { action ->
                when (action) {
                    is NewAgentAction.PinFolder -> press(if (action.pinned) row.keep else row.letGo)
                    is NewAgentAction.RemoveFolder -> press(row.remove)
                    else -> Unit
                }
            },
        )
    }

/** Why an agent was not started, or a folder not changed. */
@Composable
private fun whyNot(why: WhyNot): String = when (why) {
    is WhyNot.Refused -> why.v1
    is WhyNot.OutOfReach -> why.v1 ?: stringResource(R.string.agent_not_done_unreachable)
    WhyNot.Lost -> stringResource(R.string.new_agent_lost)
    WhyNot.NotKnown -> stringResource(R.string.agent_not_done_unsure)
}

@Composable
private fun notAttached(name: String, why: sh.amux.appcore.NotAttachedWhy): String = when (why) {
    is sh.amux.appcore.NotAttachedWhy.TooLarge -> stringResource(R.string.new_agent_not_attached_large, name, why.limitMb.toInt())
    sh.amux.appcore.NotAttachedWhy.NoImages -> stringResource(R.string.new_agent_not_attached_images, name)
    is sh.amux.appcore.NotAttachedWhy.Failed -> why.v1
}
