package sh.amux.features

import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.compose.runtime.rememberUpdatedState

import androidx.compose.runtime.LaunchedEffect

import sh.amux.words.CalloutKey

import sh.amux.design.ThumbTarget
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.Spacer
import sh.amux.design.IconSize
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.offset
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import sh.amux.appcore.RowState
import sh.amux.words.workingDirectory
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.Instant
import kotlinx.coroutines.delay
import androidx.compose.foundation.lazy.items
import androidx.compose.ui.draw.alpha
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxTheme
import sh.amux.design.LocalAmuxPhotographed
import sh.amux.design.Space
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.layout.heightIn
import sh.amux.push.Said
import sh.amux.push.Wants
import sh.amux.uistate.ActivityKind
import sh.amux.uistate.AgentKey
import sh.amux.wire.AgentNameProblem
import sh.amux.uistate.DeleteWarning
import sh.amux.appcore.FleetFilter
import sh.amux.appcore.FleetOnly
import sh.amux.appcore.FleetRow
import sh.amux.appvalues.HostView
import sh.amux.appvalues.RelayLink
import sh.amux.appcore.Repository
import sh.amux.appcore.SecondLine
import sh.amux.appcore.SectionKind
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import sh.amux.words.FleetCardFace
import sh.amux.words.native
import sh.amux.words.ChatWords
import sh.amux.words.FleetWords
import sh.amux.words.PlaceNames
import sh.amux.words.closed
import sh.amux.words.deletable
import sh.amux.words.elaboration
import sh.amux.words.hostName
import sh.amux.words.id
import sh.amux.words.name
import sh.amux.words.namesTheHost
import sh.amux.words.needsYou
import sh.amux.words.pinnable
import sh.amux.words.pinned
import sh.amux.words.readable
import sh.amux.words.spoken
import sh.amux.words.word

internal data class HomeCallout(
    /** The name it is put away by ([CalloutKey]). */
    val id: String,
    val title: String,
    val detail: String?,
    val icon: AmuxIcon,
    val working: Boolean = false,
    val buttonLabel: String? = null,
    val cardTestTag: String? = null,
    val actionTestTag: String? = null,
    val action: HomeAction? = null,
    val dismiss: HomeAction? = null,
)

private sealed interface RowConfirmation {
    data class Settle(val row: FleetRow, val cuts: String) : RowConfirmation
    data class Delete(val row: FleetRow) : RowConfirmation
}

