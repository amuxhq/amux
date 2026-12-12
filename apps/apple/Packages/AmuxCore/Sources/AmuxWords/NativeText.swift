import AmuxValues
import Foundation

#if canImport(UIKit)
import UIKit
public typealias NativeFont = UIFont
public typealias NativeColor = UIColor
#elseif canImport(AppKit)
import AppKit
public typealias NativeFont = NSFont
public typealias NativeColor = NSColor
#endif

#if canImport(UIKit) || canImport(AppKit)

/// Typography and ink for prose drawn as native attributed text on the Mac
/// and the iPhone, and every measurement prose is set to.
///
/// The measurements are docs/PROSE.md's proportions of the body size, so
/// both clients read as one design at their own sizes: a client gives the
/// faces and the inks, and the spacing follows from the body's size.
public struct NativeProseTheme {
    public var bodyFont: NativeFont
    public var boldFont: NativeFont
    public var italicFont: NativeFont
    public var boldItalicFont: NativeFont
    /// Inline code beside `bodyFont`; beside words of another size it is
    /// scaled with them.
    public var monoFont: NativeFont
    public var heading1Font: NativeFont
    public var heading2Font: NativeFont
    public var heading3Font: NativeFont
    /// A list's markers: the body's face with every digit one width, so
    /// `9.` and `10.` end at one edge.
    public var markerFont: NativeFont
    public var ink: NativeColor
    public var headingInk: NativeColor
    public var secondaryInk: NativeColor
    public var tertiaryInk: NativeColor
    /// Inline code's ink, the one thing but its face that sets it apart: the
    /// secondary ink in prose, and the prose's own where the words around it
    /// are already secondary. It has no ground: one butts against the letters
    /// beside it and breaks into slabs where a span wraps.
    public var codeInk: NativeColor
    public var linkColor: NativeColor?
    public var underlineLinks: Bool

    public init(
        bodyFont: NativeFont,
        boldFont: NativeFont,
        italicFont: NativeFont,
        boldItalicFont: NativeFont,
        monoFont: NativeFont,
        heading1Font: NativeFont,
        heading2Font: NativeFont,
        heading3Font: NativeFont,
        markerFont: NativeFont? = nil,
        ink: NativeColor,
        headingInk: NativeColor,
        secondaryInk: NativeColor,
        tertiaryInk: NativeColor,
        codeInk: NativeColor,
        linkColor: NativeColor? = nil,
        underlineLinks: Bool = true
    ) {
        self.bodyFont = bodyFont
        self.boldFont = boldFont
        self.italicFont = italicFont
        self.boldItalicFont = boldItalicFont
        self.monoFont = monoFont
        self.heading1Font = heading1Font
        self.heading2Font = heading2Font
        self.heading3Font = heading3Font
        self.markerFont = markerFont ?? bodyFont
        self.ink = ink
        self.headingInk = headingInk
        self.secondaryInk = secondaryInk
        self.tertiaryInk = tertiaryInk
        self.codeInk = codeInk
        self.linkColor = linkColor
        self.underlineLinks = underlineLinks
    }

    /// The body size every measurement is a proportion of.
    public var size: CGFloat { bodyFont.pointSize }
    /// The space between blocks.
    public var gap: CGFloat { (0.75 * size).rounded() }
    /// The space added between the lines of one paragraph.
    public var lineSpacing: CGFloat { (0.3 * size).rounded() }
    /// From the block before a heading to the heading: more than between
    /// paragraphs, so a heading sits with what it heads.
    public var headingAbove: CGFloat { (1.6 * gap).rounded() }
    /// From a heading to what it heads.
    public var headingBelow: CGFloat { (0.5 * gap).rounded() }
    /// Between the items of a tight list. A loose list's are a `gap` apart.
    public var tightItemSpacing: CGFloat { (0.25 * gap).rounded() }
    /// From a list's marker column to its words.
    public var markerGap: CGFloat { (0.45 * size).rounded() }
    /// Above and below a rule.
    public var ruleSpacing: CGFloat { (1.5 * gap).rounded() }
    /// A quote's words in from its bar.
    public var quoteInset: CGFloat { (0.85 * size).rounded() }
    public var quoteBar: CGFloat { 3 }
    /// A table's words: a step under the prose, so a row of cells reads as
    /// one line of a ledger.
    public var tableFont: NativeFont { bodyFont.withSize((0.93 * size * 2).rounded() / 2) }
    public var tableHeaderFont: NativeFont { boldFont.withSize(tableFont.pointSize) }
    /// Above and below the words of a table's row.
    public var tableRowPadding: CGFloat { (0.5 * gap).rounded() }
    /// Between a table's columns.
    public var tableColumnGap: CGFloat { (1.2 * size).rounded() }

