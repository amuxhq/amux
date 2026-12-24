package sh.amux.shell

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.unit.dp
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.res.stringResource
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.FilesOf
import sh.amux.appcore.Offer
import sh.amux.appcore.ProfileLine
import sh.amux.appcore.ReportView
import sh.amux.appcore.SignInEnd
import sh.amux.appcore.Standing
import sh.amux.appcore.Tool
import sh.amux.bridge.ReadFileInterface
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhoneOfferView
import sh.amux.appphone.PhonePage
import sh.amux.appphone.PhonePlace
import sh.amux.appphone.SheetKind
import sh.amux.appphone.StackPage
import sh.amux.core.mirror.PhoneMirror
import sh.amux.features.AmuxAttentionDot
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.wire.ByteKey
import sh.amux.features.AccountUi
import sh.amux.features.AgentDialogTags
import sh.amux.features.AgentList
import sh.amux.features.AgentQuestionDialog
import sh.amux.features.CoreFirstRun
import sh.amux.features.CorePro
import sh.amux.features.CoreSignInOfferSheet
import sh.amux.features.CoreReport
import sh.amux.features.NoticeDialog
import sh.amux.features.NotMadeBanner
import sh.amux.features.coreNotice
import sh.amux.features.goneNotice
import sh.amux.features.AmuxSheet
import sh.amux.features.ChatPage
import sh.amux.features.ComposerPlatform
import sh.amux.bridge.DrawnSheet
import sh.amux.features.DrawnPages
import sh.amux.features.DrawnScreen
import sh.amux.features.DrawnSheets
import sh.amux.features.DrawnWith
import sh.amux.features.DevicesPage
import sh.amux.features.NewAgentPage
import sh.amux.features.SettingsAction
import sh.amux.features.SettledPage
import sh.amux.features.SignInResultAction
import sh.amux.features.SignInResultDialog
import sh.amux.features.SignInResultUi
import sh.amux.features.TestTags
import sh.amux.features.act
import sh.amux.features.notTaken
import sh.amux.words.AccountWords
import sh.amux.appphone.Tab as PhoneTab

/** The web views of the chats' pages, for the life of the shell. */
@Composable
fun rememberPageWebs(): PageWebs {
    val context = LocalContext.current
    return remember(context) { PageWebs(context) }
}

/** What pressing it asks of the core, while it is offered and can be done. */
val PhoneOfferView.intent: PhoneIntent?
    get() = (this as? PhoneOfferView.Ready)?.v1

/**
 * The phone app as its core has it: the tab on show and its stack of pages,
 * a sheet over them, and what the core asks wherever the person is. Every
 * gesture goes to [send]; nothing here decides where the person is.
 */
