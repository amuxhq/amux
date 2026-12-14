import AmuxValues
import AmuxWords
import CoreGraphics
import CoreText
import Foundation

// MARK: - sRGB Opaque Color Blending

/// Pure CoreGraphics sRGB alpha pre-blending so canvas washes and borders draw
/// as opaque 8-bit blits on both macOS and iOS (avoiding Retina XDR `ARGB16F`
/// software alpha-compositing).
public enum ReviewColorBlend {
    private static let srgbSpace = CGColorSpace(name: CGColorSpace.sRGB)!

    /// Composites `foreground` over an opaque `base` color in sRGB, returning
    /// an opaque `CGColor`.
    public static func blendOpaqueSRGB(
        over base: CGColor, foreground: CGColor, alphaOverride: CGFloat? = nil
    ) -> CGColor {
        guard let b = base.converted(to: srgbSpace, intent: .defaultIntent, options: nil),
              let f = foreground.converted(to: srgbSpace, intent: .defaultIntent, options: nil),
              let bc = b.components, bc.count >= 3,
              let fc = f.components, fc.count >= 3
        else {
            return base
        }
        let fAlpha = fc.count >= 4 ? fc[3] : 1
        let a = max(0, min(1, alphaOverride ?? fAlpha))
        let inv = 1 - a
        let comps: [CGFloat] = [
            fc[0] * a + bc[0] * inv,
            fc[1] * a + bc[1] * inv,
            fc[2] * a + bc[2] * inv,
            1,
        ]
        return CGColor(colorSpace: srgbSpace, components: comps) ?? base
    }
}

// MARK: - Zero-Allocation Monospace Glyph Table

/// The digits of a monospaced face, looked up once, so a page of line
/// numbers draws with no allocation for each.
@MainActor
public final class ReviewGlyphTable {
    public let font: CTFont
    private let advance: CGFloat
    private let digits: [CGGlyph]

    /// `font` is the face the numbers are drawn in.
    public init(font: CTFont) {
        self.font = font
        var digits = [CGGlyph](repeating: 0, count: 10)
        var characters: [UniChar] = (0..<10).map { UniChar(0x30 + $0) }
        CTFontGetGlyphsForCharacters(font, &characters, &digits, 10)
        self.digits = digits
        var size = CGSize.zero
        var zero = digits[0]
        CTFontGetAdvancesForGlyphs(font, .horizontal, &zero, &size, 1)
        advance = size.width > 0 ? size.width : 7
    }

    /// Where text set in `font` stands in a row `height` tall.
    nonisolated public static func baseline(in height: CGFloat, font: CTFont) -> CGFloat {
        baseline(in: height, ascent: CTFontGetAscent(font), descent: CTFontGetDescent(font))
    }

    nonisolated public static func baseline(in height: CGFloat, ascent: CGFloat, descent: CGFloat) -> CGFloat {
        floor((height - (ascent + descent)) * 0.5 + ascent)
    }

    /// Draws an unsigned line number right-aligned at `rightEdge` with zero heap
    /// allocations using precomputed digit glyphs.
    public func drawNumber(
        _ value: UInt32, rightEdge: CGFloat, baselineY: CGFloat, color: CGColor, in ctx: CGContext
    ) {
        var v = value
        var count = 0
        var glyphs: (CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph) = (0, 0, 0, 0, 0, 0, 0, 0)
        withUnsafeMutablePointer(to: &glyphs) { ptr in
            ptr.withMemoryRebound(to: CGGlyph.self, capacity: 8) { buf in
                if v == 0 {
                    buf[0] = digits[0]
                    count = 1
                } else {
                    while v > 0 && count < 8 {
                        buf[count] = digits[Int(v % 10)]
                        v /= 10
                        count += 1
                    }
                    var lo = 0
                    var hi = count - 1
                    while lo < hi {
                        let tmp = buf[lo]
                        buf[lo] = buf[hi]
                        buf[hi] = tmp
                        lo += 1
                        hi -= 1
                    }
                }

                let adv = advance
                let startX = rightEdge - CGFloat(count) * adv
                var positions: (CGPoint, CGPoint, CGPoint, CGPoint, CGPoint, CGPoint, CGPoint, CGPoint) = (
                    .zero, .zero, .zero, .zero, .zero, .zero, .zero, .zero
                )
                withUnsafeMutablePointer(to: &positions) { pPtr in
                    pPtr.withMemoryRebound(to: CGPoint.self, capacity: 8) { pBuf in
                        // Positions go through the text matrix, which turns them over.
                        for i in 0..<count {
                            pBuf[i] = CGPoint(x: startX + CGFloat(i) * adv, y: -baselineY)
                        }
                        ctx.setFillColor(color)
                        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
                        CTFontDrawGlyphs(font, buf, pBuf, count, ctx)
                    }
                }
            }
        }
    }
}

// MARK: - Shared CoreText Line Cache

public struct ReviewChangedSpan: Sendable {
    public let x: CGFloat
    public let width: CGFloat

    public init(x: CGFloat, width: CGFloat) {
        self.x = x
        self.width = width
    }
}

/// One row of a line of code, ready to draw: where it starts, in columns,
/// its glyphs, and where on it the changed words are.
public struct ReviewCodeRow {
    public let start: Int
    public let line: CTLine
    public let changed: [ReviewChangedSpan]
}

/// Bounded cache of the laid out code of the lines on screen, shared by
/// macOS and iOS. It holds CoreText attributes alone, so it needs neither
/// AppKit nor UIKit.
@MainActor
public final class ReviewLineCache {
    private struct Key: Hashable {
        let key: String
        let sectionRevision: UInt64
        let dropping: Int
    }

