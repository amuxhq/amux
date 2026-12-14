import CoreGraphics
import CoreText
import Foundation

/// How a line of code is broken into the rows it is drawn on, counted in
/// columns of the monospaced face.
///
/// A row too long for the page goes on under its own indentation, two
/// columns further in, so a wrapped line never reads as a new one. Breaks
/// fall after a space or the mark that ends a token, and inside a word only
/// when a row holds nothing else. Counting columns rather than measuring
/// keeps a change of tens of thousands of lines cheap to lay out: nearly
/// every line fits, which its length alone says.
public struct CodeWrap: Equatable, Sendable {
    /// Columns a row goes on after the line's own indentation.
    public static let hang = 2
    static let tab = 4

    /// How far in the line starts, in columns.
    public let indent: Int
    /// Each row's part of the line, in UTF-16 units after its leading space.
    public let rows: [Range<Int>]

    /// The columns row `row` starts at.
    public func start(ofRow row: Int) -> Int { row == 0 ? indent : indent + Self.hang }

    /// A page `columns` wide, with indentation deeper than `cap` drawn no
    /// deeper, and the `dropped` columns every line on the page shares left
    /// out.
    public struct Page: Equatable, Sendable {
        public let columns: Int
        public let cap: Int

        public init(columns: Int, cap: Int) {
            self.columns = max(columns, 8)
            // Never so deep that nothing is left to write in.
            self.cap = min(cap, self.columns / 2)
        }
    }

    /// The columns of space `text` starts with, and the UTF-8 bytes they
    /// take.
    public static func leading(_ text: String) -> (columns: Int, bytes: Int) {
        var columns = 0
        var bytes = 0
        for byte in text.utf8 {
            switch byte {
            case 0x20: columns += 1
            case 0x09: columns += tab
            default: return (columns, bytes)
            }
            bytes += 1
        }
        return (columns, bytes)
    }

    /// The columns of indentation every one of `lines` starts with, those of
    /// nothing but space aside.
    public static func shared(_ lines: some Sequence<String>) -> Int {
        var least = Int.max
        for line in lines {
            let (columns, bytes) = leading(line)
            if bytes < line.utf8.count { least = min(least, columns) }
        }
        return least == .max ? 0 : least
    }

    /// How many rows `text` takes.
    public static func rowCount(_ text: String, on page: Page, dropping: Int = 0) -> Int {
        let (lead, bytes) = leading(text)
        let indent = min(max(0, lead - dropping), page.cap)
        // No character is wider than its UTF-8 is long but a tab.
        if indent + text.utf8.count - bytes <= page.columns, !text.utf8.dropFirst(bytes).contains(0x09) { return 1 }
        return CodeWrap(text, on: page, dropping: dropping).rows.count
    }

    public init(_ text: String, on page: Page, dropping: Int = 0) {
        let (lead, bytes) = Self.leading(text)
        indent = min(max(0, lead - dropping), page.cap)
        let rest = text.utf8.dropFirst(bytes)
        var rows: [Range<Int>] = []
        var start = 0
        var at = 0
        /// Where this row may break, and the columns used when it was seen.
        var rest16 = 0
        var column = indent
        var breakAt: (index: Int, column: Int)?
        for scalar in Substring(rest).unicodeScalars {
            let width = Self.width(scalar, at: column - (rows.isEmpty ? indent : indent + Self.hang))
            if column + width > page.columns, at > start {
                let cut = breakAt.map { $0.index } ?? at
                rows.append(start..<cut)
                start = cut
                column = indent + Self.hang + (breakAt.map { column - $0.column } ?? 0)
                breakAt = nil
            }
            column += width
            at += scalar.utf16.count
            rest16 = at
            if Self.endsToken(scalar) { breakAt = (at, column) }
        }
        rows.append(start..<rest16)
        self.rows = rows
    }

    private static func endsToken(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar {
        case " ", "\t", ",", ";", "(", "[", "{", ")", "]", "}", "/", ".", ":", "|", "&", "=": true
        default: false
        }
    }

    private static func width(_ scalar: Unicode.Scalar, at column: Int) -> Int {
        let value = scalar.value
        if value == 0x09 { return tab - max(0, column) % tab }
        if value < 0x300 { return 1 }
        if scalar.properties.generalCategory == .nonspacingMark || value == 0x200D || (0xFE00...0xFE0F).contains(value) {
            return 0
        }
        let wide =
            (0x1100...0x115F).contains(value) || (0x2E80...0xA4CF).contains(value)
            || (0xAC00...0xD7A3).contains(value) || (0xF900...0xFAFF).contains(value)
            || (0xFE30...0xFE6F).contains(value) || (0xFF00...0xFF60).contains(value)
            || (0x1F300...0x1FAFF).contains(value) || (0x20000...0x3FFFD).contains(value)
        return wide ? 2 : 1
    }
}

/// The measures of a page of code at one text size, the same for a file and
/// a change: numbers in a gutter, code after it.
public struct CodeMetrics: Equatable, Sendable {
    /// How much smaller a line's number is than its code.
    public static let numberScale: CGFloat = 0.86

    public let size: CGFloat
    /// One column of the face.
    public let advance: CGFloat
    public let lineHeight: CGFloat
    /// Where code starts.
    public let gutter: CGFloat
    /// The right edge of a line's number.
    public let numberEdge: CGFloat
    public let trailing: CGFloat
    public let indentCap: Int

    /// `compact` for a phone, whose page is a third as wide.
    public init(size: CGFloat, font: CTFont, digits: Int = 4, compact: Bool) {
        self.size = size
        var glyph: CGGlyph = 0
        var zero: UniChar = 0x30
        CTFontGetGlyphsForCharacters(font, &zero, &glyph, 1)
        var size2 = CGSize.zero
        CTFontGetAdvancesForGlyphs(font, .horizontal, &glyph, &size2, 1)
        advance = size2.width > 0 ? size2.width : size * 0.6
        lineHeight = (size * 1.58).rounded()
        let space: CGFloat = compact ? 11 : 14
        let least: CGFloat = compact ? size * 2.5 + 11 : size * 2.6 + 16
        gutter = max(least, CGFloat(digits) * advance * Self.numberScale + space + (compact ? 4 : 8)).rounded(.up)
        numberEdge = gutter - space
        trailing = compact ? 12 : 16
        indentCap = compact ? 24 : 40
    }

    /// A page of code drawn `width` wide, numbers and all.
    public func page(width: CGFloat) -> CodeWrap.Page {
        CodeWrap.Page(columns: Int((width - gutter - trailing) / advance), cap: indentCap)
    }

    /// Where a row starts, `column` columns in.
    public func x(_ column: Int) -> CGFloat { gutter + CGFloat(column) * advance }
}
