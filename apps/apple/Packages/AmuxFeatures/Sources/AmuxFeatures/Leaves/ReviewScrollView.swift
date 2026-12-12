import AmuxCore
import AmuxDesign
import AmuxWords
import CoreText
import Observation
import QuartzCore
import SwiftUI
import UIKit

// MARK: - O(log F) Sectioned Layout Index for iOS

/// Per-file layout index for the iOS Review screen.
///
/// Mirrors the Mac `ReviewLayoutIndex`: stores one entry per `ReviewFileSection`
/// so incremental per-file patches, folds, and dynamic comment-height measurements
/// only rebuild the touched section and update prefix sums in O(F) (~120 files),
/// while viewport queries, sticky header clamping, and hit testing run in O(log F).
@MainActor
struct IOSReviewLayoutIndex {
    struct Metrics: Equatable {
        let codeLineHeight: CGFloat
        let hunkHeadHeight: CGFloat
        let gapHeight: CGFloat
        let noteHeight: CGFloat
        let defaultCommentHeight: CGFloat
        let bottomPadding: CGFloat
        let gutter: CGFloat
        let numbersWidth: CGFloat
        let marksWidth: CGFloat
        let width: CGFloat
        let identifierFont: UIFont
        let captionFont: UIFont
        let isAccessibilitySize: Bool

        static func make(theme: IOSFeedTheme, width: CGFloat) -> Metrics {
            let traits = UITraitCollection(preferredContentSizeCategory: Design.category(theme.dynamicTypeSize))
            let footnoteMetrics = UIFontMetrics(forTextStyle: .footnote)
            let monoHeight = ceil(theme.monoSmallFont.lineHeight)
            return Metrics(
                codeLineHeight: max(18, monoHeight + 2),
                hunkHeadHeight: max(24, monoHeight + 10),
                gapHeight: 44,
                noteHeight: max(36, ceil(theme.captionFont.lineHeight) + 20),
                defaultCommentHeight: 88,
                bottomPadding: 120,
                gutter: theme.gutter,
                numbersWidth: ceil(footnoteMetrics.scaledValue(for: 32, compatibleWith: traits)),
                marksWidth: ceil(footnoteMetrics.scaledValue(for: 12, compatibleWith: traits)),
                width: max(width, 1),
                identifierFont: theme.design.uiFont(.identifier, at: theme.dynamicTypeSize),
                captionFont: theme.captionFont,
                isAccessibilitySize: theme.isAccessibilitySize)
        }
    }

    struct SectionLayout {
        let path: String
        let head: ReviewFileHead
        let revision: UInt64
        var rowOffset: Int
        let rows: [ReviewRow]
        let localTops: [CGFloat]
        let heights: [CGFloat]
        let totalHeight: CGFloat
        var top: CGFloat

        var bottom: CGFloat { top + totalHeight }
        var headHeight: CGFloat { heights.first ?? 44 }
    }

    enum VisibleItem {
        case row(sectionIndex: Int, localIndex: Int, globalIndex: Int, row: ReviewRow)
    }

    struct StickyHeader {
        let sectionIndex: Int
        let globalIndex: Int
        let row: ReviewRow
        let file: ReviewFileHead
        let y: CGFloat
        let height: CGFloat
    }

    struct RowLocation: Equatable {
        let sectionIndex: Int
        let localIndex: Int
        let globalIndex: Int
    }

    private(set) var metrics: Metrics
    private(set) var marksSince = true
    private(set) var aboveHeight: CGFloat = 0
    private(set) var sections: [SectionLayout] = []
    private(set) var totalHeight: CGFloat = 120
    private var measuredComments: [String: CGFloat] = [:]

    init(metrics: Metrics) {
        self.metrics = metrics
    }

    mutating func updateMetrics(_ next: Metrics, marksSince: Bool? = nil) -> Bool {
        let nextMarks = marksSince ?? self.marksSince
        let changed =
            abs(next.width - metrics.width) >= 0.5
            || abs(next.codeLineHeight - metrics.codeLineHeight) >= 0.5
            || next.isAccessibilitySize != metrics.isAccessibilitySize
            || next.identifierFont != metrics.identifierFont
            || nextMarks != self.marksSince
        guard changed else { return false }
        let widthOrTypeChanged =
            abs(next.width - metrics.width) >= 0.5
            || abs(next.codeLineHeight - metrics.codeLineHeight) >= 0.5
            || next.isAccessibilitySize != metrics.isAccessibilitySize
        if widthOrTypeChanged {
            measuredComments.removeAll(keepingCapacity: true)
        }
        metrics = next
        self.marksSince = nextMarks
        if !sections.isEmpty {
            let rebuilt = sections.map {
                buildSection(
                    path: $0.path, head: $0.head, revision: $0.revision, rowOffset: $0.rowOffset, rows: $0.rows)
            }
            sections = rebuilt
            recomputeOffsets()
        } else {
            recomputeOffsets()
        }
        return true
    }

    mutating func setAboveHeight(_ height: CGFloat) -> Bool {
        let clamped = max(0, ceil(height))
        guard abs(clamped - aboveHeight) >= 0.5 else { return false }
        aboveHeight = clamped
        recomputeOffsets()
        return true
    }

    mutating func setMeasuredCommentHeight(_ height: CGFloat, forKey key: String, inSection secIdx: Int) -> Bool {
        let clamped = max(44, ceil(height))
        if let existing = measuredComments[key], abs(existing - clamped) < 0.5 {
            return false
        }
        measuredComments[key] = clamped
        guard secIdx >= 0, secIdx < sections.count else { return false }
        let old = sections[secIdx]
        sections[secIdx] = buildSection(
            path: old.path, head: old.head, revision: old.revision, rowOffset: old.rowOffset, rows: old.rows)
        recomputeOffsets()
        return true
    }

    mutating func sync(sections incoming: [ReviewFileSection], forceRebuildAll: Bool = false) {
        if !forceRebuildAll, incoming.count == sections.count {
            var anyChanged = false
            for i in incoming.indices {
                let inc = incoming[i]
                let cur = sections[i]
                if cur.path == inc.path && cur.revision == inc.revision {
                    if cur.rowOffset != inc.rowOffset {
                        sections[i].rowOffset = inc.rowOffset
                    }
                } else {
                    sections[i] = buildSection(
                        path: inc.path, head: inc.head, revision: inc.revision, rowOffset: inc.rowOffset,
                        rows: inc.rows)
                    anyChanged = true
                }
            }
            if anyChanged { recomputeOffsets() }
            return
        }

        var existingByPath: [String: SectionLayout] = [:]
        if !forceRebuildAll {
            existingByPath.reserveCapacity(sections.count)
            for s in sections { existingByPath[s.path] = s }
        }

        var next: [SectionLayout] = []
        next.reserveCapacity(incoming.count)
        for inc in incoming {
            if !forceRebuildAll, var reused = existingByPath[inc.path], reused.revision == inc.revision {
                reused.rowOffset = inc.rowOffset
                next.append(reused)
            } else {
                next.append(
                    buildSection(
                        path: inc.path, head: inc.head, revision: inc.revision, rowOffset: inc.rowOffset,
                        rows: inc.rows))
            }
        }
        sections = next
        recomputeOffsets()
    }

    private func buildSection(
        path: String, head: ReviewFileHead, revision: UInt64, rowOffset: Int, rows: [ReviewRow]
    ) -> SectionLayout {
        var tops: [CGFloat] = []
        var heights: [CGFloat] = []
        tops.reserveCapacity(rows.count)
        heights.reserveCapacity(rows.count)
        var y: CGFloat = 0
        for row in rows {
            tops.append(y)
            let h = rowHeight(for: row)
            heights.append(h)
            y += h
        }
        return SectionLayout(
            path: path, head: head, revision: revision, rowOffset: rowOffset, rows: rows,
            localTops: tops, heights: heights, totalHeight: y, top: 0)
    }

    private func rowHeight(for row: ReviewRow) -> CGFloat {
        switch row.of {
        case .file(let head):
            return Self.measureFileHeadHeight(head: head, marksSince: marksSince, metrics: metrics)
        case .hunk:
            return metrics.hunkHeadHeight
        case .line:
            return metrics.codeLineHeight
        case .gap:
            return metrics.gapHeight
        case .comment:
            return measuredComments[row.key] ?? metrics.defaultCommentHeight
        case .loading, .noLines:
            return metrics.noteHeight
        }
    }

