package sh.amux.features

import androidx.compose.ui.graphics.Color
import sh.amux.design.AmuxColors
import sh.amux.uiformat.TokenKind

/**
 * The colour a kind of code token is drawn in, after One Dark Pro's assignment
 * of hues, and a block written as a diff in a change's green and red. A local
 * name is the one exception: there it is red, as a field is, and here it stays
 * in the reading ink, so that the two are told apart and a removed line is not
 * red on red.
 *
 * Here rather than in the design module, which holds the colours and knows
 * nothing of the bridge's values: what a token is comes from the shared
 * view, and the screens that draw code are what pair the two.
 */
internal fun AmuxColors.ink(kind: TokenKind): Color = when (kind) {
    TokenKind.PLAIN, TokenKind.VARIABLE -> ink
    TokenKind.KEYWORD -> syntax.keyword
    TokenKind.STRING -> syntax.string
    TokenKind.NUMBER, TokenKind.CONSTANT, TokenKind.PARAMETER, TokenKind.ATTRIBUTE -> syntax.number
    TokenKind.TYPE, TokenKind.MODULE, TokenKind.RECEIVER -> syntax.type
    TokenKind.FUNCTION -> syntax.function
    TokenKind.COMMENT -> syntax.comment
    TokenKind.PROPERTY, TokenKind.TAG -> syntax.property
    TokenKind.OPERATOR, TokenKind.ESCAPE -> syntax.operator
    TokenKind.PUNCTUATION -> syntax.punctuation
    TokenKind.INSERTED -> added
    TokenKind.DELETED -> removed
}

/** Drawn in the text's own ink, so a run of it needs no span. */
internal val TokenKind.takesInk: Boolean
    get() = this == TokenKind.PLAIN || this == TokenKind.VARIABLE