@Composable
fun PhoneShell(
    mirror: PhoneMirror,
    send: (PhoneIntent) -> Unit,
    blob: (ByteKey) -> ByteArray?,
    file: (ByteKey) -> ReadFileInterface?,
    modifier: Modifier = Modifier,
    local: PhoneLocal = PhoneLocal(),
    onLocal: (SettingsAction) -> Unit = {},
    webs: PageWebs = rememberPageWebs(),
    composer: ComposerPlatform = ComposerPlatform(),
    /** A picture the platform holds, by the source the core knows it as. */
    picture: (ULong) -> ByteArray? = { null },
    /** The pages drawn by the core's own toolkit; none where they are all this app's. */
    drawn: DrawnPages? = null,
    /** The sheet there is to be with one of those in it. */
    sheet: DrawnSheet? = null,
) {
    val frame = mirror.frame
    val pages = mirror.shared.pages
    val go = remember(send) { { offer: PhoneOfferView -> offer.intent?.let(send) ?: Unit } }
    val press = remember(send) { { offer: Offer -> offer.act?.let { send(PhoneIntent.Act(it)) } ?: Unit } }
    val act = remember(send) { { act: Act -> send(PhoneIntent.Act(act)) } }
    val with = remember(mirror, send, webs) {
        val web = { chat: ChatId, page: ULong ->
            val pages = mirror.shared.chats[chat]?.previews?.value?.pages.orEmpty()
            pages.firstOrNull { it.id == page }?.let { HostedWeb(webs.of(chat, it), it) }
        }
        DrawnWith(mirror, send, blob, composer, web) { onLocal(SettingsAction.ReportProblem) }
    }
    // Whether the toolkit draws what is on top now.
    var drawnOnTop by remember { mutableStateOf(false) }
    SideEffect { webs.act = act }
    // A page's web view goes once the core no longer lists the page.
    SideEffect {
        val listed = mirror.shared.chats.flatMap { (id, chat) -> chat.previews.value?.pages.orEmpty().map { id to it.id } }
        webs.keep(listed.toSet())
    }

    // Every Back the system hands the app presses the core's: it puts away
    // the sheet, leaves the page on top, or steps back at a tab's foot.
    // Disabled takes the gesture and does nothing; hidden leaves the app.
    val back = frame.back.value
    val stack = frame.stack.value
    val moves = remember { PageMoves(at(frame.tab.value, stack)) }
    if (drawn == null) {
        BackHandler(enabled = back !is PhoneOfferView.Hidden) { go(back) }
    } else {
        val leaves = stack.lastOrNull()?.let { back.intent == PhoneIntent.Leave(it.id) } == true
        val under = if (leaves) at(frame.tab.value, stack.dropLast(1)).takeIf { drawn.draws(it.name, it.place) } else null
        BackPulls(moves, enabled = back !is PhoneOfferView.Hidden, under) { go(back) }
    }

    val reportOpen = pages.report.value is ReportView.Open
    AmuxGround(
        modifier = modifier
            .then(if (reportOpen) Modifier.clearAndSetSemantics {} else Modifier)
            .testTag(TestTags.SHELL),
    ) {
        // The bar of the tabs is part of what a stack stands on, and goes
        // under a page that comes over it.
        val stands: @Composable (foot: Boolean, live: Boolean, page: @Composable () -> Unit) -> Unit = { foot, live, page ->
            Scaffold(
                containerColor = Color.Transparent,
                contentColor = AmuxTheme.colors.ink,
                contentWindowInsets = WindowInsets(0, 0, 0, 0),
                bottomBar = { if (foot) PhoneTabBar(mirror = mirror, go = go) },
            ) { innerPadding ->
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                        .consumeWindowInsets(innerPadding),
                ) {
                    page()
                    // The list the toolkit draws has a row for it.
                    val listed = drawnOnTop && frame.stack.value.isEmpty() && frame.tab.value == PhoneTab.AGENTS
                    frame.notMade.value?.takeUnless { listed || !live }?.let { notMade ->
                        val open = frame.offers.value.newAgent
                        NotMadeBanner(
                            notMade = notMade,
                            open = open.intent?.let { { go(open) } },
                            modifier = Modifier.align(Alignment.BottomCenter).padding(Space.m),
                        )
                    }
                }
            }
        }
        PhonePages(mirror, send, go, press, act, blob, file, local, onLocal, webs, composer, drawn, with, moves, stands) { drawnOnTop = it }
    }

    if (drawn != null) DrawnSheets(drawn, sheet, with, picture)
    frame.sheet.value?.takeIf { drawn == null }?.let { sheet ->
        AmuxSheet(onDismissRequest = { go(sheet.putAway) }) {
            when (sheet.kind) {
                SheetKind.NEW_AGENT -> pages.newAgent.value?.let { page ->
                    NewAgentPage(page = page, press = press, act = act, back = { go(sheet.putAway) }, blob = blob, platform = composer)
                }
                SheetKind.SETTINGS -> Settings(mirror, local, press, back = { go(sheet.putAway) }, onLocal)
                SheetKind.ACCOUNTS -> pages.accounts.value?.let { accounts ->
                    val offers = frame.offers.value
                    CoreAccountsSheet(
                        accounts = accounts,
                        press = press,
                        usage = { send(PhoneIntent.Open(PhonePage.Usage)) },
                        settings = offers.settings.intent?.let { { go(offers.settings) } },
                    )
                }
            }
        }
    }

    pages.accounts.value?.question?.takeIf { drawn == null }?.let { LeavingQuestionDialog(it, press, act) }

    pages.agents.value?.let { agents ->
        agents.question?.let { question ->
            val tags = when (frame.stack.value.lastOrNull()?.page) {
                is PhonePage.Chat, is PhonePage.Message -> AgentDialogTags.Chat
                else -> AgentDialogTags.Home
            }
            AgentQuestionDialog(question, agents.profile, press, act, tags = tags)
        }
    }

    // The core holds the account offer back while the person is busy with
    // something else, and says when it may come up.
    val account = pages.account.value
    account?.offer?.takeIf { frame.offer.value && drawn == null }?.let { offer -> CoreSignInOfferSheet(offer, press) }

    val gone = frame.gone.value?.let { gone -> goneNotice(gone.name, gone.why) { go(gone.putAway) } }
    val signInEnd = account?.end
    if (gone == null && pages.crashes.value == null && signInEnd != null) {
        val result = when (signInEnd) {
            is SignInEnd.Failed -> SignInResultUi.Failed(reason = notTaken(signInEnd.why))
            is SignInEnd.SomebodyElse -> SignInResultUi.Mismatched(
                expectedEmail = signInEnd.wanted,
                signedInEmail = signInEnd.came,
            )
        }
        SignInResultDialog(
            result = result,
            onAction = { action ->
                when (signInEnd) {
                    is SignInEnd.Failed -> when (action) {
                        SignInResultAction.TryAgain -> press(signInEnd.tryAgain)
                        SignInResultAction.Dismiss, SignInResultAction.KeepSignedInAccount -> press(signInEnd.putAway)
                    }
                    is SignInEnd.SomebodyElse -> when (action) {
                        SignInResultAction.KeepSignedInAccount -> press(signInEnd.keep)
                        SignInResultAction.TryAgain, SignInResultAction.Dismiss -> press(signInEnd.letGo)
                    }
                }
            },
        )
    } else {
        (gone ?: coreNotice(pages.crashes.value, account, pages.agents.value?.trouble, press))?.let { NoticeDialog(it) }
    }

    // A report is written over everything else, on the screen it froze.
    val clipboard = LocalClipboardManager.current
    // The toolkit's pages draw it themselves, and the offer of it.
    val reported = drawn != null && (drawnOnTop || sheet != null)
    pages.report.value?.takeUnless { reported }?.let { report ->
        CoreReport(report, picture, press, act, copy = { clipboard.setText(AnnotatedString(it)) })
    }
}

