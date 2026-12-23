import AmuxValues
import AmuxWords
import CoreGraphics
import CoreText
import Foundation

/// The faces a review is set in.
public struct ReviewFaces {
    public let code: CTFont
    /// A line's number, a little smaller than its code.
    public let number: CTFont
    /// A file's name in its head.
    public let name: CTFont
    /// Words beside it, and everything in a break but its place.
    public let words: CTFont
    /// Counts, every digit one width.
    public let digits: CTFont
    /// Where a break sits, which is named in code.
    public let place: CTFont

    public init(code: CTFont, number: CTFont, name: CTFont, words: CTFont, digits: CTFont, place: CTFont) {
        self.code = code
        self.number = number
        self.name = name
        self.words = words
        self.digits = digits
        self.place = place
    }
}

/// The colours a review is drawn in, worked out once for an appearance.
///
/// Green and red are only ever what changed, and blue only what the person
/// picked or wrote; a file's marks and buttons are in the text's own ink.
/// Washes are mixed with the ground beforehand, so the page draws opaque.
public struct ReviewInk {
    public let dark: Bool
    public let ground: CGColor
    public let line: CGColor
    public let band: CGColor
    public let text: CGColor
    public let secondary: CGColor
    public let tertiary: CGColor
    public let accent: CGColor
    public let added: CGColor
    public let removed: CGColor
    public let syntax: [TokenKind: CGColor]
    let hover: CGColor
    private let addedWash: CGColor
    private let removedWash: CGColor
    let addedMark: CGColor
    let removedMark: CGColor
    public let picked: CGColor
    private let fresh: CGColor

    public init(
        dark: Bool, ground: CGColor, line: CGColor, hover: CGColor, text: CGColor, secondary: CGColor,
        tertiary: CGColor, accent: CGColor, added: CGColor, removed: CGColor, syntax: [TokenKind: CGColor]
    ) {
        func mixed(_ colour: CGColor, _ alpha: CGFloat, over base: CGColor) -> CGColor {
            ReviewColorBlend.blendOpaqueSRGB(over: base, foreground: colour, alphaOverride: alpha)
        }
        self.dark = dark
        self.ground = ground
        self.line = ReviewColorBlend.blendOpaqueSRGB(over: ground, foreground: line)
        self.band = ReviewColorBlend.blendOpaqueSRGB(over: ground, foreground: hover)
        self.hover = hover
        self.text = text
        self.secondary = secondary
        self.tertiary = tertiary
        self.accent = accent
        self.added = added
        self.removed = removed
        self.syntax = syntax
        addedWash = mixed(added, dark ? 0.11 : 0.08, over: ground)
        removedWash = mixed(removed, dark ? 0.12 : 0.07, over: ground)
        addedMark = mixed(added, dark ? 0.28 : 0.2, over: addedWash)
        removedMark = mixed(removed, dark ? 0.3 : 0.18, over: removedWash)
        picked = mixed(accent, dark ? 0.2 : 0.12, over: ground)
        fresh = mixed(text, dark ? 0.14 : 0.08, over: ground)
    }

    /// What a line of code is drawn on. `fresh` is how newly it was opened,
    /// from 1 just now to 0.
    func wash(_ kind: LineKind, picked: Bool, hovered: Bool, fresh: CGFloat) -> CGColor? {
        if picked { return self.picked }
        let base: CGColor? = switch kind {
        case .added: addedWash
        case .removed: removedWash
        case .context: nil
        }
        if fresh > 0 {
            return ReviewColorBlend.blendOpaqueSRGB(
                over: base ?? ground, foreground: self.fresh, alphaOverride: fresh)
        }
        guard hovered else { return base }
        return ReviewColorBlend.blendOpaqueSRGB(over: base ?? ground, foreground: hover)
    }
}

/// Draws a review's rows, alike on the Mac and the phone, into a context
/// whose y grows downwards.
@MainActor
public struct ReviewPainter {
    public let faces: ReviewFaces
    public let ink: ReviewInk
    public let metrics: CodeMetrics
    /// A phone's page: bigger to touch, and two lines to a file's head.
    public let compact: Bool
    public let headHeight: CGFloat
    public let breakHeight: CGFloat
    /// A row of words: lines on their way, or why there are none.
    public let noteHeight: CGFloat
    private let page: CodeWrap.Page
    private let numbers: ReviewGlyphTable
    private let codeBaseline: CGFloat
    private let lines: ReviewLineCache

