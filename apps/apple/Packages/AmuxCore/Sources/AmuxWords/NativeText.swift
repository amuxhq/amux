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

/// Typography and ink palette for building native `NSAttributedString` prose
/// and syntax-highlighted code shared between AppKit (Mac) and UIKit (iOS).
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
    public var lineSpacing: CGFloat
    public var blockSpacing: CGFloat
    public var listItemSpacing: CGFloat
    public var headingTopSpacing: CGFloat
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
        ink: NativeColor,
        headingInk: NativeColor,
        secondaryInk: NativeColor,
        tertiaryInk: NativeColor,
        codeInk: NativeColor,
        linkColor: NativeColor? = nil,
        lineSpacing: CGFloat = 6,
        blockSpacing: CGFloat = 10,
        listItemSpacing: CGFloat = 4,
        headingTopSpacing: CGFloat = 6,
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
        self.ink = ink
        self.headingInk = headingInk
        self.secondaryInk = secondaryInk
        self.tertiaryInk = tertiaryInk
        self.codeInk = codeInk
        self.linkColor = linkColor
        self.lineSpacing = lineSpacing
        self.blockSpacing = blockSpacing
        self.listItemSpacing = listItemSpacing
        self.headingTopSpacing = headingTopSpacing
        self.underlineLinks = underlineLinks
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
        var segments: [NativeProseSegment] = []
        var pending: [ProseBlock] = []
        func flush() {
            guard !pending.isEmpty else { return }
            segments.append(.richText(pending))
            pending.removeAll(keepingCapacity: true)
        }
        for (index, block) in blocks.enumerated() {
            let isLast = index == blocks.count - 1
            switch block {
            case .paragraph, .heading:
                pending.append(block)
            case .list(_, _, _, let items):
                if Self.canFlattenList(items) {
                    pending.append(block)
                } else {
                    flush()
                    // A list containing code blocks, quotes, tables, or rules
                    // flattens its text items and splits rich sub-blocks inline.
                    Self.appendComplexList(block, streaming: streaming && isLast, into: &segments)
                }
            case .quote(let inner):
                flush()
                segments.append(.quote(inner))
            case .code(let language, let code, let closed):
                flush()
                segments.append(.code(
                    language: language.isEmpty ? nil : language,
                    text: code,
                    streaming: streaming && isLast && !closed))
            case .table(let alignments, let header, let rows):
                flush()
                segments.append(.table(alignments: alignments, header: header, rows: rows))
            case .rule:
                flush()
                segments.append(.rule)
            }
        }
        flush()
        return segments
    }

    private static func canFlattenList(_ items: [ProseItem]) -> Bool {
        for item in items {
            for block in item.blocks {
                switch block {
                case .paragraph, .heading:
                    continue
                case .list(_, _, _, let nested):
                    if !canFlattenList(nested) { return false }
                case .code, .quote, .table, .rule:
                    return false
                }
            }
        }
        return true
    }

    private static func appendComplexList(
        _ listBlock: ProseBlock, streaming: Bool, into segments: inout [NativeProseSegment]
    ) {
        guard case .list(let ordered, let start, let depth, let items) = listBlock else { return }
        let markers = ProseText.markers(ordered: ordered, start: start, items: items)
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
            if !lead.isEmpty {
                let single = ProseBlock.list(
                    ordered: ordered, start: start + UInt64(index), depth: depth,
                    items: [ProseItem(task: item.task, blocks: lead)])
                segments.append(.richText([single]))
            } else if !markers[index].isEmpty {
                let single = ProseBlock.list(
                    ordered: ordered, start: start + UInt64(index), depth: depth,
                    items: [ProseItem(task: item.task, blocks: [])])
                segments.append(.richText([single]))
            }
            if !rest.isEmpty {
                segments.append(contentsOf: partition(rest, streaming: streaming && index == items.count - 1))
            }
        }
    }
}

