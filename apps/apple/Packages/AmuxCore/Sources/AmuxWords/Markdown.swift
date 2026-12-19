import AmuxValues
import Foundation

/// An agent's prose as the Apple clients draw it.
///
/// Agents write markdown, so the transcript reads markdown: headings that are
/// headings, code that keeps its whitespace and its language, tables that line
/// up. The text arrives parsed, as the blocks every client draws
/// (`Markdown`, read by the shared view layer when it builds the row), so
/// nothing here parses: it says what a block's runs read as plain words and
/// what a list's markers read.
public enum ProseText {
    /// The runs' words, without their markup: what VoiceOver says and what a
    /// driver reads.
    public static func plain(_ runs: [InlineRun]) -> String {
        runs.map(\.text).joined()
    }

    /// The marker each item of a list is drawn after: its number counted up
    /// from the list's first, a bullet, or for a task whether it is done.
    /// A client sets them in one column as wide as the widest, so every
    /// item's words start at one edge.
    public static func markers(ordered: Bool, start: UInt64, items: [ProseItem]) -> [String] {
        items.enumerated().map { index, item in
            switch item.task {
            case .some(true): "\u{2713}"
            case .some(false): "\u{25CB}"
            case .none: ordered ? "\(start + UInt64(index))." : "\u{2022}"
            }
        }
    }
}
