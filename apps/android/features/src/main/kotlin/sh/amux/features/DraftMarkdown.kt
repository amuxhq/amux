package sh.amux.features

import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import sh.amux.design.AmuxFonts
import sh.amux.uiformat.draftRuns

/**
 * The draft's markdown shown as it will read, as the terminal shows it: a
 * quote's lines muted with their `>` receding, bold, italic and code in
 * their styles with the marks that ask for them kept and receding, styled as
 * the chat draws the same markdown. Only styles: the text, the caret and the
 * draft's length are the typed ones. The runs are the shared reading every
 * client styles its draft from.
 */
internal class DraftMarkdown(private val faint: Color, private val muted: Color) : OutputTransformation {
    override fun TextFieldBuffer.transformOutput() {
        val length = this.length
        for (run in draftRuns(asCharSequence().toString())) {
            val start = run.start.toInt()
            val end = minOf(run.end.toInt(), length)
            if (start >= end) continue
            val ink = run.ink
            addStyle(
                SpanStyle(
                    color = when {
                        ink.mark || ink.rail -> faint
                        ink.code || ink.quote -> muted
                        else -> Color.Unspecified
                    },
                    fontFamily = if (ink.code) AmuxFonts.Mono else null,
                    fontFeatureSettings = if (ink.code) AmuxFonts.MonoFeatures else null,
                    fontSize = if (ink.code) InlineCodeSize else TextUnit.Unspecified,
                    fontWeight = if (ink.bold) FontWeight.SemiBold else null,
                    fontStyle = if (ink.italic) FontStyle.Italic else null,
                ),
                start,
                end,
            )
        }
    }
}

/** Inline code's size beside the words around it: a step smaller. */
private val InlineCodeSize = 0.87f.em
