package sh.amux.features

import android.view.WindowManager
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.window.PopupProperties
import kotlin.math.roundToInt
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.drawn.PageMenu

/**
 * A menu over a page. The keyboard stays with what types: one that took it
 * would move the page behind it, and again as it closed.
 */
@Composable
internal fun PlaceMenu(open: Boolean, close: () -> Unit, content: @Composable ColumnScope.() -> Unit) = DropdownMenu(
    expanded = open,
    onDismissRequest = close,
    properties = PopupProperties(flags = WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM),
    containerColor = AmuxTheme.colors.raised,
    content = content,
)

/** The menu a [page] so wide asked for, beside what it is of. A menu within it takes its place. */
@Composable
internal fun DrawnMenu(menu: PageMenu, page: Int, chosen: (Int) -> Unit, close: () -> Unit) {
    var shown by remember(menu) { mutableStateOf(menu) }
    val of = menu.of
    // What a finger holds stays marked, and the menu opens by the finger.
    menu.finger?.let {
        Box(
            Modifier
                .offset { IntOffset(of.left.roundToInt(), of.top.roundToInt()) }
                .size(with(LocalDensity.current) { DpSize(of.width().toDp(), of.height().toDp()) })
                .background(AmuxTheme.colors.ink.copy(alpha = 0.06f), RoundedCornerShape(menu.round)),
        )
    }
    // A row across the page has what is chosen at its end.
    val left = menu.finger ?: if (of.width() > page / 2) of.right else of.left
    Box(
        Modifier
            .offset { IntOffset(left.roundToInt(), of.top.roundToInt()) }
            .layout { measurable, _ ->
                val size = Constraints.fixed((of.right - left).roundToInt(), of.height().roundToInt())
                val placed = measurable.measure(size)
                layout(placed.width, placed.height) { placed.place(0, 0) }
            },
    ) {
        PlaceMenu(open = true, close) {
            for (entry in shown.entries) {
                when (entry) {
                    PageMenu.Line -> HorizontalDivider(color = AmuxTheme.colors.hairline)
                    is PageMenu.Title -> Text(
                        text = entry.said,
                        style = AmuxTheme.typography.caption,
                        color = AmuxTheme.colors.inkMuted,
                        modifier = Modifier.padding(horizontal = Space.m, vertical = Space.s),
                    )
                    is PageMenu.Item -> Item(entry) {
                        // What was chosen is told first.
                        chosen(entry.number)
                        close()
                    }
                    is PageMenu.Under -> DropdownMenuItem(
                        text = { Text(entry.name) },
                        trailingIcon = { Sign(AmuxIcon.ChevronRight) },
                        onClick = { shown = entry.menu },
                    )
                }
            }
        }
    }
}

@Composable
private fun Item(item: PageMenu.Item, choose: () -> Unit) {
    val colors = AmuxTheme.colors
    val ink = when {
        item.off -> colors.inkFaint
        item.warns -> colors.removed
        else -> colors.ink
    }
    DropdownMenuItem(
        text = {
            Column {
                Text(text = item.name, color = ink)
                item.under?.let {
                    Text(text = it, style = AmuxTheme.typography.caption, color = if (item.off) ink else colors.inkMuted)
                }
            }
        },
        trailingIcon = if (item.ticked) ({ Sign(AmuxIcon.Check) }) else null,
        enabled = !item.off,
        onClick = choose,
        modifier = if (item.ticked) Modifier.semantics { selected = true } else Modifier,
    )
}

@Composable
private fun Sign(icon: AmuxIcon) =
    Icon(icon = icon, contentDescription = null, tint = AmuxTheme.colors.inkMuted, modifier = Modifier.size(IconSize.Control))
