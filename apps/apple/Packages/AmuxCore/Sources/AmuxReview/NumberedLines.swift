#if canImport(UIKit) || canImport(AppKit)
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import AmuxValues
import AmuxWords

/// Lays out a file's lines with their numbers in a gutter, measured and
/// wrapped as a review's are, drawing the numbers, the marks on what changed
/// and the band on the picked lines only for what is on screen.
///
/// One text view holds the whole file, so it can be selected and searched
/// across lines, and lays out what it shows rather than all of it, so a file
/// of megabytes opens at once.
public final class NumberedLines: NSLayoutManager, NSLayoutManagerDelegate {
    public struct Look {
        public var font: NativeFont
        public var number: NativeFont
        public var ink: NativeColor
        /// The lines the person picked: their band, their edge and their
        /// numbers.
        public var picked: NativeColor
        /// How much of it their band is washed with.
        public var wash: CGFloat
        public var added: NativeColor
        public var removed: NativeColor

        public init(
            font: NativeFont, number: NativeFont, ink: NativeColor, picked: NativeColor, wash: CGFloat,
            added: NativeColor, removed: NativeColor
        ) {
            self.font = font
            self.number = number
            self.ink = ink
            self.picked = picked
            self.wash = wash
            self.added = added
            self.removed = removed
        }
    }

    public private(set) var look: Look?
    public private(set) var metrics: CodeMetrics?
    /// The lines picked, counted from 1.
    public var picked: ClosedRange<Int>?
    /// Which lines the agent changed.
    public var marks: FileMarks?
    /// Where each line starts, in UTF-16 units.
    public private(set) var starts: [Int] = [0]
    private var baseline: CGFloat = 0
    private var colours: (code: HighlightedCode, ink: (TokenKind) -> NativeColor?)?
    #if canImport(UIKit)
    /// Which stretches of ``stretch`` lines have their colours.
    private var coloured = Set<Int>()
    private static let stretch = 32
    private var recolouring = false
    #else
    /// The line last drawn, and its colours.
    private var inked: (line: Int, tokens: [(range: NSRange, ink: NativeColor)]) = (0, [])
    #endif

