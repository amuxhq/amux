package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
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
import androidx.compose.ui.text.style.TextOverflow
import kotlinx.coroutines.flow.first
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.DevicePlace
import sh.amux.appcore.FilesOf
import sh.amux.appcore.Listing
import sh.amux.appcore.NoAgents
import sh.amux.appcore.Offer
import sh.amux.appcore.OfferView
import sh.amux.appcore.ReviewAct
import sh.amux.appcore.ReviewQuestion
import sh.amux.appcore.ReviewRowOf
import sh.amux.appcore.Tool
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhoneOfferView
import sh.amux.appphone.PhonePage
import sh.amux.appphone.PhonePlace
import sh.amux.appphone.Tab
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.words.DeviceWords
import sh.amux.words.FilesWords
import sh.amux.words.UsageWords

/**
 * A place whose page the core's toolkit draws, under this app's bar: its
 * title, the way back and what the bar offers to do there. [account] is the
 * one in front, for the button that switches accounts. Whether the place is
 * drawn there: this app shows a page of its own where not.
 */
@Composable
fun DrawnScreen(
    pages: DrawnPages,
    name: String,
    place: PhonePlace,
    with: DrawnWith,
    account: AccountUi?,
    modifier: Modifier = Modifier,
): Boolean {
    val drawn = pages.of(name, place) ?: return false
    val bar = Bar(drawn, with, account)
    var map by remember(drawn) { mutableStateOf(false) }
    val chat = ((place as? PhonePlace.Page)?.v1).chat()?.let(with.mirror.shared.chats::get)
    if (map && chat != null && bar.reviewMap(chat) { map = false }) return true
    AmuxGround(modifier = modifier) {
        Column(Modifier.fillMaxSize()) {
            Box {
                bar.of(place) { map = true }
                chat?.card?.value?.let { Dimmed(it.open) { with.press(it.turn) } }
            }
            DrawnPlace(drawn, with, Modifier.weight(1f))
        }
        if (place == PhonePlace.Tab(Tab.AGENTS)) bar.NewAgent(Modifier.align(Alignment.BottomEnd))
    }
    Questions(place, with, chat)
    return true
}

private fun PhonePage?.chat(): ChatId? = when (this) {
    is PhonePage.Chat -> v1
    is PhonePage.Message -> v1
    is PhonePage.Tool -> v1
    else -> null
}

/** Over the bar as the page dims what is under a chat's card, which a tap here puts away too. */
@Composable
private fun Dimmed(on: Boolean, away: () -> Unit) {
    val dim = if (AmuxTheme.colors.dark) 115 else 64
    val fades = tween<Float>(durationMillis = 220)
    Box {
        AnimatedVisibility(visible = on, enter = fadeIn(fades), exit = fadeOut(fades), modifier = Modifier.matchParentSize()) {
            Box(
                Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = dim / 255f))
                    .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = away)
                    .clearAndSetSemantics {},
            )
        }
    }
}

/** What is asked over a place before it is done, that no page asks itself. */
@Composable
private fun Questions(place: PhonePlace, with: DrawnWith, chat: ChatMirror?) {
    when {
        place == PhonePlace.Tab(Tab.DEVICES) ->
            with.mirror.shared.pages.devices.value?.problem?.let { DevicesProblemDialog(it, with.press) }
        chat == null -> Unit
        ((place as? PhonePlace.Page)?.v1 as? PhonePage.Tool)?.v2 == Tool.Review -> chat.review.value?.question?.let { asked ->
            val (asking, yes, no) = when (asked) {
                is ReviewQuestion.Discard -> Triple(ReviewAsking.Discard(asked.comments.toInt()), asked.confirm, asked.cancel)
                is ReviewQuestion.StartOver -> Triple(ReviewAsking.StartOver, asked.confirm, asked.cancel)
                is ReviewQuestion.Delete -> Triple(ReviewAsking.Delete, asked.confirm, asked.cancel)
            }
            ReviewAsked(asking) { with.press(if (it) yes else no) }
        }
        else -> ChatQuestions(chat, with.press)
    }
}