    /// How code is set: what it was laid out for is dropped when any of it
    /// changes.
    public struct Style: Equatable {
        public let font: CTFont
        public let page: CodeWrap.Page
        public let dark: Bool
        public let text: CGColor
        public let syntax: [TokenKind: CGColor]

        public init(font: CTFont, page: CodeWrap.Page, dark: Bool, text: CGColor, syntax: [TokenKind: CGColor]) {
            self.font = font
            self.page = page
            self.dark = dark
            self.text = text
            self.syntax = syntax
        }

        public static func == (a: Style, b: Style) -> Bool {
            a.dark == b.dark && a.page == b.page && CFEqual(a.font, b.font)
        }
    }

    private static let fontKey = NSAttributedString.Key(rawValue: kCTFontAttributeName as String)
    private static let colorKey = NSAttributedString.Key(rawValue: kCTForegroundColorAttributeName as String)
    private static let paragraphKey = NSAttributedString.Key(rawValue: kCTParagraphStyleAttributeName as String)
    private static let capacity = 1024

    private var entries: [Key: [ReviewCodeRow]] = [:]
    private var order: [Key] = []
    private var style: Style?

    public init() {}

    public func clear() {
        entries.removeAll(keepingCapacity: true)
        order.removeAll(keepingCapacity: true)
    }

    public func set(_ style: Style) {
        guard self.style != style else { return }
        self.style = style
        clear()
    }

    /// The rows `code` is drawn on, `dropping` columns of its indentation.
    public func rows(
        for key: String, sectionRevision: UInt64, code: ReviewCodeLine, dropping: Int = 0
    ) -> [ReviewCodeRow] {
        guard let style else { return [] }
        let ck = Key(key: key, sectionRevision: sectionRevision, dropping: dropping)
        if let hit = entries[ck] { return hit }
        let built = Self.build(code, style: style, dropping: dropping)
        if entries.count >= Self.capacity, !order.isEmpty {
            let drop = Self.capacity / 4
            for old in order.prefix(drop) { entries.removeValue(forKey: old) }
            order.removeFirst(min(drop, order.count))
        }
        entries[ck] = built
        order.append(ck)
        return built
    }

    private static func build(_ line: ReviewCodeLine, style: Style, dropping: Int) -> [ReviewCodeRow] {
        let wrap = CodeWrap(line.text, on: style.page, dropping: dropping)
        let skipBytes = CodeWrap.leading(line.text).bytes
        let text = String(Substring(line.text.utf8.dropFirst(skipBytes)))
        guard !text.isEmpty else { return [] }
        var attributes: [NSAttributedString.Key: Any] = [fontKey: style.font, colorKey: style.text]
        if text.utf8.contains(0x09) { attributes[paragraphKey] = tabs(every: style.font) }

        let attr = NSMutableAttributedString(string: text, attributes: attributes)
        let syntaxColors = style.syntax
        var changedRanges: [(Int, Int)] = []

        if text.utf8.count == text.utf16.count {
            // ASCII fast path: UTF-8 byte offsets equal UTF-16 code unit offsets.
            var byteOffset = 0
            let totalBytes = text.utf8.count
            for run in line.runs {
                let runStart = byteOffset
                let runEnd = byteOffset + Int(run.len)
                byteOffset = runEnd
                if runEnd <= skipBytes { continue }
                let start = max(0, runStart - skipBytes)
                let end = min(totalBytes, runEnd - skipBytes)
                guard end > start else { continue }
                if let color = syntaxColors[run.kind] {
                    attr.addAttribute(Self.colorKey, value: color, range: NSRange(location: start, length: end - start))
                }
                if run.changed { changedRanges.append((start, end)) }
            }
        } else {
            // Non-ASCII path: walk UTF-8 bytes from `text.utf8.startIndex` after skipping `skipBytes`.
            var byteOffset = 0
            var utf8Index = text.utf8.startIndex
            var utf16Offset = 0
            var consumedCodeBytes = 0
            for run in line.runs {
                let runStart = byteOffset
                let runEnd = byteOffset + Int(run.len)
                byteOffset = runEnd
                if runEnd <= skipBytes { continue }
                let clippedStart = max(0, runStart - skipBytes)
                let clippedEnd = runEnd - skipBytes
                // Advance to clippedStart if needed.
                while consumedCodeBytes < clippedStart, utf8Index < text.utf8.endIndex {
                    let b = text.utf8[utf8Index]
                    let step = b < 0x80 ? 1 : (b < 0xE0 ? 2 : (b < 0xF0 ? 3 : 4))
                    let u16 = step == 4 ? 2 : 1
                    let adv = min(step, text.utf8.distance(from: utf8Index, to: text.utf8.endIndex))
                    utf8Index = text.utf8.index(utf8Index, offsetBy: adv)
                    consumedCodeBytes += adv
                    utf16Offset += u16
                }
                let startUtf16 = utf16Offset
                while consumedCodeBytes < clippedEnd, utf8Index < text.utf8.endIndex {
                    let b = text.utf8[utf8Index]
                    let step = b < 0x80 ? 1 : (b < 0xE0 ? 2 : (b < 0xF0 ? 3 : 4))
                    let u16 = step == 4 ? 2 : 1
                    let adv = min(step, text.utf8.distance(from: utf8Index, to: text.utf8.endIndex))
                    utf8Index = text.utf8.index(utf8Index, offsetBy: adv)
                    consumedCodeBytes += adv
                    utf16Offset += u16
                }
                let endUtf16 = utf16Offset
                guard endUtf16 > startUtf16 else { continue }
                if let color = syntaxColors[run.kind] {
                    attr.addAttribute(
                        Self.colorKey, value: color,
                        range: NSRange(location: startUtf16, length: endUtf16 - startUtf16))
                }
                if run.changed { changedRanges.append((startUtf16, endUtf16)) }
            }
        }

        return wrap.rows.indices.map { index in
            let row = wrap.rows[index]
            let piece = wrap.rows.count == 1
                ? attr : attr.attributedSubstring(from: NSRange(location: row.lowerBound, length: row.count))
            let ct = CTLineCreateWithAttributedString(piece)
            let spans = changedRanges.compactMap { start, end -> ReviewChangedSpan? in
                let from = max(start, row.lowerBound), to = min(end, row.upperBound)
                guard to > from else { return nil }
                let x0 = CTLineGetOffsetForStringIndex(ct, from - row.lowerBound, nil)
                let x1 = CTLineGetOffsetForStringIndex(ct, to - row.lowerBound, nil)
                return x1 > x0 ? ReviewChangedSpan(x: x0, width: x1 - x0) : nil
            }
            return ReviewCodeRow(start: wrap.start(ofRow: index), line: ct, changed: spans)
        }
    }