/**
 * Primary Agents screen (and Settled archive screen when [AgentsHomeState.scope] is [HomeScope.Closed]).
 *
 * Pure Compose function of [state] and [onAction] callbacks with zero navigation,
 * activity, or network dependencies.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AgentsHome(
    state: AgentsHomeState,
    onAction: (HomeAction) -> Unit,
    modifier: Modifier = Modifier,
    searchExpanded: Boolean = false,
    onSearchExpandedChange: (Boolean) -> Unit = {},
    onPreviewDelete: (suspend (AgentKey) -> Result<DeleteWarning?>)? = null,
    validateAgentName: (String) -> AgentNameProblem? = ::defaultValidateAgentName,
    listState: LazyListState = rememberLazyListState(),
) {
    val colors = AmuxTheme.colors
    val fabExpanded by remember {
        derivedStateOf {
            listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset < 24
        }
    }

    var actionRow by remember { mutableStateOf<FleetRow?>(null) }
    var renamingRow by remember { mutableStateOf<FleetRow?>(null) }
    var confirming by remember { mutableStateOf<RowConfirmation?>(null) }

    fun runRowAction(row: FleetRow, action: RowMenuAction) {
        when (action) {
            RowMenuAction.Pin -> onAction(HomeAction.Pin(row.id))
            RowMenuAction.Unpin, RowMenuAction.Unsettle -> onAction(HomeAction.Unfile(row.id))
            RowMenuAction.Rename -> renamingRow = row
            RowMenuAction.Settle -> {
                val cuts = ChatWords.closeCuts(
                    name = row.name,
                    attention = row.card.attention,
                    jobs = row.card.backgroundJobs.toInt(),
                    subAgents = row.card.descendants.toInt(),
                )
                if (cuts != null) {
                    confirming = RowConfirmation.Settle(row, cuts)
                } else {
                    onAction(HomeAction.Settle(row.id))
                }
            }
            RowMenuAction.CancelSettle -> onAction(HomeAction.CancelSettle(row.id))
            RowMenuAction.Delete -> confirming = RowConfirmation.Delete(row)
        }
    }

    val showSearchControl = state.scope == HomeScope.Fleet &&
        (state.rows.isNotEmpty() || state.filtering)
    val searchVisible = showSearchControl && (searchExpanded || state.filtering)

    val subtitleText = when {
        state.scope != HomeScope.Fleet -> null
        state.rows.isNotEmpty() || state.filtering -> {
            if (state.needYou == 0) {
                stringResource(R.string.home_subtitle_nothing)
            } else {
                stringResource(R.string.home_subtitle_needs_you, state.needYou)
            }
        }
        else -> null
    }

    val shownCallouts = rememberHomeCallouts(state = state)
    val callouts = shownCallouts.filter { it.id !in state.dismissed }
    // A status put away is forgotten once its condition ends, card drawn or
    // not, so it comes back if the condition does.
    val liveStatuses = buildSet {
        if (state.signedIn && state.relayTrouble != null) add(CalloutKey.relayTrouble(state.relayTrouble))
        if (!state.signedIn && state.unreachableHost != null) add(CalloutKey.unreachable(state.unreachableHost))
    }
    val currentOnAction by rememberUpdatedState(onAction)
    val currentDismissed by rememberUpdatedState(state.dismissed)
    var heldStatuses by remember { mutableStateOf(liveStatuses) }
    LaunchedEffect(liveStatuses) {
        val ended = CalloutKey.ended(currentDismissed, was = heldStatuses, now = liveStatuses)
        heldStatuses = liveStatuses
        if (ended.isNotEmpty()) currentOnAction(HomeAction.Forget(ended))
    }

    AmuxGround(
        modifier = modifier.testTag(
            if (state.scope == HomeScope.Fleet) TestTags.HOME_SCREEN else TestTags.SCREEN_SETTLED,
        ),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
                AmuxTopBar(
                    title = stringResource(
                        if (state.scope == HomeScope.Fleet) R.string.home_title else R.string.home_settled_title,
                    ),
                    large = state.scope == HomeScope.Fleet,
                    subtitle = subtitleText,
                    // A count is never the accent: the rows that need you
                    // carry it, and the line only says how many.
                    subtitleModifier = Modifier.testTag(TestTags.HOME_SUBTITLE),
                    scrolled = scrolled,
                    onNavigate = if (state.scope == HomeScope.Closed) {
                        { onAction(HomeAction.Back) }
                    } else {
                        null
                    },
                    navigationModifier = Modifier.testTag(TestTags.SETTLED_BACK),
                    below = if (searchVisible) {
                        {
                            FleetSearchBar(
                                filter = state.filter,
                                needYouCount = state.needYou,
                                machines = state.machines,
                                onFilterChange = { onAction(HomeAction.Filter(it)) },
                                onClose = {
                                    if (state.filtering) {
                                        onAction(HomeAction.Filter(FleetFilter(words = "", only = null)))
                                    }
                                    onSearchExpandedChange(false)
                                },
                            )
                        }
                    } else {
                        null
                    },
                ) {
                    // While the search is open its field carries the way
                    // out, so the bar offers no second cross beside it.
                    if (showSearchControl && !searchVisible) {
                        IconButton(
                            onClick = { onSearchExpandedChange(true) },
                            modifier = Modifier.testTag(TestTags.HOME_SEARCH_TOGGLE),
                        ) {
                            Icon(
                                icon = AmuxIcon.Search,
                                contentDescription = stringResource(R.string.home_search_button),
                                tint = colors.inkMuted,
                            )
                        }
                    }
                    if (state.scope == HomeScope.Fleet) {
                        AmuxAccountAvatar(
                            account = state.selectedAccount,
                            onClick = { onAction(HomeAction.OpenAccountMenu) },
                            // Whose fleet this is, said on the control that
                            // changes it: the title does not carry it.
                            modifier = Modifier
                                .testTag(TestTags.HOME_ACCOUNTS)
                                .semantics {
                                    state.selectedAccount?.let { stateDescription = it.name }
                                },
                        )
                    }
                }
            },
            floatingActionButton = {
                if (state.offersNewAgent && (state.rows.isNotEmpty() || state.filtering)) {
                    val newAgentLabel = stringResource(R.string.home_new_agent)
                    ExtendedFloatingActionButton(
                        onClick = { onAction(HomeAction.NewAgent) },
                        expanded = fabExpanded,
                        // New Agent is the screen's one way to start
                        // something, so it takes the interactive tint.
                        containerColor = colors.accentFill,
                        contentColor = colors.onAccent,
                        icon = {
                            Icon(
                                icon = AmuxIcon.Plus,
                                contentDescription = null,
                            )
                        },
                        text = {
                            Text(
                                text = newAgentLabel,
                                style = AmuxTheme.typography.bodyEmphasis,
                            )
                        },
                        // Said once, whether the label is showing or the
                        // button has folded to its plus.
                        // The tag goes first: semantics after the clear
                        // would be cleared with the rest.
                        modifier = Modifier
                            .testTag(TestTags.HOME_NEW_AGENT)
                            .clearAndSetSemantics {
                                contentDescription = newAgentLabel
                                role = Role.Button
                                onClick {
                                    onAction(HomeAction.NewAgent)
                                    true
                                }
                            },
                    )
                }
            },
        ) { innerPadding ->
            when {
                state.scope == HomeScope.Closed -> {
                    FleetListContent(
                        state = state,
                        callouts = emptyList(),
                        listState = listState,
                        contentPadding = innerPadding,
                        onOpenRow = { onAction(HomeAction.Open(it.id)) },
                        onOpenRowMenu = { actionRow = it },
                        onRowMenuAction = ::runRowAction,
                        onAction = onAction,
                    )
                }
                state.rows.isNotEmpty() || state.filtering -> {
                    FleetListContent(
                        state = state,
                        callouts = callouts,
                        listState = listState,
                        contentPadding = innerPadding,
                        onOpenRow = { onAction(HomeAction.Open(it.id)) },
                        onOpenRowMenu = { actionRow = it },
                        onRowMenuAction = ::runRowAction,
                        onAction = onAction,
                    )
                }
                !state.loaded -> {
                    // Waiting for initial local store snapshot; keep neutral ground without spinner.
                    Box(modifier = Modifier.fillMaxSize())
                }
                state.machines.isNotEmpty() -> {
                    NoAgentsYetContent(
                        state = state,
                        callouts = callouts,
                        onAction = onAction,
                        contentPadding = innerPadding,
                    )
                }
                else -> {
                    FirstRunContent(
                        state = state,
                        onAction = onAction,
                        contentPadding = innerPadding,
                    )
                }
            }
        }
    }

    // Long-press action sheet for an agent row; TalkBack offers the same
    // actions on the row itself.
    val currentActionRow = actionRow
    if (currentActionRow != null) {
        AgentRowActionSheet(
            row = currentActionRow,
            onDismiss = { actionRow = null },
            onAction = { action ->
                actionRow = null
                runRowAction(currentActionRow, action)
            },
        )
    }

    val currentRenameRow = renamingRow
    if (currentRenameRow != null) {
        RenameAgentDialog(
            currentName = currentRenameRow.name,
            initialDraft = currentRenameRow.card.handle.ifEmpty { currentRenameRow.name },
            validateName = validateAgentName,
            onDismiss = { renamingRow = null },
            onConfirm = { name ->
                renamingRow = null
                onAction(HomeAction.Rename(currentRenameRow.id, name))
            },
            tags = AgentDialogTags.Home,
        )
    }

    when (val dialog = confirming) {
        is RowConfirmation.Settle -> {
            SettleAgentDialog(
                agentName = dialog.row.name,
                cuts = dialog.cuts,
                onDismiss = { confirming = null },
                onConfirm = {
                    confirming = null
                    onAction(HomeAction.Settle(dialog.row.id))
                },
                tags = AgentDialogTags.Home,
            )
        }
        is RowConfirmation.Delete -> {
            // Keyed by the row, so a second delete asks the host afresh.
            key(dialog.row.id) {
                DeleteAgentDialog(
                    agentName = dialog.row.name,
                    descendants = dialog.row.card.descendants.toInt(),
                    onPreviewDelete = onPreviewDelete?.let { preview -> { preview(dialog.row.id) } },
                    onDismiss = { confirming = null },
                    onConfirm = { discardingChanges ->
                        confirming = null
                        onAction(HomeAction.Delete(agent = dialog.row.id, discardingChanges = discardingChanges))
                    },
                    tags = AgentDialogTags.Home,
                )
            }
        }
        null -> Unit
    }
}

@Composable
private fun FleetSearchBar(
    filter: FleetFilter,
    needYouCount: Int,
    machines: List<HostView>,
    onFilterChange: (FleetFilter) -> Unit,
    onClose: () -> Unit,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = Space.s),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        AmuxField(
            value = filter.words,
            onValueChange = { onFilterChange(filter.copy(words = it)) },
            placeholder = stringResource(R.string.home_search_placeholder),
            // Material's search bar: the leading arrow closes the search and
            // forgets it, and the trailing cross only empties the words.
            leadingIcon = {
                IconButton(
                    onClick = onClose,
                    modifier = Modifier.testTag(TestTags.HOME_SEARCH_CLOSE),
                ) {
                    Icon(
                        icon = AmuxIcon.ArrowLeft,
                        contentDescription = stringResource(R.string.home_search_close),
                        tint = colors.inkMuted,
                    )
                }
            },
            trailingIcon = if (filter.words.isNotEmpty()) {
                {
                    val clearLabel = stringResource(R.string.home_search_clear)
                    IconButton(
                        onClick = { onFilterChange(filter.copy(words = "")) },
                        modifier = Modifier.testTag(TestTags.HOME_SEARCH_CLEAR),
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
                .testTag(TestTags.HOME_SEARCH),
        )

        val chipColors = amuxFilterChipColors()

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = Space.margin),
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            FilterChip(
                selected = filter.only == null,
                onClick = { onFilterChange(filter.copy(only = null)) },
                label = {
                    Text(
                        text = stringResource(R.string.home_filter_all),
                        style = AmuxTheme.typography.caption,
                    )
                },
                colors = chipColors,
                border = amuxFilterChipBorder(filter.only == null),
                modifier = Modifier
                    .testTag(TestTags.homeFilter("all")),
            )
            FilterChip(
                selected = filter.only == FleetOnly.NeedsYou,
                onClick = {
                    val next = if (filter.only == FleetOnly.NeedsYou) null else FleetOnly.NeedsYou
                    onFilterChange(filter.copy(only = next))
                },
                label = {
                    Text(
                        text = if (needYouCount > 0) {
                            stringResource(R.string.home_filter_needs_you_count, needYouCount)
                        } else {
                            stringResource(R.string.home_filter_needs_you)
                        },
                        style = AmuxTheme.typography.caption,
                    )
                },
                colors = chipColors,
                border = amuxFilterChipBorder(filter.only == FleetOnly.NeedsYou),
                modifier = Modifier
                    .testTag(TestTags.homeFilter("needs-you")),
            )
            FilterChip(
                selected = filter.only == FleetOnly.Working,
                onClick = {
                    val next = if (filter.only == FleetOnly.Working) null else FleetOnly.Working
                    onFilterChange(filter.copy(only = next))
                },
                label = {
                    Text(
                        text = stringResource(R.string.home_filter_working),
                        style = AmuxTheme.typography.caption,
                    )
                },
                colors = chipColors,
                border = amuxFilterChipBorder(filter.only == FleetOnly.Working),
                modifier = Modifier
                    .testTag(TestTags.homeFilter("working")),
            )
            if (machines.size > 1) {
                for (host in machines) {
                    val selected = (filter.only as? FleetOnly.Host)?.host == host.hostId
                    FilterChip(
                        selected = selected,
                        onClick = {
                            val next = if (selected) null else FleetOnly.Host(host.hostId)
                            onFilterChange(filter.copy(only = next))
                        },
                        label = {
                            Text(
                                text = PlaceNames.host(host.name),
                                style = AmuxTheme.typography.caption,
                            )
                        },
                        colors = chipColors,
                        border = amuxFilterChipBorder(selected),
                        modifier = Modifier
                            .testTag(TestTags.homeFilter("host.${host.name}")),
                    )
                }
            }
        }
    }
}

@Composable
private fun FleetListContent(
    state: AgentsHomeState,
    callouts: List<HomeCallout>,
    listState: androidx.compose.foundation.lazy.LazyListState,
    contentPadding: PaddingValues,
    onOpenRow: (FleetRow) -> Unit,
    onOpenRowMenu: (FleetRow) -> Unit,
    onRowMenuAction: (FleetRow, RowMenuAction) -> Unit,
    onAction: (HomeAction) -> Unit,
) {
    val colors = AmuxTheme.colors
    val nowInstant = remember(state.orderedAtMs) {
        Instant.ofEpochMilli(state.orderedAtMs)
    }

    val working = if (state.scope == HomeScope.Fleet) state.atWork else emptyList()

    LazyColumn(
        state = listState,
        modifier = Modifier
            .fillMaxSize()
            .testTag(TestTags.HOME_LIST),
        contentPadding = PaddingValues(
            top = contentPadding.calculateTopPadding() + Space.xs,
            bottom = contentPadding.calculateBottomPadding() + 96.dp,
        ),
    ) {
        if (state.scope == HomeScope.Fleet && callouts.isNotEmpty()) {
            item(key = "fleet-callouts") {
                Column(
                    modifier = Modifier.padding(horizontal = Space.margin, vertical = Space.s),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    for (callout in callouts) {
                        HomeCalloutView(callout = callout, onAction = onAction)
                    }
                }
            }
        }

        if (state.filtering && state.rows.isEmpty()) {
            item(key = "fleet-no-matches") {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = Space.margin, vertical = Space.xl),
                    verticalArrangement = Arrangement.spacedBy(Space.l),
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        Text(
                            text = stringResource(R.string.home_no_matches_title),
                            style = AmuxTheme.typography.screenTitle,
                            color = colors.ink,
                            modifier = Modifier.testTag(TestTags.HOME_NO_MATCHES),
                        )
                        Text(
                            text = stringResource(R.string.home_no_matches_detail),
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                        )
                    }
                    AmuxActionButton(
                        label = stringResource(R.string.action_clear),
                        kind = ActionButtonKind.Outline,
                        onClick = {
                            onAction(HomeAction.Filter(FleetFilter(words = "", only = null)))
                        },
                        modifier = Modifier.testTag(TestTags.HOME_NO_MATCHES_CLEAR),
                    )
                }
            }
        }

        if (state.scope == HomeScope.Closed) {
            val closedRows = state.closedSection?.rows.orEmpty()
            if (closedRows.isEmpty()) {
                item(key = "settled-empty") {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = Space.margin, vertical = Space.xl)
                            .testTag(TestTags.HOME_SETTLED_EMPTY),
                        verticalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Text(
                            text = stringResource(R.string.home_settled_empty_title),
                            style = AmuxTheme.typography.screenTitle,
                            color = colors.ink,
                        )
                        Text(
                            text = stringResource(R.string.home_settled_empty_detail),
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                        )
                    }
                }
            } else {
                itemsIndexed(
                    items = closedRows,
                    key = { _, row -> "closed-${row.card.agent.host}-${row.card.agent.agent}" },
                ) { index, row ->
                    AgentListRow(
                        row = row,
                        now = nowInstant,
                        showDivider = index < closedRows.lastIndex,
                        onOpen = { onOpenRow(row) },
                        onOpenMenu = { onOpenRowMenu(row) },
                        onMenuAction = { action -> onRowMenuAction(row, action) },
                    )
                }
            }
        } else {
            // At the head of the list, as a chat app keeps its archived
            // chats: within reach whatever the length of the list under it,
            // and never under the agents that are wanted.
            val closedSection = state.closedSection
            if (!state.filtering && closedSection != null && closedSection.families > 0u) {
                item(key = "settled-head-row") {
                    SettledHeadRow(
                        count = closedSection.families.toInt(),
                        onClick = { onAction(HomeAction.ShowSettled) },
                    )
                }
            }

            // One list, pinned first, then the agents that need you, then the
            // rest: each row already says which it is, so headings would only
            // repeat it and split the list into groups.
            val liveRows = state.listedLive
            itemsIndexed(
                items = liveRows,
                key = { _, row -> "live-${row.card.agent.host}-${row.card.agent.agent}" },
            ) { index, row ->
                AgentListRow(
                    row = row,
                    now = nowInstant,
                    showDivider = index < liveRows.lastIndex,
                    onOpen = { onOpenRow(row) },
                    onOpenMenu = { onOpenRowMenu(row) },
                    onMenuAction = { action -> onRowMenuAction(row, action) },
                )
            }

            if (working.isNotEmpty()) {
                item(key = "working-heading") {
                    WorkingHeading(
                        count = working.size,
                        modifier = Modifier
                            .padding(start = Space.margin, end = Space.margin, top = Space.s)
                            .testTag(TestTags.HOME_WORKING),
                    )
                }
                // Keyed as they are while stopped, so a row keeps its place's
                // state when its agent starts or stops.
                items(
                    items = working,
                    key = { row -> "live-${row.card.agent.host}-${row.card.agent.agent}" },
                ) { row ->
                    WorkingRow(
                        row = row,
                        now = nowInstant,
                        onOpen = { onOpenRow(row) },
                        onOpenMenu = { onOpenRowMenu(row) },
                        onMenuAction = { action -> onRowMenuAction(row, action) },
                    )
                }
            }

            if (state.filtering && closedSection != null && closedSection.families > 0u) {
                // Found by the search, under the rest, as a chat app finds
                // archived chats.
                item(key = "section-header-closed-search") {
                    Text(
                        text = stringResource(R.string.home_section_settled),
                        style = AmuxTheme.typography.sectionTitle,
                        color = colors.inkMuted,
                        modifier = Modifier
                            .padding(
                                start = Space.margin,
                                top = Space.l,
                                bottom = Space.xs,
                            )
                            .semantics { heading() },
                    )
                }
                itemsIndexed(
                    items = closedSection.rows,
                    key = { _, row -> "search-closed-${row.card.agent.host}-${row.card.agent.agent}" },
                ) { index, row ->
                    AgentListRow(
                        row = row,
                        now = nowInstant,
                        showDivider = index < closedSection.rows.lastIndex,
                        onOpen = { onOpenRow(row) },
                        onOpenMenu = { onOpenRowMenu(row) },
                        onMenuAction = { action -> onRowMenuAction(row, action) },
                    )
                }
            }
        }
    }
}

/** The heading over the agents at work, "Working 3", drawn as Settled's row is. */
@Composable
internal fun WorkingHeading(count: Int, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val spoken = stringResource(R.string.home_working_spoken, count)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clearAndSetSemantics {
                contentDescription = spoken
                heading()
            },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        // In the column the rows' tiles stand in.
        Icon(
            icon = AmuxIcon.Working,
            contentDescription = null,
            tint = colors.inkMuted,
            modifier = Modifier.size(16.dp),
        )
        Text(
            text = stringResource(R.string.home_section_working),
            style = AmuxTheme.typography.body,
            color = colors.inkMuted,
        )
        Spacer(Modifier.weight(1f))
        Text(
            text = count.toString(),
            style = AmuxTheme.typography.caption.copy(fontFeatureSettings = "tnum"),
            color = colors.inkMuted,
        )
    }
}