/** The bars over the places. */
private class Bar(private val drawn: Drawn, private val with: DrawnWith, private val account: AccountUi?) {
    private val shared get() = with.mirror.shared
    private val frame get() = with.mirror.frame
    private val back: (() -> Unit)?
        get() = (frame.back.value as? PhoneOfferView.Ready)?.let { offer -> { with.send(offer.v1) } }

    @Composable
    fun of(place: PhonePlace, openMap: () -> Unit) {
        when (place) {
            is PhonePlace.Tab -> when (place.v1) {
                Tab.AGENTS -> Agents()
                Tab.DEVICES -> Devices()
            }
            is PhonePlace.Page -> of(place.v1, openMap)
            PhonePlace.Sheet -> Unit
        }
    }

    @Composable
    private fun of(page: PhonePage, openMap: () -> Unit) {
        val pages = shared.pages
        when (page) {
            is PhonePage.Chat -> Chat(page.v1)
            is PhonePage.Message -> Chat(page.v1)
            is PhonePage.Tool -> when (val tool = page.v2) {
                Tool.Review -> Review(page.v1, openMap)
                else -> Files(FilesOf.Agent(page.v1), tool, shared.chats[page.v1]?.agent?.value?.card?.host.orEmpty())
            }
            is PhonePage.DeviceFiles -> {
                val host = (page.v1 as? FilesOf.Device)?.host
                Files(page.v1, page.v2, pages.devices.value?.rows?.firstOrNull { it.host == host }?.name.orEmpty())
            }
            PhonePage.Settled -> Plain(stringResource(R.string.home_settled_title))
            PhonePage.Settings -> Plain(stringResource(R.string.settings_title))
            PhonePage.Usage -> Plain(stringResource(R.string.usage_title))
            PhonePage.UsageAccount -> pages.usage.value?.open?.account.let { open ->
                Plain(open?.providerName ?: stringResource(R.string.usage_title), open?.let(UsageWords::detail))
            }
            PhonePage.Pro -> Plain(stringResource(R.string.paywall_title), pages.account.value?.account?.email)
            PhonePage.NewAgent -> {
                val folders = pages.newAgent.value?.folders
                if (folders == null) {
                    Plain(stringResource(R.string.new_agent_title))
                } else {
                    Plain(
                        folders.inside?.let { FilesWords.folder(it.name) } ?: stringResource(R.string.new_agent_folder_label),
                        pages.newAgent.value?.devices?.firstOrNull { it.chosen }?.name,
                    )
                }
            }
        }
    }

    @Composable
    private fun Plain(title: String, subtitle: String? = null) = AmuxTopBar(
        title = title,
        subtitle = subtitle?.takeIf { it.isNotBlank() },
        scrolled = drawn.scrolled,
        onNavigate = back,
        navigationModifier = Modifier.testTag(TestTags.NAV_BACK),
    )

    @Composable
    private fun Chat(id: ChatId) {
        val chat = shared.chats[id] ?: return
        ChatPageBar(
            chat = chat,
            scrolled = drawn.scrolled,
            back = back,
            press = with.press,
            open = { with.send(PhoneIntent.Open(PhonePage.Tool(id, it))) },
        )
    }

    /** There are agents, or a search that finds none. */
    private val anyAgents: Boolean
        get() {
            val list = shared.pages.fleet.value ?: return false
            return shared.agents.isNotEmpty() || list.sections.any { it.count > 0u } || list.showAll.shown
        }

