#if canImport(UIKit) || canImport(AppKit)
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import AmuxValues

/// Lays out a file's lines with their numbers in a gutter, drawing the
/// numbers and the tint on the lines a link named only for what is on
/// screen.
///
/// One text view holds the whole file, so it can be selected and searched
/// across lines, and lays out what it shows rather than all of it, so a file
/// of megabytes opens at once.
public final class NumberedLines: NSLayoutManager {
    public struct Look {
        public var font: NativeFont
        public var ink: NativeColor
        /// The number of a line the link named.
        public var namedInk: NativeColor
        /// Behind the lines the link named.
        public var tint: NativeColor

        public init(font: NativeFont, ink: NativeColor, namedInk: NativeColor, tint: NativeColor) {
            self.font = font
            self.ink = ink
            self.namedInk = namedInk
            self.tint = tint
        }
    }

    public var look: Look?
    /// The lines the link named, counted from 1.
    public private(set) var named: ClosedRange<Int>?
    /// Where each line starts, in UTF-16 units.
    public private(set) var starts: [Int] = [0]

    public override init() {
        super.init()
        allowsNonContiguousLayout = true
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    /// Takes the lines of `text`, which the storage is about to hold.
    public func count(_ text: String, named line: UInt32?, to last: UInt32?) {
        var starts = [0]
        var at = 0
        for unit in text.utf16 {
            at += 1
            if unit == 0x0A { starts.append(at) }
        }
        // The newline a file ends with starts no line of its own.
        if starts.count > 1, starts.last == at { starts.removeLast() }
        self.starts = starts
        named = line.flatMap { line in
            let first = Int(line)
            guard first >= 1, first <= starts.count else { return nil }
            return first...min(max(first, last.map(Int.init) ?? first), starts.count)
        }
    }

    /// How wide the gutter is for these lines in `look`'s font.
    public var gutter: CGFloat {
        guard look != nil else { return 0 }
        return ceil(characterWidth * CGFloat(max(2, String(starts.count).count))) + 12
    }

    private var characterWidth: CGFloat {
        guard let look else { return 0 }
        return ("0" as NSString).size(withAttributes: [.font: look.font]).width
    }

    /// How the text is set so its gutter stays clear: every row of a wrapped
    /// line starts past it, and tabs count four columns from there.
    public var paragraphStyle: NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 2
        style.firstLineHeadIndent = gutter
        style.headIndent = gutter
        let tab = characterWidth * 4
        style.tabStops = (1...16).map { NSTextTab(textAlignment: .left, location: gutter + tab * CGFloat($0)) }
        style.defaultTabInterval = tab
        return style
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

    /// Where line `number` is, laid out as needed to know.
    public func rect(ofLine number: Int) -> CGRect? {
        guard starts.indices.contains(number - 1), let length = textStorage?.length, length > 0 else { return nil }
        let glyph = glyphIndexForCharacter(at: min(starts[number - 1], length - 1))
        return lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
    }

    public override func drawBackground(forGlyphRange glyphs: NSRange, at origin: CGPoint) {
        super.drawBackground(forGlyphRange: glyphs, at: origin)
        guard let look, glyphs.length > 0 else { return }
        let gutter = gutter
        enumerateLineFragments(forGlyphRange: glyphs) { rect, _, _, range, _ in
            let character = self.characterIndexForGlyph(at: range.location)
            let line = self.line(at: character)
            let isNamed = self.named?.contains(line) == true
            if isNamed {
                look.tint.setFill()
                let band = CGRect(
                    x: origin.x, y: rect.minY + origin.y, width: rect.width, height: rect.height)
                #if canImport(UIKit)
                UIRectFillUsingBlendMode(band, .normal)
                #else
                band.fill(using: .sourceOver)
                #endif
            }
            // A wrapped line has its number on its first row alone.
            guard self.starts[line - 1] == character else { return }
            let number = String(line) as NSString
            let attributes: [NSAttributedString.Key: Any] = [
                .font: look.font, .foregroundColor: isNamed ? look.namedInk : look.ink,
            ]
            let size = number.size(withAttributes: attributes)
            number.draw(
                at: CGPoint(x: origin.x + gutter - 10 - size.width, y: rect.minY + origin.y),
                withAttributes: attributes)
        }
    }
}
#endif