/**
 * An agent at work: its tile and its name, quieter than any agent that
 * stopped. What it is doing is said, not drawn.
 */
@Composable
internal fun WorkingRow(
    row: FleetRow,
    now: Instant,
    onOpen: () -> Unit,
    onOpenMenu: () -> Unit,
    onMenuAction: (RowMenuAction) -> Unit,
    actions: List<RowMenuAction> = rowMenuActions(row),
) {
    val words = remember(row, now) { FleetCardFace.of(row, now).words?.text }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(TestTags.homeRow(row.id.agent))
            .opensAgent(row, spokenRow(row, words), onOpen, onOpenMenu, onMenuAction, actions)
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.margin),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Box(Modifier.alpha(0.5f)) { RepositoryTile(row) }
        Text(
            text = row.name,
            style = AmuxTheme.typography.body,
            color = AmuxTheme.colors.inkMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * What a row says to somebody who cannot see it, in the order it says it:
 * who, whether it stopped with something new, what and where.
 */
@Composable
private fun spokenRow(row: FleetRow, words: String?, status: FleetCardFace.Status? = null): String {
    val pinned = stringResource(R.string.home_row_spoken_pinned)
    val member = stringResource(R.string.home_row_spoken_member_needs_you)
    val new = stringResource(R.string.home_row_spoken_new)
    return remember(row, words, status) {
        buildList {
            add(row.name)
            if (row.pinned) add(pinned)
            if (row.card.unseen) add(new)
            row.card.state.spoken(PlaceNames.host(row.hostName))?.let(::add)
            if (row.memberAsks) add(member)
            if (status?.mark == FleetCardFace.Mark.Draft) add(status.word)
            words?.takeIf { it.isNotEmpty() }?.let(::add)
            add(row.card.placeAndDevice)
        }.joinToString(", ")
    }
}

/**
 * Opens the agent on a tap and its menu on a long press, TalkBack offered
 * the same actions on the row itself.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Modifier.opensAgent(
    row: FleetRow,
    spoken: String,
    onOpen: () -> Unit,
    onOpenMenu: () -> Unit,
    onMenuAction: (RowMenuAction) -> Unit,
    actions: List<RowMenuAction>,
): Modifier {
    val custom = actions.map { action ->
        CustomAccessibilityAction(rowMenuLabel(action)) {
            onMenuAction(action)
            true
        }
    }
    // An agent of a kind this build has no chat for is listed and not
    // offered to open; it still answers to a long press.
    return this
        .combinedClickable(
            onClick = if (row.readable) onOpen else ({}),
            onLongClick = onOpenMenu,
            onLongClickLabel = stringResource(R.string.action_more),
            role = if (row.readable) Role.Button else null,
        )
        .semantics {
            contentDescription = spoken
            customActions = custom
        }
}

@Composable
internal fun AgentListRow(
    row: FleetRow,
    now: Instant,
    showDivider: Boolean,
    onOpen: () -> Unit,
    onOpenMenu: () -> Unit,
    onMenuAction: (RowMenuAction) -> Unit,
    actions: List<RowMenuAction> = rowMenuActions(row),
) {
    val rowTag = TestTags.homeRow(row.id.agent)
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val density = LocalDensity.current
    val rowState = row.card.state
    val isLargeText = density.fontScale >= 1.3f

    // The card's three lines, as every client words them.
    val face = remember(row, now) { FleetCardFace.of(row, now) }
    val words = face.words
    val wordsAnnotated = remember(row, words, typography) {
        words?.let { styledSecondLine(row = row, text = it.text, monoSpan = typography.mono.toSpanStyle()) }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(rowTag),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .opensAgent(row, spokenRow(row, words?.text, face.status), onOpen, onOpenMenu, onMenuAction, actions)
                .heightIn(min = AgentRowMinHeight)
                .padding(horizontal = Space.margin, vertical = Space.m),
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            // Where it works, with its status's mark.
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                // The repository takes what room the status leaves, so the
                // status always ends at the row's edge.
                Row(
                    modifier = Modifier.weight(1f),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    RepositoryTile(row)
                    Text(
                        text = face.place,
                        style = typography.caption,
                        color = colors.inkMuted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    if (face.pinned) {
                        Icon(
                            icon = AmuxIcon.Pin,
                            contentDescription = null,
                            tint = colors.inkFaint,
                            modifier = Modifier.size(11.dp),
                        )
                    }
                }
                face.status?.let { status ->
                    // Drawn, not said, as on the Mac: the icon names it, the
                    // colour says how urgent, and the third line says the
                    // rest.
                    val tone = toneColor(status.tone)
                    Box(
                        modifier = Modifier
                            .size(22.dp)
                            .then(
                                if (status.mark == FleetCardFace.Mark.NeedsYou) {
                                    Modifier.background(tone.copy(alpha = 0.14f), CircleShape)
                                } else {
                                    Modifier
                                },
                            ),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            icon = statusIcon(status.mark),
                            contentDescription = status.word,
                            tint = tone,
                            modifier = Modifier.size(14.dp),
                        )
                    }
                }
            }
            Text(
                text = face.name,
                style = typography.identifier,
                color = if (face.dimmed) colors.ink.copy(alpha = 0.75f) else colors.ink,
                maxLines = if (isLargeText) 2 else 1,
                overflow = TextOverflow.Ellipsis,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                // The agent's own words; nothing while it has said nothing,
                // and the provider's mark stands alone at the end.
                if (words != null && wordsAnnotated != null) {
                    Text(
                        text = wordsAnnotated,
                        style = typography.detail,
                        color = toneColor(words.tone),
                        maxLines = if (rowState.needsYou || isLargeText) 2 else 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                } else {
                    Spacer(Modifier.weight(1f))
                }
                face.provider?.let { (id, name) -> ProviderMark(id, name, size = 13.dp) }
            }
        }

        if (showDivider) {
            AmuxInsetHairline(leadingInset = Space.margin)
        }
    }
}

/** A tone of the card's words in this app's colours; work going on is the normal state, and quiet. */
@Composable
private fun toneColor(tone: FleetCardFace.Tone): Color {
    val colors = AmuxTheme.colors
    return when (tone) {
        FleetCardFace.Tone.You -> colors.accent
        FleetCardFace.Tone.Working -> colors.inkFaint
        FleetCardFace.Tone.Done -> colors.ink
        FleetCardFace.Tone.Failure -> colors.removed
        FleetCardFace.Tone.Caution -> colors.accent
        FleetCardFace.Tone.Quiet -> colors.inkMuted
        FleetCardFace.Tone.Faint -> colors.inkFaint
    }
}

private fun statusIcon(mark: FleetCardFace.Mark): AmuxIcon = when (mark) {
    FleetCardFace.Mark.NeedsYou -> AmuxIcon.NeedsYou
    FleetCardFace.Mark.Working -> AmuxIcon.Working
    FleetCardFace.Mark.Done -> AmuxIcon.Done
    FleetCardFace.Mark.Failed -> AmuxIcon.Failed
    FleetCardFace.Mark.Offline -> AmuxIcon.Offline
    FleetCardFace.Mark.Draft -> AmuxIcon.Draft
}

/**
 * A repository's tile: the first and last letter of its name in white on its
 * colour, the same for every checkout of it on every client. An agent outside
 * any folder a tile can name gets a plain folder, and a provider subagent its
 * provider's bot.
 */
@Composable
private fun RepositoryTile(row: FleetRow) =
    RepositoryTile(row.card.repository, otherwise = if (row.native) AmuxIcon.Agent else AmuxIcon.Folder)

/** [repository]'s tile, or a plain one with [otherwise] on it where there is none. */
@Composable
internal fun RepositoryTile(repository: Repository?, size: Dp = 16.dp, otherwise: AmuxIcon = AmuxIcon.Folder) {
    val shape = RoundedCornerShape(size * 0.25f)
    if (repository != null) {
        // The letters are drawn to fit the tile, which keeps its size
        // whatever the reader's text size.
        val letters = with(LocalDensity.current) { (size * 0.5f).toSp() }
        Box(
            modifier = Modifier
                .size(size)
                .clip(shape)
                .background(Color(0xFF000000L or repository.colour.toLong())),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = repository.mark.uppercase(),
                style = AmuxTheme.typography.caption.copy(
                    fontSize = letters,
                    fontWeight = FontWeight.Bold,
                    lineHeight = letters,
                ),
                color = Color.White,
                maxLines = 1,
            )
        }
    } else {
        Box(
            modifier = Modifier
                .size(size)
                .clip(shape)
                .background(AmuxTheme.colors.sunken),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                icon = otherwise,
                contentDescription = null,
                tint = AmuxTheme.colors.inkMuted,
                modifier = Modifier.size(size * 0.6f),
            )
        }
    }
}

