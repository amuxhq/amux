package sh.amux.features

import androidx.compose.runtime.CompositionLocalProvider
import sh.amux.words.since
import sh.amux.appcore.AgentExit
import sh.amux.appcore.AwayReason
import sh.amux.appcore.ChatProblem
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
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filter
import sh.amux.appcore.Act
import sh.amux.appphone.PhoneIntent
import sh.amux.bridge.DrawnPage
import sh.amux.bridge.PageHost
import sh.amux.appcore.FeedAct
import sh.amux.appcore.Offer
import sh.amux.appcore.OfferView
import sh.amux.appcore.ReviewQuestion
import sh.amux.appcore.Tool
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.uiformat.AttachmentView
import sh.amux.appcore.CardState
import sh.amux.appcore.Lands
import sh.amux.appcore.RowKind
import sh.amux.wire.BlobRef
import sh.amux.appcore.Older
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.amux.wire.ByteKey
import sh.amux.words.ChatNotices
import sh.amux.words.ChatWords
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import sh.amux.appcore.ComposerAct
import sh.amux.appcore.FilesAct
import sh.amux.appcore.FilesOf
import sh.amux.appcore.MessageAct
import sh.amux.appcore.Opening
import sh.amux.appcore.ReviewAct
import sh.amux.appcore.Spot
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.words.PlaceNames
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
    platform: ComposerPlatform = ComposerPlatform(),
    /** Makes its page of the core's own drawing; none where it is made here. */
    drawn: ((PageHost) -> DrawnPage?)? = null,
    send: (PhoneIntent) -> Unit = {},
    report: () -> Unit = {},
) {
    val colors = AmuxTheme.colors
    // Start at the saved reading position or the newest row when rows are
    // already present (warm open / switch) so Frame 1 composes the visible
    // tail directly instead of laying out rows 0..N and jumping on Frame 2.
    val (initialIndex, initialOffset) = remember(chat.id) {
        val rows = chat.rows
        if (rows.isEmpty()) {
            0 to 0
        } else {
            val left = chat.feed.value.leftAt
            val leftAt = left?.let { spot -> rows.indexOfFirst { it.id == spot.row }.takeIf { it >= 0 } }
            if (leftAt != null) leftAt to (-left.below).coerceAtLeast(0)
            else rows.lastIndex to 0
        }
    }
    val listState = rememberLazyListState(
        initialFirstVisibleItemIndex = initialIndex,
        initialFirstVisibleItemScrollOffset = initialOffset,
    )
    val density = LocalDensity.current
    val reveal = rememberOverviewReveal()
    val focus = LocalFocusManager.current
    val overviewInHand = reveal.open || reveal.dragging
    LaunchedEffect(overviewInHand) { if (overviewInHand) focus.clearFocus() }
    var barPx by remember { mutableIntStateOf(0) }
    var dockPx by remember { mutableIntStateOf(0) }
    var drawnScrolled by remember(chat.id) { mutableStateOf(false) }
    AmuxGround(modifier = modifier.testTag(TestTags.SCREEN_CHAT)) {
        Scaffold(
            // Modal: TalkBack stays on the card.
            modifier = if (reveal.open) Modifier.clearAndSetSemantics {} else Modifier,
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            topBar = {
                val scrolled by remember { derivedStateOf { drawnScrolled || listState.canScrollBackward } }
                Box(Modifier.onSizeChanged { barPx = it.height }) {
                    ChatPageBar(chat = chat, scrolled = scrolled, back = back, press = press, open = open)
                }
            },
        ) { padding ->
            if (drawn != null) {
                DrawnChat(
                    chat = chat,
                    make = drawn,
                    send = send,
                    act = act,
                    blob = blob,
                    platform = platform,
                    report = report,
                    scrolled = { drawnScrolled = it },
                    modifier = Modifier.fillMaxSize().padding(top = padding.calculateTopPadding()),
                )
                return@Scaffold
            }
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(top = padding.calculateTopPadding())
                    .imePadding(),
            ) {
                ChatHead(chat, press)
                val feed = chat.feed.value
                val jumps = !feed.following && chat.rows.isNotEmpty()
                val clearance = if (feed.newActivity || jumps) FloatingClearance else 0.dp
                Box(Modifier.weight(1f)) {
                    ChatFeed(chat = chat, listState = listState, clearance = clearance, act = act, blob = blob)
                    val jumpModifier = Modifier.align(Alignment.BottomCenter).padding(bottom = Space.s)
                    if (feed.newActivity) {
                        NewActivityPill(onClick = { act(Act.Feed(chat.id, FeedAct.ToNewest)) }, modifier = jumpModifier)
                    } else if (jumps) {
                        JumpToNewestButton(onClick = { act(Act.Feed(chat.id, FeedAct.ToNewest)) }, modifier = jumpModifier)
                    }
                }
                Column(Modifier.navigationBarsPadding().onSizeChanged { dockPx = it.height }) {
                    HeldSettle(chat, press)
                    chat.feed.value.opening?.let { opening -> NotOpened(opening, press) }
                    chat.card.value?.notDone?.let { notDone -> NotDone(notDone, press) }
                    val asks = chat.asks.value
                    asks?.let {
                        CoreAsk(
                            chat = chat.id,
                            asks = it,
                            stop = chat.composer.value.stop,
                            press = press,
                            act = act,
                            modifier = Modifier.padding(start = Space.m, end = Space.m, top = Space.xs, bottom = Space.s + Space.xxs),
                        )
                    }
                    // An open ask stands in the composer's place; one only
                    // left as a record stands over it.
                    if (asks == null || asks.card.state is CardState.Dismissed) {
                        CoreComposer(chat = chat, press = press, act = act, open = open, blob = blob, platform = platform)
                    }
                }
            }
        }
        val below = WindowInsets.navigationBars.union(WindowInsets.ime).asPaddingValues().calculateBottomPadding()
        // A page that is not drawn here has the card in it.
        if (drawn == null) {
            ChatCardLayer(
                chat = chat,
                reveal = reveal,
                insets = PaddingValues(top = with(density) { barPx.toDp() }, bottom = below),
                dock = with(density) { dockPx.toDp() },
                press = press,
                open = open,
            )
        }
        chat.card.value?.let { card -> CoreSettingsSheet(chat, card, press) }
        // Whether to stop the subagent this chat is of. A job of the agent's
        // is asked about on the card, under its row.
        chat.card.value?.stopping?.takeIf { it.job == null }?.let { question ->
            ReviewConfirm(
                question = ChatWords.stopJob(chat.agent.value.name),
                detail = ChatWords.STOP_SUBAGENT_LEAVES,
                confirm = stringResource(R.string.chat_composer_native_stop),
                confirmTag = ChatComposerTags.NATIVE_STOP_CONFIRM,
                onConfirm = { press(question.stop) },
                onDismiss = { press(question.keep) },
            )
        }
        // The review's drafts are discarded from the composer's chip too,
        // and the review asks first.
        (chat.review.value?.question as? ReviewQuestion.Discard)?.let { question ->
            ReviewConfirm(
                question = ChatWords.discardDrafts(question.comments.toInt()),
                detail = ChatWords.DISCARD_DRAFTS_DETAIL,
                confirm = stringResource(R.string.review_discard_drafts),
                confirmTag = ChatComposerTags.REVIEW_DISCARD_CONFIRM,
                onConfirm = { press(question.confirm) },
                onDismiss = { press(question.cancel) },
            )
        }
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
            text = ChatNotices.notDone(notDone),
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
    open: (Tool) -> Unit,
) {
    val agent = chat.agent.value
    val fleet = agent.card
    val card = chat.card.value
    val problem = chat.feed.value.problem
    val works = card?.worksIn
    ChatBar(
        scrolled = scrolled,
        name = agent.name.ifEmpty { stringResource(R.string.overview_new_agent) },
        placeLine = fleet?.let {
            chatPlaceLine(located = it.placeAndDevice.ifEmpty { PlaceNames.host(it.host) }, host = it.host, problem = problem)
        }.orEmpty(),
        reading = when (problem) {
            is ChatProblem.Detached, is ChatProblem.HostAway -> "detached"
            is ChatProblem.ExitedAway -> "away"
            else -> "live"
        },
        unconfirmed = problem is ChatProblem.Detached || problem is ChatProblem.HostAway || problem is ChatProblem.ExitedAway,
        changes = works?.changes?.takeIf { works.reviews },
        onBack = back,
        onOpenOverview = { card?.let { press(it.turn) } },
        onOpenReview = { works?.review?.let(press) },
    ) { close ->
        @Composable
        fun item(label: String, icon: AmuxIcon, tag: String, destructive: Boolean = false, run: () -> Unit) =
            ChatMenuItem(label = label, icon = icon, tag = tag, destructive = destructive) {
                close()
                run()
            }
        if (card?.worthShowing == true) item(stringResource(R.string.chat_menu_overview), AmuxIcon.Info, ChatScreenTags.MENU_OVERVIEW) { press(card.turn) }
        card?.runsOn?.settings?.takeIf { it.shown }?.let { settings ->
            item(stringResource(R.string.chat_menu_settings), AmuxIcon.Settings, ChatScreenTags.MENU_SETTINGS) { press(settings) }
        }
        works?.review?.takeIf { it.shown }?.let { review ->
            item(stringResource(R.string.chat_menu_review), AmuxIcon.Review, ChatScreenTags.MENU_REVIEW) { press(review) }
        }
        chat.terminals.value?.open?.takeIf { it.act != null }?.let { terminal ->
            item(stringResource(R.string.chat_menu_terminal), AmuxIcon.Terminal, ChatScreenTags.MENU_TERMINAL) { press(terminal) }
        }
        item(FilesWords.FILES, AmuxIcon.Folder, ChatScreenTags.MENU_FILES) { open(Tool.Files) }
        agent.menu?.let { offers ->
            for (action in menuActions(offers)) {
                item(chatMenuLabel(action), action.icon(), action.chatTag(), destructive = action == RowMenuAction.Delete) {
                    press(offers.offer(action))
                }
            }
        }
    }
}