    /// `lines` keeps the code laid out between one drawing and the next.
    public init(
        faces: ReviewFaces, ink: ReviewInk, metrics: CodeMetrics, width: CGFloat, compact: Bool,
        lines: ReviewLineCache
    ) {
        self.faces = faces
        self.ink = ink
        self.metrics = metrics
        self.compact = compact
        self.lines = lines
        // A phone's rows grow with its text.
        headHeight = compact ? max(52, Self.height(faces.name) + Self.height(faces.words) + 14) : 36
        breakHeight = compact ? max(44, Self.height(faces.words) + 20) : 30
        noteHeight = compact ? max(44, Self.height(faces.words) + 20) : 30
        page = metrics.page(width: width)
        numbers = ReviewGlyphTable(font: faces.number)
        codeBaseline = ReviewGlyphTable.baseline(in: metrics.lineHeight, font: faces.code)
        lines.set(
            ReviewLineCache.Style(
                font: faces.code, page: page, dark: ink.dark, text: ink.text, syntax: ink.syntax))
    }

    /// A row's height. One that is a view of its own has the height measured
    /// of it, and `unmeasured` until then.
    public func height(of row: ReviewRow, measured: CGFloat?, dropping: Int, unmeasured: CGFloat) -> CGFloat {
        switch row.of {
        case .file: headHeight
        case .line(let line): CGFloat(CodeWrap.rowCount(line.text, on: page, dropping: dropping)) * metrics.lineHeight
        case .break: breakHeight
        case .loading, .noLines: noteHeight
        case .comment: measured ?? unmeasured
        }
    }

    // MARK: Code

    /// The plus on a line under the pointer, from where the code starts and
    /// the middle of its first row.
    private static let plus = CGRect(x: -13, y: -6, width: 12, height: 12)

    /// Whether `point` in a line is on its plus, which is easier to hit than
    /// it is large.
    public func onPlus(_ point: CGPoint) -> Bool {
        (metrics.gutter - 20...metrics.gutter).contains(point.x) && point.y <= metrics.lineHeight
    }

    public func draw(
        _ line: ReviewCodeLine, key: String, revision: UInt64, dropping: Int, in frame: CGRect,
        picked: Bool, hovered: Bool = false, fresh: CGFloat = 0, _ context: CGContext
    ) {
        if let wash = ink.wash(line.kind, picked: picked, hovered: hovered, fresh: fresh) {
            context.setFillColor(wash)
            context.fill(frame)
        }
        if picked {
            context.setFillColor(ink.accent)
            context.fill(CGRect(x: frame.minX, y: frame.minY, width: 2, height: frame.height))
        }
        let baseline = frame.minY + codeBaseline
        if let number = line.newLine ?? line.oldLine {
            let colour = if line.commented || picked {
                ink.accent
            } else {
                switch line.kind {
                case .added: ink.added
                case .removed: ink.removed
                case .context: ink.tertiary
                }
            }
            numbers.drawNumber(
                number, rightEdge: metrics.numberEdge, baselineY: baseline, color: colour, in: context)
        }
        if hovered {
            let box = Self.plus.offsetBy(dx: metrics.gutter, dy: frame.minY + metrics.lineHeight / 2)
            context.addPath(CGPath(roundedRect: box, cornerWidth: 4, cornerHeight: 4, transform: nil))
            context.setFillColor(ink.accent)
            context.fillPath()
            icon(.plus, in: box, side: 10, ink: CGColor(gray: 1, alpha: 1), context)
        }
        let rows = lines.rows(for: key, sectionRevision: revision, code: line, dropping: dropping)
        for (index, row) in rows.enumerated() {
            let top = frame.minY + CGFloat(index) * metrics.lineHeight
            let x = metrics.x(row.start)
            if !row.changed.isEmpty {
                context.setFillColor(line.kind == .removed ? ink.removedMark : ink.addedMark)
                for span in row.changed {
                    let mark = CGRect(
                        x: x + span.x, y: top + 1, width: span.width, height: metrics.lineHeight - 2)
                    context.addPath(CGPath(roundedRect: mark, cornerWidth: 3, cornerHeight: 3, transform: nil))
                }
                context.fillPath()
            }
            context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
            context.textPosition = CGPoint(x: x, y: top + codeBaseline)
            CTLineDraw(row.line, context)
        }
    }