/** iOS's agent row minimum: a one-line row is no shorter than a two-line one. */
private val AgentRowMinHeight = 64.dp

private fun styledSecondLine(
    row: FleetRow,
    text: String,
    monoSpan: SpanStyle,
): AnnotatedString {
    val codeFragment: String? = when (val second = row.secondLine) {
        is SecondLine.Said -> {
            val ask = second.v1 as? Said.Ask
            when (val want = ask?.wants) {
                is Wants.Run -> ChatWords.firstLine(want.command)
                is Wants.Change -> if (want.files <= 1) want.path else null
                else -> null
            }
        }
        is SecondLine.Step -> if (second.v1.code) ChatWords.firstLine(second.v1.words) else null
        else -> null
    }
    if (codeFragment.isNullOrEmpty()) return AnnotatedString(text)
    val start = text.indexOf(codeFragment)
    if (start < 0) return AnnotatedString(text)
    return buildAnnotatedString {
        append(text)
        addStyle(monoSpan, start = start, end = start + codeFragment.length)
    }
}

/**
 * The settled agents, behind one row at the head of the list: drawn as a
 * row, so it reads as a place to go, on the agents' columns, with the rule
 * under it inset to their names.
 */
@Composable
internal fun SettledHeadRow(
    count: Int,
    onClick: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val title = stringResource(R.string.home_settled_row, count)
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 56.dp)
                .clickable(role = Role.Button, onClick = onClick)
                .semantics(mergeDescendants = true) { contentDescription = title }
                .padding(horizontal = Space.margin, vertical = Space.m)
                .testTag(TestTags.HOME_SETTLED),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // In the column the cards' tiles stand in.
            Icon(
                icon = AmuxIcon.Archive,
                contentDescription = null,
                tint = colors.inkMuted,
                modifier = Modifier
                    .padding(end = 8.dp)
                    .size(16.dp),
            )
            // A way to somewhere, not an agent: quieter than the names.
            Text(
                text = stringResource(R.string.home_section_settled),
                style = AmuxTheme.typography.body,
                color = colors.inkMuted,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = count.toString(),
                style = AmuxTheme.typography.caption.copy(fontFeatureSettings = "tnum"),
                color = colors.inkMuted,
            )
        }
        AmuxInsetHairline(leadingInset = Space.margin)
    }
}

