package sh.amux.features

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import java.time.Instant
import sh.amux.appcore.Act
import sh.amux.appcore.AgentListView
import sh.amux.appcore.AgentMenu
import sh.amux.appcore.AgentRow
import sh.amux.appcore.AgentScope
import sh.amux.appcore.FleetAct
import sh.amux.appcore.NoAgents
import sh.amux.appcore.NotificationsView
import sh.amux.appcore.Offer
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.appcore.FleetOnly
import sh.amux.appcore.SectionKind
import sh.amux.words.PlaceNames

/**
 * The list of agents, as the core has it: [list] stands around [rows], which
 * follow on their own. Every button presses one of the core's offers;
 * [newAgent] and [accounts] are the phone's own ways to start an agent and to
 * switch accounts, and [account] the account in front, drawn on its button.
 * [firstRun] stands in for the list while no device is paired.
 */
@Composable
fun AgentList(
    list: AgentListView,
    rows: List<AgentRow>,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    newAgent: (() -> Unit)?,
    accounts: (() -> Unit)?,
    account: AccountUi?,
    modifier: Modifier = Modifier,
    notifications: NotificationsView? = null,
    firstRun: (@Composable (PaddingValues) -> Unit)? = null,
    openSettled: (() -> Unit)? = null,
    listState: LazyListState = rememberLazyListState(),
) {
    val colors = AmuxTheme.colors
    val search = rememberCoreField(given = { list.search }) { words, rev ->
        act(Act.Fleet(list.profile, FleetAct.Search(words, rev)))
    }
    var searching by rememberSaveable { mutableStateOf(false) }
    val narrowed = search.value.text.isNotEmpty() || list.showAll.shown
    val searchShown = searching || narrowed
    val any = rows.isNotEmpty() || list.sections.any { it.count > 0u } || narrowed
    var menuOf by remember { mutableStateOf<AgentRow?>(null) }
    val fabExpanded by remember {
        derivedStateOf { listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset < 24 }
    }

    AmuxGround(modifier = modifier.testTag(TestTags.HOME_SCREEN)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
                AmuxTopBar(
                    title = stringResource(R.string.home_title),
                    large = true,
                    subtitle = when {
                        !any -> null
                        list.needYou == 0u -> stringResource(R.string.home_subtitle_nothing)
                        else -> stringResource(R.string.home_subtitle_needs_you, list.needYou.toInt())
                    },
                    subtitleModifier = Modifier.testTag(TestTags.HOME_SUBTITLE),
                    scrolled = scrolled,
                    below = if (searchShown) {
                        {
                            AgentSearch(
                                field = search,
                                scopes = list.scopes,
                                needYou = list.needYou.toInt(),
                                press = press,
                                close = {
                                    searching = false
                                    press(list.showAll)
                                    if (search.value.text.isNotEmpty()) {
                                        search.edited(search.value.copy(text = ""))
                                    }
                                },
                            )
                        }
                    } else {
                        null
                    },
                ) {
                    if (any && !searchShown) {
                        IconButton(
                            onClick = { searching = true },
                            modifier = Modifier.testTag(TestTags.HOME_SEARCH_TOGGLE),
                        ) {
                            Icon(
                                icon = AmuxIcon.Search,
                                contentDescription = stringResource(R.string.home_search_button),
                                tint = colors.inkMuted,
                            )
                        }
                    }
                    AmuxAccountAvatar(
                        account = account,
                        onClick = accounts,
                        modifier = Modifier
                            .testTag(TestTags.HOME_ACCOUNTS)
                            .semantics {
                                account?.let { stateDescription = it.name }
                            },
                    )
                }
            },
            floatingActionButton = {
                if (newAgent != null && any) {
                    val newAgentLabel = stringResource(R.string.home_new_agent)
                    ExtendedFloatingActionButton(
                        onClick = newAgent,
                        expanded = fabExpanded,
                        containerColor = colors.accentFill,
                        contentColor = colors.onAccent,
                        icon = { Icon(icon = AmuxIcon.Plus, contentDescription = null) },
                        text = {
                            Text(text = newAgentLabel, style = AmuxTheme.typography.bodyEmphasis)
                        },
                        modifier = Modifier
                            .testTag(TestTags.HOME_NEW_AGENT)
                            .clearAndSetSemantics {
                                contentDescription = newAgentLabel
                                role = Role.Button
                                onClick {
                                    newAgent()
                                    true
                                }
                            },
                    )
                }
            },
        ) { padding ->
            val nothing = list.nothing
            if (firstRun != null && nothing is NoAgents.None && !nothing.paired) {
                firstRun(padding)
            } else {
                AgentRows(
                    list = list,
                    rows = rows,
                    narrowed = narrowed,
                    notifications = notifications?.takeIf { it.offer },
                    listState = listState,
                    contentPadding = padding,
                    press = press,
                    openSettled = openSettled,
                    openMenu = { menuOf = it },
                )
            }
        }
    }

    menuOf?.let { shown ->
        // The row as it is now: what it offers may have moved since it was held.
        val row = rows.firstOrNull { it.row.card.agent == shown.row.card.agent }
        if (row == null) {
            menuOf = null
        } else {
            AgentRowActionSheet(
                row = row.row,
                actions = menuActions(row.menu),
                onDismiss = { menuOf = null },
                onAction = { action ->
                    menuOf = null
                    press(row.menu.offer(action))
                },
            )
        }
    }
}

