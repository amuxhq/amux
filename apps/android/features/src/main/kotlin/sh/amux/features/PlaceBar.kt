package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.bridge.BarAct
import sh.amux.bridge.BarButton
import sh.amux.bridge.BarChanged
import sh.amux.bridge.BarChoice
import sh.amux.bridge.BarShows
import sh.amux.bridge.DrawnBar
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.design.thumbTarget

/**
 * The bar over a page the core's toolkit draws. [back] goes where the core
 * says it does; without one, what the core has before the title stands there.
 */
@Composable
internal fun PlaceBar(bar: DrawnBar, scrolled: Boolean, back: (() -> Unit)?) = AmuxTopBar(
    title = bar.title,
    large = bar.large,
    scrolled = scrolled,
    onNavigate = back ?: bar.start.firstOrNull()?.act?.let { { it.act() } },
    navigationIcon = if (back == null) bar.start.firstOrNull().icon() ?: AmuxIcon.ArrowLeft else AmuxIcon.ArrowLeft,
    navigationLabel = if (back == null) bar.start.firstOrNull()?.name else null,
    navigationModifier = Modifier.testTag(TestTags.NAV_BACK),
    onTitle = bar.opens?.let { { it.act() } },
    subtitle = bar.under,
    subtitleContent = bar.changed?.let { changed ->
        {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Counts(changed)
                bar.under?.let {
                    Text(text = it, color = AmuxTheme.colors.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    },
) {
    for (button in bar.end) Pressed(button)
}

@Composable
private fun Counts(of: BarChanged) =
    DiffDeltaCounts(of.added.toInt(), of.removed.toInt(), style = AmuxTheme.typography.caption)

@Composable
private fun Pressed(button: BarButton) {
    var open by remember { mutableStateOf(false) }
    val press = { if (button.choices.isEmpty()) button.act?.act() ?: Unit else open = true }
    Box {
        when (val shows = button.shows) {
            // Nobody's account.
            BarShows.Icon("user") -> AmuxAccountAvatar(account = null, onClick = press)
            is BarShows.Icon -> IconButton(onClick = press, enabled = button.act != null || button.choices.isNotEmpty()) {
                Icon(icon = named(shows.name), contentDescription = button.name, tint = AmuxTheme.colors.ink)
            }
            is BarShows.Account -> {
                val email = shows.name.takeIf { '@' in it }.orEmpty()
                val name = if (email.isEmpty()) shows.name else ""
                AmuxAccountAvatar(
                    account = AccountUi(id = "", name, email, line = "", shows.signedIn, selected = true),
                    onClick = press,
                    modifier = Modifier.semantics { stateDescription = shows.name },
                )
            }
            is BarShows.Changed -> Box(
                Modifier
                    .thumbTarget()
                    .clip(AmuxShapes.Pill)
                    .background(AmuxTheme.colors.sunken)
                    .border(AmuxTheme.metrics.hairline, AmuxTheme.colors.hairline, AmuxShapes.Pill)
                    .clickable(role = Role.Button, onClick = press)
                    .semantics { contentDescription = button.name }
                    .padding(horizontal = Space.m, vertical = Space.xs + Space.xxs),
                contentAlignment = Alignment.Center,
            ) {
                CappedFontScale {
                    DiffDeltaCounts(shows.of.added.toInt(), shows.of.removed.toInt(), Modifier.clearAndSetSemantics {})
                }
            }
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = AmuxTheme.colors.raised) {
            button.choices.forEachIndexed { at, part ->
                if (at > 0) HorizontalDivider(color = AmuxTheme.colors.hairline)
                for (choice in part) {
                    Chosen(choice) {
                        open = false
                        it.act()
                    }
                }
            }
        }
    }
}

@Composable
private fun Chosen(choice: BarChoice, choose: (BarAct) -> Unit) {
    val colors = AmuxTheme.colors
    val ink = when {
        choice.act == null -> colors.inkFaint
        choice.warns -> colors.removed
        else -> colors.ink
    }
    DropdownMenuItem(
        text = {
            Column {
                Text(text = choice.name, color = ink)
                choice.more?.let { Text(text = it, style = AmuxTheme.typography.caption, color = colors.inkMuted) }
            }
        },
        leadingIcon = (choice.shows as? BarShows.Icon)?.let { { Icon(icon = named(it.name), contentDescription = null, tint = ink) } },
        enabled = choice.act != null,
        onClick = { choice.act?.let(choose) },
        modifier = if (choice.ticked) Modifier.semantics { selected = true } else Modifier,
    )
}

private fun BarButton?.icon() = (this?.shows as? BarShows.Icon)?.let { named(it.name) }

private val icons = AmuxIcon.entries.associateBy { it.id }

private fun named(name: String): AmuxIcon = when (name) {
    // What else there is stands upright on Android.
    "ellipsis" -> AmuxIcon.EllipsisVertical
    else -> icons.getValue(name)
}
