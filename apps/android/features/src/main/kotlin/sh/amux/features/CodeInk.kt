package sh.amux.features

import androidx.compose.ui.graphics.Color
import sh.amux.design.AmuxColors
import sh.amux.uiview.TokenKind

/**
 * The colour a kind of code token is drawn in: names and punctuation in the
 * reading ink, and a block written as a diff in a change's green and red.
 *
 * Here rather than in the design module, which holds the colours and knows
 * nothing of the bridge's values: what a token is comes from the shared
 * view, and the screens that draw code are what pair the two.
 */
internal fun AmuxColors.ink(kind: TokenKind): Color = when (kind) {
    TokenKind.PLAIN -> ink
    TokenKind.KEYWORD -> syntax.keyword
    TokenKind.STRING -> syntax.string
    TokenKind.NUMBER -> syntax.number
    TokenKind.TYPE -> syntax.type
    TokenKind.FUNCTION -> syntax.function
    TokenKind.COMMENT -> syntax.comment
    TokenKind.INSERTED -> added
    TokenKind.DELETED -> removed
}