    /// A heading's face: the first three each their own, the rest the
    /// body's size in its strong face.
    public func headingFont(_ level: UInt32) -> NativeFont {
        switch level {
        case ...1: heading1Font
        case 2: heading2Font
        case 3: heading3Font
        default: boldFont
        }
    }

    /// A heading's ink: the fifth and sixth levels, rare enough to share a
    /// look, step back from the fourth.
    public func headingInk(_ level: UInt32) -> NativeColor {
        level >= 5 ? secondaryInk : headingInk
    }

    /// `font`'s strong, emphasised and both faces at `font`'s size: a
    /// table's cell sets every style in it from its own words' size.
    func faces(at font: NativeFont) -> (bold: NativeFont, italic: NativeFont, boldItalic: NativeFont) {
        let size = font.pointSize
        return (boldFont.withSize(size), italicFont.withSize(size), boldItalicFont.withSize(size))
    }

    /// The body face with every digit one width.
    public static func tabularDigits(_ font: NativeFont) -> NativeFont {
        #if canImport(UIKit)
        let descriptor = font.fontDescriptor.addingAttributes([
            .featureSettings: [[
                UIFontDescriptor.FeatureKey.type: kNumberSpacingType,
                UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
            ]],
        ])
        return UIFont(descriptor: descriptor, size: font.pointSize)
        #else
        let descriptor = font.fontDescriptor.addingAttributes([
            .featureSettings: [[
                NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector,
            ]],
        ])
        return NSFont(descriptor: descriptor, size: font.pointSize) ?? font
        #endif
    }
}

/// Partition of a markdown block list into native rendering segments.
/// Consecutive `.paragraph`, `.heading`, and `.list` blocks merge into a single
/// `.richText` segment so users can select seamlessly across them and streaming
/// appends update `NSTextStorage` incrementally at the tail.
public enum NativeProseSegment: Equatable {
    case richText([ProseBlock])
    case quote([ProseBlock])
    case code(language: String?, text: String, streaming: Bool)
    case table(alignments: [TableAlign], header: [[InlineRun]], rows: [[[InlineRun]]])
    case rule

    public static func partition(_ blocks: [ProseBlock], streaming: Bool) -> [NativeProseSegment] {
        placed(blocks, streaming: streaming, theme: nil).map(\.segment)
    }

    /// The segments with where each stands: a block inside a list's item
    /// hangs from the item's words, so it is `indent` in from the margin,
    /// and an item split from its list around such a block keeps the
    /// list's marker column, so its words line up with its siblings'.
    public static func placed(
        _ blocks: [ProseBlock], streaming: Bool, theme: NativeProseTheme?
    ) -> [NativeProsePlacement] {
        var out: [NativeProsePlacement] = []
        place(blocks, streaming: streaming, indent: 0, theme: theme, into: &out)
        return out
    }

