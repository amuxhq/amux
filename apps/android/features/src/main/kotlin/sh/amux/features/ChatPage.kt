package sh.amux.features

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import sh.amux.appcore.NotDoneView
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filter
import sh.amux.appcore.Act
import sh.amux.appcore.AsksView
import sh.amux.appcore.ChatId
import sh.amux.appcore.ComposerAct
import sh.amux.appcore.FeedAct
import sh.amux.appcore.MessageAct
import sh.amux.appcore.Offer
import sh.amux.appcore.SendOrStop
import sh.amux.appcore.Tool
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.uiview.AttachmentView
import sh.amux.wire.BlobRef
import sh.amux.appcore.Older
import sh.amux.wire.ByteKey
import sh.amux.words.ChatWords
import sh.amux.words.FilesWords
import sh.amux.words.RailJoin

/**
 * One chat, as the core has it: its agent's bar, its rows, the ask it waits
 * on, and its composer. Every button presses one of the core's offers;
 * [back] is the core's own way back, [open] opens something of the chat's
 * over it, and [blob] reads a picture's bytes once they are here.
 */
@Composable
fun ChatPage(
    chat: ChatMirror,
    back: (() -> Unit)?,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    open: (Tool) -> Unit,
    blob: (ByteKey) -> ByteArray?,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val listState = rememberLazyListState()
    val density = LocalDensity.current
    var barPx by remember { mutableIntStateOf(0) }
    var dockPx by remember { mutableIntStateOf(0) }
    AmuxGround(modifier = modifier.testTag(TestTags.SCREEN_CHAT)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                val scrolled by remember { derivedStateOf { listState.canScrollBackward } }
                Box(Modifier.onSizeChanged { barPx = it.height }) {
                    ChatPageBar(chat = chat, scrolled = scrolled, back = back, press = press, act = act, open = open)
                }
            },
        ) { padding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(top = padding.calculateTopPadding())
                    .imePadding(),
            ) {
                Box(Modifier.weight(1f)) {
                    ChatFeed(chat = chat, listState = listState, act = act, blob = blob)
                    NewActivity(chat = chat, act = act, modifier = Modifier.align(Alignment.BottomCenter))
                }
                Column(Modifier.onSizeChanged { dockPx = it.height }) {
                    chat.card.value?.notDone?.let { notDone -> NotDone(notDone, press) }
                    chat.asks.value?.let { asks -> ChatAsk(asks = asks, press = press) }
                    ChatComposerBar(chat = chat, act = act, press = press)
                }
            }
        }
        val below = WindowInsets.navigationBars.union(WindowInsets.ime).asPaddingValues().calculateBottomPadding()
        ChatCardLayer(
            chat = chat,
            insets = PaddingValues(top = with(density) { barPx.toDp() }, bottom = below),
            dock = with(density) { dockPx.toDp() },
            press = press,
            open = open,
        )
        chat.card.value?.let { card -> CoreSettingsSheet(chat, card, press, act) }
    }
}

/** What was asked of the agent and not done, until it is put away. */
@Composable
private fun NotDone(notDone: NotDoneView, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = Space.margin).testTag(ChatScreenTags.NOT_DONE),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = notDoneWords(notDone),
            style = AmuxTheme.typography.caption,
            color = colors.removed,
            modifier = Modifier.weight(1f),
        )
        IconButton(onClick = { press(notDone.putAway) }, enabled = notDone.putAway.act != null) {
            Icon(icon = AmuxIcon.X, contentDescription = stringResource(R.string.action_close))
        }
    }
}