    // MARK: Breaks

    /// Lines left out: the arrows that read on from either side of them in
    /// the numbers' column, where the code below sits, and what opens all of
    /// the function it is in. The edge an arrow opens at is ruled while the
    /// pointer is on it.
    public func draw(
        _ gap: ReviewBreak, face: ReviewBreakFace, in frame: CGRect, hovered: ReviewBreakFace.Part?,
        _ context: CGContext
    ) {
        context.setFillColor(ink.band)
        context.fill(frame)
        if let hovered {
            context.setFillColor(hovered == .up || hovered == .down ? ink.secondary : ink.band)
            let edge: CGFloat = hovered == .up ? frame.maxY - 1.5 : frame.minY
            if hovered == .up || hovered == .down {
                context.fill(CGRect(x: frame.minX, y: edge, width: frame.width, height: 1.5))
            }
        }
        for item in face.items {
            let rect = item.rect.offsetBy(dx: frame.minX, dy: frame.minY)
            let lit = item.part == hovered
            switch item.part {
            case .up: icon(.arrowUp, in: rect, side: compact ? 17 : 13, ink: lit ? ink.text : ink.tertiary, context)
            case .down: icon(.arrowDown, in: rect, side: compact ? 17 : 13, ink: lit ? ink.text : ink.tertiary, context)
            case .all: break
            case .whole: break
            }
        }
        if gap.all != nil {
            icon(
                .unfoldVertical,
                in: CGRect(x: metrics.numberEdge - 13, y: frame.minY, width: 13, height: frame.height),
                side: 13, ink: ink.tertiary, context)
        }
        var right = frame.maxX - (compact ? 14 : 16)
        if let label = face.label {
            let words = set(label.text, faces.words, hovered == .all || hovered == .whole ? ink.text : ink.secondary)
            if let count = label.count.map({ set($0, faces.words, ink.tertiary) }) {
                right -= count.width
                write(count, x: right, in: frame, context)
                right -= 7
            }
            right -= words.width
            write(words, x: right, in: frame, context)
            right -= 12
        }
        let left = max(metrics.gutter, face.items.map { $0.part == .up || $0.part == .down ? $0.rect.maxX + 6 : 0 }.max() ?? 0)
        let place = gap.scope.isEmpty
            ? (gap.all == nil ? set(ChatWords.lines(gap.hidden), faces.words, ink.tertiary) : nil)
            : set(compact ? gap.scope.last ?? "" : gap.scope.joined(separator: " › "), faces.place, ink.secondary)
        // A few letters of a name say nothing.
        if let place, right - left >= min(place.width, 6 * metrics.advance) {
            write(place, x: left, in: frame, room: right - left, from: .start, context)
        }
    }

    /// A line of words in a row of its own.
    public func note(_ words: String, in frame: CGRect, inset: CGFloat, _ context: CGContext) {
        write(set(words, faces.words, ink.tertiary), x: frame.minX + inset, in: frame, room: frame.width - inset * 2, context)
    }

    // MARK: A file's head