/**
 * [host] once it has stood out of reach for [OfferPatienceMs] on screen. A
 * device just paired, or one the app has come back to, reads out of reach
 * until it is dialled, and an offer to sign in made then would be wrong.
 */
@Composable
private fun rememberStoodUnreachable(host: String?): String? {
    val photographed = LocalAmuxPhotographed.current
    val inFront = LocalLifecycleOwner.current.lifecycle.currentStateAsState().value == Lifecycle.State.RESUMED
    var stood by remember { mutableStateOf(host.takeIf { photographed }) }
    LaunchedEffect(host, inFront) {
        if (!photographed) {
            stood = null
            if (host == null || !inFront) return@LaunchedEffect
            delay(OfferPatienceMs)
        }
        stood = host
    }
    return stood
}

/** Longer than a link on the local network takes to come up, by a margin. */
private const val OfferPatienceMs = 5_000L

@Composable
private fun rememberHomeCallouts(state: AgentsHomeState): List<HomeCallout> {
    val stoodUnreachable = rememberStoodUnreachable(if (state.signedIn) null else state.unreachableHost)
    val items = mutableListOf<HomeCallout>()
    if (state.signedIn && state.relayTrouble != null) {
        val act = if (state.relay == RelayLink.SIGN_IN_AGAIN) HomeAction.SignIn else HomeAction.OpenHosts
        val key = CalloutKey.relayTrouble(state.relayTrouble)
        items += HomeCallout(
            id = key,
            dismiss = HomeAction.Dismiss(key),
            title = state.relayTrouble,
            detail = null,
            icon = if (act == HomeAction.SignIn) AmuxIcon.UserX else AmuxIcon.Offline,
            working = act == HomeAction.SignIn && state.signingIn,
            action = act,
        )
    } else if (state.signedIn && state.accountPro != true && state.heldAwayHost != null) {
        val key = CalloutKey.subscribeOffer(state.heldAwayHost)
        items += HomeCallout(
            id = key,
            dismiss = HomeAction.Dismiss(key),
            title = stringResource(R.string.callout_away_title, state.heldAwayHost),
            detail = stringResource(R.string.callout_away_detail),
            icon = AmuxIcon.UserX,
            buttonLabel = stringResource(R.string.callout_subscribe),
            cardTestTag = TestTags.HOME_CALLOUT_SUBSCRIBE_CARD,
            actionTestTag = TestTags.HOME_CALLOUT_SUBSCRIBE,
            action = HomeAction.Subscribe,
        )
    } else if (stoodUnreachable != null && stoodUnreachable == state.unreachableHost) {
        val key = CalloutKey.unreachable(stoodUnreachable)
        items += HomeCallout(
            id = key,
            dismiss = HomeAction.Dismiss(key),
            title = stringResource(R.string.callout_unreachable_title, stoodUnreachable),
            detail = stringResource(R.string.callout_unreachable_detail),
            icon = AmuxIcon.UserX,
            working = state.signingIn,
            buttonLabel = if (state.signingIn) null else stringResource(R.string.callout_sign_in),
            cardTestTag = TestTags.HOME_CALLOUT_SIGN_IN_CARD,
            actionTestTag = TestTags.HOME_CALLOUT_SIGN_IN,
            action = HomeAction.SignIn,
        )
    }
    if (state.offerNotifications) {
        items += HomeCallout(
            id = CalloutKey.NOTIFICATIONS_OFFER,
            title = stringResource(R.string.callout_notifications_title),
            detail = stringResource(R.string.callout_notifications_detail),
            icon = AmuxIcon.Bell,
            buttonLabel = stringResource(R.string.callout_notifications_turn_on),
            cardTestTag = TestTags.HOME_CALLOUT_NOTIFICATIONS_CARD,
            actionTestTag = TestTags.HOME_CALLOUT_NOTIFICATIONS,
            action = HomeAction.TurnOnNotifications,
            dismiss = HomeAction.Dismiss(CalloutKey.NOTIFICATIONS_OFFER),
        )
    }
    return items
}

