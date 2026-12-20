import AmuxValues
import CoreText
import Foundation

/// How a terminal's cells are measured and drawn in one font.
public struct TerminalMetrics: Equatable, @unchecked Sendable {
    public let font: CTFont
    public let bold: CTFont
    public let italic: CTFont
    public let boldItalic: CTFont
    /// One cell.
    public let cell: CGSize
    /// The baseline, down from a cell's top.
    public let baseline: CGFloat

    /// Metrics of a monospaced face, the line `leading` of its own height.
    /// The app hands in each style: its face is a variable font, whose
    /// weight a bold trait does not reach.
    public init(font: CTFont, bold: CTFont, italic: CTFont, boldItalic: CTFont, leading: CGFloat = 1.16) {
        self.font = font
        self.bold = bold
        self.italic = italic
        self.boldItalic = boldItalic
        var glyph = CTFontGetGlyphWithName(font, "M" as CFString)
        var advance = CGSize.zero
        CTFontGetAdvancesForGlyphs(font, .horizontal, &glyph, &advance, 1)
        let (ascent, descent) = (CTFontGetAscent(font), CTFontGetDescent(font))
        let height = ((ascent + descent) * leading).rounded(.up)
        cell = CGSize(width: max(1, advance.width), height: max(1, height))
        baseline = ((height - (ascent + descent)) / 2 + ascent).rounded()
    }

    public static func == (one: TerminalMetrics, other: TerminalMetrics) -> Bool {
        CFEqual(one.font, other.font) && one.cell == other.cell
    }

    func font(bold isBold: Bool, italic isItalic: Bool) -> CTFont {
        isBold ? (isItalic ? boldItalic : bold) : (isItalic ? italic : font)
    }

    /// How many columns and rows fit `size` inside `gutter` on each side.
    public func grid(fitting size: CGSize, gutter: CGFloat) -> (cols: Int, rows: Int) {
        let cols = Int(((size.width - gutter * 2) / cell.width).rounded(.down))
        let rows = Int(((size.height - gutter) / cell.height).rounded(.down))
        return (max(1, cols), max(1, rows))
    }
}

/// What a canvas draws: the visible lines and what is on them.
public struct TerminalPicture: Equatable {
    public var lines: [TerminalLine]
    /// The whole-history row of the first line.
    public var top: UInt64
    /// The cursor, its line counted from the first visible one; nil when
    /// hidden or scrolled out of view.
    public var cursor: TerminalCursorView?
    public var selection: TerminalSelection?
    /// A link drawn underlined: the pointer is over it.
    public var hovered: TerminalLinkPlace?
    /// Text an input method is composing, drawn underlined at the cursor
    /// until it is typed.
    public var composing = ""

    public init(
        lines: [TerminalLine], top: UInt64 = 0, cursor: TerminalCursorView? = nil,
        selection: TerminalSelection? = nil, hovered: TerminalLinkPlace? = nil
    ) {
        self.lines = lines
        self.top = top
        self.cursor = cursor
        self.selection = selection
        self.hovered = hovered
    }

    /// The `count` lines `screen` shows from its own top, or from `top`,
    /// with its cursor.
    @MainActor
    public init(_ screen: TerminalScreen, from top: UInt64? = nil, rows count: Int) {
        let top = top ?? screen.top
        var cursor = screen.header?.cursor
        if let at = cursor {
            let row = screen.scrollback + UInt64(at.line)
            if row >= top, row < top + UInt64(count) {
                cursor?.line = UInt32(row - top)
            } else {
                cursor = nil
            }
        }
        self.init(lines: screen.visible(count, from: top), top: top, cursor: cursor)
    }
}

/// A link on a whole-history row, as the canvas finds it under a pointer.
public struct TerminalLinkPlace: Equatable, Sendable {
    public var row: UInt64
    public var link: TerminalLink

    public init(row: UInt64, link: TerminalLink) {
        self.row = row
        self.link = link
    }
}

/// Where a point falls on a terminal's grid of cells.
public enum TerminalCells {
    /// The whole-history cell at `location`, in the grid view's own
    /// top-left coordinates.
    public static func point(
        at location: CGPoint, top: UInt64, metrics: TerminalMetrics, gutter: CGFloat, cols: Int, rows: Int
    ) -> TerminalPoint {
        let column = Int(((location.x - gutter) / metrics.cell.width).rounded(.down))
        let row = Int((location.y / metrics.cell.height).rounded(.down))
        return TerminalPoint(
            row: top + UInt64(max(0, min(rows - 1, row))), column: UInt32(max(0, min(cols - 1, column))))
    }
}