    private static func place(
        _ blocks: [ProseBlock], streaming: Bool, indent: CGFloat, theme: NativeProseTheme?,
        into segments: inout [NativeProsePlacement]
    ) {
        var pending: [ProseBlock] = []
        func flush() {
            guard !pending.isEmpty else { return }
            segments.append(NativeProsePlacement(segment: .richText(pending), indent: indent))
            pending.removeAll(keepingCapacity: true)
        }
        for (index, block) in blocks.enumerated() {
            let isLast = index == blocks.count - 1
            switch block {
            case .paragraph, .heading:
                pending.append(block)
            case .list(_, _, _, _, let items):
                if Self.canFlattenList(items) {
                    pending.append(block)
                } else {
                    flush()
                    // A list holding code, quotes, tables or rules: each
                    // item's words as text, its other blocks hung from them.
                    Self.placeComplexList(
                        block, streaming: streaming && isLast, indent: indent, theme: theme, into: &segments)
                }
            case .quote(let inner):
                flush()
                segments.append(NativeProsePlacement(segment: .quote(inner), indent: indent))
            case .code(let language, let code, let closed):
                flush()
                segments.append(NativeProsePlacement(
                    segment: .code(
                        language: language.isEmpty ? nil : language, text: code,
                        streaming: streaming && isLast && !closed),
                    indent: indent))
            case .table(let alignments, let header, let rows):
                flush()
                segments.append(NativeProsePlacement(
                    segment: .table(alignments: alignments, header: header, rows: rows), indent: indent))
            case .rule:
                flush()
                segments.append(NativeProsePlacement(segment: .rule, indent: indent))
            }
        }
        flush()
    }

    private static func canFlattenList(_ items: [ProseItem]) -> Bool {
        for item in items {
            for block in item.blocks {
                switch block {
                case .paragraph, .heading:
                    continue
                case .list(_, _, _, _, let nested):
                    if !canFlattenList(nested) { return false }
                case .code, .quote, .table, .rule:
                    return false
                }
            }
        }
        return true
    }

    private static func placeComplexList(
        _ listBlock: ProseBlock, streaming: Bool, indent: CGFloat, theme: NativeProseTheme?,
        into segments: inout [NativeProsePlacement]
    ) {
        guard case .list(let ordered, let start, let depth, let tight, let items) = listBlock else { return }
        let markers = ProseText.markers(ordered: ordered, start: start, items: items)
        let column = theme.map { NativeText.markerColumn(markers, theme: $0) }
        let hang = theme.map { indent + (column ?? 0) + $0.markerGap } ?? indent
        for (index, item) in items.enumerated() {
            var lead: [ProseBlock] = []
            var rest: [ProseBlock] = []
            var split = false
            for block in item.blocks {
                if !split, case .paragraph = block {
                    lead.append(block)
                } else if !split, case .heading = block {
                    lead.append(block)
                } else {
                    split = true
                    rest.append(block)
                }
            }
            let single = ProseBlock.list(
                ordered: ordered, start: start + UInt64(index), depth: depth, tight: tight,
                items: [ProseItem(task: item.task, blocks: lead)])
            segments.append(NativeProsePlacement(segment: .richText([single]), indent: indent, markerColumn: column))
            if !rest.isEmpty {
                place(
                    rest, streaming: streaming && index == items.count - 1, indent: hang, theme: theme,
                    into: &segments)
            }
        }
    }

    /// Whether the segment starts with a heading.
    var leadsWithHeading: Bool {
        if case .richText(let blocks) = self, case .heading = blocks.first { return true }
        return false
    }

    /// Whether the segment ends with a heading.
    var endsWithHeading: Bool {
        if case .richText(let blocks) = self, case .heading = blocks.last { return true }
        return false
    }
}

/// A segment and where it stands.
public struct NativeProsePlacement: Equatable {
    public var segment: NativeProseSegment
    /// How far in from the margin it stands: a block in a list's item hangs
    /// from the item's words.
    public var indent: CGFloat
    /// A list item's marker column, when the item was split from its list:
    /// the whole list's, so its words line up with its siblings'.
    public var markerColumn: CGFloat?

    public init(segment: NativeProseSegment, indent: CGFloat = 0, markerColumn: CGFloat? = nil) {
        self.segment = segment
        self.indent = indent
        self.markerColumn = markerColumn
    }