@Composable
internal fun HomeCalloutView(
    callout: HomeCallout,
    onAction: (HomeAction) -> Unit,
) {
    AmuxEmptyCard(
        title = callout.title,
        detail = callout.detail,
        icon = callout.icon,
        working = callout.working,
        buttonLabel = callout.buttonLabel,
        buttonTestTag = callout.actionTestTag,
        onButtonClick = callout.action?.let { act -> { onAction(act) } },
        onCardClick = if (callout.buttonLabel == null) callout.action?.let { act -> { onAction(act) } } else null,
        onDismiss = callout.dismiss?.let { act -> { onAction(act) } },
        modifier = if (callout.cardTestTag != null) Modifier.testTag(callout.cardTestTag) else Modifier,
    )
}

/** What can be done to an agent from the list, in the order the sheet offers it. */
internal enum class RowMenuAction { Pin, Unpin, Rename, Settle, Unsettle, CancelSettle, Delete }

/** The actions [row] offers: the long-press sheet's rows and TalkBack's actions on the row. */
internal fun rowMenuActions(row: FleetRow): List<RowMenuAction> = buildList {
    if (row.pinnable) add(if (row.pinned) RowMenuAction.Unpin else RowMenuAction.Pin)
    add(RowMenuAction.Rename)
    when {
        row.closed -> {
            add(RowMenuAction.Unsettle)
            if (row.deletable) add(RowMenuAction.Delete)
        }
        row.card.closeHeld -> add(RowMenuAction.CancelSettle)
        else -> add(RowMenuAction.Settle)
    }
}

