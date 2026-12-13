import AmuxCore
import AmuxDesign

extension Design {
    /// The colour a kind of code token is drawn in, after One Dark Pro's
    /// assignment of hues, and a block written as a diff in a change's green
    /// and red. A local name is the one exception: there it is red, as a
    /// field is, and here it stays in the reading ink, so that the two are
    /// told apart and a removed line is not red on red.
    ///
    /// Here rather than in the design package, which holds the colours and
    /// knows nothing of the bridge's values: what a token is comes from the
    /// shared view, and the screens that draw code are what pair the two.
    func ink(_ kind: TokenKind) -> Ramp {
        switch kind {
        case .plain, .variable: ink
        case .keyword: syntax.keyword
        case .string: syntax.string
        case .number, .constant, .parameter, .attribute: syntax.number
        case .type, .module, .receiver: syntax.type
        case .function: syntax.function
        case .comment: syntax.comment
        case .property, .tag: syntax.property
        case .operator, .escape: syntax.operator
        case .punctuation: syntax.punctuation
        case .inserted: added
        case .deleted: removed
        }
    }
}