/// The painting itself, in a top-left coordinate space: each platform's
/// grid view draws with it directly. It draws every span in its colours,
/// box drawing as shapes, the selection, the cursor, and the command marks
/// (a small mark in the margin by each command, red by a failed one).
public struct TerminalPainter {
    let picture: TerminalPicture
    let metrics: TerminalMetrics
    let theme: TerminalTheme
    let gutter: CGFloat
    let focused: Bool
    let cg: CGContext

    public init(
        picture: TerminalPicture, metrics: TerminalMetrics, theme: TerminalTheme, gutter: CGFloat, focused: Bool,
        on cg: CGContext
    ) {
        (self.picture, self.metrics, self.theme, self.gutter, self.focused, self.cg) =
            (picture, metrics, theme, gutter, focused, cg)
    }

    private var cell: CGSize { metrics.cell }

    func x(_ column: Int) -> CGFloat { gutter + CGFloat(column) * cell.width }
    func y(_ line: Int) -> CGFloat { CGFloat(line) * cell.height }

    public func draw(_ size: CGSize) {
        for (index, line) in picture.lines.enumerated() {
            drawMark(line, at: index)
            for span in line.spans {
                if let ground = theme.inks(of: span).ground {
                    cg.setFillColor(ground.cgColor)
                    cg.fill(rect(of: span, line: index))
                }
            }
        }
        drawSelection()
        for (index, line) in picture.lines.enumerated() {
            for span in line.spans where !span.invisible {
                drawText(span, line: index, colour: theme.inks(of: span).text)
            }
        }
        drawHovered()
        if picture.composing.isEmpty { drawCursor() } else { drawComposing() }
    }

    private func drawComposing() {
        guard let cursor = picture.cursor, Int(cursor.line) < picture.lines.count else { return }
        let line = ctLine(picture.composing, font: metrics.font, ink: theme.foreground.cgColor)
        let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        let (left, top) = (x(Int(cursor.column)), y(Int(cursor.line)))
        cg.setFillColor(theme.background.cgColor)
        cg.fill(CGRect(x: left, y: top, width: width, height: cell.height))
        place(line, x: left, line: Int(cursor.line))
        cg.setFillColor(theme.foreground.cgColor)
        cg.fill(CGRect(x: left, y: top + metrics.baseline + 2, width: width, height: 1))
    }

    private func rect(of span: TerminalSpan, line: Int) -> CGRect {
        // Grounds meet their neighbours on the pixel grid.
        let left = x(Int(span.column)).rounded()
        let right = x(Int(span.column + span.cells)).rounded()
        return CGRect(x: left, y: y(line), width: right - left, height: cell.height)
    }

    // MARK: - Text

    private func drawText(_ span: TerminalSpan, line: Int, colour: TerminalColour) {
        let ink = colour.cgColor
        let paint = theme.paint(of: span).cgColor
        let font = metrics.font(bold: span.bold, italic: span.italic)
        let characters = Array(span.text)
        let narrow = characters.count == Int(span.cells)
        if narrow {
            var at = 0
            while at < characters.count {
                if BoxDrawing.covers(String(characters[at])) {
                    BoxDrawing.draw(
                        String(characters[at]), in: cellRect(Int(span.column) + at, line: line),
                        colour: BoxDrawing.paints(characters[at]) ? paint : ink, on: cg)
                    at += 1
                    continue
                }
                var run = ""
                let start = at
                while at < characters.count, !BoxDrawing.covers(String(characters[at])) {
                    run.append(characters[at])
                    at += 1
                }
                drawRun(run, column: Int(span.column) + start, cells: at - start, line: line, font: font, ink: ink)
            }
        } else {
            drawRun(
                span.text, column: Int(span.column), cells: Int(span.cells), line: line, font: font, ink: ink,
                centred: true)
        }
        decorate(span, line: line, ink: ink)
    }

    /// Draws `text` over `cells` cells. A run whose glyphs keep the grid
    /// is drawn as one line; one with a fallback glyph of another width is
    /// drawn character by character, each in its own cell.
    private func drawRun(
        _ text: String, column: Int, cells: Int, line: Int, font: CTFont, ink: CGColor, centred: Bool = false
    ) {
        guard text.contains(where: { $0 != " " }) else { return }
        let whole = ctLine(text, font: font, ink: ink)
        let width = CGFloat(CTLineGetTypographicBounds(whole, nil, nil, nil))
        let expected = CGFloat(cells) * cell.width
        if centred {
            place(whole, x: x(column) + (expected - width) / 2, line: line)
        } else if abs(width - expected) < 0.5 || cells == 1 {
            place(whole, x: cells == 1 ? x(column) + (expected - width) / 2 : x(column), line: line)
        } else {
            for (offset, character) in text.enumerated() where character != " " {
                let one = ctLine(String(character), font: font, ink: ink)
                let w = CGFloat(CTLineGetTypographicBounds(one, nil, nil, nil))
                place(one, x: x(column + offset) + (cell.width - w) / 2, line: line)
            }
        }
    }