    public func draw(
        _ head: ReviewHeadFace, in frame: CGRect, picked: Bool, hovered: ReviewHeadFace.Part?,
        _ context: CGContext
    ) {
        let file = head.file
        context.setFillColor(picked ? ink.picked : ink.ground)
        context.fill(frame)
        context.setFillColor(ink.line)
        context.fill(CGRect(x: frame.minX, y: frame.maxY - 1, width: frame.width, height: 1))
        func placed(_ rect: CGRect) -> CGRect { rect.offsetBy(dx: frame.minX, dy: frame.minY) }

        icon(
            file.folded ? .chevronRight : .chevronDown, in: placed(head.twist), side: compact ? 16 : 12,
            ink: ink.tertiary, context)
        if let rect = head.only {
            icon(
                .foldVertical, in: placed(rect), side: compact ? 19 : 14,
                ink: hovered == .onlyChanges ? ink.text : ink.secondary, context)
        }
        if let rect = head.comment {
            icon(
                .messageSquarePlus, in: placed(rect), side: 14,
                ink: hovered == .comment ? ink.text : ink.secondary, context)
        }
        if let rect = head.whole {
            icon(
                .fileText, in: placed(rect), side: compact ? 19 : 14,
                ink: hovered == .wholeFile ? ink.text : ink.secondary, context)
        }
        if let rect = head.tick { tick(file.read, in: placed(rect), lit: hovered == .read, context) }
        if let rect = head.counts {
            var x = frame.minX + rect.minX
            if file.added > 0 {
                let words = set("+\(file.added)", faces.digits, ink.added)
                write(words, x: x, in: frame, context)
                x += words.width + 5
            }
            if file.removed > 0 { write(set("\u{2212}\(file.removed)", faces.digits, ink.removed), x: x, in: frame, context) }
        }
        if let rect = head.comments {
            let at = placed(rect)
            let side: CGFloat = compact ? 15 : 13
            icon(
                .messageSquareText, in: CGRect(x: at.minX, y: at.minY, width: side, height: at.height), side: side,
                ink: ink.accent, context)
            write(set("\(file.comments)", faces.digits, ink.accent), x: at.minX + side + 4, in: frame, context)
        }

        let words = placed(head.words)
        let quiet = file.read
        let name = set(
            (file.path as NSString).lastPathComponent, faces.name, quiet ? ink.secondary : ink.text,
            struck: file.status == .deleted)
        let folder = (file.path as NSString).deletingLastPathComponent
        if compact {
            let under = head.scope.last ?? head.about ?? folder
            guard !under.isEmpty else {
                write(name, x: words.minX, in: frame, room: words.width, context)
                return
            }
            let height = Self.height(faces.name) + Self.height(faces.words)
            let top = frame.minY + floor((frame.height - height) / 2)
            let first = CGRect(x: words.minX, y: top, width: words.width, height: Self.height(faces.name))
            write(name, x: words.minX, in: first, room: words.width, context)
            write(
                set(under, faces.words, ink.tertiary), x: words.minX,
                in: CGRect(x: words.minX, y: first.maxY, width: words.width, height: Self.height(faces.words)),
                room: words.width, from: head.scope.isEmpty && head.about == nil ? .start : .end, context)
            return
        }
        // The name is always whole; the folder gives way before the place
        // in it does.
        var room = words.width - name.width
        let place = head.scope.isEmpty
            ? head.about.map { set("  " + $0, faces.words, ink.tertiary) }
            : set(" › " + head.scope.joined(separator: " › "), faces.words, ink.secondary)
        let placeWidth = min(place?.width ?? 0, max(0, room))
        room -= placeWidth
        let path = folder.isEmpty ? nil : set(folder + "/", faces.words, ink.tertiary)
        var x = words.minX
        if let path, room >= min(path.width, 24) {
            let width = min(path.width, room)
            write(path, x: x, in: frame, room: width, from: .start, context)
            x += width
        }
        write(name, x: x, in: frame, room: words.maxX - x, context)
        x += name.width
        if let place { write(place, x: x, in: frame, room: placeWidth, context) }
    }

    /// Read or not, in the text's ink: an empty ring, or one filled in.
    private func tick(_ read: Bool, in rect: CGRect, lit: Bool, _ context: CGContext) {
        if read {
            context.setFillColor(ink.secondary)
            context.fillEllipse(in: rect)
            icon(.check, in: rect, side: rect.width * 0.66, ink: ink.ground, context)
        } else {
            context.setStrokeColor(lit ? ink.text : ink.tertiary)
            context.setLineWidth(1.4)
            context.strokeEllipse(in: rect.insetBy(dx: 0.7, dy: 0.7))
        }
    }

    // MARK: Words and icons

    struct Words {
        let line: CTLine
        let width: CGFloat
        let font: CTFont
        let colour: CGColor
        let struck: Bool
    }

    private func set(_ text: String, _ font: CTFont, _ colour: CGColor, struck: Bool = false) -> Words {
        Self.set(text, font, colour, struck: struck)
    }

