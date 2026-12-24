package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExtendedFloatingActionButton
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import kotlinx.coroutines.flow.first
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.ReviewAct
import sh.amux.appcore.ReviewQuestion
import sh.amux.appcore.ReviewRowOf
import sh.amux.appcore.Tool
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

/**
 * A place whose page the core's toolkit draws, under this app's bar, which
 * says and does what the core has for it. Whether the place is drawn there:
 * this app shows a page of its own where not.
 */
@Composable
fun DrawnScreen(pages: DrawnPages, name: String, place: PhonePlace, with: DrawnWith, modifier: Modifier = Modifier): Boolean {
    val drawn = pages.of(name, place) ?: return false
    val bar = drawn.bar
    var map by remember(drawn) { mutableStateOf(false) }
    val chat = ((place as? PhonePlace.Page)?.v1).chat()?.let(with.mirror.shared.chats::get)
    if (map && chat != null && ReviewMap(chat, with) { map = false }) return true
    BackHandler(enabled = bar?.leaves != null) { bar?.leaves?.act() }
    AmuxGround(modifier = modifier) {
        Column(Modifier.fillMaxSize()) {
            Box {
                // A tab's own page has nowhere to go back to.
                val back = with.mirror.frame.back.value as? PhoneOfferView.Ready
                val goBack = back?.takeIf { bar?.large != true }?.let { offer -> { with.send(offer.v1) } }
                bar?.let { PlaceBar(it, drawn.scrolled, goBack) }
                chat?.card?.value?.let { Dimmed(it.open) { with.press(it.turn) } }
            }
            DrawnPlace(drawn, with, Modifier.weight(1f), reviewMap = { map = true })
        }
        // It is said under the title how the agents are once there are any.
        if (place == PhonePlace.Tab(Tab.AGENTS) && bar?.under != null) {
            NewAgent(with, wide = !drawn.scrolled, Modifier.align(Alignment.BottomEnd))
        }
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

/** The review's files and what is in them, in its place; false where there is none. */
@Composable
private fun ReviewMap(chat: ChatMirror, with: DrawnWith, close: () -> Unit): Boolean {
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