@Composable
private fun chatMenuLabel(action: RowMenuAction): String = stringResource(
    when (action) {
        RowMenuAction.Pin -> R.string.chat_menu_pin
        RowMenuAction.Unpin -> R.string.chat_menu_unpin
        RowMenuAction.Rename -> R.string.chat_menu_rename
        RowMenuAction.Settle -> R.string.chat_menu_settle
        RowMenuAction.Unsettle -> R.string.chat_menu_unsettle
        RowMenuAction.CancelSettle -> R.string.chat_menu_cancel_stop
        RowMenuAction.Delete -> R.string.chat_menu_delete
    },
)

private fun RowMenuAction.chatTag(): String = when (this) {
    RowMenuAction.Pin -> ChatScreenTags.MENU_PIN
    RowMenuAction.Unpin -> ChatScreenTags.MENU_UNPIN
    RowMenuAction.Rename -> ChatScreenTags.MENU_RENAME
    RowMenuAction.Settle -> ChatScreenTags.MENU_SETTLE
    RowMenuAction.Unsettle -> ChatScreenTags.MENU_UNSETTLE
    RowMenuAction.CancelSettle -> ChatScreenTags.MENU_CANCEL_STOP
    RowMenuAction.Delete -> ChatScreenTags.MENU_DELETE
}