    /// A tab inside a line goes to the next four columns, as the wrapping
    /// counts it.
    private static func tabs(every font: CTFont) -> CTParagraphStyle {
        var zero: UniChar = 0x30
        var glyph: CGGlyph = 0
        CTFontGetGlyphsForCharacters(font, &zero, &glyph, 1)
        var size = CGSize.zero
        CTFontGetAdvancesForGlyphs(font, .horizontal, &glyph, &size, 1)
        var interval = size.width * CGFloat(CodeWrap.tab)
        var stops = [] as CFArray
        return withUnsafeBytes(of: &interval) { interval in
            withUnsafeBytes(of: &stops) { stops in
                let settings = [
                    CTParagraphStyleSetting(
                        spec: .tabStops, valueSize: MemoryLayout<CFArray>.size, value: stops.baseAddress!),
                    CTParagraphStyleSetting(
                        spec: .defaultTabInterval, valueSize: MemoryLayout<CGFloat>.size, value: interval.baseAddress!),
                ]
                return CTParagraphStyleCreate(settings, settings.count)
            }
        }
    }
}

// MARK: - Shared Scroll Anchor & Viewport Priority Ordering

/// Scroll anchor captured before a layout mutation so background batches landing
/// above the viewport (or loading rows turning into real diff hunks) keep the
/// reader's position steady without jumping.
public struct ReviewScrollAnchor: Equatable, Sendable {
    public let rowKey: String
    public let fileHeadKey: String?
    public let deltaY: CGFloat
    public let oldTop: CGFloat

    public init(rowKey: String, fileHeadKey: String?, deltaY: CGFloat, oldTop: CGFloat) {
        self.rowKey = rowKey
        self.fileHeadKey = fileHeadKey
        self.deltaY = deltaY
        self.oldTop = oldTop
    }
}

/// Orders unfetched file paths around the currently visible section range:
/// visible sections FIRST, then lookahead below the viewport, and lookbehind
/// above the viewport LAST (so files above the reader do not arrive and expand
/// before the visible files finish loading).
public enum ReviewPriorityOrder {
    public static func prioritizedPaths(
        visibleRange: Range<Int>,
        sectionPaths: [String],
        toFetch: [String],
        lookahead: Int = 4,
        lookbehind: Int = 1
    ) -> [String] {
        guard !toFetch.isEmpty, !sectionPaths.isEmpty else { return [] }
        let wanted = Set(toFetch)
        var result: [String] = []
        result.reserveCapacity(visibleRange.count + lookahead + lookbehind)

        // 1. Visible sections first.
        let visStart = max(0, visibleRange.lowerBound)
        let visEnd = min(sectionPaths.count, visibleRange.upperBound)
        for i in visStart..<visEnd {
            let p = sectionPaths[i]
            if wanted.contains(p) { result.append(p) }
        }
        // 2. Lookahead below the viewport.
        let aheadEnd = min(sectionPaths.count, visEnd + lookahead)
        if visEnd < aheadEnd {
            for i in visEnd..<aheadEnd {
                let p = sectionPaths[i]
                if wanted.contains(p) { result.append(p) }
            }
        }
        // 3. Lookbehind above the viewport last.
        let behindStart = max(0, visStart - lookbehind)
        if behindStart < visStart {
            for i in behindStart..<visStart {
                let p = sectionPaths[i]
                if wanted.contains(p) { result.append(p) }
            }
        }
        return result
    }
}

// MARK: - Shared O(log F) Sectioned Layout Engine

/// Input snapshot describing one file section's rows for [`ReviewSectionIndex`].
public struct ReviewSectionInput {
    public let path: String
    public let revision: UInt64
    public let rowOffset: Int
    public let rows: [ReviewRow]

    public init(path: String, revision: UInt64, rowOffset: Int, rows: [ReviewRow]) {
        self.path = path
        self.revision = revision
        self.rowOffset = rowOffset
        self.rows = rows
    }
}

/// Result of updating a dynamic row's measured height (e.g. a hosted comment
/// card), carrying the row's document top before the update and the height delta
/// so the scroll view can keep content below it steady when the row sits above
/// the viewport's top edge.
public struct ReviewHeightUpdate: Equatable, Sendable {
    public let changed: Bool
    public let oldRowTop: CGFloat
    public let deltaHeight: CGFloat

    public static let unchanged = ReviewHeightUpdate(changed: false, oldRowTop: 0, deltaHeight: 0)
}