    /// The space between two segments one under the other: a heading has
    /// more above it than below it, a rule stands apart, and everything
    /// else is a gap apart.
    public static func spacing(
        from above: NativeProsePlacement, to below: NativeProsePlacement, theme: NativeProseTheme
    ) -> CGFloat {
        if case .rule = above.segment { return theme.ruleSpacing }
        if case .rule = below.segment { return theme.ruleSpacing }
        if below.segment.leadsWithHeading { return theme.headingAbove }
        if above.segment.endsWithHeading { return theme.headingBelow }
        return theme.gap
    }
}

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
        // words beside it.
        let cap = max(48, min(room * 0.4, room / CGFloat(count)))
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

/// Shared AppKit/UIKit `NSAttributedString` builders for markdown prose and
/// syntax-highlighted code blocks.
public enum NativeText {
    /// The longest inline code span whose spaces hold too: a short command
    /// reads as one thing. A code span never breaks after a `$`, a `.` or a
    /// `{`, as the text engine would; it may break after a `/`, where a path
    /// or an address reads on, and a longer span at its spaces.
    static let unbrokenCode = 24

    /// U+2060, which keeps the characters either side of it on one line.
    static let joiner: Character = "\u{2060}"
    /// U+2028, a new line inside a paragraph: the paragraph's own line
    /// spacing, not the space between blocks.
    static let lineSeparator = "\u{2028}"
    /// U+200B, a place a line may break that draws nothing.
    static let breakable = "\u{200B}"

    /// Text drawn by these builders as it was written: the joiners that keep
    /// a short code span together taken out, and a line break inside a
    /// paragraph a newline again. What a copy, a reply's quote or a driver
    /// reads.
    public static func asWritten(_ drawn: String) -> String {
        guard drawn.contains(joiner) || drawn.contains(lineSeparator) || drawn.contains(breakable) else {
            return drawn
        }
        return drawn.replacingOccurrences(of: String(joiner), with: "")
            .replacingOccurrences(of: breakable, with: "")
            .replacingOccurrences(of: lineSeparator, with: "\n")
    }

    /// Drawn text as it was written, its look kept: what a rich copy puts
    /// on the pasteboard beside the words.
    public static func asWritten(_ drawn: NSAttributedString) -> NSAttributedString {
        let string = drawn.string as NSString
        guard drawn.string.contains(joiner) || drawn.string.contains(lineSeparator)
            || drawn.string.contains(breakable)
        else { return drawn }
        let out = NSMutableAttributedString(attributedString: drawn)
        var at = string.length - 1
        while at >= 0 {
            switch string.character(at: at) {
            case 0x2060, 0x200B: out.deleteCharacters(in: NSRange(location: at, length: 1))
            case 0x2028: out.replaceCharacters(in: NSRange(location: at, length: 1), with: "\n")
            default: break
            }
            at -= 1
        }
        return out
    }

    /// `text` without the joiners that hold code spans together, for a
    /// table's cell too narrow for its longest span: the span may break
    /// where the text engine would, and after a `.` or a `:` too, which it
    /// would not, so `localhost:3000` breaks before its port rather than
    /// inside it; never after a `$` or an opening bracket.
    public static func unjoined(_ text: NSAttributedString) -> NSAttributedString {
        guard text.string.contains(joiner) else { return text }
        let out = NSMutableAttributedString(attributedString: text)
        let string = out.string as NSString
        var at = string.length - 1
        while at >= 0 {
            if string.character(at: at) == 0x2060 {
                let before = at > 0 ? string.character(at: at - 1) : 0
                let after = at + 1 < string.length ? string.character(at: at + 1) : 0
                let opens = (before == 0x2E || before == 0x3A) && after != before
                // `$`, `(`, `<`, `[` and `{` stay with what they open.
                let leads = [0x24, 0x28, 0x3C, 0x5B, 0x7B].contains(before)
                if leads {
                    // keep the joiner
                } else if opens {
                    out.replaceCharacters(in: NSRange(location: at, length: 1), with: breakable)
                } else {
                    out.deleteCharacters(in: NSRange(location: at, length: 1))
                }
            }
            at -= 1
        }
        return out
    }

