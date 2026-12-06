import AmuxValues
import Foundation

/// A draft's markdown shown as it will read, as the terminal shows it: a
/// quote's lines muted with their `>` receding, bold, italic and code in
/// their styles with the marks that ask for them kept and receding. Only
/// styles: the characters, the caret and the draft's length are the typed
/// ones. The runs are the reading every client styles its draft from
/// (`draftRuns`); each client says how a run looks.
public enum DraftMarkdown {
    /// Applies `style` to every run of `text`, over `plain` everywhere, in
    /// place. A run past the end (the draft changed since it was read) is
    /// cut to it.
    public static func restyle(
        _ text: inout AttributedString, plain: AttributeContainer, style: (DraftInk) -> AttributeContainer
    ) {
        let whole = text.startIndex..<text.endIndex
        text[whole].setAttributes(plain)
        let characters = String(text.characters)
        let utf16 = characters.utf16
        for run in draftRuns(text: characters) {
            let start = Int(run.start)
            let end = min(Int(run.end), utf16.count)
            guard start < end,
                let from = utf16.index(utf16.startIndex, offsetBy: start, limitedBy: utf16.endIndex),
                let to = utf16.index(utf16.startIndex, offsetBy: end, limitedBy: utf16.endIndex),
                let lower = AttributedString.Index(from, within: text),
                let upper = AttributedString.Index(to, within: text)
            else { continue }
            text[lower..<upper].mergeAttributes(style(run.ink))
        }
    }

    /// `text` styled afresh.
    public static func styled(
        _ text: String, plain: AttributeContainer, style: (DraftInk) -> AttributeContainer
    ) -> AttributedString {
        var out = AttributedString(text)
        restyle(&out, plain: plain, style: style)
        return out
    }
}