    static func aboutText(for head: ReviewFileHead, marksSince: Bool = true) -> String? {
        var parts: [String] = []
        if let old = head.oldPath { parts.append(ChatWords.reviewRenamedFrom(old)) }
        parts += head.flags.map(ChatWords.reviewFlag)
        if head.binary { parts.append(String(localized: "Binary file")) }
        if !head.inChange { parts.append(ChatWords.reviewOutsideChange) }
        if head.changedSinceLast && marksSince { parts.append(ChatWords.reviewChangedSinceLast) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private static func measureFileHeadHeight(
        head: ReviewFileHead, marksSince: Bool, metrics: Metrics
    ) -> CGFloat {
        let singleLine = ceil(metrics.identifierFont.lineHeight)
        let about = aboutText(for: head, marksSince: marksSince)
        let extraAbout: CGFloat = about != nil ? (2 + ceil(metrics.captionFont.lineHeight)) : 0
        let contentH = 20 + singleLine + extraAbout
        return max(44, contentH)
    }

    private mutating func recomputeOffsets() {
        var y = aboveHeight
        for i in sections.indices {
            sections[i].top = y
            y += sections[i].totalHeight
        }
        totalHeight = y + metrics.bottomPadding
    }

    // MARK: - O(log F) Queries

    func sectionRange(overlapping minY: CGFloat, maxY: CGFloat) -> Range<Int>? {
        guard !sections.isEmpty else { return nil }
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
        let first = lo
        if first >= sections.count || sections[first].top >= maxY { return nil }

        lo = first
        hi = sections.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if sections[mid].top < maxY {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        return first..<lo
    }

    func forEachVisibleItem(
        in minY: CGFloat, maxY: CGFloat, width: CGFloat,
        _ body: (VisibleItem, CGRect) -> Void
    ) {
        guard let secRange = sectionRange(overlapping: minY, maxY: maxY) else { return }
        for secIdx in secRange {
            let sec = sections[secIdx]
            let localMinY = minY - sec.top
            let localMaxY = maxY - sec.top
            let count = sec.rows.count
            guard count > 0 else { continue }

            var lo = 0
            var hi = count
            while lo < hi {
                let mid = (lo + hi) >> 1
                if sec.localTops[mid] + sec.heights[mid] <= localMinY {
                    lo = mid + 1
                } else {
                    hi = mid
                }
            }
            var rowIdx = lo
            while rowIdx < count {
                let top = sec.localTops[rowIdx]
                if top >= localMaxY { break }
                let h = sec.heights[rowIdx]
                let frame = CGRect(x: 0, y: sec.top + top, width: width, height: h)
                body(
                    .row(
                        sectionIndex: secIdx,
                        localIndex: rowIdx,
                        globalIndex: sec.rowOffset + rowIdx,
                        row: sec.rows[rowIdx]),
                    frame)
                rowIdx += 1
            }
        }
    }

    func stickyHeader(forViewportMinY minY: CGFloat) -> StickyHeader? {
        guard !sections.isEmpty else { return nil }
        var lo = 0
        var hi = sections.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if sections[mid].top <= minY {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        let secIdx = lo - 1
        guard secIdx >= 0 else { return nil }
        let sec = sections[secIdx]
        guard let firstRow = sec.rows.first, case .file(let head) = firstRow.of else { return nil }
        let headH = sec.headHeight
        guard sec.totalHeight > headH else { return nil }
        let clampedY = min(minY, sec.bottom - headH)
        return StickyHeader(
            sectionIndex: secIdx,
            globalIndex: sec.rowOffset,
            row: firstRow,
            file: head,
            y: clampedY,
            height: headH)
    }

    func topFilePath(forViewportMinY minY: CGFloat) -> String? {
        guard !sections.isEmpty else { return nil }
        var lo = 0
        var hi = sections.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if sections[mid].bottom <= minY + 1 {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        let idx = min(lo, sections.count - 1)
        return sections[idx].path
    }

    func row(atY y: CGFloat) -> RowLocation? {
        guard !sections.isEmpty else { return nil }
        var lo = 0
        var hi = sections.count - 1
        while lo <= hi {
            let mid = (lo + hi) >> 1
            let sec = sections[mid]
            if y < sec.top {
                hi = mid - 1
            } else if y >= sec.bottom {
                lo = mid + 1
            } else {
                let localY = y - sec.top
                var rLo = 0
                var rHi = sec.rows.count - 1
                while rLo <= rHi {
                    let rMid = (rLo + rHi) >> 1
                    let rTop = sec.localTops[rMid]
                    let rBot = rTop + sec.heights[rMid]
                    if localY < rTop {
                        rHi = rMid - 1
                    } else if localY >= rBot {
                        rLo = rMid + 1
                    } else {
                        return RowLocation(
                            sectionIndex: mid, localIndex: rMid, globalIndex: sec.rowOffset + rMid)
                    }
                }
                return nil
            }
        }
        return nil
    }

    /// Resolves a touch drag Y coordinate to a global code-line index clamped
    /// within `secIdx` (holding at the section's first/last code line when
    /// dragged past its bounds, and returning nil over comments/gaps/hunks).
    func codeLine(atY y: CGFloat, withinSection secIdx: Int) -> Int? {
        guard secIdx >= 0, secIdx < sections.count else { return nil }
        let sec = sections[secIdx]
        if y < sec.top {
            return firstCodeLine(in: secIdx)
        }
        if y >= sec.bottom {
            return lastCodeLine(in: secIdx)
        }
        let localY = y - sec.top
        var lo = 0
        var hi = sec.rows.count - 1
        while lo <= hi {
            let mid = (lo + hi) >> 1
            let rTop = sec.localTops[mid]
            let rBot = rTop + sec.heights[mid]
            if localY < rTop {
                hi = mid - 1
            } else if localY >= rBot {
                lo = mid + 1
            } else {
                if case .line = sec.rows[mid].of {
                    return sec.rowOffset + mid
                }
                return nil
            }
        }
        return nil
    }

    private func firstCodeLine(in secIdx: Int) -> Int? {
        let sec = sections[secIdx]
        for i in sec.rows.indices {
            if case .line = sec.rows[i].of { return sec.rowOffset + i }
        }
        return nil
    }

    private func lastCodeLine(in secIdx: Int) -> Int? {
        let sec = sections[secIdx]
        for i in sec.rows.indices.reversed() {
            if case .line = sec.rows[i].of { return sec.rowOffset + i }
        }
        return nil
    }

    func sectionIndex(containingGlobalRow globalIndex: Int) -> Int? {
        guard !sections.isEmpty else { return nil }
        var lo = 0
        var hi = sections.count - 1
        while lo <= hi {
            let mid = (lo + hi) >> 1
            let sec = sections[mid]
            let start = sec.rowOffset
            let end = start + sec.rows.count
            if globalIndex < start {
                hi = mid - 1
            } else if globalIndex >= end {
                lo = mid + 1
            } else {
                return mid
            }
        }
        return nil
    }

    func frame(ofGlobalRow globalIndex: Int, width: CGFloat) -> CGRect? {
        guard let secIdx = sectionIndex(containingGlobalRow: globalIndex) else { return nil }
        let sec = sections[secIdx]
        let localIdx = globalIndex - sec.rowOffset
        guard localIdx >= 0, localIdx < sec.rows.count else { return nil }
        return CGRect(x: 0, y: sec.top + sec.localTops[localIdx], width: width, height: sec.heights[localIdx])
    }

    func sectionTop(forKey key: String) -> CGFloat? {
        for sec in sections where sec.rows.first?.key == key {
            return sec.top
        }
        return nil
    }

    func sectionTop(forPath path: String) -> CGFloat? {
        for sec in sections where sec.path == path {
            return sec.top
        }
        return nil
    }

    func location(ofKey key: String) -> RowLocation? {
        for (secIdx, sec) in sections.enumerated() {
            if sec.rows.first?.key == key {
                return RowLocation(sectionIndex: secIdx, localIndex: 0, globalIndex: sec.rowOffset)
            }
            for (localIdx, row) in sec.rows.enumerated() where row.key == key {
                return RowLocation(sectionIndex: secIdx, localIndex: localIdx, globalIndex: sec.rowOffset + localIdx)
            }
        }
        return nil
    }

    func rowTop(forKey key: String) -> CGFloat? {
        guard let loc = location(ofKey: key) else { return nil }
        let sec = sections[loc.sectionIndex]
        return sec.top + sec.localTops[loc.localIndex]
    }
}

// MARK: - Pre-resolved Opaque Palette, Glyph Drawing & CoreText Cache

@MainActor
private struct ResolvedIOSReviewColors {
    let style: UIUserInterfaceStyle
    let designName: String
    let ground: CGColor
    let sunken: CGColor
    let hairline: CGColor
    let accent: CGColor
    let accentCommentBar: CGColor
    let ink: CGColor
    let inkUI: UIColor
    let inkMutedUI: UIColor
    let inkFaint: CGColor
    let inkFaintUI: UIColor
    let added: CGColor
    let addedUI: UIColor
    let removed: CGColor
    let removedUI: UIColor
    let addedWash: CGColor
    let removedWash: CGColor
    let extraWash: CGColor
    let selectedWash: CGColor
    let addedMark: CGColor
    let removedMark: CGColor
    let syntaxUI: [TokenKind: UIColor]
    let monoEllipsis: CTLine
    let hunkEllipsis: CTLine
    let headEllipsis: CTLine
    let captionEllipsis: CTLine

    private static func blendOpaque(over base: UIColor, foreground: UIColor, alphaOverride: CGFloat? = nil) -> UIColor {
        var br: CGFloat = 0, bg: CGFloat = 0, bb: CGFloat = 0, ba: CGFloat = 0
        var fr: CGFloat = 0, fg: CGFloat = 0, fb: CGFloat = 0, fa: CGFloat = 0
        guard base.getRed(&br, green: &bg, blue: &bb, alpha: &ba),
              foreground.getRed(&fr, green: &fg, blue: &fb, alpha: &fa)
        else { return base }
        let a = max(0, min(1, alphaOverride ?? fa))
        let inv = 1 - a
        return UIColor(red: fr * a + br * inv, green: fg * a + bg * inv, blue: fb * a + bb * inv, alpha: 1)
    }

    init(theme: IOSFeedTheme, traits: UITraitCollection, identifierFont: UIFont) {
        self.style = traits.userInterfaceStyle
        self.designName = theme.design.name

        func resolve(_ color: UIColor) -> UIColor {
            color.resolvedColor(with: traits)
        }

        let groundUI = resolve(theme.design.ground.uiColor)
        let sunkenRaw = resolve(theme.sunkenColor)
        let hairlineRaw = resolve(theme.hairlineColor)
        let accentUI = resolve(theme.accentColor)
        let inkResolved = resolve(theme.inkColor)
        let inkMutedResolved = resolve(theme.inkMutedColor)
        let inkFaintResolved = resolve(theme.inkFaintColor)
        let addedResolved = resolve(theme.addedColor)
        let removedResolved = resolve(theme.removedColor)

        self.ground = groundUI.cgColor
        self.sunken = Self.blendOpaque(over: groundUI, foreground: sunkenRaw).cgColor
        self.hairline = Self.blendOpaque(over: groundUI, foreground: hairlineRaw).cgColor
        self.accent = accentUI.cgColor
        self.accentCommentBar = Self.blendOpaque(over: groundUI, foreground: accentUI, alphaOverride: 0.6).cgColor
        self.ink = inkResolved.cgColor
        self.inkUI = inkResolved
        self.inkMutedUI = inkMutedResolved
        self.inkFaint = inkFaintResolved.cgColor
        self.inkFaintUI = inkFaintResolved
        self.added = addedResolved.cgColor
        self.addedUI = addedResolved
        self.removed = removedResolved.cgColor
        self.removedUI = removedResolved

        let addedWashUI = Self.blendOpaque(over: groundUI, foreground: addedResolved, alphaOverride: 0.12)
        let removedWashUI = Self.blendOpaque(over: groundUI, foreground: removedResolved, alphaOverride: 0.12)
        let extraWashUI = Self.blendOpaque(over: groundUI, foreground: sunkenRaw, alphaOverride: 0.5)
        let selectedWashUI = Self.blendOpaque(over: groundUI, foreground: accentUI, alphaOverride: 0.18)

        self.addedWash = addedWashUI.cgColor
        self.removedWash = removedWashUI.cgColor
        self.extraWash = extraWashUI.cgColor
        self.selectedWash = selectedWashUI.cgColor
        self.addedMark = Self.blendOpaque(over: addedWashUI, foreground: addedResolved, alphaOverride: 0.30).cgColor
        self.removedMark = Self.blendOpaque(over: removedWashUI, foreground: removedResolved, alphaOverride: 0.30).cgColor

        var syn: [TokenKind: UIColor] = [:]
        for kind in [
            TokenKind.plain, .keyword, .string, .number, .type, .function, .comment, .inserted, .deleted,
        ] {
            syn[kind] = resolve(theme.design.ink(kind).uiColor)
        }
        self.syntaxUI = syn

        self.monoEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(string: "…", attributes: [.font: theme.monoSmallFont, .foregroundColor: inkFaintResolved]))
        self.hunkEllipsis = monoEllipsis
        self.headEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(string: "…", attributes: [.font: identifierFont, .foregroundColor: inkResolved]))
        self.captionEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(string: "…", attributes: [.font: theme.captionFont, .foregroundColor: inkFaintResolved]))
    }
}

@MainActor
private final class IOSReviewGlyphs {
    let monoFont: UIFont
    let monoCTFont: CTFont
    let monoAdvance: CGFloat
    let codeBaselineOffset: CGFloat
    let hunkBaselineOffset: CGFloat
    let digitGlyphs: [CGGlyph]
    let plusGlyph: CGGlyph
    let minusGlyph: CGGlyph
    let ellipsisGlyph: CGGlyph

    init(monoFont: UIFont, codeHeight: CGFloat, hunkHeight: CGFloat) {
        self.monoFont = monoFont
        let ct = monoFont as CTFont
        self.monoCTFont = ct
        let asc = CTFontGetAscent(ct)
        let desc = CTFontGetDescent(ct)
        self.codeBaselineOffset = floor((codeHeight - (asc + desc)) * 0.5 + asc)
        self.hunkBaselineOffset = floor((hunkHeight - (asc + desc)) * 0.5 + asc)

        var digits = [CGGlyph](repeating: 0, count: 10)
        var chars: [UniChar] = (0..<10).map { UniChar(0x30 + $0) }
        CTFontGetGlyphsForCharacters(ct, &chars, &digits, 10)
        self.digitGlyphs = digits

        var adv = CGSize.zero
        var zero = digits[0]
        CTFontGetAdvancesForGlyphs(ct, .horizontal, &zero, &adv, 1)
        self.monoAdvance = adv.width > 0 ? adv.width : 7.0

        var ch: UniChar = 0x2B
        var g: CGGlyph = 0
        CTFontGetGlyphsForCharacters(ct, &ch, &g, 1)
        self.plusGlyph = g

        ch = 0x2212
        g = 0
        if !CTFontGetGlyphsForCharacters(ct, &ch, &g, 1) || g == 0 {
            ch = 0x2D
            CTFontGetGlyphsForCharacters(ct, &ch, &g, 1)
        }
        self.minusGlyph = g

        ch = 0x22EF // '⋯'
        g = 0
        if !CTFontGetGlyphsForCharacters(ct, &ch, &g, 1) || g == 0 {
            ch = 0x2026
            CTFontGetGlyphsForCharacters(ct, &ch, &g, 1)
        }
        self.ellipsisGlyph = g
    }

    func drawNumber(_ value: UInt32, rightEdge: CGFloat, baselineY: CGFloat, color: CGColor, in ctx: CGContext) {
        var v = value
        var count = 0
        var glyphs: (CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph, CGGlyph) = (0, 0, 0, 0, 0, 0, 0, 0)
        withUnsafeMutablePointer(to: &glyphs) { ptr in
            ptr.withMemoryRebound(to: CGGlyph.self, capacity: 8) { buf in
                if v == 0 {
                    buf[0] = digitGlyphs[0]
                    count = 1
                } else {
                    while v > 0 && count < 8 {
                        buf[count] = digitGlyphs[Int(v % 10)]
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

                let adv = monoAdvance
                let startX = rightEdge - CGFloat(count) * adv
                var positions: (CGPoint, CGPoint, CGPoint, CGPoint, CGPoint, CGPoint, CGPoint, CGPoint) = (
                    .zero, .zero, .zero, .zero, .zero, .zero, .zero, .zero
                )
                withUnsafeMutablePointer(to: &positions) { pPtr in
                    pPtr.withMemoryRebound(to: CGPoint.self, capacity: 8) { pBuf in
                        for i in 0..<count {
                            pBuf[i] = CGPoint(x: startX + CGFloat(i) * adv, y: baselineY)
                        }
                        ctx.setFillColor(color)
                        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
                        CTFontDrawGlyphs(monoCTFont, buf, pBuf, count, ctx)
                    }
                }
            }
        }
    }

    func drawGlyph(_ glyph: CGGlyph, x: CGFloat, baselineY: CGFloat, color: CGColor, in ctx: CGContext) {
        var g = glyph
        var pt = CGPoint(x: x, y: baselineY)
        ctx.setFillColor(color)
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        CTFontDrawGlyphs(monoCTFont, &g, &pt, 1, ctx)
    }
}

private struct IOSChangedSpan {
    let x: CGFloat
    let width: CGFloat
}

private struct IOSCachedCodeLine {
    let ctLine: CTLine
    let lineWidth: CGFloat
    let changedSpans: [IOSChangedSpan]
}

@MainActor
private final class IOSReviewLineCache {
    private struct Key: Hashable {
        let key: String
        let sectionRevision: UInt64
    }

    private static let capacity = 1024
    private var entries: [Key: IOSCachedCodeLine] = [:]
    private var order: [Key] = []
    private var hunks: [Key: (CTLine, CGFloat)] = [:]
    private var styleKey: String = ""

    func clear() {
        entries.removeAll(keepingCapacity: true)
        order.removeAll(keepingCapacity: true)
        hunks.removeAll(keepingCapacity: true)
    }

    func syncStyle(_ key: String) {
        guard styleKey != key else { return }
        styleKey = key
        clear()
    }

    func hunkLine(
        for key: String, sectionRevision: UInt64, hunk: ReviewHunkHead, font: UIFont, colors: ResolvedIOSReviewColors
    ) -> (CTLine, CGFloat) {
        let ck = Key(key: key, sectionRevision: sectionRevision)
        if let hit = hunks[ck] { return hit }
        let text = hunk.scope.isEmpty
            ? ChatWords.reviewLines(start: hunk.newStart, end: hunk.newStart)
            : hunk.scope.joined(separator: " \u{203A} ")
        let ct = CTLineCreateWithAttributedString(
            NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: colors.inkFaintUI]))
        let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
        if hunks.count >= 256 { hunks.removeAll(keepingCapacity: true) }
        hunks[ck] = (ct, w)
        return (ct, w)
    }

    func line(
        for key: String, sectionRevision: UInt64, code: ReviewCodeLine, font: UIFont, colors: ResolvedIOSReviewColors
    ) -> IOSCachedCodeLine {
        let ck = Key(key: key, sectionRevision: sectionRevision)
        if let hit = entries[ck] { return hit }
        let built = Self.build(code, font: font, colors: colors)
        if entries.count >= Self.capacity, !order.isEmpty {
            let drop = Self.capacity / 4
            for old in order.prefix(drop) { entries.removeValue(forKey: old) }
            order.removeFirst(min(drop, order.count))
        }
        entries[ck] = built
        order.append(ck)
        return built
    }

    private static func build(
        _ line: ReviewCodeLine, font: UIFont, colors: ResolvedIOSReviewColors
    ) -> IOSCachedCodeLine {
        let text = line.text.isEmpty ? " " : line.text
        if line.runs.isEmpty {
            let ct = CTLineCreateWithAttributedString(
                NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: colors.inkUI]))
            let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
            return IOSCachedCodeLine(ctLine: ct, lineWidth: w, changedSpans: [])
        }

        let attr = NSMutableAttributedString(
            string: text, attributes: [.font: font, .foregroundColor: colors.inkUI])
        var changedRanges: [(Int, Int)] = []

        if text.utf8.count == text.utf16.count {
            var offset = 0
            let total = text.utf8.count
            for run in line.runs {
                let start = offset
                let end = min(total, start + Int(run.len))
                offset = end
                guard end > start else { continue }
                if let color = colors.syntaxUI[run.kind] {
                    attr.addAttribute(.foregroundColor, value: color, range: NSRange(location: start, length: end - start))
                }
                if run.changed { changedRanges.append((start, end)) }
            }
        } else {
            let utf8 = text.utf8
            var cursor = utf8.startIndex
            var u16 = 0
            let totalU16 = text.utf16.count
            for run in line.runs {
                let next = utf8.index(cursor, offsetBy: Int(run.len), limitedBy: utf8.endIndex) ?? utf8.endIndex
                let len16 = text[cursor..<next].utf16.count
                cursor = next
                let start = u16
                let end = min(totalU16, start + len16)
                u16 = end
                guard end > start else { continue }
                if let color = colors.syntaxUI[run.kind] {
                    attr.addAttribute(.foregroundColor, value: color, range: NSRange(location: start, length: end - start))
                }
                if run.changed { changedRanges.append((start, end)) }
            }
        }

        let ct = CTLineCreateWithAttributedString(attr)
        let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
        var spans: [IOSChangedSpan] = []
        if !changedRanges.isEmpty {
            spans.reserveCapacity(changedRanges.count)
            for (s, e) in changedRanges {
                let x0 = CGFloat(CTLineGetOffsetForStringIndex(ct, s, nil))
                let x1 = CGFloat(CTLineGetOffsetForStringIndex(ct, e, nil))
                if x1 > x0 { spans.append(IOSChangedSpan(x: x0, width: x1 - x0)) }
            }
        }
        return IOSCachedCodeLine(ctLine: ct, lineWidth: w, changedSpans: spans)
    }
}