    /// A run's words as drawn: its line breaks inside the paragraph, and a
    /// short code span held on one line.
    static func drawn(_ run: InlineRun) -> String {
        var text = run.text.replacingOccurrences(of: "\n", with: lineSeparator)
        if run.code, text.count > 1 {
            let chars = Array(text)
            let long = chars.count > unbrokenCode
            var held = ""
            for (index, char) in chars.enumerated() {
                held.append(char)
                guard index + 1 < chars.count else { break }
                let next = chars[index + 1]
                if char == "/" && next != "/" { continue }
                if long && (char == " " || next == " ") { continue }
                held.append(joiner)
            }
            text = held
        }
        return text
    }

    /// Builds an `NSMutableAttributedString` for inline markdown runs.
    ///
    /// Strong and emphasised words are set at `font`'s size: a strong lead
    /// in a table's cell is never larger than the words after it.
    ///
    /// A file the agent named carries its ``FileLink/url`` and a dotted
    /// underline, in the ink of the words around it: prose names many, and a
    /// page of coloured links is hard to read. `files` is false where a tap
    /// means something else, such as picking an answer.
    public static func inline(
        _ runs: [InlineRun],
        font: NativeFont,
        boldFont: NativeFont? = nil,
        italicFont: NativeFont? = nil,
        boldItalicFont: NativeFont? = nil,
        ink: NativeColor,
        theme: NativeProseTheme,
        paragraphStyle: NSParagraphStyle,
        files: Bool = true
    ) -> NSMutableAttributedString {
        if runs.isEmpty {
            return NSMutableAttributedString()
        }
        let baseAttrs: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: ink,
            .paragraphStyle: paragraphStyle,
        ]
        if runs.count == 1, let only = runs.first,
            !only.strong, !only.emphasis, !only.strikethrough, !only.code, only.link == nil, only.file == nil
        {
            return NSMutableAttributedString(string: drawn(only), attributes: baseAttrs)
        }
        let result = NSMutableAttributedString()
        let sized = theme.faces(at: font)
        let resolvedBold = boldFont ?? sized.bold
        let resolvedItalic = italicFont ?? sized.italic
        let resolvedBoldItalic = boldItalicFont ?? sized.boldItalic
        for run in runs {
            guard !run.text.isEmpty else { continue }
            var attrs = baseAttrs
            if run.code {
                attrs[.font] = theme.monoFont.withSize(
                    theme.monoFont.pointSize * font.pointSize / theme.bodyFont.pointSize)
                attrs[.foregroundColor] = theme.codeInk
                // Code reads as the characters typed: the mono face's
                // kerning and ligatures would draw `://` as `: //`.
                attrs[.kern] = 0
                attrs[.ligature] = 0
            } else if run.strong && run.emphasis {
                attrs[.font] = resolvedBoldItalic
            } else if run.strong {
                attrs[.font] = resolvedBold
            } else if run.emphasis {
                attrs[.font] = resolvedItalic
            }
            if run.strikethrough {
                attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if let rawLink = run.link, let openable = OpenableLink(string: rawLink) {
                attrs[.link] = openable.url
                if theme.underlineLinks {
                    attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
                }
                if let linkColor = theme.linkColor {
                    attrs[.foregroundColor] = linkColor
                }
            }
            if files, let url = run.file?.url {
                attrs[.link] = url
                attrs[.underlineStyle] = NSUnderlineStyle([.single, .patternDot]).rawValue
                attrs[.underlineColor] = theme.tertiaryInk
            }
            result.append(NSAttributedString(string: drawn(run), attributes: attrs))
        }
        return result
    }

    /// Builds a combined `NSAttributedString` for a rich-text segment's blocks,
    /// returning both the string and each block's UTF-16 length (including its
    /// trailing `\n` separator when not last) for O(1) incremental tail updates.
    /// `markerColumn` is a split list item's whole list's.
    public static func richText(
        _ blocks: [ProseBlock],
        theme: NativeProseTheme,
        markerColumn: CGFloat? = nil
    ) -> (text: NSAttributedString, blockLengths: [Int]) {
        let out = NSMutableAttributedString()
        var lengths: [Int] = []
        lengths.reserveCapacity(blocks.count)
        for (index, block) in blocks.enumerated() {
            let startLen = out.length
            appendBlock(
                block,
                to: out,
                theme: theme,
                markerColumn: markerColumn,
                isFirst: index == 0,
                isLast: index == blocks.count - 1)
            if index < blocks.count - 1 {
                out.append(NSAttributedString(string: "\n"))
            }
            lengths.append(out.length - startLen)
        }
        return (out, lengths)
    }