@Composable
private fun ChatPageBar(
    chat: ChatMirror,
    scrolled: Boolean,
    back: (() -> Unit)?,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    open: (Tool) -> Unit,
) {
    val agent = chat.agent.value
    val card = agent.card
    var menu by remember { mutableStateOf(false) }
    AmuxTopBar(
        title = agent.name.ifEmpty { stringResource(R.string.overview_new_agent) },
        subtitle = card?.placeAndDevice,
        scrolled = scrolled,
        onNavigate = back,
        navigationLabel = stringResource(R.string.action_back),
        titleModifier = Modifier.testTag(ChatScreenTags.TITLE),
    ) {
        IconButton(onClick = { menu = true }, modifier = Modifier.testTag(ChatScreenTags.MORE)) {
            Icon(icon = AmuxIcon.Ellipsis, contentDescription = stringResource(R.string.action_more))
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            @Composable
            fun item(label: String, run: () -> Unit) = DropdownMenuItem(
                text = { Text(text = label, style = AmuxTheme.typography.body) },
                onClick = {
                    menu = false
                    run()
                },
            )
            item(FilesWords.FILES) { open(Tool.Files) }
            if (chat.review.value != null) item(stringResource(R.string.chat_menu_review)) { open(Tool.Review) }
            if (chat.card.value?.runsOn?.let { it.models.isNotEmpty() || it.efforts.isNotEmpty() || it.permissions.isNotEmpty() || it.modes.isNotEmpty() } == true) {
                item(stringResource(R.string.chat_settings_title)) { openSettings(chat, act) }
            }
            agent.menu?.let { offers ->
                for (action in menuActions(offers)) {
                    item(rowMenuLabel(action)) { press(offers.offer(action)) }
                }
            }
        }
    }
}

/**
 * The chat's rows, kept at the newest while the core says the reader follows
 * it, and taken to the newest, or to a row, each time the core says so.
 * Where the reader is goes back to the core as they move.
 */
@Composable
private fun ChatFeed(chat: ChatMirror, listState: LazyListState, act: (Act) -> Unit, blob: (ByteKey) -> ByteArray?) {
    val id = chat.id
    val rows = chat.rows
    val feed = chat.feed.value
    val tell by rememberUpdatedState(act)
    val agents = remember(feed.agents) { feed.agents.agents.associateBy { it.agent.agent } }
    val groups = remember(feed.agents) { feed.agents.groups.associate { it.first to it.state } }
    val host = chat.agent.value.card?.host.orEmpty()
    val callbacks = remember(id) {
        ChatRowCallbacks(
            onToggleRun = { tell(Act.Feed(id, FeedAct.Run(it))) },
            onToggleGroup = { tell(Act.Feed(id, FeedAct.Group(it))) },
            onToggleExpand = { tell(Act.Feed(id, FeedAct.Detail(it))) },
            onToggleTurn = { tell(Act.Feed(id, FeedAct.Turn(it.toULong()))) },
            onOpenLink = { tell(Act.Feed(id, FeedAct.Link(it.url))) },
            onOpenAttachment = { view ->
                val ref = when (view) {
                    is AttachmentView.Image -> view.v1
                    is AttachmentView.Video -> view.v1
                    is AttachmentView.File -> view.v1
                    // The rest are drawn whole in the row and open nothing.
                    else -> null
                }
                ref?.let { tell(Act.Feed(id, FeedAct.Open(it))) }
            },
        )
    }

    // Following: each row that comes, or grows, keeps the newest in view.
    LaunchedEffect(listState) {
        snapshotFlow { rows.size to rows.lastOrNull() }
            .filter { chat.feed.value.following && rows.isNotEmpty() }
            .collect { listState.scrollToItem(rows.lastIndex, Int.MAX_VALUE) }
    }
    LaunchedEffect(feed.toNewest) {
        if (rows.isNotEmpty()) listState.scrollToItem(rows.lastIndex, Int.MAX_VALUE)
    }
    LaunchedEffect(feed.jump?.number) {
        val jump = feed.jump ?: return@LaunchedEffect
        val at = rows.indexOfFirst { it.id == jump.row }
        if (at >= 0) listState.scrollToItem(at)
    }
    LaunchedEffect(listState) {
        snapshotFlow { !listState.canScrollForward }
            .distinctUntilChanged()
            .drop(1)
            .collect { newest -> tell(Act.Feed(id, FeedAct.Reading(newest = newest, at = null))) }
    }
    LaunchedEffect(listState) {
        snapshotFlow { listState.firstVisibleItemIndex == 0 && listState.canScrollBackward.not() }
            .distinctUntilChanged()
            .filter { it && rows.isNotEmpty() && chat.feed.value.older == Older.IDLE }
            .collect { tell(Act.Feed(id, FeedAct.Older)) }
    }

    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize().testTag(ChatScreenTags.FEED),
        contentPadding = PaddingValues(horizontal = Space.margin, vertical = Space.m),
    ) {
        if (feed.older == Older.LOADING || feed.loading) {
            item(key = "chat-loading") { FeedNotice(stringResource(R.string.chat_paging_loading), ChatScreenTags.PAGING) }
        }
        itemsIndexed(items = rows, key = { _, row -> row.id }, contentType = { _, row -> chatRowContentType(row) }) { index, row ->
            val below = rows.getOrNull(index + 1)
            val rail = remember(row, below?.id, below?.kind, below?.run) { RailJoin.of(row, next = below) }
            ChatRowView(
                row = row,
                rail = rail,
                host = host,
                openedAgents = agents,
                groupState = row.group?.let { groups[it.first] },
                imageBytes = { ref: BlobRef -> blob(ref.hash) },
                callbacks = callbacks,
            )
        }
    }
}