/**
 * Above the chat's rows: the agent that started this one, and why the
 * chat can no longer be served, if it cannot.
 */
@Composable
private fun ChatHead(chat: ChatMirror, press: (Offer) -> Unit) {
    chat.card.value?.parent?.let { parent ->
        val needsYou = parent.card.familyAttention == Attention.NEEDS_YOU || parent.card.attention == Attention.NEEDS_YOU
        ChatParentBar(name = parent.card.name, needsYou = needsYou, onOpen = { press(parent.go) })
    }
    chat.gone.value?.let { gone ->
        EndedChatBanner(message = ChatWords.gone(gone, chat.agent.value.card?.host.orEmpty()))
    }
}

/** A file of the chat's that could not be brought here to open, with the way to try again. */
@Composable
private fun NotOpened(opening: Opening, press: (Offer) -> Unit) {
    val why = opening.failed ?: return
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.m, vertical = Space.xs)
            .testTag(ChatScreenTags.FILE_NOT_OPENED),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Text(
            text = ChatWords.notOpened(opening.file.name, why),
            style = AmuxTheme.typography.detail,
            color = colors.removed,
            modifier = Modifier.weight(1f),
        )
        AmuxActionButton(
            label = stringResource(R.string.action_try_again),
            kind = ActionButtonKind.Outline,
            onClick = { press(opening.again) },
            enabled = opening.again.act != null,
        )
        AmuxEdgeIconButton(
            icon = AmuxIcon.X,
            contentDescription = stringResource(R.string.action_close),
            onClick = { press(opening.putAway) },
        )
    }
}