@Composable
internal fun rowMenuLabel(action: RowMenuAction): String = stringResource(
    when (action) {
        RowMenuAction.Pin -> R.string.home_action_pin
        RowMenuAction.Unpin -> R.string.home_action_unpin
        RowMenuAction.Rename -> R.string.home_action_rename
        RowMenuAction.Settle -> R.string.home_action_settle
        RowMenuAction.Unsettle -> R.string.home_action_unsettle
        RowMenuAction.CancelSettle -> R.string.home_action_cancel_settle
        RowMenuAction.Delete -> R.string.home_action_delete_agent
    },
)

internal fun RowMenuAction.icon(): AmuxIcon = when (this) {
    RowMenuAction.Pin, RowMenuAction.Unpin -> AmuxIcon.Pin
    RowMenuAction.Rename -> AmuxIcon.Pencil
    RowMenuAction.Settle -> AmuxIcon.Settled
    RowMenuAction.Unsettle -> AmuxIcon.ArchiveRestore
    RowMenuAction.CancelSettle -> AmuxIcon.Undo2
    RowMenuAction.Delete -> AmuxIcon.Trash2
}

@Composable
internal fun AgentRowActionSheet(
    row: FleetRow,
    onDismiss: () -> Unit,
    onAction: (RowMenuAction) -> Unit,
    actions: List<RowMenuAction> = rowMenuActions(row),
) {
    AmuxSheet(
        onDismissRequest = onDismiss,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = Space.xl)
                .testTag(TestTags.HOME_ROW_ACTIONS_SHEET),
        ) {
            AmuxSheetHeader(title = row.name)
            for (action in actions) {
                AmuxActionRow(
                    icon = action.icon(),
                    label = rowMenuLabel(action),
                    onClick = { onAction(action) },
                    destructive = action == RowMenuAction.Delete,
                    modifier = Modifier.testTag(
                        when (action) {
                            RowMenuAction.Pin -> TestTags.HOME_ACTION_PIN
                            RowMenuAction.Unpin -> TestTags.HOME_ACTION_UNPIN
                            RowMenuAction.Rename -> TestTags.HOME_ACTION_RENAME
                            RowMenuAction.Settle -> TestTags.HOME_ACTION_SETTLE
                            RowMenuAction.Unsettle -> TestTags.HOME_ACTION_UNSETTLE
                            RowMenuAction.CancelSettle -> TestTags.HOME_ACTION_CANCEL_SETTLE
                            RowMenuAction.Delete -> TestTags.HOME_ACTION_DELETE
                        },
                    ),
                )
            }
        }
    }
}