/// Shared AppKit/UIKit `NSAttributedString` builders for markdown prose and
/// syntax-highlighted code blocks.
public enum NativeText {
    /// Builds an `NSMutableAttributedString` for inline markdown runs.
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
            return NSMutableAttributedString(string: only.text, attributes: baseAttrs)
        }
        let result = NSMutableAttributedString()
        let resolvedBold = boldFont ?? theme.boldFont
        let resolvedItalic = italicFont ?? theme.italicFont
        let resolvedBoldItalic = boldItalicFont ?? theme.boldItalicFont
        for run in runs {
            guard !run.text.isEmpty else { continue }
            var attrs = baseAttrs
            if run.code {
                attrs[.font] = theme.monoFont.withSize(
                    theme.monoFont.pointSize * font.pointSize / theme.bodyFont.pointSize)
                attrs[.foregroundColor] = theme.codeInk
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
            result.append(NSAttributedString(string: run.text, attributes: attrs))
        }
        return result
    }

    /// Builds a combined `NSAttributedString` for a rich-text segment's blocks,
    /// returning both the string and each block's UTF-16 length (including its
    /// trailing `\n` separator when not last) for O(1) incremental tail updates.
    public static func richText(
        _ blocks: [ProseBlock],
        theme: NativeProseTheme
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
        theme: NativeProseTheme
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
            let rebuilt = richText(newBlocks, theme: theme)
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
        isFirst: Bool,
        isLast: Bool
    ) {
        switch block {
        case .paragraph(let runs):
            let style = NSMutableParagraphStyle()
            style.lineSpacing = theme.lineSpacing
            style.paragraphSpacing = isLast ? 0 : theme.blockSpacing
            out.append(inline(runs, font: theme.bodyFont, ink: theme.ink, theme: theme, paragraphStyle: style))

        case .heading(let level, let runs):
            let font: NativeFont = switch level {
            case ...1: theme.heading1Font
            case 2: theme.heading2Font
            default: theme.heading3Font
            }
            let style = NSMutableParagraphStyle()
            style.lineSpacing = theme.lineSpacing
            style.paragraphSpacingBefore = isFirst ? 0 : theme.headingTopSpacing
            style.paragraphSpacing = isLast ? 0 : theme.blockSpacing
            out.append(inline(
                runs,
                font: font,
                boldFont: font,
                italicFont: font,
                boldItalicFont: font,
                ink: theme.headingInk,
                theme: theme,
                paragraphStyle: style))

        case .list(let ordered, let start, _, let items):
            appendList(
                ordered: ordered,
                start: start,
                items: items,
                indentLevel: 0,
                theme: theme,
                isLastBlock: isLast,
                to: out)

        case .code, .quote, .table, .rule:
            break
        }
    }

    private static func appendList(
        ordered: Bool,
        start: UInt64,
        items: [ProseItem],
        indentLevel: Int,
        theme: NativeProseTheme,
        isLastBlock: Bool,
        to out: NSMutableAttributedString
    ) {
        let markers = ProseText.markers(ordered: ordered, start: start, items: items)
        let markerAttrs: [NSAttributedString.Key: Any] = [
            .font: theme.bodyFont,
            .foregroundColor: theme.secondaryInk,
        ]
        var maxMarkerWidth: CGFloat = 12
        for marker in markers {
            let w = (marker as NSString).size(withAttributes: markerAttrs).width
            if w > maxMarkerWidth { maxMarkerWidth = w }
        }
        let baseIndent = CGFloat(indentLevel) * 20
        let markerGap: CGFloat = 6
        let textIndent = baseIndent + ceil(maxMarkerWidth) + markerGap

        for (itemIndex, item) in items.enumerated() {
            let isLastItem = itemIndex == items.count - 1
            let itemInk = item.task == true ? theme.tertiaryInk : theme.ink
            var wroteMarker = false
            for (blockIndex, sub) in item.blocks.enumerated() {
                let isLastSub = isLastItem && blockIndex == item.blocks.count - 1
                let trailingSpace: CGFloat = isLastSub
                    ? (isLastBlock ? 0 : theme.blockSpacing)
                    : theme.listItemSpacing
                switch sub {
                case .paragraph(let runs), .heading(_, let runs):
                    if out.length > 0 && (itemIndex > 0 || blockIndex > 0 || indentLevel > 0) {
                        out.append(NSAttributedString(string: "\n"))
                    }
                    let style = NSMutableParagraphStyle()
                    style.lineSpacing = theme.lineSpacing
                    style.paragraphSpacing = trailingSpace
                    style.headIndent = textIndent
                    if !wroteMarker {
                        style.firstLineHeadIndent = baseIndent
                        style.tabStops = [NSTextTab(textAlignment: .left, location: textIndent)]
                        var mAttrs = markerAttrs
                        mAttrs[.paragraphStyle] = style
                        out.append(NSAttributedString(string: "\(markers[itemIndex])\t", attributes: mAttrs))
                        wroteMarker = true
                    } else {
                        style.firstLineHeadIndent = textIndent
                    }
                    out.append(inline(runs, font: theme.bodyFont, ink: itemInk, theme: theme, paragraphStyle: style))
                case .list(let subOrdered, let subStart, _, let subItems):
                    appendList(
                        ordered: subOrdered,
                        start: subStart,
                        items: subItems,
                        indentLevel: indentLevel + 1,
                        theme: theme,
                        isLastBlock: isLastBlock && isLastSub,
                        to: out)
                case .code, .quote, .table, .rule:
                    break
                }
            }
            if !wroteMarker {
                if out.length > 0 && (itemIndex > 0 || indentLevel > 0) {
                    out.append(NSAttributedString(string: "\n"))
                }
                let style = NSMutableParagraphStyle()
                style.lineSpacing = theme.lineSpacing
                style.paragraphSpacing = isLastItem ? (isLastBlock ? 0 : theme.blockSpacing) : theme.listItemSpacing
                style.firstLineHeadIndent = baseIndent
                style.headIndent = textIndent
                var mAttrs = markerAttrs
                mAttrs[.paragraphStyle] = style
                out.append(NSAttributedString(string: markers[itemIndex], attributes: mAttrs))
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