/// Shared O(log F) sectioned vertical layout index for both macOS and iOS Review
/// canvases.
///
/// Stores one section per file with local row offsets so incremental per-file
/// patches, folds, inline writers, and measured comment height updates only
/// rebuild the touched section and shift subsequent tops in O(F), while
/// viewport queries, sticky headers, hit-testing, and anchor resolution run in
/// O(log F).
public struct ReviewSectionIndex {
    public struct Section {
        public let path: String
        public let revision: UInt64
        public var top: CGFloat
        public var height: CGFloat
        public var rowOffset: Int
        public var rows: [ReviewRow]
        public var localTops: [CGFloat]
        public var localHeights: [CGFloat]
        /// The columns of indentation left out of each row's code; empty
        /// when none is.
        public var dropped: [Int]
        public var writerAfterLocal: Int?
        public var writerTop: CGFloat
        public var writerHeight: CGFloat

        public func dropping(_ local: Int) -> Int { dropped.isEmpty ? 0 : dropped[local] }

        public var bottom: CGFloat { top + height }
        public var headHeight: CGFloat { localHeights.first ?? 34 }
        public var rowRange: Range<Int> { rowOffset..<(rowOffset + rows.count) }
        public var fileHead: ReviewFileHead? {
            if case .file(let head) = rows.first?.of { return head }
            return nil
        }
        /// Its lines are still on their way.
        public var isLoading: Bool {
            guard rows.count > 1, case .loading = rows[1].of else { return false }
            return true
        }
    }

    public enum VisibleItem {
        case above
        case row(sectionIndex: Int, localIndex: Int, globalIndex: Int, row: ReviewRow)
        case writer(afterGlobalIndex: Int)
    }

    public struct StickyHeader {
        public let sectionIndex: Int
        public let globalIndex: Int
        public let row: ReviewRow
        public let file: ReviewFileHead
        public let y: CGFloat
        public let height: CGFloat
    }

    public struct RowLocation: Equatable, Sendable {
        public let sectionIndex: Int
        public let localIndex: Int
        public let globalIndex: Int
    }

    public private(set) var sections: [Section] = []
    public private(set) var aboveHeight: CGFloat = 0
    public private(set) var showAbove: Bool = false
    public private(set) var writerAfterGlobal: Int?
    public private(set) var writerHeight: CGFloat
    public private(set) var bottomPadding: CGFloat
    public private(set) var totalHeight: CGFloat = 0
    private var measuredHeights: [String: CGFloat] = [:]

    /// Leaves out of the code the indentation that all the lines between
    /// two breaks share, for a page too narrow to spend it.
    private let dropsSharedIndent: Bool

    /// A row's height: its measured one where it has one, and the columns
    /// of its indentation left out.
    public typealias RowHeight = (_ row: ReviewRow, _ measured: CGFloat?, _ dropping: Int) -> CGFloat

    public init(
        defaultWriterHeight: CGFloat = 112, bottomPadding: CGFloat = 12, dropsSharedIndent: Bool = false
    ) {
        self.writerHeight = defaultWriterHeight
        self.bottomPadding = bottomPadding
        self.dropsSharedIndent = dropsSharedIndent
    }

    public func measuredHeight(forKey key: String) -> CGFloat? {
        measuredHeights[key]
    }

    public mutating func clearMeasuredHeights() {
        measuredHeights.removeAll(keepingCapacity: true)
    }

    public mutating func setBottomPadding(_ padding: CGFloat) {
        guard abs(bottomPadding - padding) >= 0.5 else { return }
        bottomPadding = padding
        recomputeTotalHeight()
    }

    /// Reconciles the layout with the latest sections, optional top `above`
    /// area, and optional inline writer. Untouched sections whose `path`,
    /// `revision`, row count, and writer membership did not change reuse their
    /// precomputed `localTops` and `localHeights`.
    @discardableResult
    public mutating func sync(
        sections incoming: [ReviewSectionInput],
        showAbove: Bool = false,
        writerAfterGlobal: Int? = nil,
        forceRebuildAll: Bool = false,
        heightForRow: RowHeight
    ) -> Bool {
        self.showAbove = showAbove
        self.writerAfterGlobal = writerAfterGlobal

        let canPatchInPlace = !forceRebuildAll
            && incoming.count == sections.count
            && incoming.indices.allSatisfy { incoming[$0].path == sections[$0].path }

        var y: CGFloat = showAbove ? aboveHeight : 0
        var anyChanged = false

        if canPatchInPlace {
            for i in incoming.indices {
                let snap = incoming[i]
                let newWriterLocal = localWriterIndex(for: snap, writerAfterGlobal: writerAfterGlobal)
                let oldSection = sections[i]
                let sameContent = snap.revision != 0
                    && snap.revision == oldSection.revision
                    && snap.rows.count == oldSection.rows.count
                    && newWriterLocal == oldSection.writerAfterLocal

                if sameContent {
                    if oldSection.top != y || oldSection.rowOffset != snap.rowOffset {
                        sections[i].top = y
                        sections[i].rowOffset = snap.rowOffset
                        anyChanged = true
                    }
                    y += sections[i].height
                } else {
                    let rebuilt = buildSection(snap, top: y, writerAfterLocal: newWriterLocal, heightForRow: heightForRow)
                    sections[i] = rebuilt
                    y += rebuilt.height
                    anyChanged = true
                }
            }
        } else {
            var existingByPath: [String: Section] = [:]
            if !forceRebuildAll {
                existingByPath.reserveCapacity(sections.count)
                for s in sections { existingByPath[s.path] = s }
            }
            var rebuilt: [Section] = []
            rebuilt.reserveCapacity(incoming.count)
            for snap in incoming {
                let writerLocal = localWriterIndex(for: snap, writerAfterGlobal: writerAfterGlobal)
                if !forceRebuildAll, var reused = existingByPath[snap.path],
                   snap.revision != 0, reused.revision == snap.revision,
                   reused.rows.count == snap.rows.count,
                   reused.writerAfterLocal == writerLocal
                {
                    reused.top = y
                    reused.rowOffset = snap.rowOffset
                    rebuilt.append(reused)
                    y += reused.height
                } else {
                    let section = buildSection(snap, top: y, writerAfterLocal: writerLocal, heightForRow: heightForRow)
                    rebuilt.append(section)
                    y += section.height
                }
            }
            sections = rebuilt
            anyChanged = true
        }

        let newTotal = sections.isEmpty && !showAbove ? bottomPadding : (y + bottomPadding)
        if newTotal != totalHeight {
            totalHeight = newTotal
            anyChanged = true
        }
        return anyChanged
    }

