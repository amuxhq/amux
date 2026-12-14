import AmuxValues
import Foundation

#if canImport(UIKit)
import UIKit
public typealias NativeView = UIView
#elseif canImport(AppKit)
import AppKit
public typealias NativeView = NSView
#endif

#if canImport(UIKit) || canImport(AppKit)

/// How a table's columns share the room it has (docs/PROSE.md): a table
/// whose words all fit on one line is as wide as they are; otherwise each
/// column takes what it needs up to an even share, and the columns that
/// need more share what the others leave. One whose longest words do not
/// fit is wider than the room and scrolls.
public enum TableLayout {
    /// A cell's narrowest width, its longest word, and its widest, its
    /// words on one line.
    public static func extent(_ text: NSAttributedString) -> (least: CGFloat, most: CGFloat) {
        guard text.length > 0 else { return (0, 0) }
        let most = ceil(text.boundingRect(
            with: CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil).width)
        let string = text.string as NSString
        let joiner = unichar(0x2060)
        var least: CGFloat = 0
        var start = 0
        func word(_ end: Int) {
            guard end > start else { return }
            let piece = text.attributedSubstring(from: NSRange(location: start, length: end - start))
            least = max(least, ceil(piece.size().width))
        }
        for at in 0..<string.length {
            let c = string.character(at: at)
            // A line may break after a slash a code span leaves open.
            if c == 0x2F, at + 1 < string.length, string.character(at: at + 1) != joiner,
                string.character(at: at + 1) != 0x2F
            {
                word(at + 1)
                start = at + 1
                continue
            }
            let breaks = c == 0x20 || c == 0x0A || c == 0x2028 || c == 0x09
            guard breaks else { continue }
            // A space a code span holds together is part of its word.
            let held = (at > 0 && string.character(at: at - 1) == joiner)
                || (at + 1 < string.length && string.character(at: at + 1) == joiner)
            if held && c == 0x20 { continue }
            word(at)
            start = at + 1
        }
        word(string.length)
        return (min(least, most), most)
    }

    /// Each column's width: `least` and `most` are each column's widest
    /// cell's, `room` the width there is and `gap` what parts columns.
    public static func columns(least: [CGFloat], most: [CGFloat], room: CGFloat, gap: CGFloat) -> [CGFloat] {
        let count = least.count
        guard count > 0 else { return [] }
        let gaps = gap * CGFloat(count - 1)
        if most.reduce(0, +) + gaps <= room { return most }
        // A word longer than a good part of the room breaks inside itself
        // rather than pushing the table off the page.
        // Shared evenly, so one long address cannot starve the column of
        // words beside it. Whole points, as every column is: a text view
        // takes a quarter of a point's change of width for none, and would
        // keep lines broken for the width before.
        let cap = max(48, min(room * 0.4, room / CGFloat(count)).rounded(.down))
        let least = least.map { min($0, cap) }
        let narrowest = least.reduce(0, +) + gaps
        if narrowest >= room { return least }
        // Every column is as wide as one level, but never under its longest
        // word nor over its words on one line: a narrow column takes all it
        // needs, and the wide ones share what it leaves evenly.
        let space = room - gaps
        func width(at level: CGFloat) -> CGFloat {
            zip(least, most).reduce(0) { $0 + min(max(level, $1.0), max($1.0, $1.1)) }
        }
        var low: CGFloat = 0
        var high = max(most.max() ?? 0, space)
        for _ in 0..<40 {
            let mid = (low + high) / 2
            if width(at: mid) > space { high = mid } else { low = mid }
        }
        // The search ends a hair under the level; don't floor that to a point less.
        return zip(least, most).map { floor(min(max(low, $0.0), max($0.0, $0.1)) + 0.01) }
    }
}

/// The selectable words of one table cell, as each app draws them.
@MainActor
public protocol NativeTableCell: NativeView {
    /// The words it shows.
    var shown: String { get }
    func show(_ text: NSAttributedString)
    func measureHeight(forWidth width: CGFloat) -> CGFloat
}

/// A markdown table's cells and rules, placed the same on the Mac and the
/// iPhone (docs/PROSE.md): its header over a firm rule and its rows parted by
/// faint ones. The view it is drawn in holds one and gives it the width.
///
/// Every row keeps its own cells, height and rule. A reply's table gains rows
/// while it is on screen, and heights kept in a list beside the rows were
/// once read for a row they had not been measured for.
@MainActor
public final class NativeTable {
    /// What a client gives its tables beyond the prose's own measurements.
    public struct Look {
        public var theme: NativeProseTheme
        public var headerInk: NativeColor
        public var ink: NativeColor
        /// How thick a rule is.
        public var line: CGFloat
        public var cell: @MainActor () -> any NativeTableCell
        public var rowRule: @MainActor () -> NativeView

        public init(
            theme: NativeProseTheme, headerInk: NativeColor, ink: NativeColor, line: CGFloat,
            cell: @escaping @MainActor () -> any NativeTableCell,
            rowRule: @escaping @MainActor () -> NativeView
        ) {
            self.theme = theme
            self.headerInk = headerInk
            self.ink = ink
            self.line = line
            self.cell = cell
            self.rowRule = rowRule
        }
    }

    private struct Cell {
        let view: any NativeTableCell
        let text: NSAttributedString
        let least: CGFloat
        let most: CGFloat