// MARK: - Shared File Header Drawing & Pinned Sticky View

@MainActor
private enum IOSReviewFileHeadDrawer {
    static func draw(
        file: ReviewFileHead,
        in rect: CGRect,
        marksSince: Bool,
        selected: Bool,
        metrics: IOSReviewLayoutIndex.Metrics,
        monoSmallFont: UIFont,
        colors: ResolvedIOSReviewColors,
        ctx: CGContext
    ) {
        ctx.setFillColor(selected ? colors.selectedWash : colors.ground)
        ctx.fill(rect)
        if selected {
            ctx.setFillColor(colors.accent)
            ctx.fill(CGRect(x: rect.minX, y: rect.minY, width: 3, height: rect.height))
        }
        ctx.setFillColor(colors.hairline)
        ctx.fill(CGRect(x: rect.minX, y: rect.maxY - 0.5, width: rect.width, height: 0.5))

        // Fold chevron on the leading edge.
        let leftPad = metrics.gutter
        ctx.saveGState()
        ctx.setStrokeColor(colors.inkFaint)
        ctx.setLineWidth(1.5)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        let cy = rect.minY + 10 + ceil(metrics.identifierFont.lineHeight) * 0.5
        if file.folded {
            ctx.move(to: CGPoint(x: leftPad + 4, y: cy - 4))
            ctx.addLine(to: CGPoint(x: leftPad + 9, y: cy))
            ctx.addLine(to: CGPoint(x: leftPad + 4, y: cy + 4))
        } else {
            ctx.move(to: CGPoint(x: leftPad + 2, y: cy - 2.5))
            ctx.addLine(to: CGPoint(x: leftPad + 6.5, y: cy + 2.5))
            ctx.addLine(to: CGPoint(x: leftPad + 11, y: cy - 2.5))
        }
        ctx.strokePath()
        ctx.restoreGState()

        let idCT = metrics.identifierFont as CTFont
        let idAsc = CTFontGetAscent(idCT)
        let pathBaselineY = rect.minY + 10 + floor(idAsc)

        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)