    public mutating func rebuildAll(heightForRow: RowHeight) {
        var y: CGFloat = showAbove ? aboveHeight : 0
        for i in sections.indices {
            let old = sections[i]
            let snap = ReviewSectionInput(
                path: old.path, revision: old.revision, rowOffset: old.rowOffset, rows: old.rows)
            let rebuilt = buildSection(snap, top: y, writerAfterLocal: old.writerAfterLocal, heightForRow: heightForRow)
            sections[i] = rebuilt
            y += rebuilt.height
        }
        recomputeTotalHeight()
    }

    /// Updates the height of the top `above` area (`NothingSince` on Mac or
    /// views/banners/empty on iOS) and shifts all sections below it in O(F).
    @discardableResult
    public mutating func setAboveHeight(_ height: CGFloat, minimum: CGFloat = 0) -> Bool {
        let clamped = max(minimum, ceil(height))
        guard abs(aboveHeight - clamped) >= 0.5 else { return false }
        aboveHeight = clamped
        if showAbove {
            shiftSectionsFrom(0)
            return true
        }
        return false
    }

    /// Records a measured height for a variable-height row (e.g. a comment card),
    /// reflows its section, shifts subsequent sections, and returns the row's
    /// previous top + height delta for anchor-preserving scroll adjustment.
    @discardableResult
    public mutating func setMeasuredHeight(
        _ height: CGFloat,
        forKey key: String,
        inSection sectionIndex: Int,
        minimum: CGFloat = 20,
        heightForRow: RowHeight
    ) -> ReviewHeightUpdate {
        let clamped = max(minimum, ceil(height))
        if let existing = measuredHeights[key], abs(existing - clamped) < 0.5 {
            return .unchanged
        }
        guard sections.indices.contains(sectionIndex) else {
            measuredHeights[key] = clamped
            return .unchanged
        }
        let sec = sections[sectionIndex]
        guard let localIdx = sec.rows.firstIndex(where: { $0.key == key }) else {
            measuredHeights[key] = clamped
            return .unchanged
        }
        let oldTop = sec.top + sec.localTops[localIdx]
        let oldHeight = sec.localHeights[localIdx]
        measuredHeights[key] = clamped
        reflowSection(sectionIndex, heightForRow: heightForRow)
        let newHeight = sections[sectionIndex].localHeights[localIdx]
        return ReviewHeightUpdate(changed: true, oldRowTop: oldTop, deltaHeight: newHeight - oldHeight)
    }

    /// Records the measured height of the inline writer (Mac).
    @discardableResult
    public mutating func setWriterHeight(
        _ height: CGFloat, heightForRow: RowHeight
    ) -> Bool {
        let clamped = max(44, ceil(height))
        guard abs(writerHeight - clamped) >= 0.5 else { return false }
        writerHeight = clamped
        if let global = writerAfterGlobal, let loc = location(ofGlobalRow: global) {
            reflowSection(loc.sectionIndex, heightForRow: heightForRow)
            return true
        }
        return false
    }

    // MARK: - Anchor Capture & Resolution (Fix #6)

    /// Captures the row currently at `viewportMinY` along with its enclosing
    /// file head key so that if the row disappears on arrival (e.g. a `.loading`
    /// placeholder replaced by diff hunks), resolution falls back cleanly to the
    /// file head instead of letting earlier arrivals push the viewport down.
    public func captureAnchor(atViewportMinY viewportMinY: CGFloat) -> ReviewScrollAnchor? {
        guard viewportMinY > 0.5, let loc = row(atY: viewportMinY) else { return nil }
        let sec = sections[loc.sectionIndex]
        let rowTop = sec.top + sec.localTops[loc.localIndex]
        let headKey = sec.rows.first.flatMap { row -> String? in
            if case .file = row.of { return row.key }
            return nil
        }
        return ReviewScrollAnchor(
            rowKey: sec.rows[loc.localIndex].key,
            fileHeadKey: headKey,
            deltaY: viewportMinY - rowTop,
            oldTop: rowTop)
    }

    /// An anchor on one row, for a change to the page that must not move it:
    /// lines opened above it grow the page upwards.
    public func captureAnchor(ofKey key: String, atViewportMinY viewportMinY: CGFloat) -> ReviewScrollAnchor? {
        rowTop(forKey: key).map {
            ReviewScrollAnchor(rowKey: key, fileHeadKey: nil, deltaY: viewportMinY - $0, oldTop: $0)
        }
    }

    /// Resolves a previously captured [`ReviewScrollAnchor`] against the updated
    /// layout, returning the new target `viewportMinY` if the anchor moved by at
    /// least `0.5` pt (or `nil` if no shift is needed).
    public func resolveAnchor(_ anchor: ReviewScrollAnchor) -> CGFloat? {
        if let newLoc = location(ofKey: anchor.rowKey) {
            let sec = sections[newLoc.sectionIndex]
            let newTop = sec.top + sec.localTops[newLoc.localIndex]
            guard abs(newTop - anchor.oldTop) >= 0.5 else { return nil }
            return newTop + anchor.deltaY
        }
        // Fallback when the anchored row vanished (e.g. `.loading` row replaced
        // by loaded diff hunks): keep the reader pinned to the same file's head.
        if let headKey = anchor.fileHeadKey, let headTop = sectionTop(forKey: headKey) {
            guard abs(headTop - anchor.oldTop) >= 0.5 else { return nil }
            return headTop
        }
        return nil
    }