    @Composable
    private fun Agents() {
        val list = shared.pages.fleet.value ?: return
        val narrowed = list.showAll.shown
        val any = anyAgents
        BackHandler(enabled = drawn.searching && !narrowed) { drawn.search(false) }
        AmuxTopBar(
            title = stringResource(R.string.home_title),
            large = true,
            subtitle = when {
                !any -> null
                list.needYou == 0u -> stringResource(R.string.home_subtitle_nothing)
                else -> stringResource(R.string.home_subtitle_needs_you, list.needYou.toInt())
            },
            subtitleModifier = Modifier.testTag(TestTags.HOME_SUBTITLE),
            scrolled = drawn.scrolled,
        ) {
            if (any && !drawn.searching && !narrowed) {
                IconButton(onClick = { drawn.search(true) }, modifier = Modifier.testTag(TestTags.HOME_SEARCH_TOGGLE)) {
                    Icon(
                        icon = AmuxIcon.Search,
                        contentDescription = stringResource(R.string.home_search_button),
                        tint = AmuxTheme.colors.inkMuted,
                    )
                }
            }
            AmuxAccountAvatar(
                account = account,
                onClick = (frame.offers.value.accounts as? PhoneOfferView.Ready)?.let { offer -> { with.send(offer.v1) } },
                modifier = Modifier
                    .testTag(TestTags.HOME_ACCOUNTS)
                    .semantics { account?.let { stateDescription = it.name } },
            )
        }
    }

    /** Over the end of the list of agents, wide until it is scrolled. */
    @Composable
    fun NewAgent(modifier: Modifier) {
        val start = frame.offers.value.newAgent as? PhoneOfferView.Ready ?: return
        val first = shared.pages.fleet.value?.nothing as? NoAgents.None
        if (!anyAgents || first?.paired == false) return
        // It would stand on the keyboard, over what is found.
        if (WindowInsets.ime.exclude(WindowInsets.navigationBars).getBottom(androidx.compose.ui.platform.LocalDensity.current) > 0) return
        val label = stringResource(R.string.home_new_agent)
        ExtendedFloatingActionButton(
            onClick = { with.send(start.v1) },
            expanded = !drawn.scrolled,
            containerColor = AmuxTheme.colors.accentFill,
            contentColor = AmuxTheme.colors.onAccent,
            icon = { Icon(icon = AmuxIcon.Plus, contentDescription = null) },
            text = { Text(text = label, style = AmuxTheme.typography.bodyEmphasis) },
            modifier = modifier
                .padding(Space.l)
                .testTag(TestTags.HOME_NEW_AGENT)
                .clearAndSetSemantics {
                    contentDescription = label
                    role = Role.Button
                    onClick {
                        with.send(start.v1)
                        true
                    }
                },
        )
    }

    @Composable
    private fun Devices() {
        val devices = shared.pages.devices.value ?: return
        val open = devices.open?.let { host -> devices.rows.firstOrNull { it.host == host } }
        if (open == null) {
            return AmuxTopBar(
                title = stringResource(R.string.hosts_title),
                large = true,
                subtitle = devicesSubtitle(devices.rows.filter { it.place == DevicePlace.PAIRED }),
                subtitleModifier = Modifier.testTag(TestTags.HOSTS_SUBTITLE),
                scrolled = drawn.scrolled,
            )
        }
        // One not paired is named on its page, with what pairing it means.
        val offered = open.place == DevicePlace.READY || open.place == DevicePlace.IGNORED
        AmuxTopBar(
            title = if (offered) "" else open.name,
            subtitle = if (offered) null else DeviceWords.status(open, System.currentTimeMillis()),
            subtitleModifier = Modifier.testTag(HostPageTags.REACH),
            scrolled = drawn.scrolled,
            onNavigate = { with.press(devices.addDevice) },
            navigationModifier = Modifier.testTag(HostPageTags.BACK),
        )
    }

    @Composable
    private fun Review(id: ChatId, openMap: () -> Unit) {
        val review = shared.chats[id]?.review?.value
        val page = review?.page.takeIf { review?.round == null }
        ReviewTopBar(
            header = page?.header,
            scrolled = drawn.scrolled,
            onBack = { back?.invoke() },
            onMap = openMap,
            onRefresh = { page?.refresh?.let(with.press) },
            onDiscard = { review?.discard?.let(with.press) },
            onStartOver = { page?.startOver?.let(with.press) },
        )
    }