    /// Incrementally updates `storage` when streaming appends tokens to a
    /// `.richText` segment, rebuilding only from the first differing block
    /// onward so TextKit preserves layout for all unchanged leading blocks.
    public static func updateRichText(
        storage: NSTextStorage,
        oldBlocks: [ProseBlock],
        oldLengths: [Int],
        newBlocks: [ProseBlock],
        theme: NativeProseTheme,
        markerColumn: CGFloat? = nil
    ) -> [Int] {
        var prefix = 0
        let limit = min(oldBlocks.count, newBlocks.count)
        while prefix < limit && oldBlocks[prefix] == newBlocks[prefix] {
            prefix += 1
        }
        // If blocks were added or removed right after the matched prefix, the
        // block at `prefix - 1` changed its `isLast` / trailing `\n` state, so
        // rebuild it too.
        let countChanged = oldBlocks.count != newBlocks.count
        if countChanged && prefix > 0 && (prefix == oldBlocks.count || prefix == newBlocks.count) {
            prefix -= 1
        }
        if prefix == oldBlocks.count && prefix == newBlocks.count {
            return oldLengths
        }
        var prefixUTF16 = 0
        for i in 0..<prefix {
            prefixUTF16 += oldLengths[i]
        }
        // Guard against any external length mismatch.
        if prefixUTF16 > storage.length {
            let rebuilt = richText(newBlocks, theme: theme, markerColumn: markerColumn)
            storage.beginEditing()
            storage.setAttributedString(rebuilt.text)
            storage.endEditing()
            return rebuilt.blockLengths
        }
        let tail = NSMutableAttributedString()
        var newLengths = Array(oldLengths.prefix(prefix))
        newLengths.reserveCapacity(newBlocks.count)
        for index in prefix..<newBlocks.count {
            let startLen = tail.length
            appendBlock(
                newBlocks[index],
                to: tail,
                theme: theme,
                markerColumn: markerColumn,
                isFirst: index == 0,
                isLast: index == newBlocks.count - 1)
            if index < newBlocks.count - 1 {
                tail.append(NSAttributedString(string: "\n"))
            }
            newLengths.append(tail.length - startLen)
        }
        storage.beginEditing()
        storage.replaceCharacters(
            in: NSRange(location: prefixUTF16, length: storage.length - prefixUTF16),
            with: tail)
        storage.endEditing()
        return newLengths
    }

    private static func appendBlock(
        _ block: ProseBlock,
        to out: NSMutableAttributedString,
        theme: NativeProseTheme,
        markerColumn: CGFloat?,
        isFirst: Bool,
        isLast: Bool
    ) {
        switch block {
        case .paragraph(let runs):
            let style = NSMutableParagraphStyle()
            style.lineSpacing = theme.lineSpacing
            style.paragraphSpacing = isLast ? 0 : theme.gap
            out.append(inline(runs, font: theme.bodyFont, ink: theme.ink, theme: theme, paragraphStyle: style))

        case .heading(let level, let runs):
            let font = theme.headingFont(level)
            let style = NSMutableParagraphStyle()
            style.lineSpacing = theme.lineSpacing
            // The block before ends a gap down; a heading adds the rest.
            style.paragraphSpacingBefore = isFirst ? 0 : theme.headingAbove - theme.gap
            style.paragraphSpacing = isLast ? 0 : theme.headingBelow
            out.append(inline(
                runs,
                font: font,
                boldFont: font,
                italicFont: font,
                boldItalicFont: font,
                ink: theme.headingInk(level),
                theme: theme,
                paragraphStyle: style))

        case .list(let ordered, let start, _, let tight, let items):
            appendList(
                ordered: ordered,
                start: start,
                tight: tight,
                items: items,
                indent: 0,
                column: markerColumn,
                theme: theme,
                trailing: isLast ? 0 : theme.gap,
                to: out)

        case .code, .quote, .table, .rule:
            break
        }
    }

