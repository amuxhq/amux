import AmuxValues
import CoreText
import Foundation

/// A terminal's output sent into the chat, drawn the same on the phone and
/// the Mac: the command and how it went, then its last rows in the
/// terminal's colours on the terminal's ground; all of the text once opened.
/// The app gives it a place and the ground's shape.
public struct TerminalCardPainter {
    public let card: TerminalCard
    /// How the command went, worded by the app: `exit 101 · 42s`.
    public let outcome: String
    public let expanded: Bool
    public let metrics: TerminalMetrics
    public let theme: TerminalTheme

    public static let inset = CGSize(width: 12, height: 10)
    private static let gap: CGFloat = 6

    private let rows: [TerminalLine]
    /// Opened rows with characters that leave the grid, such as Chinese or
    /// an emoji, by their place in `rows`: the text says nothing of cells, so
    /// each is laid out as the font has it.
    private var loose: [Int: CTLine] = [:]

    public init(
        card: TerminalCard, outcome: String, expanded: Bool, metrics: TerminalMetrics, theme: TerminalTheme
    ) {
        self.card = card
        self.outcome = outcome
        self.expanded = expanded
        self.metrics = metrics
        self.theme = theme
        if expanded, let text = card.text {
            let lines = text.trimmingCharacters(in: .newlines)
                .split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
            for (index, line) in lines.enumerated() where !line.utf8.allSatisfy({ $0 < 0x80 }) {
                let whole = Self.line(line, font: metrics.font, colour: theme.foreground)
                let cells = CGFloat(CTLineGetTypographicBounds(whole, nil, nil, nil)) / metrics.cell.width
                if abs(cells - CGFloat(line.count)) > 0.1 { loose[index] = whole }
            }
            rows = lines.enumerated()
                .map { [loose] index, line in
                    if loose[index] != nil { return .blank }
                    return TerminalLine(
                        spans: [
                            TerminalSpan(
                                text: line, cells: UInt32(line.count), column: 0, fg: .default, bg: .default,
                                bold: false, italic: false, faint: false, inverse: false, invisible: false,
                                strikethrough: false, underline: .none, underlineColor: .default)
                        ], wrapped: false, mark: nil, links: [])
                }
        } else {
            rows = card.tail.map { TerminalLine(spans: $0, wrapped: false, mark: nil, links: []) }
        }
    }

    /// Opening it would show more than the rows already drawn.
    public static func expands(_ card: TerminalCard) -> Bool {
        guard let text = card.text else { return false }
        return text.split(separator: "\n").count > card.tail.count + 1
    }

    private var title: String { card.command.isEmpty ? card.name : "$ " + card.command }

    /// How it went stands under the command where there is no room beside it,
    /// so a narrow card cuts neither.
    private func stacks(in room: CGFloat) -> Bool {
        !outcome.isEmpty && CGFloat(title.count + 2 + outcome.count) * metrics.cell.width > room
    }

    public func size(within width: CGFloat) -> CGSize {
        let onGrid = rows.compactMap { $0.spans.last.map { CGFloat($0.column + $0.cells) } }.max() ?? 0
        let offGrid = loose.values.map { CGFloat(CTLineGetTypographicBounds($0, nil, nil, nil)) }.max() ?? 0
        let widest = max(onGrid, offGrid / metrics.cell.width)
        let outcome = outcome.isEmpty ? 0 : CGFloat(outcome.count + 2)
        let natural = max(widest, CGFloat(title.count) + outcome) * metrics.cell.width + Self.inset.width * 2
        let drawn = min(width, natural.rounded(.up))
        let headings = stacks(in: drawn - Self.inset.width * 2) ? 2 : 1
        let height = Self.inset.height * 2 + metrics.cell.height * CGFloat(rows.count + headings)
            + (rows.isEmpty ? 0 : Self.gap)
        return CGSize(width: drawn, height: height)
    }

    /// Draws in a top-left space whose ground is already there.
    public func draw(in size: CGSize, on cg: CGContext) {
        let room = size.width - Self.inset.width * 2
        cg.saveGState()
        cg.clip(to: CGRect(x: Self.inset.width, y: 0, width: room, height: size.height))
        let top = Self.inset.height
        let failed = card.exitCode.map { $0 != 0 } ?? false
        let trailing = Self.line(outcome, font: metrics.font, colour: failed ? theme.failure : theme.ansi[7])
        let trailingWidth = outcome.isEmpty ? 0 : CGFloat(CTLineGetTypographicBounds(trailing, nil, nil, nil))
        let heading = Self.line(title, font: metrics.bold, colour: theme.foreground)
        let stacked = stacks(in: room)
        let left = max(0, room - (trailingWidth > 0 && !stacked ? trailingWidth + metrics.cell.width * 2 : 0))
        let cut = CTLineCreateTruncatedLine(
            heading, left, .end, Self.line("…", font: metrics.bold, colour: theme.foreground)) ?? heading
        place(cut, x: Self.inset.width, top: top, on: cg)
        if trailingWidth > 0 {
            place(
                trailing, x: Self.inset.width + (stacked ? 0 : room - trailingWidth),
                top: top + (stacked ? metrics.cell.height : 0), on: cg)
        }
        cg.translateBy(x: Self.inset.width, y: top + metrics.cell.height * (stacked ? 2 : 1) + Self.gap)
        // Rows wider than the card are cut between characters, not through one.
        let whole = (room / metrics.cell.width).rounded(.down) * metrics.cell.width
        cg.clip(to: CGRect(x: 0, y: 0, width: whole, height: size.height))
        TerminalPainter(
            picture: TerminalPicture(lines: rows), metrics: metrics, theme: theme, gutter: 0, focused: false, on: cg
        ).draw(CGSize(width: room, height: metrics.cell.height * CGFloat(rows.count)))
        for (index, line) in loose { place(line, x: 0, top: metrics.cell.height * CGFloat(index), on: cg) }
        cg.restoreGState()
    }

    private static func line(_ text: String, font: CTFont, colour: TerminalColour) -> CTLine {
        CTLineCreateWithAttributedString(
            NSAttributedString(
                string: text,
                attributes: [
                    NSAttributedString.Key(kCTFontAttributeName as String): font,
                    NSAttributedString.Key(kCTForegroundColorAttributeName as String): colour.cgColor,
                ]))
    }

    private func place(_ text: CTLine, x: CGFloat, top: CGFloat, on cg: CGContext) {
        cg.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        cg.textPosition = CGPoint(x: x, y: top + metrics.baseline)
        CTLineDraw(text, cg)
    }
}