/** A settle that waits for the agent's device, with the way to take it back. */
@Composable
private fun HeldSettle(chat: ChatMirror, press: (Offer) -> Unit) {
    val agent = chat.agent.value
    val card = agent.card ?: return
    val cancel = agent.menu?.cancelSettle ?: return
    if (!card.closeHeld) return
    Box(Modifier.padding(horizontal = Space.m, vertical = Space.xs)) {
        HeldStopBanner(host = card.host, onCancelStop = { press(cancel) })
    }
}

/**
 * The chat's rows, kept at the newest while the core says the reader follows
 * it, and taken to the newest, or to a row, each time the core says so.
 * Where the reader is goes back to the core as they move.
 */
@Composable
private fun ChatFeed(
    chat: ChatMirror,
    listState: LazyListState,
    clearance: Dp,
    act: (Act) -> Unit,
    blob: (ByteKey) -> ByteArray?,
) {
    val id = chat.id
    val rows = chat.rows
    val feed = chat.feed.value
    val readyBytes = chat.bytes.value
    val tell by rememberUpdatedState(act)
    val imageBytes: (BlobRef) -> ByteArray? = remember(id, blob, readyBytes) {
        // Fresh lookup object per bytes snapshot so rememberDecodedImage
        // (keyed on revision = imageBytes) retries pending blobs once they land.
        object : (BlobRef) -> ByteArray? {
            override fun invoke(ref: BlobRef): ByteArray? {
                blob(ref.hash)?.let { return it }
                // A picture on screen whose bytes nobody asked for yet.
                if (drawsPicture(ref) && readyBytes.none { it.key == ref.hash }) {
                    tell(Act.Feed(id, FeedAct.Fetch(ref.hash)))
                }
                return null
            }
        }
    }
    val agents = remember(feed.agents) { feed.agents.agents.associateBy { it.agent.agent } }
    val groups = remember(feed.agents) { feed.agents.groups.associate { it.first to it.state } }
    val host = chat.agent.value.card?.host.orEmpty()
    val clipboard = LocalClipboardManager.current
    // Selected words are quoted into the message while there is one to
    // write: a quote carries the words, so the core cannot offer it whole.
    // into the message while there is one to write.
    val takesReplies = chat.composer.value.field != null
    val callbacks = remember(id, takesReplies) {
        ChatRowCallbacks(
            onOpenAgent = { agent -> chat.feed.value.goTo.firstOrNull { it.agent == agent }?.go?.act?.let(tell) },
            onOpenImage = { hash, label ->
                tell(Act.Feed(id, FeedAct.Open(BlobRef(hash = hash, name = label, mime = "image/png", size = 0uL))))
            },
            onOpenFile = { link -> tell(Act.Files(FilesOf.Agent(id), FilesAct.Open(link, aside = false))) },
            onCopyCode = { code -> clipboard.setText(AnnotatedString(code)) },
            onReply = if (takesReplies) {
                { words -> tell(Act.Composer(id, ComposerAct.Write(MessageAct.Quote(words, null)))) }
            } else {
                null
            },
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
                    is AttachmentView.Terminal -> view.v1.file
                    is AttachmentView.SentReview -> {
                        tell(Act.Review(id, ReviewAct.OpenRound(view.review, view.text)))
                        null
                    }
                    // The rest are drawn whole in the row and open nothing.
                    else -> null
                }
                ref?.let { tell(Act.Feed(id, FeedAct.Open(it))) }
            },
        )
    }

    val landings by remember(chat) {
        derivedStateOf {
            chat.composer.value.underway
                .filter { it.prompt.lands == Lands.FEED && it.discard is OfferView.Hidden }
                .map { it.prompt }
        }
    }

    // Following: each row that comes, or grows, keeps the newest in view,
    // unless the reader has the list in hand.
    LaunchedEffect(listState) {
        snapshotFlow { Triple(rows.size, rows.lastOrNull(), landings.size) }
            .filter { chat.feed.value.following && (rows.isNotEmpty() || landings.isNotEmpty()) && !listState.isScrollInProgress }
            .collect {
                val last = (rows.size + landings.size - 1).coerceAtLeast(0)
                listState.scrollToItem(last, Int.MAX_VALUE)
            }
    }
    // A list made anew opens where the reader left the chat, else at its
    // newest row, which the core is told it now follows.
    var opened by remember(listState) { mutableStateOf(false) }
    LaunchedEffect(feed.toNewest, rows.isNotEmpty()) {
        if (rows.isEmpty()) return@LaunchedEffect
        val left = feed.leftAt.takeIf { !opened }?.let { at -> rows.indexOfFirst { it.id == at.row } to -at.below }
        opened = true
        if (left != null && left.first >= 0) {
            listState.scrollToItem(left.first, left.second)
            return@LaunchedEffect
        }
        listState.scrollToItem(rows.lastIndex, Int.MAX_VALUE)
        if (!chat.feed.value.following) tell(Act.Feed(id, FeedAct.Reading(newest = true, at = null)))
    }
    LaunchedEffect(feed.jump?.number) {
        val jump = feed.jump ?: return@LaunchedEffect
        val at = rows.indexOfFirst { it.id == jump.row }
        if (at >= 0) listState.scrollToItem(at)
    }
    // Where the reader is goes back each time a scroll settles. Read on every
    // frame instead, a row growing past the bottom before following catches
    // up would pass for the reader leaving the newest.
    LaunchedEffect(listState) {
        snapshotFlow { listState.isScrollInProgress }
            .distinctUntilChanged()
            .filter { !it }
            .drop(1)
            .collect {
                val newest = !listState.canScrollForward
                val first = listState.layoutInfo.visibleItemsInfo.firstOrNull()
                val at = first?.takeIf { !newest }?.let { Spot(row = it.key as? String ?: return@let null, below = it.offset) }
                tell(Act.Feed(id, FeedAct.Reading(newest = newest, at = at)))
            }
    }
    LaunchedEffect(listState) {
        snapshotFlow { listState.firstVisibleItemIndex == 0 && listState.canScrollBackward.not() }
            .distinctUntilChanged()
            .filter { it && rows.isNotEmpty() && chat.feed.value.hasOlder && chat.feed.value.older == Older.IDLE }
            .collect { tell(Act.Feed(id, FeedAct.Older)) }
    }

    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize().padding(bottom = clearance).testTag(ChatScreenTags.FEED),
        contentPadding = PaddingValues(horizontal = Space.margin, vertical = Space.m),
    ) {
        if (feed.older == Older.LOADING || feed.loading) {
            item(key = "chat-loading") { FeedNotice(stringResource(R.string.chat_paging_loading), ChatScreenTags.PAGING) }
        }
        if (rows.isEmpty() && landings.isEmpty() && !feed.nothingYet && !feed.loading) {
            val awayPair: Pair<String, AwayReason>? = when (val problem = feed.problem) {
                is ChatProblem.HostAway -> (problem.host ?: host) to problem.away
                is ChatProblem.ExitedAway -> (problem.host ?: host) to problem.away
                is ChatProblem.Detached -> (problem.host ?: host) to AwayReason.OFFLINE
                else -> null
            }
            if (awayPair != null) {
                item(key = "chat-empty-notice") {
                    TranscriptNoticeRow(text = awayNoticeText(awayPair.first, awayPair.second), tag = ChatScreenTags.AWAY)
                }
            }
        }
        if (feed.nothingYet && landings.isEmpty()) {
            item(key = "chat-empty-notice") {
                TranscriptNoticeRow(text = stringResource(R.string.chat_empty), tag = ChatScreenTags.EMPTY)
            }
        }
        itemsIndexed(items = rows, key = { _, row -> row.id }, contentType = { _, row -> chatRowContentType(row) }) { index, row ->
            val above = rows.getOrNull(index - 1)
            val roomAbove = when (above?.kind) {
                is RowKind.Prose, is RowKind.Prompt -> RowGridMetrics.ProseBottom
                else -> 0.dp
            }
            val below = rows.getOrNull(index + 1)
            val rail = remember(row, below?.id, below?.kind, below?.run) { RailJoin.of(row, next = below) }
            // The row the core names carries the live mark: timed on the
            // step at work, untimed on the newest step between steps.
            val carries = feed.live?.takeIf { it.row == row.id }
            CompositionLocalProvider(LocalLiveStep provides feed.activity?.takeIf { carries?.timed == true }?.since) {
                ChatRowView(
                    row = row,
                    rail = rail,
                    pulsing = carries?.timed == false,
                    host = host,
                    openedAgents = agents,
                    groupState = row.group?.let { groups[it.first] },
                    imageBytes = imageBytes,
                    callbacks = callbacks,
                    roomAbove = roomAbove,
                )
            }
        }
        itemsIndexed(
            items = landings,
            key = { index, prompt -> "landing:$index:${prompt.inputId}" },
            contentType = { _, _ -> "landing" },
        ) { index, prompt ->
            val stateText = remember(prompt.underway, host) {
                ChatWords.underway(prompt.underway, host = host)
            }
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag(ChatScreenTags.landing(index)),
                horizontalAlignment = Alignment.End,
            ) {
                CompositionLocalProvider(LocalOpenFile provides callbacks.onOpenFile) {
                    PromptBubbleRow(
                        parts = prompt.text,
                        steered = false,
                        expanded = false,
                        onToggleExpand = null,
                        imageBytes = imageBytes,
                        onOpenAttachment = callbacks.onOpenAttachment,
                        onOpenLink = callbacks.onOpenLink,
                        onCopyCode = callbacks.onCopyCode,
                    )
                }
                if (stateText != null) {
                    Text(
                        text = stateText,
                        style = AmuxTheme.typography.caption,
                        color = AmuxTheme.colors.inkMuted,
                        modifier = Modifier.padding(top = Space.xs),
                    )
                }
            }
        }
        // Anything else the agent is doing, or why it failed, stands at the end:
        // unless its last turn closes with that already.
        val failed = when (val problem = feed.problem) {
            is ChatProblem.Exited -> problem.v1
            is ChatProblem.ExitedAway -> problem.exit
            else -> null
        } as? AgentExit.Failed
        val activity = feed.activity?.takeIf { feed.live == null }
        val ended = failed?.takeIf { it.detail != null && feed.activity == null }?.let(ChatWords::exited)
        if (activity != null || ended != null) {
            item(key = "chat-feed-end", contentType = "feed-end") { FeedEndLine(activity, ended) }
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

@Composable
private fun awayNoticeText(host: String, away: AwayReason): String = when (away) {
    AwayReason.DEVICE_REVOKED -> stringResource(R.string.chat_away_revoked, host)
    AwayReason.DEVICE_SIGNED_OUT -> stringResource(R.string.chat_away_signed_out, host)
    AwayReason.RELAY_NEEDS_PRO -> stringResource(R.string.chat_away_free, host)
    AwayReason.OFFLINE -> stringResource(R.string.chat_away_plain, host)
}