    // MARK: - O(log F) Queries

    public func forEachVisibleItem(
        in minY: CGFloat, maxY: CGFloat, width: CGFloat, _ body: (VisibleItem, CGRect) -> Void
    ) {
        if showAbove, aboveHeight > minY, 0 < maxY {
            body(.above, CGRect(x: 0, y: 0, width: width, height: aboveHeight))
        }
        guard !sections.isEmpty, let firstSec = firstSectionIndex(endingAfter: minY) else { return }

        for sIdx in firstSec..<sections.count {
            let sec = sections[sIdx]
            if sec.top >= maxY { break }
            let localMinY = minY - sec.top
            let localMaxY = maxY - sec.top
            let firstLocal = firstRowIndex(in: sec, endingAfter: localMinY)
            for lIdx in firstLocal..<sec.rows.count {
                let rowTop = sec.localTops[lIdx]
                if rowTop >= localMaxY { break }
                let rowHeight = sec.localHeights[lIdx]
                let globalIdx = sec.rowOffset + lIdx
                if rowTop + rowHeight > localMinY {
                    body(
                        .row(sectionIndex: sIdx, localIndex: lIdx, globalIndex: globalIdx, row: sec.rows[lIdx]),
                        CGRect(x: 0, y: sec.top + rowTop, width: width, height: rowHeight))
                }
                if sec.writerAfterLocal == lIdx {
                    if sec.writerTop + sec.writerHeight > localMinY && sec.writerTop < localMaxY {
                        body(
                            .writer(afterGlobalIndex: globalIdx),
                            CGRect(x: 0, y: sec.top + sec.writerTop, width: width, height: sec.writerHeight))
                    }
                }
            }
        }
    }

    public func sectionRange(overlapping minY: CGFloat, maxY: CGFloat) -> Range<Int>? {
        guard !sections.isEmpty, let first = firstSectionIndex(endingAfter: minY) else { return nil }
        var end = first
        while end < sections.count, sections[end].top < maxY { end += 1 }
        return first < end ? first..<end : nil
    }

    public func stickyHeader(
        forViewportMinY viewportMinY: CGFloat, requireScrolledPastHead: Bool = true
    ) -> StickyHeader? {
        guard !sections.isEmpty else { return nil }
        let clampedMinY = max(0, viewportMinY)
        guard let sIdx = sectionIndex(containing: clampedMinY) else { return nil }
        let sec = sections[sIdx]
        guard let firstRow = sec.rows.first, case .file(let head) = firstRow.of else { return nil }
        let headH = sec.headHeight
        if requireScrolledPastHead {
            guard clampedMinY > sec.top else { return nil }
        } else {
            guard sec.height > headH else { return nil }
        }
        let maxStickyY = max(sec.top, sec.bottom - headH)
        let stickyY = min(clampedMinY, maxStickyY)
        return StickyHeader(
            sectionIndex: sIdx, globalIndex: sec.rowOffset, row: firstRow, file: head, y: stickyY, height: headH)
    }

    public func topFileKey(forViewportMinY viewportMinY: CGFloat) -> String? {
        guard !sections.isEmpty else { return nil }
        let clampedMinY = max(0, viewportMinY)
        if let sIdx = sectionIndex(containing: clampedMinY),
           let firstRow = sections[sIdx].rows.first,
           case .file = firstRow.of
        {
            return firstRow.key
        }
        for sec in sections {
            if let firstRow = sec.rows.first, case .file = firstRow.of {
                return firstRow.key
            }
        }
        return nil
    }