/** Where the person is, with this much of the tab's stack. */
private fun at(tab: PhoneTab, stack: List<StackPage>): At {
    val top = stack.lastOrNull()
    return when (top) {
        null -> At("foot-$tab", PhonePlace.Tab(tab), 0, null)
        else -> At(top.id.toString(), PhonePlace.Page(top.page), stack.size, top.id)
    }
}

/**
 * The page on top of the tab's stack, or the tab's foot. Each keeps what it
 * holds of its own (where it is scrolled, a search opened) while it is on the
 * stack, by the id the core gave it, and forgets it once it leaves.
 */
@Composable
private fun PhonePages(
    mirror: PhoneMirror,
    send: (PhoneIntent) -> Unit,
    go: (PhoneOfferView) -> Unit,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    blob: (ByteKey) -> ByteArray?,
    file: (ByteKey) -> ReadFileInterface?,
    local: PhoneLocal,
    onLocal: (SettingsAction) -> Unit,
    webs: PageWebs,
    composer: ComposerPlatform,
    drawn: DrawnPages?,
    with: DrawnWith,
    moves: PageMoves,
    /** Puts a page over the tabs' bar, where it is what a stack stands on. */
    stands: @Composable (foot: Boolean, live: Boolean, page: @Composable () -> Unit) -> Unit,
    /** Whether the toolkit draws what is on top. */
    onTop: (Boolean) -> Unit,
) {
    val frame = mirror.frame
    val goBack = { go(frame.back.value) }
    val tab = frame.tab.value
    val stack = frame.stack.value
    val top: StackPage? = stack.lastOrNull()
    val holder = rememberSaveableStateHolder()
    val kept = remember { mutableMapOf<PhoneTab, Set<ULong>>() }
    // Left, and not yet out of sight.
    val going = remember { mutableSetOf<String>() }
    val now = at(tab, stack)
    if (drawn != null) moves.goes(now, moves = drawn.draws(now.name, now.place) && drawn.draws(moves.on.name, moves.on.place))
    val shown = moves.shown
    SideEffect {
        val there = stack.mapTo(mutableSetOf()) { it.id }
        kept[tab]?.minus(there)?.forEach {
            holder.removeState(it.toString())
            going += it.toString()
        }
        kept[tab] = there
        val gone = going.filter { name -> shown.none { it.name == name } }
        going -= gone.toSet()
        if (drawn != null) gone.forEach(drawn::forget)
    }
    if (drawn != null) {
        val draws = drawn.draws(now.name, now.place)
        SideEffect { onTop(draws) }
        if (draws) {
            MovingPages(moves) { at, live ->
                stands(at.id == null, live) { DrawnScreen(drawn, at.name, at.place, with, live) }
            }
            return
        }
    }
    val page: @Composable () -> Unit = { holder.SaveableStateProvider(now.name) {
        when (val page = top?.page) {
            null -> when (tab) {
                PhoneTab.AGENTS -> AgentsFoot(mirror = mirror, send = send, go = go, press = press, act = act)
                PhoneTab.DEVICES -> DevicesFoot(mirror = mirror, send = send, press = press)
            }
            // The chat over one of its files or its review is drawn as the
            // chat is; the core puts the keys in its field.
            is PhonePage.Chat -> ChatOnTop(mirror, page.v1, send, go, press, act, blob, composer)
            is PhonePage.Message -> ChatOnTop(mirror, page.v1, send, go, press, act, blob, composer)
            is PhonePage.Tool -> when (page.v2) {
                Tool.Review -> mirror.shared.chats[page.v1]?.let { chat ->
                    CoreReview(chat = chat, id = page.v1, press = press, act = act, back = goBack)
                }
                is Tool.Page -> mirror.shared.chats[page.v1]?.let { chat ->
                    CorePage(chat = chat, id = page.v1, page = (page.v2 as Tool.Page).v1, webs = webs, press = press, back = goBack)
                }
                is Tool.Terminal -> mirror.shared.chats[page.v1]?.let { chat ->
                    CoreTerminal(chat = chat, id = page.v1, view = (page.v2 as Tool.Terminal).v1, press = press, act = act, back = goBack)
                }
                else -> {
                val device = mirror.shared.chats[page.v1]?.agent?.value?.card?.host.orEmpty()
                FilesPage(mirror, FilesOf.Agent(page.v1), page.v2, device, send, goBack, file)
                }
            }
            is PhonePage.DeviceFiles -> {
                val host = (page.v1 as? FilesOf.Device)?.host
                val device = mirror.shared.pages.devices.value?.rows?.firstOrNull { it.host == host }?.name.orEmpty()
                FilesPage(mirror, page.v1, page.v2, device, send, goBack, file)
            }
            PhonePage.Settled -> SettledPage(rows = mirror.shared.agents, press = press, back = goBack)
            PhonePage.NewAgent -> mirror.shared.pages.newAgent.value?.let { page ->
                NewAgentPage(page = page, press = press, act = act, back = goBack, blob = blob, platform = composer)
            }
            PhonePage.Settings -> Settings(mirror, local, press, back = goBack, onLocal)
            PhonePage.Usage -> mirror.shared.pages.usage.value?.let { page ->
                CoreUsage(page, press, goBack)
            }
            PhonePage.UsageAccount -> mirror.shared.pages.usage.value?.let { page ->
                page.open?.let { CoreUsage(page, press, goBack, it) }
            }
            PhonePage.Pro -> mirror.shared.pages.pro.value?.let { pro ->
                CorePro(pro = pro, email = mirror.shared.pages.account.value?.account?.email, press = press, back = goBack)
            }
        }
    } }
    stands(top == null, true, page)
}