@Composable
private fun FeedNotice(text: String, tag: String) {
    Text(
        text = text,
        style = AmuxTheme.typography.caption,
        color = AmuxTheme.colors.inkMuted,
        modifier = Modifier.fillMaxWidth().padding(vertical = Space.l).testTag(tag),
    )
}

/** Rows came that the reader, back in the chat's history, has not seen: a way to the newest. */
@Composable
private fun NewActivity(chat: ChatMirror, act: (Act) -> Unit, modifier: Modifier) {
    if (!chat.feed.value.newActivity) return
    AmuxActionButton(
        label = stringResource(R.string.chat_new_activity),
        kind = ActionButtonKind.Outline,
        onClick = { act(Act.Feed(chat.id, FeedAct.ToNewest)) },
        modifier = modifier.padding(Space.s).testTag(ChatScreenTags.NEW_ACTIVITY),
    )
}

/** The ask the agent waits on, answered by the core's own answers. */
@Composable
private fun ChatAsk(asks: AsksView, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.margin, vertical = Space.s)
            .testTag(AskReviewTags.ASK_CARD),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Text(text = ChatWords.headline(asks.card), style = AmuxTheme.typography.bodyEmphasis, color = colors.ink)
        val answers = listOfNotNull(asks.main) + asks.others + asks.refusals
        for (answer in answers) {
            AmuxActionButton(
                label = ChatWords.outcome(answer.outcome),
                kind = if (answer == asks.main) ActionButtonKind.Primary else ActionButtonKind.Outline,
                onClick = { press(answer.press) },
                enabled = answer.press.act != null,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

/** The field the person writes to the agent in, and the one button that sends or stops. */
@Composable
private fun ChatComposerBar(chat: ChatMirror, act: (Act) -> Unit, press: (Offer) -> Unit) {
    val colors = AmuxTheme.colors
    val composer = chat.composer.value
    val id: ChatId = chat.id
    val field = rememberCoreField(given = { chat.composer.value.field }) { words, rev ->
        act(Act.Composer(id, ComposerAct.Write(MessageAct.Typed(words, rev))))
    }
    Column(modifier = Modifier.fillMaxWidth().navigationBarsPadding()) {
        if (composer.field == null) return@Column
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.s, vertical = Space.xs),
            verticalAlignment = Alignment.Bottom,
        ) {
            AmuxField(
                value = field.value,
                onValueChange = field::edited,
                singleLine = false,
                maxLines = 6,
                modifier = Modifier.weight(1f).testTag(ChatComposerTags.INPUT_FIELD),
            )
            val (icon, offer, label) = when (val button = composer.button) {
                is SendOrStop.Send -> Triple(AmuxIcon.ArrowUp, button.v1, R.string.chat_composer_send)
                is SendOrStop.Queue -> Triple(AmuxIcon.ArrowUp, button.v1, R.string.chat_composer_queue)
                is SendOrStop.Stop -> Triple(AmuxIcon.Square, button.v1, R.string.chat_composer_interrupt)
            }
            IconButton(
                onClick = { press(offer) },
                enabled = offer.act != null,
                modifier = Modifier.testTag(ChatComposerTags.SEND_BUTTON),
            ) {
                Icon(icon = icon, contentDescription = stringResource(label))
            }
        }
    }
}
