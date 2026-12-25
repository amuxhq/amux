package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.union
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.pullToRefresh
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import sh.amux.appcore.Act
import sh.amux.appcore.CardAct
import sh.amux.appcore.CardView
import sh.amux.appcore.ChatId
import sh.amux.appcore.ReviewQuestion
import sh.amux.appcore.Tool
import sh.amux.appphone.PhoneOfferView
import sh.amux.appphone.PhonePage
import sh.amux.appphone.PhonePlace
import sh.amux.appphone.Tab
import sh.amux.bridge.BarPull
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space

/**
 * A place whose page the core's toolkit draws, under this app's bar, which
 * says and does what the core has for it. One that is not [live] is on its
 * way out of sight, and stays as it is.
 */
@Composable
fun DrawnScreen(pages: DrawnPages, name: String, place: PhonePlace, with: DrawnWith, live: Boolean = true, modifier: Modifier = Modifier) {
    val drawn = pages.of(name, place) ?: return
    val bar = drawn.bar
    val chat = ((place as? PhonePlace.Page)?.v1).chat()?.let(with.mirror.shared.chats::get)
    BackHandler(enabled = live && bar?.leaves != null) { bar?.leaves?.act() }
    val overview = chat?.card?.value?.takeIf { ((place as? PhonePlace.Page)?.v1) !is PhonePage.Tool }
    val card = overview?.let { pages.card(name, PhonePlace.Card(chat.id)) }
    val reveal = rememberOverviewReveal()
    var barTall by remember { mutableIntStateOf(0) }
    AmuxGround(modifier = modifier) {
        // TalkBack stays on the card while that is open.
        val under = if (card != null && reveal.open) Modifier.clearAndSetSemantics {} else Modifier
        Column(under.fillMaxSize()) {
            Box(Modifier.onSizeChanged { barTall = it.height }) {
                // A tab's own page has nowhere to go back to. The core's Back
                // is that of the page the person is on.
                val back = with.mirror.frame.back.value as? PhoneOfferView.Ready
                val goBack = when {
                    bar?.large == true -> null
                    live -> back?.let { offer -> { with.send(offer.v1) } }
                    else -> ({})
                }
                bar?.let { PlaceBar(it, drawn.scrolled, goBack) }
            }
            ReadAgain(bar?.pulls, Modifier.weight(1f)) {
                DrawnPlace(drawn, with, Modifier.fillMaxSize(), gives = bar?.pulls != null, live = live)
            }
        }
        if (overview != null && card != null) Overview(chat.id, drawn, card, overview, reveal, with, live, top = barTall)
        // It is said under the title how the agents are once there are any.
        if (place == PhonePlace.Tab(Tab.AGENTS) && bar?.under != null) {
            NewAgent(with, wide = !drawn.scrolled, Modifier.align(Alignment.BottomEnd))
        }
    }
    if (live) Questions(place, with, chat)
}

/**
 * A page that is read again when it is pulled down from its beginning, where
 * it [pulls]. Only a pull shows it, and not a refresh asked for in another way.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ReadAgain(pulls: BarPull?, modifier: Modifier, page: @Composable () -> Unit) {
    val now by rememberUpdatedState(pulls)
    val state = rememberPullToRefreshState()
    var asked by remember { mutableStateOf(false) }
    LaunchedEffect(asked) {
        if (!asked) return@LaunchedEffect
        // The page says a moment later that it is being read, or never where
        // that took no time.
        delay(600)
        snapshotFlow { now?.going }.first { it != true }
        asked = false
    }
    Box(
        modifier.pullToRefresh(asked, state, enabled = pulls != null) {
            asked = true
            now?.act?.act()
        },
    ) {
        page()
        PullToRefreshDefaults.Indicator(state, asked, Modifier.align(Alignment.TopCenter))
    }
}

private fun PhonePage?.chat(): ChatId? = when (this) {
    is PhonePage.Chat -> v1
    is PhonePage.Message -> v1
    is PhonePage.Tool -> v1
    else -> null
}

/**
 * The overview of the chat on [page], in the drawer that brings it in over
 * page and bar. The page knows where the drawer's edge is to stand.
 */
@Composable
private fun Overview(chat: ChatId, page: Drawn, card: Drawn, view: CardView, reveal: OverviewReveal, with: DrawnWith, live: Boolean, top: Int) {
    val density = LocalDensity.current
    val focus = LocalFocusManager.current
    val inHand = reveal.open || reveal.dragging
    LaunchedEffect(inHand) { if (inHand) focus.clearFocus() }
    val covered = WindowInsets.navigationBars.union(WindowInsets.ime)
    val below = covered.getBottom(density)
    with(density) {
        ChatCardLayer(
            card = view,
            reveal = reveal,
            insets = PaddingValues(top = top.toDp(), bottom = below.toDp()),
            // The place is over what stands at the foot already.
            dock = { (page.view.height - page.tabEnds - below).toDp() - Space.s },
            press = with.press,
            goneOn = { with.act(Act.Card(chat, CardAct.GoneOn)) },
        ) { room ->
            AmuxChrome(Modifier.testTag(TestTags.OVERVIEW)) {
                // Nothing of the screen's edges reaches it.
                DrawnPlace(card, with, Modifier.heightIn(max = room).consumeWindowInsets(covered), hugs = true, live = live)
            }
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
        ((place as? PhonePlace.Page)?.v1 as? PhonePage.Tool)?.v2 is Tool.Terminal ->
            chat.terminals.value?.let { TerminalQuestions(it, chat.id, with) }
        else -> ChatQuestions(chat, with.press)
    }
}

/** Over the end of the list of agents, wide until it is scrolled. */
@Composable
private fun NewAgent(with: DrawnWith, wide: Boolean, modifier: Modifier) {
    val start = with.mirror.frame.offers.value.newAgent as? PhoneOfferView.Ready ?: return
    // It would stand on the keyboard, over what is found.
    if (WindowInsets.ime.exclude(WindowInsets.navigationBars).getBottom(LocalDensity.current) > 0) return
    val label = stringResource(R.string.home_new_agent)
    ExtendedFloatingActionButton(
        onClick = { with.send(start.v1) },
        expanded = wide,
        containerColor = AmuxTheme.colors.accentFill,
        contentColor = AmuxTheme.colors.onAccent,
        icon = { Icon(icon = AmuxIcon.Plus, contentDescription = null) },
        text = { Text(text = label, style = AmuxTheme.typography.bodyEmphasis) },
        modifier = modifier
            .padding(Space.l)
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