@Composable
private fun AgentRows(
    list: AgentListView,
    rows: List<AgentRow>,
    narrowed: Boolean,
    notifications: NotificationsView?,
    listState: LazyListState,
    contentPadding: PaddingValues,
    press: (Offer) -> Unit,
    openSettled: (() -> Unit)?,
    openMenu: (AgentRow) -> Unit,
) {
    val now = remember(rows) { Instant.now() }
    val closedSection = list.sections.firstOrNull { it.kind == SectionKind.CLOSED }
    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize().testTag(TestTags.HOME_LIST),
        contentPadding = PaddingValues(
            top = contentPadding.calculateTopPadding() + Space.xs,
            bottom = contentPadding.calculateBottomPadding() + 96.dp,
        ),
    ) {
        notifications?.let { offer ->
            item(key = "notifications") {
                NotificationsOffer(offer, press, Modifier.padding(horizontal = Space.margin, vertical = Space.s))
            }
        }
        list.nothing?.let { nothing ->
            item(key = "nothing") { NoAgentsListed(nothing) }
        }
        if (!narrowed && openSettled != null && closedSection != null && closedSection.count > 0u) {
            item(key = "section-closed") {
                SettledHeadRow(count = closedSection.count.toInt(), onClick = openSettled)
            }
        }
        for (section in list.sections) {
            if (section.kind == SectionKind.CLOSED && openSettled != null && !narrowed) continue
            val held = rows.filter { it.section == section.kind }
            when (section.kind) {
                SectionKind.CLOSED -> if (openSettled == null) {
                    item(key = "section-closed") {
                        SettledHeadRow(count = section.count.toInt(), onClick = { press(section.fold) })
                    }
                }
                SectionKind.WORKING -> item(key = "section-working") {
                    WorkingHeading(
                        count = section.count.toInt(),
                        modifier = Modifier
                            .padding(start = Space.margin, end = Space.margin, top = Space.s)
                            .testTag(TestTags.HOME_WORKING),
                    )
                }
                else -> Unit
            }
            itemsIndexed(items = held, key = { _, row -> rowKey(row) }) { index, row ->
                val actions = remember(row.menu) { menuActions(row.menu) }
                if (section.kind == SectionKind.WORKING) {
                    WorkingRow(
                        row = row.row,
                        now = now,
                        onOpen = { press(row.menu.open) },
                        onOpenMenu = { openMenu(row) },
                        onMenuAction = { press(row.menu.offer(it)) },
                        actions = actions,
                    )
                } else {
                    AgentListRow(
                        row = row.row,
                        now = now,
                        showDivider = index < held.lastIndex,
                        onOpen = { press(row.menu.open) },
                        onOpenMenu = { openMenu(row) },
                        onMenuAction = { press(row.menu.offer(it)) },
                        actions = actions,
                    )
                }
            }
        }
    }
}

/** The Settled archive page pushed over the Agents tab. */
@Composable
fun SettledPage(
    rows: List<AgentRow>,
    press: (Offer) -> Unit,
    back: () -> Unit,
    modifier: Modifier = Modifier,
    listState: LazyListState = rememberLazyListState(),
) {
    val colors = AmuxTheme.colors
    val closed = remember(rows) { rows.filter { it.section == SectionKind.CLOSED } }
    val now = remember(closed) { Instant.now() }
    var menuOf by remember { mutableStateOf<AgentRow?>(null) }

    AmuxGround(modifier = modifier.testTag(TestTags.SCREEN_SETTLED)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
                AmuxTopBar(
                    title = stringResource(R.string.home_settled_title),
                    large = false,
                    scrolled = scrolled,
                    onNavigate = back,
                    navigationModifier = Modifier.testTag(TestTags.SETTLED_BACK),
                )
            },
        ) { padding ->
            LazyColumn(
                state = listState,
                modifier = Modifier.fillMaxSize().testTag(TestTags.HOME_LIST),
                contentPadding = PaddingValues(
                    top = padding.calculateTopPadding() + Space.xs,
                    bottom = padding.calculateBottomPadding() + 96.dp,
                ),
            ) {
                if (closed.isEmpty()) {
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
                    itemsIndexed(items = closed, key = { _, row -> rowKey(row) }) { index, row ->
                        val actions = remember(row.menu) { menuActions(row.menu) }
                        AgentListRow(
                            row = row.row,
                            now = now,
                            showDivider = index < closed.lastIndex,
                            onOpen = { press(row.menu.open) },
                            onOpenMenu = { menuOf = row },
                            onMenuAction = { press(row.menu.offer(it)) },
                            actions = actions,
                        )
                    }
                }
            }
        }
    }

    menuOf?.let { shown ->
        val row = closed.firstOrNull { it.row.card.agent == shown.row.card.agent }
        if (row == null) {
            menuOf = null
        } else {
            AgentRowActionSheet(
                row = row.row,
                actions = menuActions(row.menu),
                onDismiss = { menuOf = null },
                onAction = { action ->
                    menuOf = null
                    press(row.menu.offer(action))
                },
            )
        }
    }
}