        /// Sets the cell's words for a column `width` wide, held together
        /// where they fit and broken where the text engine would where not,
        /// and measures them.
        @MainActor func height(forWidth width: CGFloat) -> CGFloat {
            let fitted = least > width + 0.5 ? NativeText.unjoined(text) : text
            if view.shown != fitted.string { view.show(fitted) }
            return view.measureHeight(forWidth: max(1, width))
        }
    }

    private struct Row {
        let cells: [Cell]
        /// What parts the row from the next: none under the last.
        let rule: NativeView?
        var height: CGFloat = 0
    }

    /// Where the cells stand for a width they were measured at.
    private struct Measured {
        let width: CGFloat
        let columns: [CGFloat]
        let size: CGSize
    }

    private let page: NativeView
    private let headerRule: NativeView
    private let look: Look
    private var header: Row
    private var rows: [Row]
    private var measured: Measured?

    /// The table drawn on `page`, whose cells and rules it adds. A table
    /// whose words change is a new one; `remove` takes the old one away.
    public init(
        alignments: [TableAlign], header: [[InlineRun]], rows: [[[InlineRun]]], look: Look,
        on page: NativeView, headerRule: NativeView
    ) {
        self.look = look
        self.page = page
        self.headerRule = headerRule
        let columns = max(header.count, rows.map(\.count).max() ?? 0)
        let theme = look.theme
        func cell(_ runs: [InlineRun], column: Int, isHeader: Bool) -> Cell {
            let style = NSMutableParagraphStyle()
            style.lineSpacing = (theme.lineSpacing * 0.6).rounded()
            switch column < alignments.count ? alignments[column] : .none {
            case .center: style.alignment = .center
            case .right: style.alignment = .right
            case .left, .none: style.alignment = .left
            }
            let font = isHeader ? theme.tableHeaderFont : theme.tableFont
            let text = NativeText.inline(
                runs, font: font,
                boldFont: isHeader ? font : nil, italicFont: nil, boldItalicFont: nil,
                ink: isHeader ? look.headerInk : look.ink,
                theme: theme, paragraphStyle: style)
            let view = look.cell()
            view.show(text)
            page.addSubview(view)
            let extent = TableLayout.extent(text)
            return Cell(view: view, text: text, least: extent.least, most: extent.most)
        }
        func row(_ cells: [[InlineRun]], isHeader: Bool, rule: NativeView?) -> Row {
            Row(
                cells: (0..<columns).map { column in
                    cell(column < cells.count ? cells[column] : [], column: column, isHeader: isHeader)
                }, rule: rule)
        }
        self.header = row(header, isHeader: true, rule: nil)
        self.rows = rows.enumerated().map { index, cells in
            guard index < rows.count - 1 else { return row(cells, isHeader: false, rule: nil) }
            let rule = look.rowRule()
            page.addSubview(rule)
            return row(cells, isHeader: false, rule: rule)
        }
    }

    public func remove() {
        for row in [header] + rows {
            for cell in row.cells { cell.view.removeFromSuperview() }
            row.rule?.removeFromSuperview()
        }
    }

    /// How large the table is in `width`: wider than it where a table's
    /// longest words do not fit, and then it scrolls.
    public func size(forWidth width: CGFloat) -> CGSize { measure(width).size }

    /// Stands every cell and rule where it goes for `width`.
    public func place(forWidth width: CGFloat) {
        let measured = measure(width)
        let pad = look.theme.tableRowPadding
        func stand(_ row: Row, y: CGFloat) {
            var x: CGFloat = 0
            for (cell, column) in zip(row.cells, measured.columns) {
                cell.view.frame = CGRect(x: x, y: y, width: column, height: row.height)
                x += column + look.theme.tableColumnGap
            }
        }
        func rule(_ view: NativeView, y: CGFloat) {
            view.frame = CGRect(x: 0, y: y, width: measured.size.width, height: look.line)
        }
        stand(header, y: 0)
        var y = header.height + pad
        rule(headerRule, y: y)
        y += look.line
        for row in rows {
            y += pad
            stand(row, y: y)
            y += row.height + pad
            if let parting = row.rule {
                rule(parting, y: y)
                y += look.line
            }
        }
    }

    private func measure(_ width: CGFloat) -> Measured {
        if let measured, abs(measured.width - width) < 0.25 { return measured }
        var least = header.cells.map(\.least)
        var most = header.cells.map(\.most)
        for row in rows {
            least = zip(least, row.cells).map { max($0, $1.least) }
            most = zip(most, row.cells).map { max($0, $1.most) }
        }
        let gap = look.theme.tableColumnGap
        let columns = TableLayout.columns(least: least, most: most, room: max(1, width), gap: gap)
        func height(_ row: Row) -> CGFloat {
            zip(row.cells, columns).map { $0.height(forWidth: $1) }.max() ?? 0
        }
        // Header, a pad, the rule, then each row padded above and below,
        // with a hairline between rows and nothing under the last.
        let pad = look.theme.tableRowPadding
        header.height = height(header)
        var total = header.height + pad + look.line
        for index in rows.indices {
            rows[index].height = height(rows[index])
            total += pad + rows[index].height + (rows[index].rule == nil ? 0 : pad + look.line)
        }
        let measured = Measured(
            width: width, columns: columns,
            size: CGSize(
                width: columns.reduce(0, +) + gap * CGFloat(max(0, columns.count - 1)), height: ceil(total)))
        self.measured = measured
        return measured
    }
}

#endif