    static func set(_ text: String, _ font: CTFont, _ colour: CGColor, struck: Bool = false) -> Words {
        let attributes: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): colour,
        ]
        let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
        return Words(
            line: line, width: ceil(CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))), font: font,
            colour: colour, struck: struck)
    }

    static func height(_ font: CTFont) -> CGFloat {
        ceil((CTFontGetAscent(font) + CTFontGetDescent(font)) * 1.12)
    }

    private func write(
        _ words: Words, x: CGFloat, in frame: CGRect, room: CGFloat = .greatestFiniteMagnitude,
        from end: CTLineTruncationType = .end, _ context: CGContext
    ) {
        guard room > 4 else { return }
        var line = words.line
        if words.width > room {
            let mark = Self.set("…", words.font, words.colour).line
            guard let cut = CTLineCreateTruncatedLine(line, Double(room), end, mark) else { return }
            line = cut
        }
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        let baseline = frame.minY + ReviewGlyphTable.baseline(in: frame.height, font: words.font)
        context.textPosition = CGPoint(x: x, y: baseline)
        CTLineDraw(line, context)
        guard words.struck else { return }
        context.setFillColor(words.colour)
        context.fill(
            CGRect(x: x, y: baseline - CTFontGetXHeight(words.font) / 2 - 0.5, width: min(words.width, room), height: 1))
    }

    private func icon(_ icon: AmuxIcon, in rect: CGRect, side: CGFloat, ink: CGColor, _ context: CGContext) {
        context.saveGState()
        context.translateBy(x: rect.midX - side / 2, y: rect.midY - side / 2)
        icon.draw(in: context, side: side, ink: ink)
        context.restoreGState()
    }
}

/// What a break offers, and where each offer is in its row.
@MainActor
public struct ReviewBreakFace {
    public enum Part: Hashable, Sendable { case all, whole, up, down }

    public struct Item {
        public let part: Part
        public let rect: CGRect
        public let lines: ReviewLines
        public let help: String
    }

    public let items: [Item]
    /// The words at its end: what is opened, and how much.
    let label: (text: String, count: String?)?

    public init(_ gap: ReviewBreak, width: CGFloat, height: CGFloat, faces: ReviewFaces, metrics: CodeMetrics, compact: Bool) {
        if gap.loading {
            items = []
            label = (String(localized: "Loading…"), nil)
            return
        }
        if let all = gap.all {
            let words = ChatWords.reviewShow(gap.hidden)
            items = [Item(part: .all, rect: CGRect(x: 0, y: 0, width: width, height: height), lines: all, help: words)]
            label = (words, nil)
            return
        }
        var items: [Item] = []
        let side: CGFloat = compact ? 36 : 21
        var x = compact ? 3 : metrics.gutter - 5 - side * (gap.up != nil && gap.down != nil ? 2 : 1)
        if let down = gap.down {
            items.append(
                Item(part: .down, rect: CGRect(x: x, y: 0, width: side, height: height), lines: down,
                     help: ChatWords.reviewMoreBelow))
            x += side
        }
        if let up = gap.up {
            items.append(
                Item(part: .up, rect: CGRect(x: x, y: 0, width: side, height: height), lines: up,
                     help: ChatWords.reviewMoreAbove))
        }
        if let whole = gap.whole {
            let words = ChatWords.reviewWhole(whole)
            let count = ChatWords.lines(whole.count)
            let clear = CGColor(gray: 0, alpha: 1)
            let room = ReviewPainter.set(words, faces.words, clear).width + ReviewPainter.set(count, faces.words, clear).width
            let wide = room + 7 + (compact ? 28 : 32)
            items.append(
                Item(part: .whole, rect: CGRect(x: width - wide, y: 0, width: wide, height: height), lines: whole.lines,
                     help: words))
            label = (words, count)
        } else {
            label = nil
        }
        self.items = items
    }

    /// What is at `point` in the row.
    public func item(at point: CGPoint) -> Item? { items.first { $0.rect.contains(point) } }
}

/// A file's head: what it says and where each of its buttons is.
@MainActor
public struct ReviewHeadFace {
    public enum Part: Hashable, Sendable { case onlyChanges, comment, wholeFile, read }