        // Trailing delta (+N −M) and comment badge.
        var rightX = rect.maxX - metrics.gutter
        func drawRight(_ text: String, font: UIFont, color: UIColor, gap: CGFloat = 6) {
            let ct = CTLineCreateWithAttributedString(
                NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color]))
            let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
            rightX -= w
            ctx.textPosition = CGPoint(x: rightX, y: pathBaselineY)
            CTLineDraw(ct, ctx)
            rightX -= gap
        }

        if file.removed > 0 { drawRight("\u{2212}\(file.removed)", font: monoSmallFont, color: colors.removedUI) }
        if file.added > 0 { drawRight("+\(file.added)", font: monoSmallFont, color: colors.addedUI) }
        if file.comments > 0 {
            drawRight("\(file.comments)", font: metrics.captionFont, color: UIColor(cgColor: colors.accent), gap: 3)
            let iconW: CGFloat = 11
            let iconH: CGFloat = 10
            rightX -= iconW
            let iy = cy - iconH * 0.5
            ctx.saveGState()
            ctx.setStrokeColor(colors.accent)
            ctx.setLineWidth(1.2)
            let bubble = CGRect(x: rightX, y: iy, width: iconW, height: iconH - 2)
            ctx.addPath(CGPath(roundedRect: bubble, cornerWidth: 2, cornerHeight: 2, transform: nil))
            ctx.strokePath()
            ctx.restoreGState()
            rightX -= 6
        }

        // File path, head-truncated to fit.
        let leftX = leftPad + 22
        let avail = max(0, rightX - leftX - 4)
        guard avail > 0 else { return }

        let pathColor = file.inChange ? colors.inkUI : colors.inkMutedUI
        let pathLine = CTLineCreateWithAttributedString(
            NSAttributedString(string: file.path, attributes: [.font: metrics.identifierFont, .foregroundColor: pathColor]))
        let pathW = CGFloat(CTLineGetTypographicBounds(pathLine, nil, nil, nil))
        ctx.textPosition = CGPoint(x: leftX, y: pathBaselineY)
        if pathW > avail, let trunc = CTLineCreateTruncatedLine(pathLine, Double(avail), .start, colors.headEllipsis) {
            CTLineDraw(trunc, ctx)
        } else {
            CTLineDraw(pathLine, ctx)
        }

        if let about = IOSReviewLayoutIndex.aboutText(for: file, marksSince: marksSince) {
            let capCT = metrics.captionFont as CTFont
            let aboutY = rect.minY + 10 + ceil(metrics.identifierFont.lineHeight) + 2 + floor(CTFontGetAscent(capCT))
            let aboutLine = CTLineCreateWithAttributedString(
                NSAttributedString(string: about, attributes: [.font: metrics.captionFont, .foregroundColor: colors.inkFaintUI]))
            let aboutW = CGFloat(CTLineGetTypographicBounds(aboutLine, nil, nil, nil))
            ctx.textPosition = CGPoint(x: leftX, y: aboutY)
            if aboutW > avail, let trunc = CTLineCreateTruncatedLine(aboutLine, Double(avail), .end, colors.captionEllipsis) {
                CTLineDraw(trunc, ctx)
            } else {
                CTLineDraw(aboutLine, ctx)
            }
        }
    }
}

private final class IOSReviewCanvasLayer: CALayer {
    nonisolated(unsafe) weak var owner: IOSReviewCanvasView?

    override func draw(in ctx: CGContext) {
        nonisolated(unsafe) let unsafeOwner = owner
        nonisolated(unsafe) let unsafeCtx = ctx
        MainActor.assumeIsolated {
            unsafeOwner?.drawLayer(in: unsafeCtx)
        }
    }
}

/// Viewport-sized 8-bit opaque `CALayer` canvas pinned to the visible rect of
/// `IOSReviewFeedView`. Never exceeds screen bounds, avoiding iOS Metal 8192px
/// backing-store limits and `ARGB16F` software blending.
@MainActor
private final class IOSReviewCanvasView: UIView {
    var onDraw: ((CGContext, CGRect) -> Void)?

    override class var layerClass: AnyClass { IOSReviewCanvasLayer.self }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        isUserInteractionEnabled = false
        contentMode = .redraw
        if let canvasLayer = layer as? IOSReviewCanvasLayer {
            canvasLayer.owner = self
            canvasLayer.isOpaque = true
            canvasLayer.contentsFormat = .RGBA8Uint
            canvasLayer.needsDisplayOnBoundsChange = false
            canvasLayer.actions = [
                "position": NSNull(),
                "bounds": NSNull(),
                "contents": NSNull(),
            ]
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        syncScale()
    }

    func syncScale() {
        let scale = window?.screen.scale ?? traitCollection.displayScale
        if scale > 0, layer.contentsScale != scale {
            layer.contentsScale = scale
        }
        layer.isOpaque = true
        layer.contentsFormat = .RGBA8Uint
    }

    func drawLayer(in ctx: CGContext) {
        let localClip = ctx.boundingBoxOfClipPath
        guard !localClip.isEmpty else { return }
        let originY = frame.minY
        let dirtyInDoc = CGRect(
            x: localClip.minX,
            y: localClip.minY + originY,
            width: localClip.width,
            height: localClip.height)
        ctx.saveGState()
        ctx.translateBy(x: 0, y: -originY)
        onDraw?(ctx, dirtyInDoc)
        ctx.restoreGState()
    }
}

/// Single pinned sticky file header floating at the top of the visible diff.
@MainActor
private final class IOSReviewStickyHeaderView: UIView, UIContextMenuInteractionDelegate {
    private var file: ReviewFileHead?
    private var globalIndex: Int = 0
    private var marksSince = true
    private var selected = false

    var onDrawHead: ((CGContext, CGRect, ReviewFileHead, Bool, Bool) -> Void)?
    var onToggle: ((String) -> Void)?
    var onCommentOnFile: ((Int) -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        layer.isOpaque = true
        layer.contentsFormat = .RGBA8Uint
        let tap = UITapGestureRecognizer(target: self, action: #selector(handleTap))
        addGestureRecognizer(tap)
        addInteraction(UIContextMenuInteraction(delegate: self))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(file: ReviewFileHead, globalIndex: Int, marksSince: Bool, selected: Bool) {
        let changed = self.file != file || self.globalIndex != globalIndex
            || self.marksSince != marksSince || self.selected != selected
        self.file = file
        self.globalIndex = globalIndex
        self.marksSince = marksSince
        self.selected = selected
        accessibilityLabel = file.path
        accessibilityValue = [file.folded ? "folded" : "open", selected ? "selected" : nil]
            .compactMap { $0 }.joined(separator: " ")
        if changed { setNeedsDisplay() }
    }

    @objc private func handleTap() {
        guard let path = file?.path else { return }
        onToggle?(path)
    }

    override func draw(_ rect: CGRect) {
        guard let file, let ctx = UIGraphicsGetCurrentContext() else { return }
        onDrawHead?(ctx, bounds, file, marksSince, selected)
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let file else { return nil }
        let idx = globalIndex
        let path = file.path
        let folded = file.folded
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            let comment = UIAction(
                title: String(localized: "Comment on the File"),
                image: AmuxIcon.messageSquareText.uiImage(size: 22)
            ) { _ in self?.onCommentOnFile?(idx) }
            let toggle = UIAction(
                title: folded ? String(localized: "Open") : String(localized: "Fold"),
                image: (folded ? AmuxIcon.chevronDown : AmuxIcon.chevronRight).uiImage(size: 22)
            ) { _ in self?.onToggle?(path) }
            return UIMenu(children: [comment, toggle])
        }
    }
}

// MARK: - Imperative Scroll Controller

/// Imperative scroll handle bridging `ReviewScreen` toolbar actions (`files`
/// menu, title tap-to-top, and comment sheet line focus) into `IOSReviewFeedView`.
@MainActor
final class IOSReviewScrollController {
    weak var view: IOSReviewFeedView?

    func scrollToTop() {
        view?.scrollToTop()
    }

    func scrollToFile(path: String) {
        view?.scrollToFile(path: path)
    }