/** A row is keyed by its agent alone, so it keeps its place's state as it moves between sections. */
private fun rowKey(row: AgentRow): String = "agent-${row.row.card.agent.host}-${row.row.card.agent.agent}"

@Composable
private fun AgentSearch(
    field: CoreField,
    scopes: List<AgentScope>,
    needYou: Int,
    press: (Offer) -> Unit,
    close: () -> Unit,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier.fillMaxWidth().padding(bottom = Space.s),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        AmuxField(
            value = field.value,
            onValueChange = field::edited,
            placeholder = stringResource(R.string.home_search_placeholder),
            leadingIcon = {
                IconButton(onClick = close, modifier = Modifier.testTag(TestTags.HOME_SEARCH_CLOSE)) {
                    Icon(
                        icon = AmuxIcon.ArrowLeft,
                        contentDescription = stringResource(R.string.home_search_close),
                        tint = colors.inkMuted,
                    )
                }
            },
            trailingIcon = if (field.value.text.isNotEmpty()) {
                {
                    IconButton(
                        onClick = { field.edited(field.value.copy(text = "")) },
                        modifier = Modifier.testTag(TestTags.HOME_SEARCH_CLEAR),
                    ) {
                        Icon(
                            icon = AmuxIcon.X,
                            contentDescription = stringResource(R.string.home_search_clear),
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
            for (scope in scopes) {
                FilterChip(
                    selected = scope.on,
                    onClick = { press(scope.pick) },
                    label = { Text(text = scopeLabel(scope, needYou), style = AmuxTheme.typography.caption) },
                    colors = chipColors,
                    border = amuxFilterChipBorder(scope.on),
                    modifier = Modifier.testTag(TestTags.homeFilter(scopeTag(scope))),
                )
            }
        }
    }
}

@Composable
private fun scopeLabel(scope: AgentScope, needYou: Int): String = when (val only = scope.only) {
    null -> stringResource(R.string.home_filter_all)
    FleetOnly.NeedsYou -> if (needYou > 0) {
        stringResource(R.string.home_filter_needs_you_count, needYou)
    } else {
        stringResource(R.string.home_filter_needs_you)
    }
    FleetOnly.Working -> stringResource(R.string.home_filter_working)
    is FleetOnly.Host -> PlaceNames.host(scope.device ?: "")
}

private fun scopeTag(scope: AgentScope): String = when (scope.only) {
    null -> "all"
    FleetOnly.NeedsYou -> "needs-you"
    FleetOnly.Working -> "working"
    is FleetOnly.Host -> "host.${scope.device}"
}

/** What is said where no agent is listed. */
@Composable
private fun NoAgentsListed(nothing: NoAgents) {
    val colors = AmuxTheme.colors
    val (title, detail) = when (nothing) {
        NoAgents.Unknown -> return
        NoAgents.NoneFound -> R.string.home_no_matches_title to R.string.home_no_matches_detail
        // With no device paired the first run is drawn in its place.
        is NoAgents.None -> R.string.home_no_agents_title to R.string.home_no_agents_detail
    }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.margin, vertical = Space.xl)
            .testTag(TestTags.HOME_NO_MATCHES),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Text(text = stringResource(title), style = AmuxTheme.typography.screenTitle, color = colors.ink)
        Text(text = stringResource(detail), style = AmuxTheme.typography.detail, color = colors.inkMuted)
    }
}

/** What a row's menu offers, in the order the sheet lists it. */
internal fun menuActions(menu: AgentMenu): List<RowMenuAction> = buildList {
    if (menu.pin.shown) add(RowMenuAction.Pin)
    if (menu.unpin.shown) add(RowMenuAction.Unpin)
    if (menu.rename.shown) add(RowMenuAction.Rename)
    if (menu.settle.shown) add(RowMenuAction.Settle)
    if (menu.cancelSettle.shown) add(RowMenuAction.CancelSettle)
    if (menu.putBack.shown) add(RowMenuAction.Unsettle)
    if (menu.delete.shown) add(RowMenuAction.Delete)
}

internal fun AgentMenu.offer(action: RowMenuAction): Offer = when (action) {
    RowMenuAction.Pin -> pin
    RowMenuAction.Unpin -> unpin
    RowMenuAction.Rename -> rename
    RowMenuAction.Settle -> settle
    RowMenuAction.Unsettle -> putBack
    RowMenuAction.CancelSettle -> cancelSettle
    RowMenuAction.Delete -> delete
}