@Composable
private fun ChatOnTop(
    mirror: PhoneMirror,
    id: ChatId,
    send: (PhoneIntent) -> Unit,
    go: (PhoneOfferView) -> Unit,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    blob: (ByteKey) -> ByteArray?,
    composer: ComposerPlatform,
) {
    val chat = mirror.shared.chats[id] ?: return
    val back = mirror.frame.back.value
    ChatPage(
        chat = chat,
        back = back.intent?.let { { go(back) } },
        press = press,
        act = act,
        open = { tool -> send(PhoneIntent.Open(PhonePage.Tool(id, tool))) },
        blob = blob,
        platform = composer,
    )
}

@Composable
private fun Settings(
    mirror: PhoneMirror,
    local: PhoneLocal,
    press: (Offer) -> Unit,
    back: () -> Unit,
    onLocal: (SettingsAction) -> Unit,
) {
    val pages = mirror.shared.pages
    CoreSettings(
        accounts = pages.accounts.value,
        account = pages.account.value,
        settings = pages.settings.value,
        export = pages.export.value,
        appearance = pages.appearance.value,
        notifications = pages.notifications.value,
        local = local,
        press = press,
        back = back,
        onLocal = onLocal,
    )
}

/** What of an agent's or a device's files a page shows. */
@Composable
private fun FilesPage(
    mirror: PhoneMirror,
    of: FilesOf,
    tool: Tool,
    device: String,
    send: (PhoneIntent) -> Unit,
    back: () -> Unit,
    file: (ByteKey) -> ReadFileInterface?,
) {
    val files = mirror.shared.files[of]
    when (tool) {
        is Tool.Folder -> CoreFolder(files, of, tool.v1, device, send, back)
        is Tool.File -> CoreFile(files, of, tool.v1, device, send, back, file)
        else -> Unit
    }
}

