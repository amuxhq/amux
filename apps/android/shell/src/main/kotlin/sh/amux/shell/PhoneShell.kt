package sh.amux.shell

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
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.res.stringResource
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.Offer
import sh.amux.appcore.ReportView
import sh.amux.appcore.SignInEnd
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhoneOfferView
import sh.amux.appphone.PhonePlace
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
import sh.amux.features.AgentQuestionDialog
import sh.amux.features.NoticeDialog
import sh.amux.features.NotMadeBanner
import sh.amux.features.coreNotice
import sh.amux.features.goneNotice
import sh.amux.features.ComposerPlatform
import sh.amux.bridge.DrawnSheet
import sh.amux.features.DrawnPages
import sh.amux.features.DrawnScreen
import sh.amux.features.DrawnSheets
import sh.amux.features.DrawnWith
import sh.amux.features.SignInResultAction
import sh.amux.features.SignInResultDialog
import sh.amux.features.SignInResultUi
import sh.amux.features.TestTags
import sh.amux.features.act
import sh.amux.features.notTaken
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
    /** Begins a report of a problem, of the screen as it is. */
    report: () -> Unit,
    /** The pages, which the core's own toolkit draws. */
    drawn: DrawnPages,
    /** The sheet there is to be over them. */
    sheet: DrawnSheet?,
    modifier: Modifier = Modifier,
    webs: PageWebs = rememberPageWebs(),
    composer: ComposerPlatform = ComposerPlatform(),
    /** A picture the platform holds, by the source the core knows it as. */
    picture: (ULong) -> ByteArray? = { null },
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
        DrawnWith(mirror, send, blob, composer, web, report)
    }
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
    val leaves = stack.lastOrNull()?.let { back.intent == PhoneIntent.Leave(it.id) } == true
    val under = if (leaves) at(frame.tab.value, stack.dropLast(1)) else null
    BackPulls(moves, enabled = back !is PhoneOfferView.Hidden, under) { go(back) }

    val reportOpen = pages.report.value is ReportView.Open
    AmuxGround(
        modifier = modifier
            .then(if (reportOpen) Modifier.clearAndSetSemantics {} else Modifier),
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
                    // The list of agents has a row for it.
                    val listed = frame.stack.value.isEmpty() && frame.tab.value == PhoneTab.AGENTS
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
        PhonePages(at(frame.tab.value, stack), frame.tab.value, stack, drawn, with, moves, stands)
    }

    DrawnSheets(drawn, sheet, with, picture)

    pages.agents.value?.let { agents ->
        agents.question?.let { AgentQuestionDialog(it, agents.profile, press, act) }
    }

    val account = pages.account.value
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
 * The page on top of the tab's stack, or the tab's foot, and while one comes
 * or goes the other. Each is as it was left while it is on the stack, by the
 * id the core gave it, and is forgotten once it is off it and out of sight.
 */
@Composable
private fun PhonePages(
    now: At,
    tab: PhoneTab,
    stack: List<StackPage>,
    drawn: DrawnPages,
    with: DrawnWith,
    moves: PageMoves,
    /** Puts a page over the tabs' bar, where it is what a stack stands on. */
    stands: @Composable (foot: Boolean, live: Boolean, page: @Composable () -> Unit) -> Unit,
) {
    val kept = remember { mutableMapOf<PhoneTab, Set<ULong>>() }
    // Left, and not yet out of sight.
    val going = remember { mutableSetOf<String>() }
    moves.goes(now)
    val shown = moves.shown
    SideEffect {
        val there = stack.mapTo(mutableSetOf()) { it.id }
        kept[tab]?.minus(there)?.mapTo(going) { it.toString() }
        kept[tab] = there
        val gone = going.filter { name -> shown.none { it.name == name } }
        going -= gone.toSet()
        gone.forEach(drawn::forget)
    }
    MovingPages(moves) { at, live ->
        stands(at.id == null, live) { DrawnScreen(drawn, at.name, at.place, with, live) }
    }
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