    private func ctLine(_ text: String, font: CTFont, ink: CGColor) -> CTLine {
        let attributes: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): ink,
            // A terminal's cells are one character each: `!=` stays two.
            NSAttributedString.Key(kCTLigatureAttributeName as String): 0,
        ]
        return CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
    }

    private func place(_ text: CTLine, x: CGFloat, line: Int) {
        cg.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        cg.textPosition = CGPoint(x: x, y: y(line) + metrics.baseline)
        CTLineDraw(text, cg)
    }

    private func cellRect(_ column: Int, line: Int) -> CGRect {
        let left = x(column).rounded()
        return CGRect(x: left, y: y(line), width: x(column + 1).rounded() - left, height: cell.height)
    }

    private func decorate(_ span: TerminalSpan, line: Int, ink: CGColor) {
        let (left, right) = (x(Int(span.column)), x(Int(span.column + span.cells)))
        let thickness = max(1, (cell.height / 16).rounded())
        if span.strikethrough {
            cg.setFillColor(ink)
            cg.fill(
                CGRect(x: left, y: y(line) + metrics.baseline - CTFontGetXHeight(metrics.font) / 2,
                       width: right - left, height: thickness))
        }
        guard span.underline != .none else { return }
        let colour = span.underlineColor == .default
            ? ink : TerminalTheme.lifted(theme.colour(span.underlineColor, fallback: theme.foreground),
                                         on: theme.background).cgColor
        let under = y(line) + metrics.baseline + max(2, CTFontGetDescent(metrics.font) * 0.4)
        cg.saveGState()
        cg.setFillColor(colour)
        cg.setStrokeColor(colour)
        cg.setLineWidth(thickness)
        switch span.underline {
        case .none: break
        case .single: cg.fill(CGRect(x: left, y: under, width: right - left, height: thickness))
        case .double:
            cg.fill(CGRect(x: left, y: under - thickness, width: right - left, height: thickness))
            cg.fill(CGRect(x: left, y: under + thickness, width: right - left, height: thickness))
        case .curly:
            let path = CGMutablePath()
            let step = cell.width / 2
            path.move(to: CGPoint(x: left, y: under))
            var at = left
            var up = true
            while at < right {
                let next = min(at + step, right)
                path.addQuadCurve(
                    to: CGPoint(x: next, y: under),
                    control: CGPoint(x: (at + next) / 2, y: under + (up ? -thickness * 2 : thickness * 2)))
                at = next
                up.toggle()
            }
            cg.addPath(path)
            cg.strokePath()
        case .dotted, .dashed:
            let on = span.underline == .dotted ? thickness : cell.width * 0.6
            cg.setLineDash(phase: 0, lengths: [on, on])
            cg.move(to: CGPoint(x: left, y: under + thickness / 2))
            cg.addLine(to: CGPoint(x: right, y: under + thickness / 2))
            cg.strokePath()
        }
        cg.restoreGState()
    }

    // MARK: - Over the text

    private func drawSelection() {
        guard let selection = picture.selection else { return }
        let ordered = selection.start.row < selection.end.row
            || (selection.start.row == selection.end.row && selection.start.column <= selection.end.column)
        let (start, end) = ordered ? (selection.start, selection.end) : (selection.end, selection.start)
        cg.setFillColor(theme.selection.cgColor.copy(alpha: theme.selectionAlpha)!)
        for (index, line) in picture.lines.enumerated() {
            let row = picture.top + UInt64(index)
            guard row >= start.row, row <= end.row else { continue }
            let from = row == start.row ? Int(start.column) : 0
            let filled = line.spans.last.map { Int($0.column + $0.cells) } ?? 0
            // Rows wholly selected end where their text does, plus a cell
            // standing for the line break a copy carries.
            let to = row == end.row ? Int(end.column) + 1 : max(filled, from) + 1
            guard to > from else { continue }
            cg.fill(CGRect(x: x(from), y: y(index), width: CGFloat(to - from) * cell.width, height: cell.height))
        }
    }

    private func drawHovered() {
        guard let hovered = picture.hovered, hovered.row >= picture.top else { return }
        let index = Int(hovered.row - picture.top)
        guard index < picture.lines.count else { return }
        let left = x(Int(hovered.link.column))
        let right = x(Int(hovered.link.column + hovered.link.cells))
        cg.setFillColor(theme.foreground.cgColor)
        cg.fill(CGRect(x: left, y: y(index) + metrics.baseline + 2, width: right - left, height: 1))
    }

    /// The cursor's bounding rectangle in grid coordinates, or `nil` when no
    /// visible cursor is on screen or IME composition is active.
    public static func cursorRect(
        picture: TerminalPicture, metrics: TerminalMetrics, gutter: CGFloat
    ) -> CGRect? {
        guard picture.composing.isEmpty, let cursor = picture.cursor,
              Int(cursor.line) < picture.lines.count
        else { return nil }
        let line = Int(cursor.line)
        let spans = picture.lines[line].spans
        let under = spans.first { cursor.column >= $0.column && cursor.column < $0.column + $0.cells }
        let cells = under.map { $0.text.count == Int($0.cells) ? 1 : Int($0.cells) } ?? 1
        let column = cells > 1 ? Int(under!.column) : Int(cursor.column)
        let left = (gutter + CGFloat(column) * metrics.cell.width).rounded()
        let right = (gutter + CGFloat(column + cells) * metrics.cell.width).rounded()
        return CGRect(x: left, y: CGFloat(line) * metrics.cell.height, width: right - left, height: metrics.cell.height)
    }

    /// Draws only the cursor into a context whose origin is the grid origin
    /// (translated to the cursor layer's origin by the caller).
    public func drawCursorOnly() {
        guard picture.composing.isEmpty else { return }
        drawCursor()
    }

    private func drawCursor() {
        guard let cursor = picture.cursor, Int(cursor.line) < picture.lines.count else { return }
        let line = Int(cursor.line)
        let spans = picture.lines[line].spans
        let under = spans.first { cursor.column >= $0.column && cursor.column < $0.column + $0.cells }
        let cells = under.map { $0.text.count == Int($0.cells) ? 1 : Int($0.cells) } ?? 1
        let column = cells > 1 ? Int(under!.column) : Int(cursor.column)
        let left = x(column).rounded()
        let box = CGRect(x: left, y: y(line), width: x(column + cells).rounded() - left, height: cell.height)
        let ink = theme.foreground
        cg.setFillColor(ink.cgColor)
        guard focused else {
            // Quiet while the keys go elsewhere.
            cg.setStrokeColor(ink.mixed(with: theme.background, 0.5).cgColor)
            cg.setLineWidth(1)
            cg.stroke(box.insetBy(dx: 0.5, dy: 0.5))
            return
        }
        switch cursor.shape {
        case .bar:
            cg.fill(CGRect(x: box.minX, y: box.minY, width: 2, height: box.height))
        case .underline:
            cg.fill(CGRect(x: box.minX, y: box.maxY - 2, width: box.width, height: 2))
        case .block:
            cg.fill(box)
            guard let under, !under.invisible else { return }
            let text: String
            if cells > 1 {
                text = under.text
            } else {
                let offset = Int(cursor.column - under.column)
                let characters = Array(under.text)
                guard offset < characters.count else { return }
                text = String(characters[offset])
            }
            let colour = TerminalTheme.lifted(theme.background, on: ink).cgColor
            if BoxDrawing.covers(text) {
                BoxDrawing.draw(text, in: cellRect(column, line: line), colour: colour, on: cg)
            } else {
                drawRun(
                    text, column: column, cells: cells, line: line,
                    font: metrics.font(bold: under.bold, italic: under.italic), ink: colour, centred: cells > 1)
            }
        }
    }

    // MARK: - Commands

    /// A mark in the margin by a command, red when it failed. It is all
    /// that sets commands apart: rules across the screen would cut up what
    /// programs print.
    private func drawMark(_ line: TerminalLine, at index: Int) {
        guard let mark = line.mark, !mark.command.isEmpty else { return }
        let failed = mark.exitCode.map { $0 != 0 } ?? false
        cg.setFillColor((failed ? theme.failure : theme.mark).cgColor)
        let height = (cell.height * 0.6).rounded()
        let bar = CGRect(x: max(2, gutter / 2 - 2), y: y(index) + (cell.height - height) / 2, width: 3, height: height)
        cg.addPath(CGPath(roundedRect: bar, cornerWidth: 1.5, cornerHeight: 1.5, transform: nil))
        cg.fillPath()
    }
}