    public override init() {
        super.init()
        allowsNonContiguousLayout = true
        delegate = self
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    /// Takes the lines of `text`, which the storage is about to hold, to be
    /// drawn in `look` with the code at `size`.
    public func count(_ text: String, look: Look, size: CGFloat, compact: Bool) {
        var starts = [0]
        var at = 0
        for unit in text.utf16 {
            at += 1
            if unit == 0x0A { starts.append(at) }
        }
        // The newline a file ends with starts no line of its own.
        if starts.count > 1, starts.last == at { starts.removeLast() }
        self.starts = starts
        self.look = look
        let metrics = CodeMetrics(
            size: size, font: look.font as CTFont, digits: String(starts.count).count, compact: compact)
        self.metrics = metrics
        baseline = ReviewGlyphTable.baseline(in: metrics.lineHeight, font: look.font as CTFont)
        #if canImport(UIKit)
        coloured = []
        #else
        inked = (0, [])
        #endif
    }

    /// Colours the text from `code` as its lines are reached. A file's
    /// colours are thousands of attributes: set on all of it at once they
    /// hold up the page, and most of it is never reached.
    public func colour(_ code: HighlightedCode?, _ ink: @escaping (TokenKind) -> NativeColor?) {
        colours = code.map { ($0, ink) }
        #if canImport(UIKit)
        coloured = []
        #else
        inked = (0, [])
        #endif
    }

    /// The colours in line `number`, as ranges of the whole text.
    private func tokens(ofLine number: Int) -> [(range: NSRange, ink: NativeColor)] {
        guard let colours, let text = textStorage, starts.indices.contains(number - 1) else { return [] }
        let start = starts[number - 1]
        let end = number < starts.count ? starts[number] : text.length
        guard start < end, end <= text.length else { return [] }
        var line = Substring(text.mutableString.substring(with: NSRange(location: start, length: end - start)))
        line.makeContiguousUTF8()
        while line.last?.isNewline == true { line = line.dropLast() }
        var tokens: [(range: NSRange, ink: NativeColor)] = []
        colours.code.tokens(of: line, at: number - 1) { token, kind in
            guard let ink = colours.ink(kind) else { return }
            tokens.append((NSRange(location: start + token.location, length: token.length), ink))
        }
        return tokens
    }

    #if canImport(UIKit)
    /// Colours move nothing, so setting them only draws the lines again.
    /// Laid out again as after any other edit, every stretch reached would
    /// hold the scroll up while the text view measured itself.
    public override func processEditing(
        for text: NSTextStorage, edited: NSTextStorage.EditActions, range: NSRange, changeInLength delta: Int,
        invalidatedRange: NSRange
    ) {
        guard !recolouring else { return }
        super.processEditing(
            for: text, edited: edited, range: range, changeInLength: delta, invalidatedRange: invalidatedRange)
    }

    /// Colours the lines between `top` and `bottom` of `container`, and a
    /// page either side of them, which are about to be drawn.
    public func colour(from top: CGFloat, to bottom: CGFloat, in container: NSTextContainer) {
        guard colours != nil, let text = textStorage, text.length > 0 else { return }
        let page = bottom - top
        let seen = glyphRange(
            forBoundingRectWithoutAdditionalLayout: CGRect(
                x: 0, y: top - page, width: container.size.width, height: page * 3), in: container)
        guard seen.length > 0 else { return }
        let range = characterRange(forGlyphRange: seen, actualGlyphRange: nil)
        let first = (line(at: range.location) - 1) / Self.stretch
        let last = (line(at: range.upperBound - 1) - 1) / Self.stretch
        for stretch in first...last where coloured.insert(stretch).inserted {
            recolouring = true
            text.beginEditing()
            for number in stretch * Self.stretch + 1...min((stretch + 1) * Self.stretch, starts.count) {
                for token in tokens(ofLine: number) {
                    text.addAttribute(.foregroundColor, value: token.ink, range: token.range)
                }
            }
            text.endEditing()
            recolouring = false
            let from = starts[stretch * Self.stretch]
            let next = (stretch + 1) * Self.stretch
            let to = next < starts.count ? starts[next] : text.length
            invalidateDisplay(forCharacterRange: NSRange(location: from, length: to - from))
        }
    }
    #else
    /// The colours of the characters from `index` on, asked for as they are
    /// drawn.
    public func layoutManager(
        _ layoutManager: NSLayoutManager, shouldUseTemporaryAttributes attributes: [NSAttributedString.Key: Any],
        forDrawingToScreen: Bool, atCharacterIndex index: Int, effectiveRange: NSRangePointer?
    ) -> [NSAttributedString.Key: Any]? {
        guard colours != nil else { return attributes }
        let number = line(at: index)
        if inked.line != number { inked = (number, tokens(ofLine: number)) }
        let next = inked.tokens.first { $0.range.upperBound > index }
        let end = number < starts.count ? starts[number] : textStorage?.length ?? index + 1
        guard let next, next.range.location <= index else {
            effectiveRange?.pointee = NSRange(location: index, length: (next?.range.location ?? end) - index)
            return attributes
        }
        effectiveRange?.pointee = NSRange(location: index, length: next.range.upperBound - index)
        return attributes.merging([.foregroundColor: next.ink]) { $1 }
    }
    #endif

    public var gutter: CGFloat { metrics?.gutter ?? 0 }

    /// Sets every line of `text` to start past the gutter and go on under
    /// its own indentation. Indentation deeper than the page has room for is
    /// drawn as deep as it has: the spaces are there to copy, at no width.
    public func indent(_ text: NSMutableAttributedString) {
        guard let metrics else { return }
        let whole = text.string as NSString
        let none = NativeFont.systemFont(ofSize: 0.01)
        var styles: [Int: NSParagraphStyle] = [:]
        func style(_ columns: Int) -> NSParagraphStyle {
            if let made = styles[columns] { return made }
            let style = NSMutableParagraphStyle()
            style.firstLineHeadIndent = metrics.gutter
            style.headIndent = metrics.x(min(columns, metrics.indentCap) + CodeWrap.hang)
            style.tailIndent = -metrics.trailing
            style.tabStops = []
            style.defaultTabInterval = metrics.advance * CGFloat(CodeWrap.tab)
            styles[columns] = style
            return style
        }
        // Lines in a row mostly share their indentation, so their style is
        // set on all of them at once.
        var from = 0
        var columns = 0
        for (index, start) in starts.enumerated() {
            var at = start
            var deep = 0
            while at < whole.length {
                let unit = whole.character(at: at)
                guard unit == 0x20 || unit == 0x09 else { break }
                if deep >= metrics.indentCap { break }
                deep += unit == 0x09 ? CodeWrap.tab : 1
                at += 1
            }
            if deep >= metrics.indentCap {
                var end = at
                while end < whole.length, [0x20, 0x09].contains(whole.character(at: end)) { end += 1 }
                if end > at { text.addAttribute(.font, value: none, range: NSRange(location: at, length: end - at)) }
            }
            if index == 0 {
                columns = deep
            } else if deep != columns {
                text.addAttribute(.paragraphStyle, value: style(columns), range: NSRange(location: from, length: start - from))
                from = start
                columns = deep
            }
        }
        if text.length > from {
            text.addAttribute(
                .paragraphStyle, value: style(columns), range: NSRange(location: from, length: text.length - from))
        }
    }

    public func layoutManager(
        _ layoutManager: NSLayoutManager, shouldSetLineFragmentRect rect: UnsafeMutablePointer<CGRect>,
        lineFragmentUsedRect used: UnsafeMutablePointer<CGRect>, baselineOffset: UnsafeMutablePointer<CGFloat>,
        in container: NSTextContainer, forGlyphRange glyphs: NSRange
    ) -> Bool {
        guard let metrics else { return false }
        rect.pointee.size.height = metrics.lineHeight
        used.pointee.size.height = metrics.lineHeight
        baselineOffset.pointee = baseline
        return true
    }

    /// A line whose first word is longer than the page breaks inside that
    /// word, rather than leaving its indentation alone on a row of its own.
    public func layoutManager(_ layoutManager: NSLayoutManager, shouldBreakLineByWordBeforeCharacterAt index: Int) -> Bool {
        guard let text = textStorage?.mutableString else { return true }
        for at in starts[line(at: index) - 1]..<index where ![0x20, 0x09].contains(text.character(at: at)) { return true }
        return false
    }

    /// The line, counted from 1, that holds the character at `index`.
    public func line(at index: Int) -> Int {
        var low = 0
        var high = starts.count
        while low < high {
            let middle = (low + high) / 2
            if starts[middle] <= index { low = middle + 1 } else { high = middle }
        }
        return max(1, low)
    }

    /// The line at height `y` of `container`, and the top of its first row.
    public func line(atY y: CGFloat, in container: NSTextContainer) -> (line: Int, top: CGFloat)? {
        guard let length = textStorage?.length, length > 0 else { return nil }
        ensureLayout(forBoundingRect: CGRect(x: 0, y: y, width: container.size.width, height: 1), in: container)
        let glyph = glyphIndex(for: CGPoint(x: 0, y: y), in: container)
        let line = line(at: characterIndexForGlyph(at: glyph))
        return rect(ofLine: line).map { (line, $0.minY) }
    }

    /// Where line `number`'s first row is, laid out as needed to know.
    public func rect(ofLine number: Int) -> CGRect? {
        guard starts.indices.contains(number - 1), let length = textStorage?.length, length > 0 else { return nil }
        let glyph = glyphIndexForCharacter(at: min(starts[number - 1], length - 1))
        return lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
    }

    public override func drawBackground(forGlyphRange glyphs: NSRange, at origin: CGPoint) {
        super.drawBackground(forGlyphRange: glyphs, at: origin)
        guard let look, let metrics, glyphs.length > 0 else { return }
        func fill(_ colour: NativeColor, _ rect: CGRect) {
            colour.setFill()
            #if canImport(UIKit)
            UIRectFillUsingBlendMode(rect, .normal)
            #else
            rect.fill(using: .sourceOver)
            #endif
        }
        let plain: [NSAttributedString.Key: Any] = [.font: look.number, .foregroundColor: look.ink]
        let lit: [NSAttributedString.Key: Any] = [.font: look.number, .foregroundColor: look.picked]
        enumerateLineFragments(forGlyphRange: glyphs) { rect, _, _, range, _ in
            let character = self.characterIndexForGlyph(at: range.location)
            let line = self.line(at: character)
            let picked = self.picked?.contains(line) == true
            let y = rect.minY + origin.y
            if picked {
                fill(look.picked.withAlphaComponent(look.wash), CGRect(x: 0, y: y, width: origin.x + rect.width, height: rect.height))
                fill(look.picked, CGRect(x: 0, y: y, width: 2, height: rect.height))
            }
            let first = self.starts[line - 1] == character
            let bar = origin.x + metrics.gutter - 8
            switch self.marks?.mark(line: line) {
            case .changed: fill(look.added, CGRect(x: bar, y: y, width: 3, height: rect.height))
            case .removedBefore: if first { fill(look.removed, CGRect(x: bar, y: y - 4, width: 3, height: 8)) }
            case nil: break
            }
            // A wrapped line has its number on its first row alone.
            guard first else { return }
            let number = String(line) as NSString
            let attributes = picked ? lit : plain
            let width = number.size(withAttributes: attributes).width
            number.draw(
                at: CGPoint(x: origin.x + metrics.numberEdge - width, y: y + self.baseline - look.number.ascender),
                withAttributes: attributes)
        }
    }
}
#endif