    /// How wide a list's marker column is: its widest marker, and never
    /// narrower than a bullet's room, so a bulleted list's words start where
    /// a short numbered list's do.
    public static func markerColumn(_ markers: [String], theme: NativeProseTheme) -> CGFloat {
        let attrs: [NSAttributedString.Key: Any] = [.font: theme.markerFont]
        var widest = (0.8 * theme.size).rounded()
        for marker in markers {
            widest = max(widest, ceil((marker as NSString).size(withAttributes: attrs).width))
        }
        return widest
    }

    private static func appendList(
        ordered: Bool,
        start: UInt64,
        tight: Bool,
        items: [ProseItem],
        indent: CGFloat,
        column: CGFloat?,
        theme: NativeProseTheme,
        trailing: CGFloat,
        to out: NSMutableAttributedString
    ) {
        let markers = ProseText.markers(ordered: ordered, start: start, items: items)
        let markerAttrs: [NSAttributedString.Key: Any] = [
            .font: theme.markerFont,
            .foregroundColor: theme.secondaryInk,
        ]
        let markerEnd = indent + (column ?? markerColumn(markers, theme: theme))
        let textIndent = markerEnd + theme.markerGap
        let between = tight ? theme.tightItemSpacing : theme.gap

        func style(lastInList: Bool, marked: Bool) -> NSMutableParagraphStyle {
            let style = NSMutableParagraphStyle()
            style.lineSpacing = theme.lineSpacing
            style.paragraphSpacing = lastInList ? trailing : between
            style.headIndent = textIndent
            if marked {
                // The marker ends at the column's edge, numbers right-aligned;
                // the words start a gap after it.
                style.firstLineHeadIndent = indent
                style.tabStops = [
                    NSTextTab(textAlignment: .right, location: markerEnd),
                    NSTextTab(textAlignment: .left, location: textIndent),
                ]
            } else {
                style.firstLineHeadIndent = textIndent
            }
            return style
        }

        for (itemIndex, item) in items.enumerated() {
            let isLastItem = itemIndex == items.count - 1
            let itemInk = item.task == true ? theme.tertiaryInk : theme.ink
            var wroteMarker = false
            for (blockIndex, sub) in item.blocks.enumerated() {
                let isLastSub = isLastItem && blockIndex == item.blocks.count - 1
                switch sub {
                case .paragraph(let runs), .heading(_, let runs):
                    if out.length > 0 && (itemIndex > 0 || blockIndex > 0 || indent > 0) {
                        out.append(NSAttributedString(string: "\n"))
                    }
                    let paragraph = style(lastInList: isLastSub, marked: !wroteMarker)
                    if !wroteMarker {
                        var attrs = markerAttrs
                        attrs[.paragraphStyle] = paragraph
                        out.append(NSAttributedString(string: "\t\(markers[itemIndex])\t", attributes: attrs))
                        wroteMarker = true
                    }
                    out.append(inline(runs, font: theme.bodyFont, ink: itemInk, theme: theme, paragraphStyle: paragraph))
                case .list(let subOrdered, let subStart, _, let subTight, let subItems):
                    appendList(
                        ordered: subOrdered,
                        start: subStart,
                        tight: subTight,
                        items: subItems,
                        indent: textIndent,
                        column: nil,
                        theme: theme,
                        trailing: isLastSub ? trailing : between,
                        to: out)
                case .code, .quote, .table, .rule:
                    break
                }
            }
            if !wroteMarker {
                if out.length > 0 && (itemIndex > 0 || indent > 0) {
                    out.append(NSAttributedString(string: "\n"))
                }
                var attrs = markerAttrs
                attrs[.paragraphStyle] = style(lastInList: isLastItem, marked: true)
                out.append(NSAttributedString(string: "\t\(markers[itemIndex])", attributes: attrs))
            }
        }
    }