    public func topFilePath(forViewportMinY viewportMinY: CGFloat) -> String? {
        guard !sections.isEmpty else { return nil }
        var lo = 0
        var hi = sections.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if sections[mid].bottom <= viewportMinY + 1 {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        return sections[min(lo, sections.count - 1)].path
    }

    /// The line being read: the first line of code at or under `y`, in the
    /// file that is at `y`.
    public func lineRead(atY y: CGFloat) -> (file: ReviewFileHead, line: ReviewCodeLine)? {
        guard let index = sectionIndex(containing: max(0, y)) else { return nil }
        let section = sections[index]
        guard let file = section.fileHead else { return nil }
        for row in section.rows[firstRowIndex(in: section, endingAfter: y - section.top)...] {
            if case .line(let line) = row.of { return (file, line) }
        }
        return nil
    }

    /// The line of the file as it now is to open all of it at, coming from
    /// `y`: the line being read, or after lines the change removed the next
    /// one still there. Nil where `y` is in another file.
    public func lineLeft(atY y: CGFloat, in path: String) -> UInt32? {
        guard let index = sectionIndex(containing: max(0, y)), sections[index].path == path else { return nil }
        let section = sections[index]
        for row in section.rows[firstRowIndex(in: section, endingAfter: y - section.top)...] {
            if case .line(let line) = row.of, let number = line.newLine { return number }
        }
        return nil
    }

    /// The first changed line of the run of them after `y`, or of the last
    /// one before it.
    public func change(after y: CGFloat, forward: Bool) -> (key: String, top: CGFloat)? {
        guard let from = firstSectionIndex(endingAfter: y) ?? (forward ? nil : sections.indices.last) else { return nil }
        for index in forward ? Array(from..<sections.count) : Array((0...from).reversed()) {
            let section = sections[index]
            var found: (key: String, top: CGFloat)?
            var inside = false
            for (local, row) in section.rows.enumerated() {
                guard case .line(let line) = row.of, line.kind != .context else {
                    if case .comment = row.of { continue }
                    inside = false
                    continue
                }
                defer { inside = true }
                guard !inside else { continue }
                let top = section.top + section.localTops[local]
                if forward, top > y + 1 { return (row.key, top) }
                if !forward, top < y - 1 { found = (row.key, top) }
            }
            if let found { return found }
        }
        return nil
    }

    /// The most digits a line's number has.
    public var numberDigits: Int {
        var most: UInt32 = 0
        for section in sections {
            for row in section.rows.reversed() {
                guard case .line(let line) = row.of else { continue }
                most = max(most, line.newLine ?? 0, line.oldLine ?? 0)
                break
            }
        }
        return String(most).count
    }

    public func sectionTop(forKey fileKey: String) -> CGFloat? {
        for sec in sections where sec.rows.first?.key == fileKey {
            return sec.top
        }
        return nil
    }

    public func sectionTop(forPath path: String) -> CGFloat? {
        for sec in sections where sec.path == path {
            return sec.top
        }
        return nil
    }

    public func rowTop(forKey key: String) -> CGFloat? {
        guard let loc = location(ofKey: key) else { return nil }
        let sec = sections[loc.sectionIndex]
        return sec.top + sec.localTops[loc.localIndex]
    }

    public func row(atY y: CGFloat) -> RowLocation? {
        guard let sIdx = sectionIndex(containing: y) else { return nil }
        let sec = sections[sIdx]
        let localY = y - sec.top
        if sec.writerAfterLocal != nil, localY >= sec.writerTop, localY < sec.writerTop + sec.writerHeight {
            return nil
        }
        let lIdx = firstRowIndex(in: sec, endingAfter: localY)
        guard lIdx < sec.rows.count else { return nil }
        let top = sec.localTops[lIdx]
        let height = sec.localHeights[lIdx]
        guard localY >= top && localY < top + height else { return nil }
        return RowLocation(sectionIndex: sIdx, localIndex: lIdx, globalIndex: sec.rowOffset + lIdx)
    }

    public func codeLine(atY y: CGFloat, withinSection sectionIndex: Int?) -> RowLocation? {
        if let sIdx = sectionIndex {
            guard sections.indices.contains(sIdx) else { return nil }
            let sec = sections[sIdx]
            let localY = y - sec.top
            if localY >= 0 && localY < sec.height {
                if sec.writerAfterLocal != nil,
                   localY >= sec.writerTop && localY < sec.writerTop + sec.writerHeight
                {
                    return nil
                }
                let lIdx = firstRowIndex(in: sec, endingAfter: localY)
                if lIdx < sec.rows.count {
                    let top = sec.localTops[lIdx]
                    let height = sec.localHeights[lIdx]
                    if localY >= top && localY < top + height {
                        if case .line = sec.rows[lIdx].of {
                            return RowLocation(sectionIndex: sIdx, localIndex: lIdx, globalIndex: sec.rowOffset + lIdx)
                        }
                        if let firstLine = firstCodeLine(in: sIdx), y < sec.top + sec.localTops[firstLine] {
                            return RowLocation(
                                sectionIndex: sIdx, localIndex: firstLine, globalIndex: sec.rowOffset + firstLine)
                        }
                        if let lastLine = lastCodeLine(in: sIdx),
                           y >= sec.top + sec.localTops[lastLine] + sec.localHeights[lastLine]
                        {
                            return RowLocation(
                                sectionIndex: sIdx, localIndex: lastLine, globalIndex: sec.rowOffset + lastLine)
                        }
                        return nil
                    }
                }
            }
            if let firstLine = firstCodeLine(in: sIdx), y < sec.top + sec.localTops[firstLine] {
                return RowLocation(sectionIndex: sIdx, localIndex: firstLine, globalIndex: sec.rowOffset + firstLine)
            }
            if let lastLine = lastCodeLine(in: sIdx),
               y >= sec.top + sec.localTops[lastLine] + sec.localHeights[lastLine]
            {
                return RowLocation(sectionIndex: sIdx, localIndex: lastLine, globalIndex: sec.rowOffset + lastLine)
            }
            return nil
        }

        guard let loc = row(atY: y) else { return nil }
        if case .line = sections[loc.sectionIndex].rows[loc.localIndex].of {
            return loc
        }
        return nil
    }

    public func location(ofGlobalRow globalIndex: Int) -> RowLocation? {
        guard !sections.isEmpty, globalIndex >= 0 else { return nil }
        var lo = 0
        var hi = sections.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            let sec = sections[mid]
            if sec.rowOffset + sec.rows.count <= globalIndex {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        guard lo < sections.count else { return nil }
        let sec = sections[lo]
        let local = globalIndex - sec.rowOffset
        guard local >= 0 && local < sec.rows.count else { return nil }
        return RowLocation(sectionIndex: lo, localIndex: local, globalIndex: globalIndex)
    }

    public func location(ofKey key: String) -> RowLocation? {
        for sIdx in sections.indices {
            let sec = sections[sIdx]
            for lIdx in sec.rows.indices where sec.rows[lIdx].key == key {
                return RowLocation(sectionIndex: sIdx, localIndex: lIdx, globalIndex: sec.rowOffset + lIdx)
            }
        }
        return nil
    }

    public func frame(ofGlobalRow globalIndex: Int, width: CGFloat) -> CGRect? {
        guard let loc = location(ofGlobalRow: globalIndex) else { return nil }
        let sec = sections[loc.sectionIndex]
        return CGRect(
            x: 0,
            y: sec.top + sec.localTops[loc.localIndex],
            width: width,
            height: sec.localHeights[loc.localIndex])
    }

    public func writerFrame(width: CGFloat) -> CGRect? {
        guard let global = writerAfterGlobal, let loc = location(ofGlobalRow: global) else { return nil }
        let sec = sections[loc.sectionIndex]
        guard sec.writerAfterLocal == loc.localIndex else { return nil }
        return CGRect(x: 0, y: sec.top + sec.writerTop, width: width, height: sec.writerHeight)
    }

    public func prioritizedPaths(
        overlapping minY: CGFloat, maxY: CGFloat, toFetch: [String], lookahead: Int = 4, lookbehind: Int = 1
    ) -> [String] {
        guard !toFetch.isEmpty, let range = sectionRange(overlapping: minY, maxY: maxY) else { return [] }
        return ReviewPriorityOrder.prioritizedPaths(
            visibleRange: range,
            sectionPaths: sections.map(\.path),
            toFetch: toFetch,
            lookahead: lookahead,
            lookbehind: lookbehind)
    }

    // MARK: - Internals

    private func localWriterIndex(for snap: ReviewSectionInput, writerAfterGlobal: Int?) -> Int? {
        guard let global = writerAfterGlobal else { return nil }
        let local = global - snap.rowOffset
        guard local >= 0 && local < snap.rows.count else { return nil }
        return local
    }

    private func buildSection(
        _ snap: ReviewSectionInput,
        top: CGFloat,
        writerAfterLocal: Int?,
        heightForRow: RowHeight
    ) -> Section {
        var localTops: [CGFloat] = []
        var localHeights: [CGFloat] = []
        localTops.reserveCapacity(snap.rows.count)
        localHeights.reserveCapacity(snap.rows.count)
        var y: CGFloat = 0
        var writerTop: CGFloat = 0
        let dropped = dropsSharedIndent ? Self.sharedIndents(snap.rows) : []
        for i in snap.rows.indices {
            let row = snap.rows[i]
            let h = heightForRow(row, measuredHeights[row.key], dropped.isEmpty ? 0 : dropped[i])
            localTops.append(y)
            localHeights.append(h)
            y += h
            if writerAfterLocal == i {
                writerTop = y
                y += writerHeight
            }
        }
        return Section(
            path: snap.path,
            revision: snap.revision,
            top: top,
            height: y,
            rowOffset: snap.rowOffset,
            rows: snap.rows,
            localTops: localTops,
            localHeights: localHeights,
            dropped: dropped,
            writerAfterLocal: writerAfterLocal,
            writerTop: writerTop,
            writerHeight: writerAfterLocal != nil ? writerHeight : 0)
    }

    /// For each row, the indentation every line it is shown with shares: the
    /// lines from one break to the next. Empty when no run shares any.
    static func sharedIndents(_ rows: [ReviewRow]) -> [Int] {
        var dropped = [Int](repeating: 0, count: rows.count)
        var any = false
        var start = 0
        var least = Int.max
        func close(_ end: Int) {
            if least > 0, least < .max {
                any = true
                for i in start..<end { dropped[i] = least }
            }
            start = end
            least = .max
        }
        for (i, row) in rows.enumerated() {
            switch row.of {
            case .line(let line):
                let (columns, bytes) = CodeWrap.leading(line.text)
                if bytes < line.text.utf8.count { least = min(least, columns) }
            case .break: close(i)
            default: break
            }
        }
        close(rows.count)
        return any ? dropped : []
    }

    private mutating func reflowSection(
        _ sectionIndex: Int, heightForRow: RowHeight
    ) {
        let old = sections[sectionIndex]
        let snap = ReviewSectionInput(
            path: old.path, revision: old.revision, rowOffset: old.rowOffset, rows: old.rows)
        sections[sectionIndex] = buildSection(
            snap, top: old.top, writerAfterLocal: old.writerAfterLocal, heightForRow: heightForRow)
        shiftSectionsFrom(sectionIndex + 1)
    }

    private mutating func shiftSectionsFrom(_ startIndex: Int) {
        var y: CGFloat
        if startIndex == 0 {
            y = showAbove ? aboveHeight : 0
        } else {
            y = sections[startIndex - 1].bottom
        }
        for i in startIndex..<sections.count {
            sections[i].top = y
            y += sections[i].height
        }
        recomputeTotalHeight()
    }

    private mutating func recomputeTotalHeight() {
        let contentEnd = sections.last?.bottom ?? (showAbove ? aboveHeight : 0)
        totalHeight = sections.isEmpty && !showAbove ? bottomPadding : (contentEnd + bottomPadding)
    }

    private func firstSectionIndex(endingAfter minY: CGFloat) -> Int? {
        var lo = 0
        var hi = sections.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if sections[mid].bottom <= minY {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        return lo < sections.count ? lo : nil
    }

    private func sectionIndex(containing y: CGFloat) -> Int? {
        guard let idx = firstSectionIndex(endingAfter: y) else { return nil }
        return sections[idx].top <= y ? idx : nil
    }

    private func firstRowIndex(in sec: Section, endingAfter localMinY: CGFloat) -> Int {
        var lo = 0
        var hi = sec.rows.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            let rowBottom = sec.localTops[mid] + sec.localHeights[mid]
                + (sec.writerAfterLocal == mid ? sec.writerHeight : 0)
            if rowBottom <= localMinY {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        return lo
    }

    private func firstCodeLine(in sectionIndex: Int) -> Int? {
        let rows = sections[sectionIndex].rows
        for i in rows.indices {
            if case .line = rows[i].of { return i }
        }
        return nil
    }

    private func lastCodeLine(in sectionIndex: Int) -> Int? {
        let rows = sections[sectionIndex].rows
        for i in rows.indices.reversed() {
            if case .line = rows[i].of { return i }
        }
        return nil
    }
}