    func scrollToRow(key: String, anchorFraction: CGFloat = 0.3) {
        view?.scrollToRow(key: key, anchorFraction: anchorFraction)
    }
}

/// Observes the active top file path in isolation so scrolling past file
/// headers only updates the toolbar `files` menu checkmark without invalidating
/// the entire `ReviewScreen` body.
@MainActor
@Observable
final class IOSReviewVisibleFile {
    var path: String?
}

// MARK: - Virtualized UIKit Review Scroll View

@MainActor
final class IOSReviewFeedView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate,
    UIContextMenuInteractionDelegate
{
    private static let hostedOverscan: CGFloat = 120

    private let canvas = IOSReviewCanvasView(frame: .zero)
    private let hostedContainer = UIView(frame: .zero)
    private let stickyHeader = IOSReviewStickyHeaderView(frame: .zero)
    private let refresh = UIRefreshControl()
    private let selectionFeedback = UISelectionFeedbackGenerator()

    private var session: ReviewSession?
    private var theme: IOSFeedTheme
    private var env: ReviewHostEnvironment
    private var layoutIndex: IOSReviewLayoutIndex
    private let lineCache = IOSReviewLineCache()
    private var resolvedColors: ResolvedIOSReviewColors?
    private var glyphs: IOSReviewGlyphs?

    private weak var visibleFile: IOSReviewVisibleFile?
    private var reported: ReportedElements?
    private var onTapLine: ((Int) -> Void)?
    private var onCommentOnFile: ((Int) -> Void)?
    private var onEditComment: ((ReviewCommentRow) -> Void)?
    private var buildAbove: (() -> AnyView)?
    private var hasAbove = false
    private var lastAboveSignature: UInt64 = 0
    private var footHeight: CGFloat = 0

    // Rare hosted views.
    private var aboveHost: UIHostingController<AnyView>?
    private var activeHosted: [String: UIHostingController<AnyView>] = [:]
    private var activeHostedSig: [String: UInt64] = [:]

    // Gesture recognizers retained for delegate disambiguation.
    private var tapGesture: UITapGestureRecognizer!
    private var holdGesture: UILongPressGestureRecognizer!

    // Sync deduplication.
    private var lastRevision: UInt64 = .max
    private var lastSnapshot: String?
    private var lastView: ReviewView?
    private var lastSelected: ClosedRange<Int>?
    private var lastWidth: CGFloat = 0
    private var observationGen: UInt64 = 0

    // Touch drag selection & edge auto-scroll.
    private var dragSectionIndex: Int?
    private var dragReachedGlobal: Int?
    private var dragViewportY: CGFloat?
    private var edgeScrollTask: Task<Void, Never>?

    init(theme: IOSFeedTheme, env: ReviewHostEnvironment) {
        self.theme = theme
        self.env = env
        let metrics = IOSReviewLayoutIndex.Metrics.make(theme: theme, width: 393)
        self.layoutIndex = IOSReviewLayoutIndex(metrics: metrics)
        super.init(frame: .zero)

        backgroundColor = theme.design.ground.uiColor
        alwaysBounceVertical = true
        keyboardDismissMode = .interactive
        delegate = self

        addSubview(canvas)
        addSubview(hostedContainer)
        stickyHeader.isHidden = true
        addSubview(stickyHeader)

        refresh.addTarget(self, action: #selector(handleRefresh), for: .valueChanged)
        refreshControl = refresh

        canvas.onDraw = { [weak self] ctx, dirtyRect in
            self?.drawCanvas(in: ctx, dirtyRect: dirtyRect)
        }
        stickyHeader.onDrawHead = { [weak self] ctx, rect, file, marksSince, selected in
            self?.drawHead(in: ctx, rect: rect, file: file, marksSince: marksSince, selected: selected)
        }
        stickyHeader.onToggle = { [weak self] path in self?.toggleFileFromSticky(path) }
        stickyHeader.onCommentOnFile = { [weak self] idx in self?.onCommentOnFile?(idx) }

        let tap = UITapGestureRecognizer(target: self, action: #selector(handleTap(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = self
        addGestureRecognizer(tap)
        self.tapGesture = tap

        let hold = UILongPressGestureRecognizer(target: self, action: #selector(handleHoldDrag(_:)))
        hold.minimumPressDuration = ReviewScreen.hold
        hold.delegate = self
        addGestureRecognizer(hold)
        self.holdGesture = hold

        addInteraction(UIContextMenuInteraction(delegate: self))
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitDisplayScale.self]) {
            (self: IOSReviewFeedView, _) in
            self.resolvedColors = nil
            self.lineCache.clear()
            self.canvas.syncScale()
            self.invalidateCanvas()
            self.stickyHeader.setNeedsDisplay()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    deinit {
        edgeScrollTask?.cancel()
    }

    func update(
        session: ReviewSession,
        theme: IOSFeedTheme,
        env: ReviewHostEnvironment,
        hasAbove: Bool,
        aboveSignature: UInt64,
        footHeight: CGFloat,
        visibleFile: IOSReviewVisibleFile,
        reported: ReportedElements,
        onTapLine: @escaping (Int) -> Void,
        onCommentOnFile: @escaping (Int) -> Void,
        onEditComment: @escaping (ReviewCommentRow) -> Void,
        buildAbove: @escaping () -> AnyView
    ) {
        self.visibleFile = visibleFile
        self.reported = reported
        self.onTapLine = onTapLine
        self.onCommentOnFile = onCommentOnFile
        self.onEditComment = onEditComment
        self.buildAbove = buildAbove
        self.footHeight = footHeight

        let marksSince = session.page.header?.view == .all
        let themeChanged = self.theme !== theme || self.env != env
        self.theme = theme
        self.env = env
        if themeChanged || layoutIndex.marksSince != marksSince {
            backgroundColor = theme.design.ground.uiColor
            resolvedColors = nil
            glyphs = nil
            lineCache.clear()
            updateMetricsIfNeeded(width: max(bounds.width, 1), marksSince: marksSince)
        }

        let aboveChanged = self.hasAbove != hasAbove || self.lastAboveSignature != aboveSignature
        self.hasAbove = hasAbove
        self.lastAboveSignature = aboveSignature
        if !hasAbove {
            aboveHost?.view.removeFromSuperview()
            aboveHost = nil
            _ = layoutIndex.setAboveHeight(0)
        } else {
            syncAboveHost(forceContentUpdate: themeChanged || aboveChanged)
        }

        let switched = self.session !== session
        if switched {
            self.session = session
            resetForNewSession()
            observationGen &+= 1
            observeSession(generation: observationGen)
        }
        syncFromSession(force: switched || themeChanged || aboveChanged)
    }

    private func resetForNewSession() {
        lastRevision = .max
        lastSnapshot = nil
        lastView = nil
        lastSelected = nil
        endDrag()
        lineCache.clear()
        stickyHeader.isHidden = true
        for host in activeHosted.values { host.view.removeFromSuperview() }
        activeHosted.removeAll()
        activeHostedSig.removeAll()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let width = bounds.width
        if width > 0, abs(width - lastWidth) >= 0.5 {
            lastWidth = width
            updateMetricsIfNeeded(width: width, marksSince: session?.page.header?.view == .all)
            if hasAbove { syncAboveHost(forceContentUpdate: false) }
            updateContentSize()
            syncCanvasAndOverlays()
            invalidateCanvas()
        } else {
            syncCanvasFrame()
            syncStickyHeader()
        }
    }

    private func updateMetricsIfNeeded(width: CGFloat, marksSince: Bool? = nil) {
        let next = IOSReviewLayoutIndex.Metrics.make(theme: theme, width: width)
        if layoutIndex.updateMetrics(next, marksSince: marksSince) {
            glyphs = nil
        }
    }

    private func toggleFileFromSticky(_ path: String) {
        guard let session else { return }
        if let sec = layoutIndex.sections.first(where: { $0.path == path }), !sec.head.folded {
            let topEdge = contentOffset.y + adjustedContentInset.top
            if topEdge > sec.top {
                let target = clampOffsetY(sec.top - adjustedContentInset.top)
                setContentOffset(CGPoint(x: 0, y: target), animated: false)
            }
        }
        session.toggleFile(path)
    }

    // MARK: - Observation & Sync

    private func observeSession(generation: UInt64) {
        guard generation == observationGen, let session else { return }
        withObservationTracking {
            _ = session.revision
            _ = session.selected
            _ = session.page.header?.snapshot
            _ = session.page.header?.view
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.observationGen == generation else { return }
                self.observeSession(generation: generation)
                self.syncFromSession(force: false)
            }
        }
    }

    private func syncFromSession(force: Bool) {
        guard let session else { return }
        let rev = session.revision
        let snap = session.page.header?.snapshot
        let viewMode = session.page.header?.view
        let selected = session.selected

        let oldSelected = lastSelected
        let snapshotOrViewChanged = snap != lastSnapshot || viewMode != lastView
        let pageChanged = force || rev != lastRevision || snapshotOrViewChanged
        let selectionChanged = force || selected != oldSelected
        guard pageChanged || selectionChanged else { return }

        if snapshotOrViewChanged { lineCache.clear() }
        lastRevision = rev
        lastSnapshot = snap
        lastView = viewMode
        lastSelected = selected

        if pageChanged {
            let visMinY = contentOffset.y + adjustedContentInset.top
            let heldAnchor: (key: String, deltaY: CGFloat, oldTop: CGFloat)? = {
                guard visMinY > 1, let loc = layoutIndex.row(atY: visMinY) else { return nil }
                let sec = layoutIndex.sections[loc.sectionIndex]
                let rowTop = sec.top + sec.localTops[loc.localIndex]
                return (sec.rows[loc.localIndex].key, visMinY - rowTop, rowTop)
            }()

            layoutIndex.sync(sections: session.fileSections, forceRebuildAll: force)
            updateContentSize()

            if let heldAnchor, let newLoc = layoutIndex.location(ofKey: heldAnchor.key) {
                let sec = layoutIndex.sections[newLoc.sectionIndex]
                let newTop = sec.top + sec.localTops[newLoc.localIndex]
                if abs(newTop - heldAnchor.oldTop) >= 0.5 {
                    let targetOffset = newTop + heldAnchor.deltaY - adjustedContentInset.top
                    let clamped = clampOffsetY(targetOffset)
                    setContentOffset(CGPoint(x: 0, y: clamped), animated: false)
                }
            }

            syncCanvasAndOverlays()
            invalidateCanvas()
        } else if selectionChanged {
            invalidateSelectionDelta(old: oldSelected, new: selected)
            syncStickyHeader()
            if env.reportsElements { publishReportedElements() }
        }
    }

    private func updateContentSize() {
        let width = max(bounds.width, 1)
        let height = max(layoutIndex.totalHeight, bounds.height)
        let target = CGSize(width: width, height: height)
        if contentSize != target {
            contentSize = target
        }
        let containerFrame = CGRect(origin: .zero, size: target)
        if hostedContainer.frame != containerFrame {
            hostedContainer.frame = containerFrame
        }
    }

    private func clampOffsetY(_ y: CGFloat) -> CGFloat {
        let minY = -adjustedContentInset.top
        let maxY = max(minY, contentSize.height - bounds.height + adjustedContentInset.bottom)
        return min(maxY, max(minY, y))
    }

    // MARK: - Imperative Navigation

    func scrollToTop() {
        setContentOffset(CGPoint(x: 0, y: -adjustedContentInset.top), animated: true)
    }

    func scrollToFile(path: String) {
        guard let top = layoutIndex.sectionTop(forPath: path) else { return }
        if let session, session.page.toFetch.contains(path) {
            session.prioritize([path])
        }
        let target = clampOffsetY(top - adjustedContentInset.top)
        setContentOffset(CGPoint(x: 0, y: target), animated: false)
        syncCanvasAndOverlays()
    }

    func scrollToRow(key: String, anchorFraction: CGFloat) {
        guard let top = layoutIndex.rowTop(forKey: key) else { return }
        let visH = max(1, bounds.height - adjustedContentInset.top - adjustedContentInset.bottom)
        let target = clampOffsetY(top - adjustedContentInset.top - visH * anchorFraction)
        setContentOffset(CGPoint(x: 0, y: target), animated: true)
    }

    // MARK: - UIScrollViewDelegate

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        syncCanvasAndOverlays()
    }

    @objc private func handleRefresh() {
        guard let session else {
            refresh.endRefreshing()
            return
        }
        Task { @MainActor [weak self] in
            _ = await session.refresh()?.value
            self?.refresh.endRefreshing()
        }
    }

    // MARK: - Viewport Canvas & Overlays

    private func syncCanvasFrame() {
        guard bounds.width > 0, bounds.height > 0 else { return }
        let target = CGRect(x: 0, y: contentOffset.y, width: bounds.width, height: bounds.height)
        if canvas.frame != target {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            canvas.frame = target
            CATransaction.commit()
            canvas.layer.setNeedsDisplay()
        }
    }

    private func invalidateCanvas(inDocRect docRect: CGRect? = nil) {
        syncCanvasFrame()
        guard let docRect else {
            canvas.layer.setNeedsDisplay()
            return
        }
        let clipped = docRect.intersection(canvas.frame)
        guard !clipped.isNull, !clipped.isEmpty else { return }
        let local = clipped.offsetBy(dx: -canvas.frame.minX, dy: -canvas.frame.minY)
        canvas.layer.setNeedsDisplay(local)
    }

    private func invalidateSelectionDelta(old: ClosedRange<Int>?, new: ClosedRange<Int>?) {
        let width = max(bounds.width, 1)
        for range in [old, new].compactMap({ $0 }) {
            guard let top = layoutIndex.frame(ofGlobalRow: range.lowerBound, width: width),
                  let bot = layoutIndex.frame(ofGlobalRow: range.upperBound, width: width)
            else { continue }
            let union = CGRect(x: 0, y: top.minY, width: width, height: bot.maxY - top.minY)
            invalidateCanvas(inDocRect: union)
        }
    }

    private func syncStickyHeader() {
        guard let session else { return }
        let topEdge = contentOffset.y + adjustedContentInset.top
        let width = max(bounds.width, 1)
        if let sticky = layoutIndex.stickyHeader(forViewportMinY: topEdge) {
            let selected = session.isSelected(sticky.globalIndex)
            let marksSince = session.page.header?.view == .all
            stickyHeader.configure(
                file: sticky.file, globalIndex: sticky.globalIndex, marksSince: marksSince, selected: selected)
            let target = CGRect(x: 0, y: sticky.y, width: width, height: sticky.height)
            if stickyHeader.frame != target { stickyHeader.frame = target }
            if stickyHeader.isHidden { stickyHeader.isHidden = false }
        } else if !stickyHeader.isHidden {
            stickyHeader.isHidden = true
        }
    }

    private func syncCanvasAndOverlays() {
        syncCanvasFrame()
        syncStickyHeader()
        guard let session else { return }

        let topEdge = contentOffset.y + adjustedContentInset.top
        if let visibleFile {
            let nextPath = layoutIndex.topFilePath(forViewportMinY: topEdge)
            if visibleFile.path != nextPath {
                visibleFile.path = nextPath
            }
        }

        let visMinY = contentOffset.y - Self.hostedOverscan
        let visMaxY = contentOffset.y + bounds.height + Self.hostedOverscan
        let width = max(bounds.width, 1)

        var seenHosted: Set<String> = []
        var measuredCommentUpdates: [(key: String, secIdx: Int, height: CGFloat)] = []

        layoutIndex.forEachVisibleItem(in: visMinY, maxY: visMaxY, width: width) { item, frame in
            guard case .row(let secIdx, _, _, let row) = item else { return }
            switch row.of {
            case .gap(let gap):
                seenHosted.insert(row.key)
                let sig = hashValue(gap)
                let host = ensureHosted(forKey: row.key, signature: sig) { [weak session] in
                    AnyView(ReviewGapRow(gap: gap) { session?.moreContext($0) })
                }
                if host.view.frame != frame { host.view.frame = frame }
            case .comment(let comment):
                seenHosted.insert(row.key)
                let sig = hashValue(comment)
                let host = ensureHosted(forKey: row.key, signature: sig) { [weak self, weak session] in
                    AnyView(
                        Button {
                            if comment.folded {
                                session?.toggleComment(comment.id)
                            } else {
                                self?.onEditComment?(comment)
                            }
                        } label: {
                            ReviewCommentCard(comment: comment)
                        }
                        .buttonStyle(.amuxPush)
                        .accessibilityHint(comment.folded ? "Opens the comment" : "Edits the comment")
                        .identified("review.comment", label: comment.text, value: ReviewWords.commentValue(comment)))
                }
                let measured = max(44, ceil(host.sizeThatFits(in: CGSize(width: width, height: .greatestFiniteMagnitude)).height))
                if abs(measured - frame.height) >= 0.5 {
                    measuredCommentUpdates.append((row.key, secIdx, measured))
                }
                let actualFrame = CGRect(x: 0, y: frame.minY, width: width, height: measured)
                if host.view.frame != actualFrame { host.view.frame = actualFrame }
            case .file, .hunk, .line, .loading, .noLines:
                break
            }
        }

        // Apply any variable comment-height updates AFTER `forEachVisibleItem`
        // finishes (avoiding Swift exclusivity violation on `self.layoutIndex`),
        // then reposition hosted views and redraw the canvas.
        if !measuredCommentUpdates.isEmpty {
            var anyHeightChanged = false
            for update in measuredCommentUpdates {
                if layoutIndex.setMeasuredCommentHeight(update.height, forKey: update.key, inSection: update.secIdx) {
                    anyHeightChanged = true
                }
            }
            if anyHeightChanged {
                updateContentSize()
                layoutIndex.forEachVisibleItem(in: visMinY, maxY: visMaxY, width: width) { item, frame in
                    guard case .row(_, _, _, let row) = item else { return }
                    if let host = activeHosted[row.key], host.view.frame != frame {
                        host.view.frame = frame
                    }
                }
                syncStickyHeader()
                invalidateCanvas()
            }
        }

        for key in Array(activeHosted.keys) where !seenHosted.contains(key) {
            activeHosted.removeValue(forKey: key)?.view.removeFromSuperview()
            activeHostedSig.removeValue(forKey: key)
        }

        prioritizeVisibleFiles(minY: contentOffset.y, maxY: contentOffset.y + bounds.height)
        if env.reportsElements { publishReportedElements() }
    }

    private func syncAboveHost(forceContentUpdate: Bool) {
        guard hasAbove, let buildAbove else { return }
        let width = max(bounds.width, 320)
        let wrapped = AnyView(buildAbove().environment(\.design, env.design))
        let host: UIHostingController<AnyView>
        if let existing = aboveHost {
            host = existing
            if forceContentUpdate { host.rootView = wrapped }
        } else {
            host = UIHostingController(rootView: wrapped)
            host.view.backgroundColor = .clear
            host.sizingOptions = []
            hostedContainer.addSubview(host.view)
            aboveHost = host
        }
        let h = ceil(host.sizeThatFits(in: CGSize(width: width, height: .greatestFiniteMagnitude)).height)
        let target = CGRect(x: 0, y: 0, width: width, height: h)
        if host.view.frame != target { host.view.frame = target }
        if layoutIndex.setAboveHeight(h) {
            updateContentSize()
        }
    }

    private func ensureHosted(
        forKey key: String, signature: UInt64, build: () -> AnyView
    ) -> UIHostingController<AnyView> {
        func wrapped() -> AnyView {
            AnyView(build().environment(\.design, env.design))
        }
        if let existing = activeHosted[key] {
            if activeHostedSig[key] != signature {
                existing.rootView = wrapped()
                activeHostedSig[key] = signature
            }
            return existing
        }
        let host = UIHostingController(rootView: wrapped())
        host.view.backgroundColor = .clear
        host.sizingOptions = []
        hostedContainer.addSubview(host.view)
        activeHosted[key] = host
        activeHostedSig[key] = signature
        return host
    }

    private func hashValue<T: Hashable>(_ value: T) -> UInt64 {
        var h = Hasher()
        h.combine(value)
        h.combine(env.design.name)
        return UInt64(bitPattern: Int64(h.finalize()))
    }

    private func prioritizeVisibleFiles(minY: CGFloat, maxY: CGFloat) {
        guard let session else { return }
        let toFetch = session.page.toFetch
        guard !toFetch.isEmpty else { return }
        guard let range = layoutIndex.sectionRange(overlapping: minY, maxY: maxY) else { return }
        let start = max(0, range.lowerBound - 1)
        let end = min(layoutIndex.sections.count, range.upperBound + 4)
        let wanted = Set(toFetch)
        var visibleWanted: [String] = []
        for i in start..<end {
            let p = layoutIndex.sections[i].path
            if wanted.contains(p) { visibleWanted.append(p) }
        }
        if !visibleWanted.isEmpty { session.prioritize(visibleWanted) }
    }

    // MARK: - CoreText Canvas Drawing

    private func colors() -> ResolvedIOSReviewColors {
        let style = traitCollection.userInterfaceStyle
        if let cached = resolvedColors, cached.style == style, cached.designName == theme.design.name {
            return cached
        }
        let built = ResolvedIOSReviewColors(
            theme: theme, traits: traitCollection, identifierFont: layoutIndex.metrics.identifierFont)
        resolvedColors = built
        return built
    }

    private func glyphTable() -> IOSReviewGlyphs {
        if let glyphs { return glyphs }
        let built = IOSReviewGlyphs(
            monoFont: theme.monoSmallFont,
            codeHeight: layoutIndex.metrics.codeLineHeight,
            hunkHeight: layoutIndex.metrics.hunkHeadHeight)
        glyphs = built
        return built
    }

    private func drawHead(
        in ctx: CGContext, rect: CGRect, file: ReviewFileHead, marksSince: Bool, selected: Bool
    ) {
        IOSReviewFileHeadDrawer.draw(
            file: file, in: rect, marksSince: marksSince, selected: selected,
            metrics: layoutIndex.metrics, monoSmallFont: theme.monoSmallFont,
            colors: colors(), ctx: ctx)
    }

    private func drawCanvas(in ctx: CGContext, dirtyRect: CGRect) {
        let colors = self.colors()
        ctx.setFillColor(colors.ground)
        ctx.fill(dirtyRect)
        guard let session else { return }

        let styleKey = "\(theme.design.name)/\(traitCollection.userInterfaceStyle.rawValue)/\(theme.dynamicTypeSize)"
        lineCache.syncStyle(styleKey)

        let glyphs = self.glyphTable()
        let metrics = layoutIndex.metrics
        let width = max(bounds.width, 1)
        let selected = session.selected
        let marksSince = session.page.header?.view == .all

        layoutIndex.forEachVisibleItem(in: dirtyRect.minY, maxY: dirtyRect.maxY, width: width) { item, frame in
            guard case .row(let secIdx, _, let globalIdx, let row) = item else { return }
            let secRev = layoutIndex.sections[secIdx].revision
            switch row.of {
            case .line(let line):
                drawCodeLine(
                    key: row.key, sectionRevision: secRev, line: line, in: frame,
                    selected: selected?.contains(globalIdx) ?? false,
                    metrics: metrics, glyphs: glyphs, colors: colors, ctx: ctx)
            case .hunk(let hunk):
                drawHunk(
                    key: row.key, sectionRevision: secRev, hunk: hunk, in: frame,
                    metrics: metrics, glyphs: glyphs, colors: colors, ctx: ctx)
            case .file(let head):
                IOSReviewFileHeadDrawer.draw(
                    file: head, in: frame, marksSince: marksSince,
                    selected: selected?.contains(globalIdx) ?? false,
                    metrics: metrics, monoSmallFont: theme.monoSmallFont,
                    colors: colors, ctx: ctx)
            case .loading:
                let ct = CTLineCreateWithAttributedString(
                    NSAttributedString(
                        string: String(localized: "Loading…"),
                        attributes: [.font: theme.captionFont, .foregroundColor: colors.inkMutedUI]))
                let asc = CTFontGetAscent(theme.captionFont as CTFont)
                let desc = CTFontGetDescent(theme.captionFont as CTFont)
                ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
                ctx.textPosition = CGPoint(x: metrics.gutter, y: frame.minY + floor((frame.height - (asc + desc)) * 0.5 + asc))
                CTLineDraw(ct, ctx)
            case .noLines(_, let why):
                let ct = CTLineCreateWithAttributedString(
                    NSAttributedString(
                        string: ChatWords.reviewNoLines(why),
                        attributes: [.font: theme.captionFont, .foregroundColor: colors.inkFaintUI]))
                let asc = CTFontGetAscent(theme.captionFont as CTFont)
                let desc = CTFontGetDescent(theme.captionFont as CTFont)
                ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
                ctx.textPosition = CGPoint(x: metrics.gutter, y: frame.minY + floor((frame.height - (asc + desc)) * 0.5 + asc))
                CTLineDraw(ct, ctx)
            case .gap, .comment:
                break
            }
        }
    }

    private func drawCodeLine(
        key: String, sectionRevision: UInt64, line: ReviewCodeLine, in frame: CGRect,
        selected: Bool, metrics: IOSReviewLayoutIndex.Metrics, glyphs: IOSReviewGlyphs,
        colors: ResolvedIOSReviewColors, ctx: CGContext
    ) {
        // 1. Single opaque line background.
        let bg: CGColor?
        if selected {
            bg = colors.selectedWash
        } else {
            switch line.kind {
            case .added: bg = colors.addedWash
            case .removed: bg = colors.removedWash
            case .context: bg = line.extra ? colors.extraWash : nil
            }
        }
        if let bg {
            ctx.setFillColor(bg)
            ctx.fill(frame)
        }

        // 2. Leading selection / commented accent bar.
        if selected {
            ctx.setFillColor(colors.accent)
            ctx.fill(CGRect(x: 0, y: frame.minY, width: 3, height: frame.height))
        } else if line.commented {
            ctx.setFillColor(colors.accentCommentBar)
            ctx.fill(CGRect(x: 0, y: frame.minY, width: 2, height: frame.height))
        }

        let baselineY = frame.minY + glyphs.codeBaselineOffset
        let numRightEdge = 4 + metrics.numbersWidth

        // 3. Single line number (newLine ?? oldLine) via zero-alloc glyphs.
        if let number = line.newLine ?? line.oldLine {
            glyphs.drawNumber(
                number, rightEdge: numRightEdge, baselineY: baselineY,
                color: line.commented ? colors.accent : colors.inkFaint, in: ctx)
        }

        // 4. Diff sign (+ / −).
        let markX = numRightEdge + 8
        switch line.kind {
        case .added:
            glyphs.drawGlyph(glyphs.plusGlyph, x: markX, baselineY: baselineY, color: colors.added, in: ctx)
        case .removed:
            glyphs.drawGlyph(glyphs.minusGlyph, x: markX, baselineY: baselineY, color: colors.removed, in: ctx)
        case .context:
            break
        }

        // 5. Syntax-colored code + changed-word marks.
        let codeStartX = markX + metrics.marksWidth
        let availWidth = max(0, frame.width - codeStartX - 12)
        guard availWidth > 0 else { return }

        let cached = lineCache.line(
            for: key, sectionRevision: sectionRevision, code: line, font: theme.monoSmallFont, colors: colors)

        ctx.saveGState()
        ctx.clip(to: CGRect(x: codeStartX, y: frame.minY, width: availWidth, height: frame.height))
        if !cached.changedSpans.isEmpty {
            ctx.setFillColor(line.kind == .removed ? colors.removedMark : colors.addedMark)
            for span in cached.changedSpans {
                ctx.fill(CGRect(x: codeStartX + span.x, y: frame.minY + 1, width: span.width, height: frame.height - 2))
            }
        }
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        ctx.textPosition = CGPoint(x: codeStartX, y: baselineY)
        if cached.lineWidth > availWidth,
           let trunc = CTLineCreateTruncatedLine(cached.ctLine, Double(availWidth), .end, colors.monoEllipsis)
        {
            CTLineDraw(trunc, ctx)
        } else {
            CTLineDraw(cached.ctLine, ctx)
        }
        ctx.restoreGState()
    }

    private func drawHunk(
        key: String, sectionRevision: UInt64, hunk: ReviewHunkHead, in frame: CGRect,
        metrics: IOSReviewLayoutIndex.Metrics, glyphs: IOSReviewGlyphs,
        colors: ResolvedIOSReviewColors, ctx: CGContext
    ) {
        ctx.setFillColor(colors.sunken)
        ctx.fill(frame)
        let baselineY = frame.minY + glyphs.hunkBaselineOffset
        let numRightEdge = 4 + metrics.numbersWidth
        glyphs.drawGlyph(
            glyphs.ellipsisGlyph, x: numRightEdge - glyphs.monoAdvance, baselineY: baselineY,
            color: colors.inkFaint, in: ctx)

        let textX = numRightEdge + 8 + metrics.marksWidth
        let avail = max(0, frame.width - textX - 12)
        guard avail > 0 else { return }
        let (ct, w) = lineCache.hunkLine(
            for: key, sectionRevision: sectionRevision, hunk: hunk, font: theme.monoSmallFont, colors: colors)
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        ctx.textPosition = CGPoint(x: textX, y: baselineY)
        if w > avail, let trunc = CTLineCreateTruncatedLine(ct, Double(avail), .start, colors.hunkEllipsis) {
            CTLineDraw(trunc, ctx)
        } else {
            CTLineDraw(ct, ctx)
        }
    }

    // MARK: - Touch Gestures & Selection Drag

    private func isTouchOverStickyOrHosted(_ pt: CGPoint) -> Bool {
        if !stickyHeader.isHidden, stickyHeader.frame.contains(pt) { return true }
        if let hit = hostedContainer.hitTest(pt, with: nil), hit !== hostedContainer { return true }
        return false
    }

    override func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        if gestureRecognizer === holdGesture {
            let pt = gestureRecognizer.location(in: self)
            if isTouchOverStickyOrHosted(pt) { return false }
            guard let loc = layoutIndex.row(atY: pt.y),
                  case .line = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex].of
            else { return false }
            return true
        }
        if gestureRecognizer === tapGesture {
            let pt = gestureRecognizer.location(in: self)
            return !isTouchOverStickyOrHosted(pt)
        }
        return super.gestureRecognizerShouldBegin(gestureRecognizer)
    }

    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        gestureRecognizer === tapGesture && otherGestureRecognizer === panGestureRecognizer
    }

    @objc private func handleTap(_ gesture: UITapGestureRecognizer) {
        guard gesture.state == .ended else { return }
        let pt = gesture.location(in: self)
        if isTouchOverStickyOrHosted(pt) { return }
        guard let loc = layoutIndex.row(atY: pt.y) else { return }
        let row = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex]
        switch row.of {
        case .file(let head):
            session?.toggleFile(head.path)
        case .line:
            onTapLine?(loc.globalIndex)
        case .hunk, .gap, .comment, .loading, .noLines:
            break
        }
    }

    @objc private func handleHoldDrag(_ gesture: UILongPressGestureRecognizer) {
        let pt = gesture.location(in: self)
        switch gesture.state {
        case .began:
            endDrag()
            guard let loc = layoutIndex.row(atY: pt.y),
                  case .line = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex].of
            else { return }
            dragSectionIndex = loc.sectionIndex
            dragReachedGlobal = loc.globalIndex
            dragViewportY = pt.y - contentOffset.y
            selectionFeedback.prepare()
            selectionFeedback.selectionChanged()
            session?.select(loc.globalIndex)
            startEdgeScrollIfNeeded()
        case .changed:
            guard dragSectionIndex != nil else { return }
            dragViewportY = pt.y - contentOffset.y
            reachDrag(atContentY: pt.y)
            startEdgeScrollIfNeeded()
        case .ended, .cancelled, .failed:
            endDrag()
        default:
            break
        }
    }

    private func reachDrag(atContentY y: CGFloat) {
        guard let secIdx = dragSectionIndex,
              let lineIdx = layoutIndex.codeLine(atY: y, withinSection: secIdx),
              lineIdx != dragReachedGlobal
        else { return }
        dragReachedGlobal = lineIdx
        session?.extend(to: lineIdx)
    }

    private func edgeSpeed() -> CGFloat {
        guard let finger = dragViewportY, dragSectionIndex != nil else { return 0 }
        let top = adjustedContentInset.top
        let bottom = bounds.height - adjustedContentInset.bottom - footHeight
        return SelectionDrag.speed(at: finger, top: top, bottom: bottom)
    }

    private func startEdgeScrollIfNeeded() {
        guard edgeScrollTask == nil, edgeSpeed() != 0 else { return }
        edgeScrollTask = Task { @MainActor [weak self] in
            var last = ContinuousClock.now
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(16))
                guard let self, let finger = self.dragViewportY else { break }
                let speed = self.edgeSpeed()
                guard speed != 0 else { break }
                let now = ContinuousClock.now
                let elapsed = (now - last).components
                last = now
                let seconds = Double(elapsed.seconds) + Double(elapsed.attoseconds) * 1e-18
                let nextY = self.clampOffsetY(self.contentOffset.y + speed * seconds)
                guard abs(nextY - self.contentOffset.y) >= 0.5 else { break }
                self.setContentOffset(CGPoint(x: 0, y: nextY), animated: false)
                self.syncCanvasAndOverlays()
                self.reachDrag(atContentY: nextY + finger)
            }
            if !Task.isCancelled { self?.edgeScrollTask = nil }
        }
    }

    private func endDrag() {
        edgeScrollTask?.cancel()
        edgeScrollTask = nil
        dragSectionIndex = nil
        dragReachedGlobal = nil
        dragViewportY = nil
    }

    // MARK: - Context Menu on Inline File Headers

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let loc = layoutIndex.row(atY: location.y),
              case .file(let head) = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex].of
        else { return nil }
        let globalIdx = loc.globalIndex
        let path = head.path
        let folded = head.folded
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            let comment = UIAction(
                title: String(localized: "Comment on the File"),
                image: AmuxIcon.messageSquareText.uiImage(size: 22)
            ) { _ in self?.onCommentOnFile?(globalIdx) }
            let toggle = UIAction(
                title: folded ? String(localized: "Open") : String(localized: "Fold"),
                image: (folded ? AmuxIcon.chevronDown : AmuxIcon.chevronRight).uiImage(size: 22)
            ) { _ in self?.session?.toggleFile(path) }
            return UIMenu(children: [comment, toggle])
        }
    }

    // MARK: - Driving-Door Element Reporting & VoiceOver Accessibility

    override var isAccessibilityElement: Bool {
        get { false }
        set {}
    }

    override var accessibilityElements: [Any]? {
        get {
            guard let session else { return nil }
            let visMinY = contentOffset.y
            let visMaxY = contentOffset.y + bounds.height
            let width = max(bounds.width, 1)
            var out: [Any] = []
            if let aboveView = aboveHost?.view, aboveView.superview != nil {
                out.append(aboveView)
            }
            layoutIndex.forEachVisibleItem(in: visMinY, maxY: visMaxY, width: width) { item, frame in
                guard case .row(_, _, let globalIdx, let row) = item else { return }
                switch row.of {
                case .file(let head):
                    let el = UIAccessibilityElement(accessibilityContainer: self)
                    el.accessibilityIdentifier = "review.file"
                    el.accessibilityLabel = head.path
                    let sel = session.isSelected(globalIdx)
                    el.accessibilityValue = [head.folded ? "folded" : "open", sel ? "selected" : nil]
                        .compactMap { $0 }.joined(separator: " ")
                    el.accessibilityTraits = sel ? [.button, .selected] : [.button]
                    el.accessibilityFrameInContainerSpace = frame
                    let path = head.path
                    let foldName = head.folded ? String(localized: "Open") : String(localized: "Fold")
                    el.accessibilityCustomActions = [
                        UIAccessibilityCustomAction(name: foldName) { [weak self] _ in
                            self?.session?.toggleFile(path)
                            return true
                        },
                        UIAccessibilityCustomAction(name: String(localized: "Comment on the File")) { [weak self] _ in
                            self?.onCommentOnFile?(globalIdx)
                            return true
                        },
                    ]
                    out.append(el)
                case .line(let line):
                    let el = UIAccessibilityElement(accessibilityContainer: self)
                    el.accessibilityIdentifier = "review.line.\(row.key)"
                    let number = (line.newLine ?? line.oldLine).map { ChatWords.reviewLines(start: $0, end: $0) }
                    let kindWord: String? = switch line.kind {
                    case .added: String(localized: "added")
                    case .removed: String(localized: "removed")
                    case .context: nil
                    }
                    let headPrefix = [number, kindWord].compactMap { $0 }.joined(separator: ", ")
                    el.accessibilityLabel = headPrefix.isEmpty ? line.text : "\(headPrefix): \(line.text)"
                    let sel = session.isSelected(globalIdx)
                    el.accessibilityValue = [line.commented ? "commented" : nil, sel ? "selected" : nil]
                        .compactMap { $0 }.joined(separator: " ")
                    el.accessibilityTraits = sel ? [.selected] : []
                    el.accessibilityFrameInContainerSpace = frame
                    el.accessibilityCustomActions = [
                        UIAccessibilityCustomAction(name: String(localized: "Select line")) { [weak self] _ in
                            self?.onTapLine?(globalIdx)
                            return true
                        },
                    ]
                    out.append(el)
                case .hunk(let hunk):
                    let el = UIAccessibilityElement(accessibilityContainer: self)
                    el.accessibilityIdentifier = "review.hunk"
                    el.accessibilityLabel = hunk.scope.isEmpty
                        ? ChatWords.reviewLines(start: hunk.newStart, end: hunk.newStart)
                        : hunk.scope.joined(separator: " \u{203A} ")
                    el.accessibilityFrameInContainerSpace = frame
                    out.append(el)
                case .loading:
                    let el = UIAccessibilityElement(accessibilityContainer: self)
                    el.accessibilityIdentifier = "review.loading"
                    el.accessibilityLabel = String(localized: "Loading…")
                    el.accessibilityFrameInContainerSpace = frame
                    out.append(el)
                case .noLines(_, let why):
                    let el = UIAccessibilityElement(accessibilityContainer: self)
                    el.accessibilityIdentifier = "review.noLines"
                    el.accessibilityLabel = ChatWords.reviewNoLines(why)
                    el.accessibilityFrameInContainerSpace = frame
                    out.append(el)
                case .gap, .comment:
                    if let hosted = activeHosted[row.key]?.view {
                        out.append(hosted)
                    }
                }
            }
            return out
        }
        set {}
    }

    private func publishReportedElements() {
        guard let reported, let session else { return }
        let visMinY = contentOffset.y
        let visMaxY = contentOffset.y + bounds.height
        let width = max(bounds.width, 1)
        let prefix = env.reportedPrefix
        var items: [IdentifiedElement] = []

        func appendItem(_ identifier: String, label: String?, value: String?, frame: CGRect) {
            if let prefix, !identifier.hasPrefix(prefix) { return }
            let rect: CGRect = env.reportsGeometry ? convert(frame, to: nil) : .zero
            items.append(IdentifiedElement(identifier: identifier, label: label, value: value, frame: rect, enabled: true))
        }

        if let aboveView = aboveHost?.view, aboveView.superview != nil, aboveView.frame.maxY > visMinY,
           aboveView.frame.minY < visMaxY
        {
            let aboveFrame = aboveView.frame
            if let header = session.page.header, header.views.count > 1 {
                appendItem(
                    "review.views", label: ChatWords.reviewView(header.view),
                    value: header.view.rawValue, frame: aboveFrame)
            }
            for banner in session.page.banners {
                appendItem("review.banner", label: ChatWords.reviewBanner(banner), value: nil, frame: aboveFrame)
            }
            if let empty = session.page.empty {
                appendItem("review.empty", label: ChatWords.reviewEmpty(empty), value: empty.rawValue, frame: aboveFrame)
            }
        }

        layoutIndex.forEachVisibleItem(in: visMinY, maxY: visMaxY, width: width) { item, frame in
            guard case .row(_, _, let globalIdx, let row) = item else { return }
            switch row.of {
            case .file(let head):
                let sel = session.isSelected(globalIdx)
                let val = [head.folded ? "folded" : "open", sel ? "selected" : nil]
                    .compactMap { $0 }.joined(separator: " ")
                appendItem("review.file", label: head.path, value: val, frame: frame)
            case .line(let line):
                let sel = session.isSelected(globalIdx)
                let val = [line.commented ? "commented" : nil, sel ? "selected" : nil]
                    .compactMap { $0 }.joined(separator: " ")
                appendItem("review.line.\(row.key)", label: line.text, value: val, frame: frame)
            case .hunk(let hunk):
                let scope = hunk.scope.isEmpty
                    ? ChatWords.reviewLines(start: hunk.newStart, end: hunk.newStart)
                    : hunk.scope.joined(separator: " \u{203A} ")
                appendItem("review.hunk", label: scope, value: nil, frame: frame)
            case .loading:
                appendItem("review.loading", label: String(localized: "Loading…"), value: nil, frame: frame)
            case .noLines(_, let why):
                appendItem("review.noLines", label: ChatWords.reviewNoLines(why), value: nil, frame: frame)
            case .gap(let gap):
                appendItem(
                    "review.gap", label: ChatWords.reviewGap(gap),
                    value: gap.loading ? "loading" : nil, frame: frame)
                if !gap.loading {
                    if let up = gap.up {
                        appendItem("review.gap.up", label: ChatWords.reviewMore(up, up: true), value: nil, frame: frame)
                    }
                    if let down = gap.down {
                        appendItem("review.gap.down", label: ChatWords.reviewMore(down, up: false), value: nil, frame: frame)
                    }
                }
            case .comment(let comment):
                appendItem(
                    "review.comment", label: comment.text,
                    value: ReviewWords.commentValue(comment), frame: frame)
            }
        }
        reported.elements = items
    }
}

