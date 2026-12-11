package sh.amux.features

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.appvalues.TerminalLine
import sh.amux.design.AmuxFonts
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uiview.TerminalCard
import sh.amux.uiview.TerminalSpan

/**
 * A terminal's output sent into the chat: the command and how it went, over
 * its last rows as the terminal drew them. A tap goes to the whole of it:
 * the rest opens in the card when it came with the message, as a long paste
 * does, and as a file when it did not.
 */
@Composable
internal fun TerminalCardView(
    card: TerminalCard,
    expanded: Boolean,
    onOpen: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val metrics = AmuxTheme.metrics
    val open = stringResource(R.string.terminal_card_open)
    Surface(
        shape = RoundedCornerShape(metrics.controlRadius),
        // The terminal's own ground, which its colours are picked to read on.
        color = colors.ground,
        border = BorderStroke(metrics.hairline, colors.hairline),
        modifier = modifier.testTag(ChatRowTags.TERMINAL_CARD),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = ThumbTarget.MinSize)
                .then(
                    if (onOpen != null) {
                        Modifier.clickable(role = Role.Button, onClickLabel = open, onClick = onOpen)
                    } else {
                        Modifier
                    },
                )
                .padding(horizontal = Space.m, vertical = Space.s),
            verticalArrangement = Arrangement.spacedBy(Space.xs),
        ) {
            Text(
                text = if (card.command.isEmpty()) {
                    card.name
                } else {
                    stringResource(R.string.terminal_card_command, card.command)
                },
                style = typography.monoSmall.copy(fontFeatureSettings = AmuxFonts.MonoFeatures),
                color = colors.ink,
                maxLines = if (expanded) Int.MAX_VALUE else 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (card.command.isNotEmpty()) {
                Text(
                    text = terminalEnded(card.exitCode, card.durationMs),
                    style = typography.caption,
                    color = if ((card.exitCode ?: 0) != 0) colors.removed else colors.inkMuted,
                )
            }
            val text = card.text
            if (expanded && text != null) {
                Text(
                    text = text.trimEnd('\n'),
                    style = typography.monoSmall.copy(fontFeatureSettings = AmuxFonts.MonoFeatures),
                    color = colors.inkMuted,
                )
            } else if (card.tail.isNotEmpty()) {
                TerminalRows(rows = card.tail)
            }
        }
    }
}

/** Rows in the terminal's colours, each on one line however long, as a terminal shows them. */
@Composable
private fun TerminalRows(rows: List<List<TerminalSpan>>) {
    val painter = rememberTerminalPainter(scale = CARD_SCALE)
    val lines = remember(rows) {
        rows.map { TerminalLine(spans = it, wrapped = false, mark = null, links = emptyList()) }
    }
    val spoken = remember(rows) {
        rows.joinToString("\n") { row -> row.joinToString("") { it.text }.trimEnd() }
    }
    val height = with(LocalDensity.current) { (painter.cellHeight * rows.size).toDp() }
    Canvas(
        modifier = Modifier
            .fillMaxWidth()
            .height(height)
            .clipToBounds()
            .semantics { contentDescription = spoken },
    ) {
        drawIntoCanvas { canvas ->
            lines.forEachIndexed { index, line ->
                painter.line(
                    canvas = canvas.nativeCanvas,
                    line = line,
                    x = 0f,
                    y = index * painter.cellHeight,
                    selected = null,
                    cursor = null,
                    focused = false,
                )
            }
        }
    }
}

/** Under the terminal's own size, for a line to show more of itself in a message's width. */
private const val CARD_SCALE = 0.88f