    /// Colours a fenced code block directly from `HighlightedCode`'s packed
    /// UTF-8 span triples in one pass without allocating `[CodeRun]` arrays.
    public static func highlightedCode(
        _ code: String,
        highlighted: HighlightedCode?,
        font: NativeFont,
        baseInk: NativeColor,
        lineSpacing: CGFloat,
        paragraphStyle: NSParagraphStyle? = nil,
        colour: (TokenKind) -> NativeColor?
    ) -> NSAttributedString {
        let spaced = NSMutableParagraphStyle()
        spaced.lineSpacing = lineSpacing
        let style = paragraphStyle ?? spaced
        let baseAttrs: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: baseInk,
            .paragraphStyle: style,
        ]
        let out = NSMutableAttributedString(string: code, attributes: baseAttrs)
        guard let highlighted, !highlighted.lines.isEmpty else { return out }

        let utf8 = code.utf8
        var lineIndex = 0
        var lineStartUTF8 = utf8.startIndex
        var lineStartUTF16 = 0
        let totalUTF16 = out.length

        while lineIndex < highlighted.lines.count && lineStartUTF16 <= totalUTF16 {
            var lineEndUTF8 = lineStartUTF8
            while lineEndUTF8 < utf8.endIndex && utf8[lineEndUTF8] != 0x0A {
                utf8.formIndex(after: &lineEndUTF8)
            }
            let fullLineUTF16Count = code[lineStartUTF8..<lineEndUTF8].utf16.count
            // `highlight` strips a trailing `\r` before `\n`, so hash and match
            // spans against the CR-stripped slice while still advancing UTF-16
            // offsets across the full CRLF line.
            var contentEndUTF8 = lineEndUTF8
            if contentEndUTF8 > lineStartUTF8 {
                let beforeEnd = utf8.index(before: contentEndUTF8)
                if utf8[beforeEnd] == 0x0D {
                    contentEndUTF8 = beforeEnd
                }
            }
            let lineUTF8Count = utf8.distance(from: lineStartUTF8, to: contentEndUTF8)
            let lineSlice = code[lineStartUTF8..<contentEndUTF8]
            let lineUTF16Count = lineSlice.utf16.count
            let spans = highlighted.lines[lineIndex]
            if !spans.isEmpty,
                lineIndex < highlighted.hashes.count,
                lineUTF8Count > 0,
                HighlightedCode.lineHash(String(lineSlice)) == highlighted.hashes[lineIndex]
            {
                let isAscii = lineUTF8Count == lineUTF16Count
                var i = 0
                while i + 2 < spans.count {
                    let sByte = Int(spans[i])
                    let eByte = Int(spans[i + 1])
                    let kind = HighlightedCode.tokenKind(spans[i + 2])
                    i += 3
                    guard sByte >= 0, eByte > sByte, eByte <= lineUTF8Count,
                        let tokenColor = colour(kind)
                    else { continue }
                    let sUTF16: Int
                    let eUTF16: Int
                    if isAscii {
                        sUTF16 = sByte
                        eUTF16 = eByte
                    } else {
                        let sIdx = utf8.index(lineStartUTF8, offsetBy: sByte)
                        let eIdx = utf8.index(sIdx, offsetBy: eByte - sByte)
                        sUTF16 = code[lineStartUTF8..<sIdx].utf16.count
                        eUTF16 = sUTF16 + code[sIdx..<eIdx].utf16.count
                    }
                    out.addAttribute(
                        .foregroundColor,
                        value: tokenColor,
                        range: NSRange(location: lineStartUTF16 + sUTF16, length: eUTF16 - sUTF16))
                }
            }
            lineIndex += 1
            if lineEndUTF8 == utf8.endIndex { break }
            lineStartUTF8 = utf8.index(after: lineEndUTF8)
            lineStartUTF16 += fullLineUTF16Count + 1
        }
        return out
    }
}

#endif