// MARK: - SwiftUI Bridge

struct ReviewHostEnvironment: Equatable {
    let design: Design
    let dynamicTypeSize: DynamicTypeSize
    let reportsElements: Bool
    let reportedPrefix: String?
    let reportsGeometry: Bool
}

struct IOSReviewScrollHost: UIViewRepresentable {
    let session: ReviewSession
    let theme: IOSFeedTheme
    let env: ReviewHostEnvironment
    let hasAbove: Bool
    let aboveSignature: UInt64
    let footHeight: CGFloat
    let controller: IOSReviewScrollController
    let visibleFile: IOSReviewVisibleFile
    let reported: ReportedElements
    let onTapLine: (Int) -> Void
    let onCommentOnFile: (Int) -> Void
    let onEditComment: (ReviewCommentRow) -> Void
    let buildAbove: () -> AnyView

    func makeUIView(context: Context) -> IOSReviewFeedView {
        let view = IOSReviewFeedView(theme: theme, env: env)
        controller.view = view
        view.update(
            session: session, theme: theme, env: env, hasAbove: hasAbove, aboveSignature: aboveSignature,
            footHeight: footHeight, visibleFile: visibleFile, reported: reported, onTapLine: onTapLine,
            onCommentOnFile: onCommentOnFile, onEditComment: onEditComment, buildAbove: buildAbove)
        return view
    }

    func updateUIView(_ view: IOSReviewFeedView, context: Context) {
        controller.view = view
        view.update(
            session: session, theme: theme, env: env, hasAbove: hasAbove, aboveSignature: aboveSignature,
            footHeight: footHeight, visibleFile: visibleFile, reported: reported, onTapLine: onTapLine,
            onCommentOnFile: onCommentOnFile, onEditComment: onEditComment, buildAbove: buildAbove)
    }
}