    /** The review's files and what is in them, in its place; false where there is none. */
    @Composable
    fun reviewMap(chat: ChatMirror, close: () -> Unit): Boolean {
        val page = chat.review.value?.page ?: return false
        val header = page.header ?: return false
        BackHandler(onBack = close)
        val act = { it: ReviewAct -> with.act(Act.Review(chat.id, it)) }
        val search = rememberHeldWords(page.search)
        ReviewMapScreen(
            header = header,
            heads = chat.reviewRows.mapNotNull { (it.of as? ReviewRowOf.File)?.v1 },
            reading = page.here?.path,
            find = { words ->
                search.typed(words)?.let { act(ReviewAct.Search(it)) }
                snapshotFlow { chat.review.value?.page }.first { it == null || it.search.words.text == words }?.found
            },
            onGoTo = { path, key ->
                act(ReviewAct.GoTo(path, key))
                close()
            },
            onClose = close,
        )
        return true
    }

    @Composable
    private fun Files(of: FilesOf, tool: Tool, device: String) {
        val files = shared.files[of]
        when (tool) {
            is Tool.File -> {
                val file = files?.open?.value?.firstOrNull { it.id == tool.v1 }
                AmuxTopBar(
                    title = file?.name.orEmpty(),
                    scrolled = drawn.scrolled,
                    onNavigate = back,
                    navigationModifier = Modifier.testTag(TestTags.NAV_BACK),
                    subtitleContent = {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s),
                        ) {
                            file?.changed?.let {
                                DiffDeltaCounts(it.added.toInt(), it.removed.toInt(), style = AmuxTheme.typography.caption)
                            }
                            Text(
                                text = device,
                                style = AmuxTheme.typography.caption,
                                color = AmuxTheme.colors.inkMuted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    },
                ) {
                    if (file == null) return@AmuxTopBar
                    file.showChange.act?.let {
                        IconButton(onClick = { with.act(it) }, modifier = Modifier.testTag(FileTags.REVIEW)) {
                            Icon(AmuxIcon.Review, contentDescription = FilesWords.SHOW_IN_REVIEW, tint = AmuxTheme.colors.ink)
                        }
                    }
                    More(
                        Choice(stringResource(R.string.file_share), AmuxIcon.Share, FileTags.SHARE, file.share),
                        Choice(FilesWords.REFRESH, AmuxIcon.RefreshCw, FileTags.REFRESH, file.again),
                        Choice(FilesWords.FIND, AmuxIcon.Search, FileTags.FIND, file.find),
                    )
                }
            }
            else -> {
                val at = Listing.Folder((tool as? Tool.Folder)?.v1.orEmpty())
                val folder = files?.folders?.value?.firstOrNull { it.at == at }
                AmuxTopBar(
                    title = folder?.name?.takeIf { it.isNotEmpty() }?.let(FilesWords::folder) ?: FilesWords.FILES,
                    subtitle = device,
                    scrolled = drawn.scrolled,
                    onNavigate = back,
                    navigationModifier = Modifier.testTag(TestTags.NAV_BACK),
                ) {
                    val refresh = files?.refresh?.value?.press ?: return@AmuxTopBar
                    More(
                        Choice(FilesWords.NEW_AGENT_HERE, AmuxIcon.Plus, FilesTags.NEW_AGENT, folder?.newAgent),
                        Choice(FilesWords.REFRESH, AmuxIcon.RefreshCw, FilesTags.REFRESH, refresh),
                    )
                }
            }
        }
    }

    private class Choice(val name: String, val icon: AmuxIcon, val tag: String, val does: Offer?)

    /** What else can be done, behind three dots; nothing where none of it can. */
    @Composable
    private fun More(vararg choices: Choice) {
        val there = choices.filter { it.does is OfferView.Ready }
        if (there.isEmpty()) return
        var open by remember { mutableStateOf(false) }
        Box {
            IconButton(onClick = { open = true }, modifier = Modifier.testTag(FilesTags.MORE)) {
                Icon(AmuxIcon.EllipsisVertical, contentDescription = stringResource(R.string.action_more), tint = AmuxTheme.colors.ink)
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = AmuxTheme.colors.raised) {
                for (choice in there) {
                    FilesMenuItem(choice.name, choice.icon, choice.tag) {
                        open = false
                        choice.does?.let(with.press)
                    }
                }
            }
        }
    }
}