@Composable
private fun DevicesFoot(mirror: PhoneMirror, send: (PhoneIntent) -> Unit, press: (Offer) -> Unit) {
    val devices = mirror.shared.pages.devices.value ?: return
    val clipboard = LocalClipboardManager.current
    DevicesPage(
        devices = devices,
        network = mirror.shared.pages.network.value,
        nowMs = System.currentTimeMillis(),
        press = press,
        copy = { clipboard.setText(AnnotatedString(it)) },
    )
}

@Composable
private fun AgentsFoot(
    mirror: PhoneMirror,
    send: (PhoneIntent) -> Unit,
    go: (PhoneOfferView) -> Unit,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
) {
    val pages = mirror.shared.pages
    val list = pages.fleet.value ?: return
    val offers = mirror.frame.offers.value
    AgentList(
        list = list,
        rows = mirror.shared.agents,
        press = press,
        act = act,
        newAgent = offers.newAgent.intent?.let { { go(offers.newAgent) } },
        accounts = offers.accounts.intent?.let { { go(offers.accounts) } },
        account = pages.account.value?.account?.takeIf { it.standing != Standing.NO_ACCOUNT }?.let(::accountUi),
        notifications = pages.notifications.value,
        openSettled = { send(PhoneIntent.Open(PhonePage.Settled)) },
        firstRun = { padding ->
            CoreFirstRun(
                devices = pages.devices.value?.rows.orEmpty(),
                network = pages.network.value,
                account = pages.account.value,
                nowMs = System.currentTimeMillis(),
                press = press,
                contentPadding = padding,
            )
        },
    )
}

/** The account in front, as the button that switches accounts draws it. */
internal fun accountUi(line: ProfileLine): AccountUi {
    val signedIn = line.standing != Standing.NO_ACCOUNT && line.standing != Standing.SIGNED_OUT
    return AccountUi(
        id = line.profile.toString(),
        name = line.name.ifEmpty { line.email },
        email = line.email,
        line = AccountWords.line(signedIn = signedIn, computers = line.seen?.devices?.toInt(), email = line.email),
        signedIn = signedIn,
        selected = line.inFront,
    )
}

@Composable
private fun PhoneTabBar(mirror: PhoneMirror, go: (PhoneOfferView) -> Unit) {
    val colors = AmuxTheme.colors
    val needsYou = (mirror.shared.pages.agents.value?.needYou ?: 0u) > 0u
    val newDevices = mirror.shared.pages.devicesAround.value.new
    Column {
        AmuxHairline(color = colors.hairline.copy(alpha = 0.7f))
        NavigationBar(containerColor = colors.raised, contentColor = colors.ink) {
            val itemColors = NavigationBarItemDefaults.colors(
                selectedIconColor = colors.ink,
                selectedTextColor = colors.ink,
                unselectedIconColor = colors.inkMuted,
                unselectedTextColor = colors.inkMuted,
                indicatorColor = colors.sunken,
            )
            for (tab in mirror.frame.tabs.value) {
                val agents = tab.tab == PhoneTab.AGENTS
                NavigationBarItem(
                    selected = tab.on,
                    onClick = { go(tab.select) },
                    icon = {
                        TabIcon(
                            icon = if (agents) AmuxIcon.Home else AmuxIcon.Devices,
                            selected = tab.on,
                            dot = when {
                                agents && needsYou -> stringResource(R.string.shell_tab_needs_you)
                                !agents && newDevices -> stringResource(R.string.shell_tab_new_devices)
                                else -> null
                            },
                        )
                    },
                    label = {
                        Text(
                            text = stringResource(if (agents) R.string.shell_tab_agents else R.string.shell_tab_computers),
                            style = AmuxTheme.typography.caption,
                        )
                    },
                    colors = itemColors,
                    modifier = Modifier.testTag(if (agents) TestTags.TAB_AGENTS else TestTags.TAB_HOSTS),
                )
            }
        }
    }
}

/**
 * A tab's icon, with a dot and nothing to read while something there asks for
 * a look: an agent needs the person, or a device is new. [dot] is what
 * TalkBack says of it.
 */
@Composable
internal fun TabIcon(icon: AmuxIcon, selected: Boolean, dot: String?) {
    Box {
        Icon(icon = icon, solid = selected, contentDescription = dot)
        if (dot != null) {
            AmuxAttentionDot(modifier = Modifier.align(Alignment.TopEnd).offset(x = 6.dp, y = (-2).dp))
        }
    }
}
