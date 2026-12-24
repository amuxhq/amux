package sh.amux.features

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.isSpecified
import androidx.compose.ui.unit.min
import sh.amux.design.AmuxColors
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.uiformat.AttachmentView

/**
 * How a chip set in a line of words is drawn: as tall as the line, so lines
 * with chips keep the spacing of lines without, and as wide as its words,
 * up to a cap past which a name shortens at its end.
 *
 * The composer's field and a sent message both lay chips among words, and
 * both need a chip's width before the words are laid out, to keep room for
 * it in the line; [width] measures it the way [InlineChip] draws it.
 */
@Immutable
internal class ChipMetrics(
    val height: Dp,
    private val measurer: TextMeasurer,
    private val style: TextStyle,
    private val density: Density,
    private val colors: AmuxColors,
) {
    val glyph: Dp = (height * 0.68f).coerceIn(12.dp, 22.dp)
    val cross: Dp = glyph * 0.8f

    fun label(view: AttachmentView): AnnotatedString {
        val (name, detail) = ChatWords.chipParts(view)
        return buildAnnotatedString {
            withStyle(SpanStyle(color = colors.ink)) { append(name) }
            if (detail.isNotEmpty()) {
                withStyle(SpanStyle(color = colors.inkFaint)) { append("  $detail") }
            }
        }
    }

    fun width(view: AttachmentView, removable: Boolean): Dp {
        val words = with(density) { measurer.measure(label(view), style, maxLines = 1, softWrap = false).size.width.toDp() }
        val ends = Pad * 2 + glyph + Gap + if (removable) Gap + cross else 0.dp
        // A pixel's slack, so rounding to the screen's pixels never cuts the
        // words a chip was measured to hold.
        return ends + min(words, MaxLabel) + 1.dp
    }

    companion object {
        val Pad: Dp = 6.dp
        val Gap: Dp = 4.dp
        val MaxLabel: Dp = 180.dp
    }
}

/** Chip metrics for words set in [lineHeight]: each chip as tall as one of their lines. */
@Composable
internal fun rememberChipMetrics(lineHeight: TextUnit): ChipMetrics {
    val density = LocalDensity.current
    val measurer = rememberTextMeasurer()
    val style = AmuxTheme.typography.caption
    val colors = AmuxTheme.colors
    return remember(lineHeight, density, measurer, style, colors) {
        val line = if (lineHeight.isSpecified) with(density) { lineHeight.toDp() } else 22.dp
        ChipMetrics(
            height = (line - 2.dp).coerceAtLeast(18.dp),
            measurer = measurer,
            style = style,
            density = density,
            colors = colors,
        )
    }
}

/**
 * An attachment as a chip among words: its picture or the icon of its kind,
 * its name and what it measures, and a cross when the draft can drop it.
 * What a tap on it does belongs to the words it sits in. Where those words
 * say it to TalkBack (a sent message's placeholder does) the chip says
 * nothing; in the composer's field, whose text holds only a private-use
 * character for it, it says [spoken] itself.
 */
@Composable
internal fun InlineChip(
    view: AttachmentView,
    metrics: ChipMetrics,
    removable: Boolean,
    thumbnail: ImageBitmap?,
    modifier: Modifier = Modifier,
    spoken: String? = null,
) {
    val colors = AmuxTheme.colors
    val label = remember(view, metrics) { metrics.label(view) }
    Row(
        modifier = modifier
            .clearAndSetSemantics { spoken?.let { contentDescription = it } }
            .size(width = metrics.width(view, removable), height = metrics.height)
            .clip(ChipShape)
            .background(colors.ink.copy(alpha = ChipFillAlpha))
            .padding(horizontal = ChipMetrics.Pad),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(ChipMetrics.Gap),
    ) {
        if (thumbnail != null) {
            Image(
                bitmap = thumbnail,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .size(metrics.glyph)
                    .clip(RoundedCornerShape(3.dp)),
            )
        } else {
            Icon(
                icon = attachmentKindIcon(ChatWords.chipKind(view)),
                contentDescription = null,
                tint = colors.inkMuted,
                modifier = Modifier.size(metrics.glyph),
            )
        }
        Text(
            text = label,
            style = AmuxTheme.typography.caption,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false),
        )
        if (removable) {
            Icon(
                icon = AmuxIcon.X,
                contentDescription = null,
                tint = colors.inkFaint,
                modifier = Modifier.size(metrics.cross),
            )
        }
    }
}

private val ChipShape = RoundedCornerShape(6.dp)

/** A faint wash of the ink, so a chip reads on any surface it is set on. */
private const val ChipFillAlpha = 0.08f

private fun attachmentKindIcon(kind: ChatWords.AttachmentKind): AmuxIcon = when (kind) {
    ChatWords.AttachmentKind.Image -> AmuxIcon.Image
    ChatWords.AttachmentKind.Video -> AmuxIcon.Play
    ChatWords.AttachmentKind.File -> AmuxIcon.FileText
    ChatWords.AttachmentKind.Text -> AmuxIcon.FileText
    ChatWords.AttachmentKind.Review -> AmuxIcon.Review
    ChatWords.AttachmentKind.Page -> AmuxIcon.Globe
    ChatWords.AttachmentKind.Terminal -> AmuxIcon.Terminal
    ChatWords.AttachmentKind.Empty -> AmuxIcon.Paperclip
}