    public let file: ReviewFileHead
    /// The definitions around the line at the top of the page; none until
    /// the head's own row has scrolled past.
    public let scope: [String]
    /// Why it is in the list as it is: renamed, generated, changed since the
    /// last round.
    let about: String?
    let twist: CGRect
    public let words: CGRect
    let comments: CGRect?
    public let only: CGRect?
    let counts: CGRect?
    /// None on a phone, whose head has no room for it: its menu comments on
    /// the file.
    public let comment: CGRect?
    public let whole: CGRect?
    public let tick: CGRect?

    /// `since` when the page can say what changed since the last round.
    public init(
        _ file: ReviewFileHead, scope: [String], since: Bool, width: CGFloat, height: CGFloat, faces: ReviewFaces,
        compact: Bool, marks: Bool = true
    ) {
        self.file = file
        self.scope = scope
        about = Self.about(file, since: since)
        let gap: CGFloat = compact ? 9 : 7
        let black = CGColor(gray: 0, alpha: 1)
        func centred(_ right: CGFloat, _ side: CGFloat) -> CGRect {
            CGRect(x: right - side, y: (height - side) / 2, width: side, height: side)
        }
        func wide(_ text: String) -> CGFloat { ReviewPainter.set(text, faces.digits, black).width }

        let leading: CGFloat = compact ? 8 : 12
        twist = CGRect(x: leading, y: 0, width: compact ? 24 : 14, height: height)
        let start = twist.maxX + gap
        var right = width - (compact ? 14 : 12)
        if marks, file.inChange {
            let side: CGFloat = compact ? 26 : 18
            tick = centred(right, side)
            right -= side + gap
        } else {
            tick = nil
        }
        if marks, file.status != .deleted {
            let side: CGFloat = compact ? 26 : 24
            whole = centred(right, side)
            right -= side + (compact ? gap : 4)
        } else {
            whole = nil
        }
        if marks, !compact {
            comment = centred(right, 24)
            right -= 24 + 4
        } else {
            comment = nil
        }
        var counted: CGFloat = 0
        if file.added > 0 { counted += wide("+\(file.added)") }
        if file.removed > 0 { counted += wide("\u{2212}\(file.removed)") + (file.added > 0 ? 5 : 0) }
        // Large text on a phone leaves room for the name or for the counts,
        // and the list of files says the counts too.
        let name = ReviewPainter.set((file.path as NSString).lastPathComponent, faces.name, black).width
        let cramped = right - counted - start < min(name, width * 0.35)
        if counted > 0, !cramped {
            counts = CGRect(x: right - counted, y: 0, width: counted, height: height)
            right -= counted + gap
        } else {
            counts = nil
        }
        if file.opened, !file.folded {
            let side: CGFloat = compact ? 26 : 24
            only = centred(right, side)
            right -= side + gap
        } else {
            only = nil
        }
        if file.comments > 0 {
            let side = (compact ? 15 : 13) + 4 + wide("\(file.comments)")
            comments = CGRect(x: right - side, y: 0, width: side, height: height)
            right -= side + gap
        } else {
            comments = nil
        }
        words = CGRect(x: start, y: 0, width: max(0, right - start), height: height)
    }

    /// The button at `point` in the head; nil for the rest of it, which
    /// folds the file. `slop` widens each for a finger.
    public func part(at point: CGPoint, slop: CGFloat = 4) -> Part? {
        for (part, rect) in [(Part.read, tick), (.wholeFile, whole), (.comment, comment), (.onlyChanges, only)] {
            if let rect, abs(point.x - rect.midX) <= rect.width / 2 + slop { return part }
        }
        return nil
    }

    public func help(_ part: Part) -> String {
        switch part {
        case .onlyChanges: ChatWords.reviewOnlyChanges
        case .comment: ChatWords.reviewCommentOn(start: 0, end: 0)
        case .wholeFile: ChatWords.reviewWholeFile
        case .read: file.read ? ChatWords.reviewMarkUnread : ChatWords.reviewMarkRead
        }
    }

    /// What a file says of itself under its name, or after it.
    public static func about(_ file: ReviewFileHead, since: Bool) -> String? {
        var parts: [String] = []
        if let old = file.oldPath { parts.append(ChatWords.reviewRenamedFrom(old)) }
        parts += file.flags.map(ChatWords.reviewFlag)
        if !file.inChange {
            parts.append(ChatWords.reviewOutsideChange)
        } else if since, file.changedSinceLast {
            parts.append(ChatWords.reviewChangedSinceLast)
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}
