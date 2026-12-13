import AmuxReview
import AmuxValues
import AmuxWords
import AppKit
import CoreText
import SwiftUI

// MARK: - Layout Index (delegated to shared AmuxReview.ReviewSectionIndex)

/// Thin macOS metrics wrapper over the shared O(log F) `AmuxReview.ReviewSectionIndex`.
struct ReviewLayoutIndex {
    enum Metrics {
        static let fileHeadHeight: CGFloat = 34
        static let hunkHeadHeight: CGFloat = 24
        static let codeLineHeight: CGFloat = 18
        static let gapHeight: CGFloat = 28
        static let loadingHeight: CGFloat = 30
        static let noLinesHeight: CGFloat = 30
        static let defaultCommentHeight: CGFloat = 68
        static let defaultWriterHeight: CGFloat = 112
        static let defaultNothingSinceHeight: CGFloat = 36
        static let bottomPadding: CGFloat = 12
    }

    typealias Section = ReviewSectionIndex.Section
    typealias VisibleItem = ReviewSectionIndex.VisibleItem
    typealias StickyHeader = ReviewSectionIndex.StickyHeader
    typealias RowLocation = ReviewSectionIndex.RowLocation

    private var core = ReviewSectionIndex(
        defaultWriterHeight: Metrics.defaultWriterHeight,
        bottomPadding: Metrics.bottomPadding)

    init() {
        _ = core.setAboveHeight(Metrics.defaultNothingSinceHeight, minimum: 24)
    }

    var sections: [Section] { core.sections }
    var totalHeight: CGFloat { core.sections.isEmpty && !core.showAbove ? 0 : core.totalHeight }

    var totalRowCount: Int {
        guard let last = core.sections.last else { return 0 }
        return last.rowOffset + last.rows.count
    }

    func row(atGlobalIndex globalIndex: Int) -> ReviewRow? {
        guard let loc = core.location(ofGlobalRow: globalIndex) else { return nil }
        return core.sections[loc.sectionIndex].rows[loc.localIndex]
    }

    private static func rowHeight(_ row: ReviewRow, measured: CGFloat?) -> CGFloat {
        switch row.of {
        case .file: Metrics.fileHeadHeight
        case .hunk: Metrics.hunkHeadHeight
        case .line: Metrics.codeLineHeight
        case .gap: Metrics.gapHeight
        case .loading: Metrics.loadingHeight
        case .noLines: Metrics.noLinesHeight
        case .comment: measured ?? Metrics.defaultCommentHeight
        }
    }

    @discardableResult
    mutating func sync(
        sections incoming: [ReviewSectionSnapshot],
        showNothingSince: Bool,
        writerAfterGlobal: Int?,
        forceRebuildAll: Bool = false
    ) -> Bool {
        let inputs = incoming.map {
            ReviewSectionInput(path: $0.path, revision: $0.revision, rowOffset: $0.rowOffset, rows: $0.rows)
        }
        return core.sync(
            sections: inputs,
            showAbove: showNothingSince,
            writerAfterGlobal: writerAfterGlobal,
            forceRebuildAll: forceRebuildAll,
            heightForRow: Self.rowHeight)
    }

    @discardableResult
    mutating func setMeasuredHeight(
        _ height: CGFloat, forKey key: String, inSection sectionIndex: Int
    ) -> ReviewHeightUpdate {
        core.setMeasuredHeight(
            height, forKey: key, inSection: sectionIndex, minimum: 20, heightForRow: Self.rowHeight)
    }

    @discardableResult
    mutating func setWriterHeight(_ height: CGFloat) -> Bool {
        core.setWriterHeight(height, heightForRow: Self.rowHeight)
    }

    @discardableResult
    mutating func setNothingSinceHeight(_ height: CGFloat) -> Bool {
        core.setAboveHeight(height, minimum: 24)
    }

    func forEachVisibleItem(
        in minY: CGFloat, maxY: CGFloat, width: CGFloat, _ body: (VisibleItem, CGRect) -> Void
    ) {
        core.forEachVisibleItem(in: minY, maxY: maxY, width: width, body)
    }

    func topFileKey(forViewportMinY viewportMinY: CGFloat) -> String? {
        core.topFileKey(forViewportMinY: viewportMinY)
    }

    func sectionTop(forKey fileKey: String) -> CGFloat? {
        core.sectionTop(forKey: fileKey)
    }

    func stickyHeader(forViewportMinY viewportMinY: CGFloat) -> StickyHeader? {
        core.stickyHeader(forViewportMinY: viewportMinY, requireScrolledPastHead: true)
    }

    func row(atY y: CGFloat) -> RowLocation? {
        core.row(atY: y)
    }

    func line(atY y: CGFloat, withinSection sectionIndex: Int?) -> RowLocation? {
        core.codeLine(atY: y, withinSection: sectionIndex)
    }

    func location(ofGlobalRow globalIndex: Int) -> RowLocation? {
        core.location(ofGlobalRow: globalIndex)
    }

    func location(ofKey key: String) -> RowLocation? {
        core.location(ofKey: key)
    }

    func frame(ofGlobalRow globalIndex: Int, width: CGFloat = 1) -> CGRect? {
        core.frame(ofGlobalRow: globalIndex, width: width)
    }

    func writerFrame(width: CGFloat = 1) -> CGRect? {
        core.writerFrame(width: width)
    }

    func captureAnchor(atViewportMinY viewportMinY: CGFloat) -> ReviewScrollAnchor? {
        core.captureAnchor(atViewportMinY: viewportMinY)
    }

    func resolveAnchor(_ anchor: ReviewScrollAnchor) -> CGFloat? {
        core.resolveAnchor(anchor)
    }

    func prioritizedPaths(overlapping minY: CGFloat, maxY: CGFloat, toFetch: [String]) -> [String] {
        core.prioritizedPaths(overlapping: minY, maxY: maxY, toFetch: toFetch, lookahead: 4, lookbehind: 1)
    }
}

// MARK: - Pre-resolved Colors & Typography

/// Concrete `CGColor` / `NSColor` palette resolved once per appearance switch
/// so every `draw(_:)` pass does zero dynamic color resolution or allocation.
@MainActor
private struct ResolvedReviewColors {
    let isDark: Bool
    let content: CGColor
    let line: CGColor
    let hover: CGColor
    let selected: CGColor
    let text: CGColor
    let textNS: NSColor
    let textSecondary: CGColor
    let textSecondaryNS: NSColor
    let textTertiary: CGColor
    let textTertiaryNS: NSColor
    let accent: CGColor
    let added: CGColor
    let addedNS: NSColor
    let removed: CGColor
    let removedNS: NSColor
    let addedWash: CGColor
    let removedWash: CGColor
    let contextHover: CGColor
    let addedHover: CGColor
    let removedHover: CGColor
    let contextSelected: CGColor
    let addedSelected: CGColor
    let removedSelected: CGColor
    let addedMark: CGColor
    let removedMark: CGColor
    let syntaxCG: [TokenKind: CGColor]
    let ellipsisLine: CTLine
    let hunkEllipsisLine: CTLine
    let metaEllipsisLine: CTLine

    init(isDark: Bool) {
        self.isDark = isDark
        let baseCG = (Palette.nsContent.usingColorSpace(.sRGB) ?? Palette.nsContent).cgColor
        self.content = baseCG
        self.line = ReviewColorBlend.blendOpaqueSRGB(over: baseCG, foreground: Palette.nsLine.cgColor)
        let hoverCG = ReviewColorBlend.blendOpaqueSRGB(over: baseCG, foreground: Palette.nsHover.cgColor)
        self.hover = hoverCG
        self.selected = ReviewColorBlend.blendOpaqueSRGB(
            over: baseCG, foreground: Palette.nsAccent.cgColor, alphaOverride: 0.14)
        self.textNS = NSColor(cgColor: Palette.nsText.cgColor) ?? Palette.nsText
        self.text = textNS.cgColor
        self.textSecondaryNS = NSColor(cgColor: Palette.nsTextSecondary.cgColor) ?? Palette.nsTextSecondary
        self.textSecondary = textSecondaryNS.cgColor
        self.textTertiaryNS = NSColor(cgColor: Palette.nsTextTertiary.cgColor) ?? Palette.nsTextTertiary
        self.textTertiary = textTertiaryNS.cgColor
        self.accent = Palette.nsAccent.cgColor
        self.addedNS = NSColor(cgColor: Palette.nsAdded.cgColor) ?? Palette.nsAdded
        self.added = addedNS.cgColor
        self.removedNS = NSColor(cgColor: Palette.nsRemoved.cgColor) ?? Palette.nsRemoved
        self.removed = removedNS.cgColor

        let addedWashCG = ReviewColorBlend.blendOpaqueSRGB(
            over: baseCG, foreground: Palette.nsAdded.cgColor, alphaOverride: PatchText.wash)
        let removedWashCG = ReviewColorBlend.blendOpaqueSRGB(
            over: baseCG, foreground: Palette.nsRemoved.cgColor, alphaOverride: PatchText.wash)
        self.addedWash = addedWashCG
        self.removedWash = removedWashCG
        self.contextHover = hoverCG
        self.addedHover = ReviewColorBlend.blendOpaqueSRGB(over: addedWashCG, foreground: Palette.nsHover.cgColor)
        self.removedHover = ReviewColorBlend.blendOpaqueSRGB(over: removedWashCG, foreground: Palette.nsHover.cgColor)
        self.contextSelected = self.selected
        self.addedSelected = ReviewColorBlend.blendOpaqueSRGB(
            over: addedWashCG, foreground: Palette.nsAccent.cgColor, alphaOverride: 0.14)
        self.removedSelected = ReviewColorBlend.blendOpaqueSRGB(
            over: removedWashCG, foreground: Palette.nsAccent.cgColor, alphaOverride: 0.14)
        self.addedMark = ReviewColorBlend.blendOpaqueSRGB(
            over: addedWashCG, foreground: Palette.nsAdded.cgColor, alphaOverride: 0.26)
        self.removedMark = ReviewColorBlend.blendOpaqueSRGB(
            over: removedWashCG, foreground: Palette.nsRemoved.cgColor, alphaOverride: 0.26)

        var map: [TokenKind: CGColor] = [:]
        for kind in [
            TokenKind.keyword, .string, .number, .type, .function, .comment, .inserted, .deleted,
        ] {
            if let ns = Palette.nsSyntax(kind) {
                map[kind] = ns.cgColor
            }
        }
        self.syntaxCG = map

        let monoEll = NSAttributedString(
            string: "…", attributes: [.font: ReviewTypography.monoFont, .foregroundColor: textTertiaryNS])
        self.ellipsisLine = CTLineCreateWithAttributedString(monoEll)
        self.hunkEllipsisLine = ellipsisLine
        let metaEll = NSAttributedString(
            string: "…", attributes: [.font: ReviewTypography.metaFont, .foregroundColor: textTertiaryNS])
        self.metaEllipsisLine = CTLineCreateWithAttributedString(metaEll)
    }
}

@MainActor
private enum ReviewTypography {
    static let monoFont: NSFont = Faces.mono(.small)
    static let metaFont: NSFont = Faces.ui(.meta)
    static let metaMediumFont: NSFont = Faces.ui(.meta, weight: .medium)
    static let metaDigitFont: NSFont = Faces.ui(.meta, digits: true)

    static let glyphs = ReviewGlyphTable(
        monoFont: monoFont as CTFont,
        codeHeight: ReviewLayoutIndex.Metrics.codeLineHeight,
        hunkHeight: ReviewLayoutIndex.Metrics.hunkHeadHeight)

    static let metaAscent: CGFloat = CTFontGetAscent(metaFont)
    static let metaDescent: CGFloat = CTFontGetDescent(metaFont)

    static let headBaselineOffset: CGFloat = ReviewGlyphTable.baseline(
        in: ReviewLayoutIndex.Metrics.fileHeadHeight, ascent: metaAscent, descent: metaDescent)
    static let statusBaselineOffset: CGFloat = ReviewGlyphTable.baseline(
        in: ReviewLayoutIndex.Metrics.noLinesHeight, ascent: metaAscent, descent: metaDescent)
}

// MARK: - Shared File Header Drawing & Sticky View

@MainActor
private enum ReviewFileHeadDrawer {
    static func draw(
        file: ReviewFileHead,
        in rect: CGRect,
        viewMode: ReviewView?,
        rounds: UInt32,
        selected: Bool,
        colors: ResolvedReviewColors,
        ctx: CGContext
    ) {
        // 1. Opaque content ground + optional selection overlay + bottom hairline.
        ctx.setFillColor(colors.content)
        ctx.fill(rect)
        if selected {
            ctx.setFillColor(colors.selected)
            ctx.fill(rect)
        }
        ctx.setFillColor(colors.line)
        ctx.fill(CGRect(x: rect.minX, y: rect.maxY - 1, width: rect.width, height: 1))

        // 2. Fold chevron at x = 12.
        ctx.saveGState()
        ctx.setStrokeColor(colors.textTertiary)
        ctx.setLineWidth(1.25)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        let cy = rect.midY
        if file.folded {
            ctx.move(to: CGPoint(x: rect.minX + 15.5, y: cy - 3.5))
            ctx.addLine(to: CGPoint(x: rect.minX + 19.5, y: cy))
            ctx.addLine(to: CGPoint(x: rect.minX + 15.5, y: cy + 3.5))
        } else {
            ctx.move(to: CGPoint(x: rect.minX + 14.0, y: cy - 2.0))
            ctx.addLine(to: CGPoint(x: rect.minX + 17.5, y: cy + 2.0))
            ctx.addLine(to: CGPoint(x: rect.minX + 21.0, y: cy - 2.0))
        }
        ctx.strokePath()
        ctx.restoreGState()

        let baselineY = rect.minY + ReviewTypography.headBaselineOffset
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)

        // 3. Right-side metadata laid out right-to-left.
        var rightX = rect.maxX - 12
        let metaDigit = ReviewTypography.metaDigitFont
        let metaFont = ReviewTypography.metaFont

        func drawRightBadge(_ text: String, font: NSFont, color: NSColor) {
            let ct = CTLineCreateWithAttributedString(
                NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color]))
            let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
            rightX -= w
            ctx.textPosition = CGPoint(x: rightX, y: baselineY)
            CTLineDraw(ct, ctx)
            rightX -= 6
        }

        if file.removed > 0 { drawRightBadge("−\(file.removed)", font: metaDigit, color: colors.removedNS) }
        if file.added > 0 { drawRightBadge("+\(file.added)", font: metaDigit, color: colors.addedNS) }
        if file.status == .deleted { drawRightBadge("deleted", font: metaFont, color: colors.removedNS) }
        if file.status == .added { drawRightBadge("new", font: metaFont, color: colors.addedNS) }
        if file.comments > 0 {
            drawRightBadge("\(file.comments)", font: metaDigit, color: colors.textSecondaryNS)
            let iconW: CGFloat = 11
            let iconH: CGFloat = 10
            rightX -= iconW - 2
            let iy = rect.minY + floor((rect.height - iconH) * 0.5)
            ctx.saveGState()
            ctx.setStrokeColor(colors.textSecondary)
            ctx.setLineWidth(1.1)
            let bubble = CGRect(x: rightX, y: iy, width: iconW, height: iconH - 2)
            ctx.addPath(CGPath(roundedRect: bubble, cornerWidth: 2, cornerHeight: 2, transform: nil))
            ctx.strokePath()
            ctx.restoreGState()
            rightX -= 6
        }

        // 4. Left-side path + badges, head-truncated if needed.
        let leftX = rect.minX + 30
        let avail = max(0, rightX - leftX - 4)
        guard avail > 0 else { return }

        let attr = NSMutableAttributedString()
        if let old = file.oldPath {
            attr.append(
                NSAttributedString(
                    string: "\(old) → ", attributes: [.font: metaFont, .foregroundColor: colors.textTertiaryNS]))
        }
        let folder = (file.path as NSString).deletingLastPathComponent
        let name = (file.path as NSString).lastPathComponent
        if !folder.isEmpty {
            attr.append(
                NSAttributedString(
                    string: folder + "/", attributes: [.font: metaFont, .foregroundColor: colors.textTertiaryNS]))
        }
        attr.append(
            NSAttributedString(
                string: name, attributes: [.font: ReviewTypography.metaMediumFont, .foregroundColor: colors.textNS]))

        var suffixes: [String] = file.flags.map(ChatWords.reviewFlag)
        if !file.inChange {
            suffixes.append(ChatWords.reviewOutsideChange)
        } else if viewMode == .all, rounds > 0, file.changedSinceLast {
            suffixes.append(ChatWords.reviewChangedSinceLast)
        }
        for suffix in suffixes {
            attr.append(
                NSAttributedString(
                    string: "  " + suffix, attributes: [.font: metaFont, .foregroundColor: colors.textTertiaryNS]))
        }

        let ct = CTLineCreateWithAttributedString(attr)
        let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
        ctx.textPosition = CGPoint(x: leftX, y: baselineY)
        if w > avail, let truncated = CTLineCreateTruncatedLine(ct, Double(avail), .start, colors.metaEllipsisLine) {
            CTLineDraw(truncated, ctx)
            return
        }
        CTLineDraw(ct, ctx)
    }
}

/// Single pinned sticky header view floating over the top of the viewport.
@MainActor
private final class ReviewStickyHeaderView: NSView {
    private var file: ReviewFileHead?
    private var rowKey: String = ""
    private var viewMode: ReviewView?
    private var rounds: UInt32 = 0
    private var selected = false

    var resolveColors: ((Bool) -> ResolvedReviewColors)?
    var onToggle: ((String) -> Void)?
    var onCommentOnFile: ((String) -> Void)?

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        wantsLayer = true
        layer?.isOpaque = true
        layer?.contentsFormat = .RGBA8Uint
    }

    func configure(
        file: ReviewFileHead, rowKey: String, view: ReviewView?, rounds: UInt32, selected: Bool
    ) {
        let changed = self.file != file || self.rowKey != rowKey
            || self.viewMode != view || self.rounds != rounds || self.selected != selected
        self.file = file
        self.rowKey = rowKey
        self.viewMode = view
        self.rounds = rounds
        self.selected = selected
        if changed {
            needsDisplay = true
            setAccessibilityElement(true)
            setAccessibilityRole(.button)
            setAccessibilityLabel(file.path)
            setAccessibilityValue(
                [file.folded ? "folded" : "open", selected ? "selected" : nil]
                    .compactMap { $0 }.joined(separator: " "))
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard let path = file?.path else { return false }
        onToggle?(path)
        return true
    }

    override func mouseDown(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        guard bounds.contains(pt), let path = file?.path else { return }
        onToggle?(path)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let file else { return nil }
        let menu = NSMenu()
        let commentItem = NSMenuItem(
            title: "Comment on the File", action: #selector(commentAction), keyEquivalent: "")
        commentItem.target = self
        menu.addItem(commentItem)
        let toggleItem = NSMenuItem(
            title: file.folded ? "Show Changes" : "Fold", action: #selector(toggleAction), keyEquivalent: "")
        toggleItem.target = self
        menu.addItem(toggleItem)
        return menu
    }

    @objc private func commentAction() {
        onCommentOnFile?(rowKey)
    }

    @objc private func toggleAction() {
        guard let path = file?.path else { return }
        onToggle?(path)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let file, let ctx = NSGraphicsContext.current?.cgContext, let resolveColors else { return }
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let colors = resolveColors(isDark)
            ReviewFileHeadDrawer.draw(
                file: file, in: bounds, viewMode: viewMode, rounds: rounds, selected: selected,
                colors: colors, ctx: ctx)
        }
    }
}

/// Lightweight spinner row used only while a file is `.loading`.
@MainActor
private final class ReviewLoadingCell: NSView {
    private let spinner = NSProgressIndicator()

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        spinner.style = .spinning
        spinner.controlSize = .mini
        spinner.isIndeterminate = true
        addSubview(spinner)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func start() { spinner.startAnimation(nil) }
    func stop() { spinner.stopAnimation(nil) }

    override func layout() {
        super.layout()
        spinner.frame = CGRect(x: 12, y: floor((bounds.height - 12) * 0.5), width: 12, height: 12)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let ct = CTLineCreateWithAttributedString(
                NSAttributedString(
                    string: "Loading…",
                    attributes: [.font: ReviewTypography.metaFont, .foregroundColor: Palette.nsTextTertiary]))
            ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
            ctx.textPosition = CGPoint(x: 32, y: ReviewTypography.statusBaselineOffset)
            CTLineDraw(ct, ctx)
        }
    }
}

// MARK: - Viewport-Sized 8-Bit CoreText Canvas & Document Container

/// Single viewport-sized `CALayer`-backed canvas pinned to the visible rect of
/// `ReviewFeedView`.
///
/// Using a plain 8-bit `RGBA8Uint` opaque `CALayer` sized to the visible
/// viewport (rather than letting AppKit tile a 350,000+ pt `NSViewBackingLayer`)
/// avoids `CGDisplayList` tiling replay, `ARGB16F` extended-range promotion,
/// and multi-screen `preparedContentRect` overdraw during wide-pane scrolling,
/// scrubbing, and file jumps.
private final class ReviewCanvasLayer: CALayer {
    nonisolated(unsafe) weak var owner: ReviewCanvasView?

    override func draw(in ctx: CGContext) {
        let unsafeOwner = owner
        nonisolated(unsafe) let unsafeCtx = ctx
        MainActor.assumeIsolated {
            unsafeOwner?.drawLayer(in: unsafeCtx)
        }
    }
}

@MainActor
private final class ReviewCanvasView: NSView {
    var onDraw: ((CGContext, NSRect, Bool) -> Void)?

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func makeBackingLayer() -> CALayer {
        let layer = ReviewCanvasLayer()
        layer.owner = self
        layer.isOpaque = true
        layer.contentsFormat = .RGBA8Uint
        layer.isGeometryFlipped = true
        layer.needsDisplayOnBoundsChange = false
        layer.actions = [
            "position": NSNull(),
            "bounds": NSNull(),
            "contents": NSNull(),
            "frame": NSNull(),
        ]
        return layer
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncBackingScale()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        syncBackingScale()
        layer?.setNeedsDisplay()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        layer?.setNeedsDisplay()
    }

    private func syncBackingScale() {
        guard let layer else { return }
        let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
        if layer.contentsScale != scale {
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
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        effectiveAppearance.performAsCurrentDrawingAppearance {
            ctx.saveGState()
            ctx.translateBy(x: 0, y: -originY)
            onDraw?(ctx, dirtyInDoc, isDark)
            ctx.restoreGState()
        }
    }
}

/// Lightweight full-height flipped document container inside `ReviewFeedView`.
/// Does not draw itself (zero tiled backing store for 350,000+ pt diffs);
/// owns the viewport-sized `canvas`, rare hosted views, sticky header container,
/// and pointer/context-menu hit testing in document coordinates.
@MainActor
private final class ReviewDocumentView: NSView {
    let canvas = ReviewCanvasView(frame: .zero)
    let hostedContainer = FlippedContainerView()
    let stickyContainer = FlippedContainerView()

    var onMouseMovedY: ((CGFloat) -> Void)?
    var onMouseExited: (() -> Void)?
    var onMouseDown: ((CGFloat, NSEvent.ModifierFlags) -> Void)?
    var onMouseDragged: ((CGFloat, NSPoint) -> Void)?
    var onMouseUp: ((CGFloat) -> Void)?
    var onContextMenu: ((CGFloat) -> NSMenu?)?
    var accessibilityChildrenProvider: (() -> [Any])?

    private var tracking: NSTrackingArea?

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func accessibilityChildren() -> [Any]? {
        accessibilityChildrenProvider?() ?? super.accessibilityChildren()
    }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        addSubview(canvas)
        addSubview(hostedContainer)
        addSubview(stickyContainer)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func layout() {
        super.layout()
        if hostedContainer.frame != bounds { hostedContainer.frame = bounds }
        if stickyContainer.frame != bounds { stickyContainer.frame = bounds }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseMoved(with event: NSEvent) {
        onMouseMovedY?(convert(event.locationInWindow, from: nil).y)
    }

    override func mouseExited(with event: NSEvent) {
        onMouseExited?()
    }

    override func mouseDown(with event: NSEvent) {
        onMouseDown?(convert(event.locationInWindow, from: nil).y, event.modifierFlags)
    }

    override func mouseDragged(with event: NSEvent) {
        onMouseDragged?(convert(event.locationInWindow, from: nil).y, event.locationInWindow)
    }

    override func mouseUp(with event: NSEvent) {
        onMouseUp?(convert(event.locationInWindow, from: nil).y)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        onContextMenu?(convert(event.locationInWindow, from: nil).y)
    }
}

@MainActor
private final class FlippedContainerView: NSView {
    override var isFlipped: Bool { true }

    /// Pass hits outside child subviews through to underlying containers and the
    /// document canvas so `stickyContainer` never intercepts clicks meant for
    /// hosted comments, gaps, or the comment writer.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }
}

// MARK: - Virtualized Review Scroll View

/// Virtualized AppKit `NSScrollView` for the Mac Review pane.
///
/// Draws code lines, hunk headers, inline file headers, and no-lines notices
/// directly on a single CoreText canvas clipped to `dirtyRect`; keeps one
/// pinned sticky file header view; hosts SwiftUI only for visible rare
/// interactive rows (`GapRow`, `CommentCard`, `CommentWriter`, `NothingSince`);
/// and notifies the runtime to prioritize fetching visible unfetched files on
/// scroll/scrub.
@MainActor
final class ReviewFeedView: NSScrollView {
    private static let hostedOverscan: CGFloat = 120

    private var review: (any ReviewPageSurface)?
    private var commentEdits: CommentEdits?
    private let document = ReviewDocumentView(frame: .zero)
    private let lineCache = ReviewLineCache()
    private var layoutIndex = ReviewLayoutIndex()
    private var resolvedColors: ResolvedReviewColors?
    private var cachedAXElements: [String: ReviewRowAccessibilityElement] = [:]

    // Rare interactive SwiftUI hosts + loading spinners (typically 0–3 total).
    private var activeLoadingCells: [String: ReviewLoadingCell] = [:]
    private var spareLoadingCells: [ReviewLoadingCell] = []
    private var activeHostedCells: [String: NSHostingView<AnyView>] = [:]
    private var activeHostedKinds: [String: UInt64] = [:]

    private lazy var stickyHeaderView: ReviewStickyHeaderView = {
        let view = ReviewStickyHeaderView(frame: .zero)
        view.isHidden = true
        view.resolveColors = { [weak self] isDark in
            self?.colors(isDark: isDark) ?? ResolvedReviewColors(isDark: isDark)
        }
        view.onToggle = { [weak self] path in self?.toggleFileFromSticky(path) }
        view.onCommentOnFile = { [weak self] key in self?.commentOnFile(key: key) }
        return view
    }()
    private var writerHost: NSHostingView<AnyView>?
    private var writerAnchorKey: String?
    private var nothingSinceHost: NSHostingView<AnyView>?

    // Interaction state.
    private var hoveredGlobalRow: Int?
    private var keyboardHeadKey: String?
    private var pressedFilePath: String?
    private var contextMenuFile: (path: String, key: String)?
    private var dragSectionIndex: Int?
    private var dragReachedGlobal: Int?
    private var dragPointerY: CGFloat?
    private var edgeScrollTask: Task<Void, Never>?

    // Sync deduplication.
    private var lastPageRevision: UInt64 = .max
    private var lastSnapshot: String?
    private var lastSelected: ClosedRange<Int>?
    private var lastWriting = false
    private var lastEmpty: ReviewEmpty?
    private var lastView: ReviewView?
    private var lastRounds: UInt32 = 0
    private var lastDocWidth: CGFloat = 0
    private var observationGeneration: UInt64 = 0
    private weak var following: FollowedFile?
    private var programmaticScroll = false

    public init() {
        super.init(frame: .zero)
        drawsBackground = true
        backgroundColor = Palette.nsContent
        hasVerticalScroller = true
        hasHorizontalScroller = false
        autohidesScrollers = true
        scrollerStyle = .overlay
        verticalScrollElasticity = .allowed
        contentView.drawsBackground = true
        contentView.backgroundColor = Palette.nsContent
        contentView.postsBoundsChangedNotifications = true
        documentView = document
        document.stickyContainer.addSubview(stickyHeaderView)

        document.canvas.onDraw = { [weak self] ctx, dirtyRect, isDark in
            self?.drawCanvas(in: ctx, dirtyRect: dirtyRect, isDark: isDark)
        }
        document.onMouseMovedY = { [weak self] y in self?.handleHover(atY: y) }
        document.onMouseExited = { [weak self] in self?.clearHover() }
        document.onMouseDown = { [weak self] y, flags in self?.handleMouseDown(atY: y, modifiers: flags) }
        document.onMouseDragged = { [weak self] y, winPt in self?.handleDragMove(atY: y, windowPoint: winPt) }
        document.onMouseUp = { [weak self] y in self?.handleMouseUp(atY: y) }
        document.onContextMenu = { [weak self] y in self?.makeContextMenu(atY: y) }
        document.accessibilityChildrenProvider = { [weak self] in self?.buildAccessibilityChildren() ?? [] }

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(clipBoundsChanged),
            name: NSView.boundsDidChangeNotification,
            object: contentView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    public override class var isCompatibleWithResponsiveScrolling: Bool { true }
    public override var acceptsFirstResponder: Bool { true }

    deinit {
        edgeScrollTask?.cancel()
    }

    func show(_ review: any ReviewPageSurface, following: FollowedFile, commentEdits: CommentEdits) {
        self.following = following
        self.commentEdits = commentEdits
        let switched = self.review !== review
        if switched {
            self.review = review
            resetForNewReview()
            observationGeneration &+= 1
            observe(generation: observationGeneration)
        }
        syncFromReview(force: switched)
    }

    /// Scrolls immediately to bring the file header with key `fileKey` to the
    /// top of the viewport in O(F), prioritizing its fetch if still loading.
    func scrollToFile(key fileKey: String) {
        guard let targetY = layoutIndex.sectionTop(forKey: fileKey) else { return }
        scrollTo(y: targetY, programmatic: true)
    }

    private func resetForNewReview() {
        lastPageRevision = .max
        lastSnapshot = nil
        lastSelected = nil
        lastWriting = false
        lastEmpty = nil
        lastView = nil
        lastRounds = 0
        keyboardHeadKey = nil
        clearHover()
        endDrag()
        lineCache.clear()
        cachedAXElements.removeAll()
        layoutIndex = ReviewLayoutIndex()
        stickyHeaderView.isHidden = true

        for cell in activeLoadingCells.values {
            cell.stop()
            cell.removeFromSuperview()
        }
        activeLoadingCells.removeAll()
        for cell in spareLoadingCells {
            cell.stop()
            cell.removeFromSuperview()
        }
        spareLoadingCells.removeAll()
        for host in activeHostedCells.values {
            host.removeFromSuperview()
        }
        activeHostedCells.removeAll()
        activeHostedKinds.removeAll()
        writerHost?.removeFromSuperview()
        writerHost = nil
        writerAnchorKey = nil
        nothingSinceHost?.removeFromSuperview()
        nothingSinceHost = nil
        scrollTo(y: 0)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, writerHost != nil else { return }
        // Once what it replaces has left: a terminal going can take the
        // keyboard the comment asked for as it appeared, and the field then
        // does not ask again.
        DispatchQueue.main.async { [weak self] in self?.returnToWriter() }
    }

    /// Back from behind another tab, a comment begun goes on at its end,
    /// unless something else has the keyboard by now.
    private func returnToWriter() {
        guard review?.writing == true, let window, window.firstResponder === window, let writerHost,
              let field = Self.field(in: writerHost), window.makeFirstResponder(field)
        else { return }
        field.currentEditor()?.selectedRange = NSRange(location: field.stringValue.utf16.count, length: 0)
    }

    private static func field(in view: NSView) -> NSTextField? {
        (view as? NSTextField) ?? view.subviews.lazy.compactMap(field).first
    }

    override func layout() {
        super.layout()
        let width = contentView.bounds.width
        if width > 0, abs(width - lastDocWidth) >= 0.5 {
            lastDocWidth = width
            updateDocumentFrame()
            syncOverlayAndHostedViews()
            invalidateCanvas()
        } else {
            syncCanvasFrame()
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        resolvedColors = nil
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        lineCache.syncStyle(isDark ? "dark" : "light")
        invalidateCanvas()
        stickyHeaderView.needsDisplay = true
    }

    private func colors(isDark: Bool) -> ResolvedReviewColors {
        if let cached = resolvedColors, cached.isDark == isDark { return cached }
        let built = ResolvedReviewColors(isDark: isDark)
        resolvedColors = built
        return built
    }

    // MARK: - Observation & Sync

    private func observe(generation: UInt64) {
        guard generation == observationGeneration, let review else { return }
        withObservationTracking {
            _ = review.pageRevision
            _ = review.page.header?.snapshot
            _ = review.page.header?.view
            _ = review.page.header?.rounds
            _ = review.page.empty
            _ = review.selected
            _ = review.anchor
            _ = review.writing
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.observationGeneration == generation else { return }
                self.observe(generation: generation)
                self.syncFromReview(force: false)
            }
        }
    }

    private func syncFromReview(force: Bool) {
        guard let review else { return }
        let pageRev = review.pageRevision
        let snapshot = review.page.header?.snapshot
        let selected = review.selected
        let writing = review.writing
        let empty = review.page.empty
        let viewMode = review.page.header?.view
        let rounds = review.page.header?.rounds ?? 0

        let wasWriting = lastWriting
        let oldSelected = lastSelected
        let snapshotOrViewChanged = snapshot != lastSnapshot || viewMode != lastView
        let pageChanged = force || pageRev != lastPageRevision || (pageRev == 0) || snapshotOrViewChanged
        let selectionChanged = force || selected != oldSelected
        let writerChanged = force || writing != lastWriting || (writing && selectionChanged)
        let headerMetaChanged = force || empty != lastEmpty || viewMode != lastView || rounds != lastRounds

        guard pageChanged || selectionChanged || writerChanged || headerMetaChanged else { return }

        if snapshotOrViewChanged {
            lineCache.clear()
        }

        lastPageRevision = pageRev
        lastSnapshot = snapshot
        lastSelected = selected
        lastWriting = writing
        lastEmpty = empty
        lastView = viewMode
        lastRounds = rounds

        if pageChanged || writerChanged || headerMetaChanged {
            let visMinY = contentView.bounds.minY
            // Hold the top visible row (with file-head fallback if a `.loading`
            // row disappears on arrival) so earlier batches never push the
            // reader's viewport away.
            let heldAnchor: ReviewScrollAnchor? = following?.unfolding == true
                ? nil
                : layoutIndex.captureAnchor(atViewportMinY: visMinY)

            let sections = review.sections
            let writerAfter = writing ? selected?.upperBound : nil
            let showNothingSince = empty == .nothingSince
            layoutIndex.sync(
                sections: sections,
                showNothingSince: showNothingSince,
                writerAfterGlobal: writerAfter,
                forceRebuildAll: force || pageRev == 0)
            updateDocumentFrame()

            if let following, following.unfolding, let held = following.held,
                let targetY = layoutIndex.sectionTop(forKey: held)
            {
                let sec = layoutIndex.sections.first { $0.rows.first?.key == held }
                if let sec, case .file(let head)? = sec.rows.first?.of, !head.folded {
                    following.unfolding = false
                    following.hold(held)
                    scrollTo(y: targetY, programmatic: true)
                }
            } else if let heldAnchor, let targetY = layoutIndex.resolveAnchor(heldAnchor) {
                scrollTo(y: targetY, programmatic: true)
            }

            syncOverlayAndHostedViews()
            invalidateCanvas()
        } else if selectionChanged {
            invalidateSelectionDiff(old: oldSelected, new: selected)
            syncStickyHeader()
        }

        if writing && !wasWriting {
            scrollWriterIntoView()
        } else if !writing && wasWriting {
            window?.makeFirstResponder(self)
        }
    }

    private func syncCanvasFrame() {
        let visible = contentView.bounds
        guard visible.width > 0, visible.height > 0 else { return }
        if document.canvas.frame != visible {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            document.canvas.frame = visible
            CATransaction.commit()
            document.canvas.layer?.setNeedsDisplay()
        }
    }

    private func invalidateCanvas(inDocRect docRect: NSRect? = nil) {
        syncCanvasFrame()
        guard let docRect else {
            document.canvas.layer?.setNeedsDisplay()
            return
        }
        let canvasFrame = document.canvas.frame
        let clipped = docRect.intersection(canvasFrame)
        guard !clipped.isNull, !clipped.isEmpty else { return }
        let local = clipped.offsetBy(dx: -canvasFrame.minX, dy: -canvasFrame.minY)
        document.canvas.layer?.setNeedsDisplay(local)
    }

    private func invalidateSelectionDiff(old: ClosedRange<Int>?, new: ClosedRange<Int>?) {
        let vis = contentView.bounds
        let width = document.bounds.width
        func invalidate(_ range: ClosedRange<Int>) {
            guard let topFrame = layoutIndex.frame(ofGlobalRow: range.lowerBound, width: width),
                let botFrame = layoutIndex.frame(ofGlobalRow: range.upperBound, width: width)
            else { return }
            let rect = CGRect(x: 0, y: topFrame.minY, width: width, height: botFrame.maxY - topFrame.minY)
            let clipped = rect.intersection(vis)
            if !clipped.isNull { invalidateCanvas(inDocRect: clipped) }
        }
        if let old { invalidate(old) }
        if let new { invalidate(new) }
    }

    private func updateDocumentFrame() {
        let width = max(contentView.bounds.width, 1)
        let height = max(layoutIndex.totalHeight, contentView.bounds.height)
        let target = CGRect(x: 0, y: 0, width: width, height: height)
        if document.frame != target {
            document.frame = target
        }
        syncCanvasFrame()
    }

    @objc private func clipBoundsChanged() {
        if !programmaticScroll {
            following?.moved()
        }
        syncCanvasFrame()
        syncOverlayAndHostedViews()
    }

    // MARK: - Single-Canvas CoreText Drawing

    private func drawCanvas(in ctx: CGContext, dirtyRect: NSRect, isDark: Bool) {
        let colors = self.colors(isDark: isDark)
        ctx.setFillColor(colors.content)
        ctx.fill(dirtyRect)
        guard let review else { return }
        let width = document.bounds.width
        let selected = review.selected
        let hovered = hoveredGlobalRow
        let viewMode = review.page.header?.view
        let rounds = review.page.header?.rounds ?? 0

        layoutIndex.forEachVisibleItem(in: dirtyRect.minY, maxY: dirtyRect.maxY, width: width) { kind, frame in
            guard case .row(let secIdx, _, let globalIdx, let row) = kind else { return }
            let secRev = layoutIndex.sections[secIdx].revision
            switch row.of {
            case .line(let codeLine):
                drawCodeLine(
                    key: row.key, sectionRevision: secRev, line: codeLine, in: frame,
                    selected: selected?.contains(globalIdx) ?? false,
                    hovered: hovered == globalIdx,
                    colors: colors, ctx: ctx)

            case .hunk(let hunk):
                drawHunkHead(
                    key: row.key, sectionRevision: secRev, hunk: hunk, in: frame, colors: colors, ctx: ctx)

            case .file(let head):
                ReviewFileHeadDrawer.draw(
                    file: head, in: frame, viewMode: viewMode, rounds: rounds,
                    selected: selected?.contains(globalIdx) ?? false,
                    colors: colors, ctx: ctx)

            case .noLines(_, let why):
                let ct = CTLineCreateWithAttributedString(
                    NSAttributedString(
                        string: ChatWords.reviewNoLines(why),
                        attributes: [.font: ReviewTypography.metaFont, .foregroundColor: colors.textTertiaryNS]))
                ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
                ctx.textPosition = CGPoint(x: 12, y: frame.minY + ReviewTypography.statusBaselineOffset)
                CTLineDraw(ct, ctx)

            case .loading, .gap, .comment:
                break
            }
        }
    }

    private func drawCodeLine(
        key: String, sectionRevision: UInt64, line: ReviewCodeLine, in frame: CGRect,
        selected: Bool, hovered: Bool, colors: ResolvedReviewColors, ctx: CGContext
    ) {
        // 1. Single opaque line background (combining diff wash + selection/hover).
        let bg: CGColor?
        if selected {
            switch line.kind {
            case .added: bg = colors.addedSelected
            case .removed: bg = colors.removedSelected
            case .context: bg = colors.contextSelected
            }
        } else if hovered {
            switch line.kind {
            case .added: bg = colors.addedHover
            case .removed: bg = colors.removedHover
            case .context: bg = colors.contextHover
            }
        } else {
            switch line.kind {
            case .added: bg = colors.addedWash
            case .removed: bg = colors.removedWash
            case .context: bg = nil
            }
        }
        if let bg {
            ctx.setFillColor(bg)
            ctx.fill(frame)
        }

        // 3. Leading 2 pt change bar.
        switch line.kind {
        case .added:
            ctx.setFillColor(colors.added)
            ctx.fill(CGRect(x: 0, y: frame.minY, width: 2, height: frame.height))
        case .removed:
            ctx.setFillColor(colors.removed)
            ctx.fill(CGRect(x: 0, y: frame.minY, width: 2, height: frame.height))
        case .context:
            break
        }

        let glyphs = ReviewTypography.glyphs
        let baselineY = frame.minY + glyphs.codeBaselineOffset
        let numColor = line.commented ? colors.accent : colors.textTertiary

        // 4. Line numbers via zero-allocation monospaced glyph draw.
        if let old = line.oldLine {
            glyphs.drawNumber(old, rightEdge: 32, baselineY: baselineY, color: numColor, in: ctx)
        }
        if let new = line.newLine {
            glyphs.drawNumber(new, rightEdge: 64, baselineY: baselineY, color: numColor, in: ctx)
        }

        // 5. Diff sign via zero-allocation glyph draw.
        switch line.kind {
        case .added:
            glyphs.drawCenteredGlyph(
                glyphs.plusGlyph, centerX: 78, baselineY: baselineY, color: colors.added, in: ctx)
        case .removed:
            glyphs.drawCenteredGlyph(
                glyphs.minusGlyph, centerX: 78, baselineY: baselineY, color: colors.removed, in: ctx)
        case .context:
            break
        }

        // 6. Syntax-coloured code + changed-word highlights.
        lineCache.syncStyle(colors.isDark ? "dark" : "light")
        let cached = lineCache.codeLine(
            for: key, sectionRevision: sectionRevision, code: line,
            font: glyphs.monoCTFont, defaultColor: colors.text, syntaxColors: colors.syntaxCG,
            stripLeadingIndent: true)
        let codeStartX: CGFloat = 86 + CGFloat(cached.indentCols) * glyphs.monoAdvance
        let availWidth = max(0, frame.width - codeStartX - 6)
        guard availWidth > 0 else { return }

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
            let truncated = CTLineCreateTruncatedLine(cached.ctLine, Double(availWidth), .end, colors.ellipsisLine)
        {
            CTLineDraw(truncated, ctx)
        } else {
            CTLineDraw(cached.ctLine, ctx)
        }
        ctx.restoreGState()
    }

    private func drawHunkHead(
        key: String, sectionRevision: UInt64, hunk: ReviewHunkHead, in frame: CGRect,
        colors: ResolvedReviewColors, ctx: CGContext
    ) {
        ctx.setFillColor(colors.hover)
        ctx.fill(frame)
        let avail = max(0, frame.width - 24)
        guard avail > 0 else { return }
        let glyphs = ReviewTypography.glyphs
        lineCache.syncStyle(colors.isDark ? "dark" : "light")
        let (ct, w) = lineCache.hunkLine(
            for: key, sectionRevision: sectionRevision, hunk: hunk,
            emptyText: "⋯", font: glyphs.monoCTFont, color: colors.textTertiary)
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        ctx.textPosition = CGPoint(x: 12, y: frame.minY + glyphs.hunkBaselineOffset)
        if w > avail,
            let truncated = CTLineCreateTruncatedLine(ct, Double(avail), .start, colors.hunkEllipsisLine)
        {
            CTLineDraw(truncated, ctx)
        } else {
            CTLineDraw(ct, ctx)
        }
    }

    // MARK: - Sticky Header & Rare Hosted Views

    private func syncStickyHeader() {
        guard let review else { return }
        let visibleRect = contentView.bounds
        let width = max(visibleRect.width, 1)
        if let sticky = layoutIndex.stickyHeader(forViewportMinY: visibleRect.minY) {
            let isSel = review.selected?.contains(sticky.globalIndex) ?? false
            stickyHeaderView.configure(
                file: sticky.file,
                rowKey: sticky.row.key,
                view: review.page.header?.view,
                rounds: review.page.header?.rounds ?? 0,
                selected: isSel)
            let target = CGRect(
                x: 0, y: sticky.y, width: width, height: ReviewLayoutIndex.Metrics.fileHeadHeight)
            if stickyHeaderView.frame != target { stickyHeaderView.frame = target }
            if stickyHeaderView.isHidden { stickyHeaderView.isHidden = false }
        } else if !stickyHeaderView.isHidden {
            stickyHeaderView.isHidden = true
        }
    }

    private func syncOverlayAndHostedViews() {
        guard let review else { return }
        let visibleRect = contentView.bounds
        let width = max(visibleRect.width, 1)
        let minY = max(0, visibleRect.minY - Self.hostedOverscan)
        let maxY = visibleRect.maxY + Self.hostedOverscan

        syncStickyHeader()

        if let following {
            let topKey = layoutIndex.topFileKey(forViewportMinY: visibleRect.minY)
            if following.top != topKey {
                following.top = topKey
            }
        }

        var seenLoading: Set<String> = []
        var seenHosted: Set<String> = []
        var sawWriter = false
        var sawNothingSince = false

        layoutIndex.forEachVisibleItem(in: minY, maxY: maxY, width: width) { kind, frame in
            switch kind {
            case .above:
                sawNothingSince = true
                let host = ensureNothingSinceHost(review: review)
                if host.frame != frame { host.frame = frame }
                if host.isHidden { host.isHidden = false }

            case .writer(let afterGlobal):
                sawWriter = true
                let host = ensureWriterHost(review: review, afterGlobal: afterGlobal)
                if host.frame != frame { host.frame = frame }
                if host.isHidden { host.isHidden = false }

            case .row(_, _, _, let row):
                let key = row.key
                switch row.of {
                case .loading:
                    seenLoading.insert(key)
                    let cell = activeLoadingCells[key] ?? borrowLoadingCell(forKey: key)
                    if cell.frame != frame { cell.frame = frame }

                case .gap(let gap):
                    seenHosted.insert(key)
                    let sig = hashGap(gap)
                    let host = ensureHostedView(forKey: key, signature: sig) { [weak review] in
                        AnyView(GapRow(gap: gap, more: { ask in review?.moreContext(ask) }))
                    }
                    if host.frame != frame { host.frame = frame }

                case .comment(let comment):
                    seenHosted.insert(key)
                    let sig = hashComment(comment)
                    let edits = commentEdits
                    let host = ensureHostedView(forKey: key, signature: sig) { [weak self, weak review] in
                        AnyView(
                            MeasuredRowWrapper(
                                onHeight: { h in
                                    self?.commentHeightMeasured(h, key: key)
                                }
                            ) {
                                CommentCard(
                                    comment: comment,
                                    edits: edits,
                                    toggle: { review?.toggleComment(comment.id) },
                                    reword: { text in review?.reword(comment.id, as: text) },
                                    delete: { review?.delete(comment.id) })
                            })
                    }
                    if host.frame != frame { host.frame = frame }

                case .line, .hunk, .file, .noLines:
                    break
                }
            }
        }

        if !activeLoadingCells.isEmpty {
            for key in Array(activeLoadingCells.keys) where !seenLoading.contains(key) {
                guard let cell = activeLoadingCells.removeValue(forKey: key) else { continue }
                cell.stop()
                if spareLoadingCells.count < 16 {
                    cell.isHidden = true
                    spareLoadingCells.append(cell)
                } else {
                    cell.removeFromSuperview()
                }
            }
        }

        if !activeHostedCells.isEmpty {
            for key in Array(activeHostedCells.keys) where !seenHosted.contains(key) {
                activeHostedCells.removeValue(forKey: key)?.removeFromSuperview()
                activeHostedKinds.removeValue(forKey: key)
            }
        }

        if !sawWriter, let writerHost, !writerHost.isHidden {
            writerHost.isHidden = true
        }
        if !sawNothingSince, let nothingSinceHost, !nothingSinceHost.isHidden {
            nothingSinceHost.isHidden = true
        }

        prioritizeVisibleFiles(minY: visibleRect.minY, maxY: visibleRect.maxY)
    }

    private func prioritizeVisibleFiles(minY: CGFloat, maxY: CGFloat) {
        guard let review else { return }
        let visibleWanted = layoutIndex.prioritizedPaths(
            overlapping: minY, maxY: maxY, toFetch: review.page.toFetch)
        if !visibleWanted.isEmpty {
            review.prioritize(visibleWanted)
        }
    }

    private func borrowLoadingCell(forKey key: String) -> ReviewLoadingCell {
        let cell: ReviewLoadingCell
        if let spare = spareLoadingCells.popLast() {
            cell = spare
            cell.isHidden = false
        } else {
            cell = ReviewLoadingCell(frame: .zero)
            document.hostedContainer.addSubview(cell)
        }
        cell.start()
        activeLoadingCells[key] = cell
        return cell
    }

    private func ensureHostedView(
        forKey key: String, signature: UInt64, build: () -> AnyView
    ) -> NSHostingView<AnyView> {
        if let existing = activeHostedCells[key] {
            if activeHostedKinds[key] != signature {
                existing.rootView = build()
                activeHostedKinds[key] = signature
            }
            return existing
        }
        let host = NSHostingView(rootView: build())
        host.translatesAutoresizingMaskIntoConstraints = true
        document.hostedContainer.addSubview(host)
        activeHostedCells[key] = host
        activeHostedKinds[key] = signature
        return host
    }

    private func ensureWriterHost(review: any ReviewPageSurface, afterGlobal: Int) -> NSHostingView<AnyView> {
        let anchorKey = "\(afterGlobal)/\(review.anchor?.path ?? "")/\(review.anchor?.start ?? 0)-\(review.anchor?.end ?? 0)"
        let content = AnyView(
            MeasuredRowWrapper(onHeight: { [weak self] h in self?.writerHeightMeasured(h) }) {
                ReviewWriterContainer(review: review)
            })
        if let writerHost {
            if writerAnchorKey != anchorKey {
                writerHost.rootView = content
                writerAnchorKey = anchorKey
            }
            return writerHost
        }
        let host = NSHostingView(rootView: content)
        host.translatesAutoresizingMaskIntoConstraints = true
        document.hostedContainer.addSubview(host)
        writerHost = host
        writerAnchorKey = anchorKey
        return host
    }

    private func ensureNothingSinceHost(review: any ReviewPageSurface) -> NSHostingView<AnyView> {
        if let nothingSinceHost { return nothingSinceHost }
        let host = NSHostingView(
            rootView: AnyView(
                MeasuredRowWrapper(onHeight: { [weak self] h in self?.nothingSinceHeightMeasured(h) }) { [weak review] in
                    NothingSince { review?.show(.all) }
                }))
        host.translatesAutoresizingMaskIntoConstraints = true
        document.hostedContainer.addSubview(host)
        nothingSinceHost = host
        return host
    }

    private func commentHeightMeasured(_ height: CGFloat, key: String) {
        guard let loc = layoutIndex.location(ofKey: key) else { return }
        let visMinY = contentView.bounds.minY
        let update = layoutIndex.setMeasuredHeight(height, forKey: key, inSection: loc.sectionIndex)
        if update.changed {
            updateDocumentFrame()
            if update.oldRowTop < visMinY, abs(update.deltaHeight) >= 0.5 {
                scrollTo(y: visMinY + update.deltaHeight, programmatic: true)
            }
            syncOverlayAndHostedViews()
            invalidateCanvas()
        }
    }

    private func writerHeightMeasured(_ height: CGFloat) {
        if layoutIndex.setWriterHeight(height) {
            updateDocumentFrame()
            syncOverlayAndHostedViews()
            invalidateCanvas()
        }
    }

    private func nothingSinceHeightMeasured(_ height: CGFloat) {
        if layoutIndex.setNothingSinceHeight(height) {
            updateDocumentFrame()
            syncOverlayAndHostedViews()
            invalidateCanvas()
        }
    }

    private func hashGap(_ gap: ReviewGap) -> UInt64 {
        var hasher = Hasher()
        hasher.combine(gap)
        return UInt64(bitPattern: Int64(hasher.finalize()))
    }

    private func hashComment(_ comment: ReviewCommentRow) -> UInt64 {
        var hasher = Hasher()
        hasher.combine(comment)
        return UInt64(bitPattern: Int64(hasher.finalize()))
    }

    // MARK: - File Header Actions & Context Menu

    private func toggleFileFromSticky(_ path: String) {
        guard let review else { return }
        if let sec = layoutIndex.sections.first(where: { $0.path == path }),
            contentView.bounds.minY > sec.top
        {
            scrollTo(y: sec.top)
        }
        review.toggleFile(path)
    }

    private func commentOnFile(key: String) {
        guard let review, let loc = layoutIndex.location(ofKey: key) else { return }
        review.select(loc.globalIndex)
        keyboardHeadKey = key
        review.writing = true
    }

    private func makeContextMenu(atY y: CGFloat) -> NSMenu? {
        guard let loc = layoutIndex.row(atY: y) else { return nil }
        let row = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex]
        guard case .file(let head) = row.of else { return nil }
        contextMenuFile = (path: head.path, key: row.key)
        let menu = NSMenu()
        let commentItem = NSMenuItem(
            title: "Comment on the File", action: #selector(contextCommentOnFile), keyEquivalent: "")
        commentItem.target = self
        menu.addItem(commentItem)
        let toggleItem = NSMenuItem(
            title: head.folded ? "Show Changes" : "Fold", action: #selector(contextToggleFile), keyEquivalent: "")
        toggleItem.target = self
        menu.addItem(toggleItem)
        return menu
    }

    @objc private func contextCommentOnFile() {
        guard let info = contextMenuFile else { return }
        commentOnFile(key: info.key)
    }

    @objc private func contextToggleFile() {
        guard let info = contextMenuFile else { return }
        review?.toggleFile(info.path)
    }

    // MARK: - Hover, Click/Drag Selection & Edge Auto-Scroll

    private func handleHover(atY y: CGFloat) {
        let next = layoutIndex.line(atY: y, withinSection: nil)?.globalIndex
        guard hoveredGlobalRow != next else { return }
        let old = hoveredGlobalRow
        hoveredGlobalRow = next
        let width = document.bounds.width
        if let old, let rect = layoutIndex.frame(ofGlobalRow: old, width: width) {
            invalidateCanvas(inDocRect: rect)
        }
        if let next, let rect = layoutIndex.frame(ofGlobalRow: next, width: width) {
            invalidateCanvas(inDocRect: rect)
        }
    }

    private func clearHover() {
        guard let old = hoveredGlobalRow else { return }
        hoveredGlobalRow = nil
        if let rect = layoutIndex.frame(ofGlobalRow: old, width: document.bounds.width) {
            invalidateCanvas(inDocRect: rect)
        }
    }

    private func handleMouseDown(atY y: CGFloat, modifiers: NSEvent.ModifierFlags) {
        pressedFilePath = nil
        guard let review, let loc = layoutIndex.row(atY: y) else { return }
        let row = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex]
        switch row.of {
        case .file(let head):
            pressedFilePath = head.path
        case .line:
            window?.makeFirstResponder(self)
            dragSectionIndex = loc.sectionIndex
            dragReachedGlobal = loc.globalIndex
            if modifiers.contains(.shift), review.selected != nil {
                review.extend(to: loc.globalIndex)
            } else {
                review.select(loc.globalIndex)
            }
            keyboardHeadKey = row.key
        default:
            break
        }
    }

    private func handleDragMove(atY y: CGFloat, windowPoint: NSPoint) {
        guard let secIdx = dragSectionIndex else { return }
        reachLine(atY: y, inSection: secIdx)
        let inClip = contentView.convert(windowPoint, from: nil)
        let pointerInViewport = inClip.y - contentView.bounds.minY
        dragPointerY = pointerInViewport
        if edgeScrollTask == nil, edgeSpeed(for: pointerInViewport) != 0 {
            startEdgeScroll()
        }
    }

    private func handleMouseUp(atY y: CGFloat) {
        if let path = pressedFilePath {
            pressedFilePath = nil
            if let loc = layoutIndex.row(atY: y),
                case .file(let head) = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex].of,
                head.path == path
            {
                review?.toggleFile(path)
            }
            return
        }
        let picked = dragSectionIndex != nil
        endDrag()
        if picked { review?.writing = true }
    }

    private func endDrag() {
        edgeScrollTask?.cancel()
        edgeScrollTask = nil
        dragSectionIndex = nil
        dragReachedGlobal = nil
        dragPointerY = nil
        pressedFilePath = nil
    }

    private func reachLine(atY y: CGFloat, inSection secIdx: Int) {
        guard let review,
            let loc = layoutIndex.line(atY: y, withinSection: secIdx),
            loc.globalIndex != dragReachedGlobal
        else { return }
        dragReachedGlobal = loc.globalIndex
        review.extend(to: loc.globalIndex)
        keyboardHeadKey = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex].key
    }

    private func edgeSpeed(for pointer: CGFloat) -> CGFloat {
        guard dragSectionIndex != nil else { return 0 }
        let height = contentView.bounds.height
        let edge = Drawing.edge
        let into: CGFloat
        if pointer < edge {
            into = -(edge - pointer)
        } else if pointer > height - edge {
            into = pointer - (height - edge)
        } else {
            return 0
        }
        let depth = min(1, abs(into) / edge)
        let speed = Drawing.slowest + (Drawing.fastest - Drawing.slowest) * depth
        return into < 0 ? -speed : speed
    }

    private func startEdgeScroll() {
        edgeScrollTask = Task { @MainActor [weak self] in
            var last = ContinuousClock.now
            while !Task.isCancelled, let self, let secIdx = self.dragSectionIndex, let pointer = self.dragPointerY {
                try? await Task.sleep(for: .milliseconds(16))
                guard !Task.isCancelled else { break }
                let speed = self.edgeSpeed(for: pointer)
                guard speed != 0 else { break }
                let now = ContinuousClock.now
                let dt = now - last
                last = now
                let seconds = Double(dt.components.seconds) + Double(dt.components.attoseconds) * 1e-18
                let maxY = max(0, self.document.bounds.height - self.contentView.bounds.height)
                let curY = self.contentView.bounds.origin.y
                let nextY = min(maxY, max(0, curY + speed * seconds))
                guard nextY != curY else { break }
                self.scrollTo(y: nextY)
                self.reachLine(atY: nextY + pointer, inSection: secIdx)
            }
            if !Task.isCancelled { self?.edgeScrollTask = nil }
        }
    }

    // MARK: - Keyboard Navigation

    override func keyDown(with event: NSEvent) {
        guard let review else {
            super.keyDown(with: event)
            return
        }
        switch event.keyCode {
        case 126: // Up arrow
            moveSelection(by: -1, extending: event.modifierFlags.contains(.shift))
        case 125: // Down arrow
            moveSelection(by: 1, extending: event.modifierFlags.contains(.shift))
        case 36, 76: // Return / Enter
            if review.anchor != nil {
                review.writing = true
            } else {
                super.keyDown(with: event)
            }
        case 53: // Escape
            if review.selected != nil {
                review.clearSelection()
            } else {
                super.keyDown(with: event)
            }
        default:
            super.keyDown(with: event)
        }
    }

    private func moveSelection(by step: Int, extending: Bool) {
        guard let review else { return }
        let total = layoutIndex.totalRowCount
        guard total > 0 else { return }
        let from = keyboardHeadKey.flatMap { layoutIndex.location(ofKey: $0)?.globalIndex }
            ?? review.selected.map { step > 0 ? $0.upperBound : $0.lowerBound }
        var at = from.map { $0 + step } ?? (step > 0 ? 0 : total - 1)
        while at >= 0 && at < total {
            if let row = layoutIndex.row(atGlobalIndex: at), Self.isSelectable(row) {
                keyboardHeadKey = row.key
                if extending, review.selected != nil {
                    review.extend(to: at)
                } else {
                    review.writing = false
                    review.select(at)
                }
                scrollRowIntoView(at)
                return
            }
            at += step
        }
    }

    private static func isSelectable(_ row: ReviewRow) -> Bool {
        switch row.of {
        case .line, .file: true
        default: false
        }
    }

    private func scrollRowIntoView(_ globalIndex: Int) {
        guard let frame = layoutIndex.frame(ofGlobalRow: globalIndex) else { return }
        let vis = contentView.bounds
        let stickyInset = ReviewLayoutIndex.Metrics.fileHeadHeight
        if frame.minY < vis.minY + stickyInset {
            scrollTo(y: max(0, frame.minY - stickyInset))
        } else if frame.maxY > vis.maxY {
            scrollTo(y: max(0, frame.maxY - vis.height))
        }
    }

    private func scrollWriterIntoView() {
        guard let frame = layoutIndex.writerFrame() else { return }
        let vis = contentView.bounds
        if frame.maxY > vis.maxY {
            scrollTo(y: max(0, frame.maxY - vis.height + 8))
        } else if frame.minY < vis.minY + ReviewLayoutIndex.Metrics.fileHeadHeight {
            scrollTo(y: max(0, frame.minY - ReviewLayoutIndex.Metrics.fileHeadHeight))
        }
    }

    private func scrollTo(y: CGFloat, programmatic: Bool = false) {
        let maxY = max(0, document.bounds.height - contentView.bounds.height)
        let clamped = min(maxY, max(0, y))
        let wasProgrammatic = programmaticScroll
        programmaticScroll = programmatic
        contentView.scroll(to: NSPoint(x: 0, y: clamped))
        reflectScrolledClipView(contentView)
        programmaticScroll = wasProgrammatic
    }

    // MARK: - VoiceOver Accessibility (Mac Canvas)

    private func buildAccessibilityChildren() -> [Any] {
        guard let review else { return [] }
        let visible = contentView.bounds
        let width = max(document.bounds.width, 1)
        var out: [Any] = []
        var seenKeys: Set<String> = []

        if !stickyHeaderView.isHidden {
            out.append(stickyHeaderView)
        }

        layoutIndex.forEachVisibleItem(in: visible.minY, maxY: visible.maxY, width: width) { item, frame in
            switch item {
            case .above:
                if let host = nothingSinceHost, !host.isHidden { out.append(host) }
            case .writer:
                if let host = writerHost, !host.isHidden { out.append(host) }
            case .row(_, _, let globalIdx, let row):
                let key = row.key
                switch row.of {
                case .gap, .comment:
                    if let host = activeHostedCells[key] { out.append(host) }
                case .file(let head):
                    seenKeys.insert(key)
                    let el = cachedElement(forKey: key)
                    let isSel = review.selected?.contains(globalIdx) ?? false
                    let path = head.path
                    el.configure(
                        role: .button,
                        label: head.path,
                        value: [head.folded ? "folded" : "open", isSel ? "selected" : nil]
                            .compactMap { $0 }.joined(separator: " "),
                        frameInParent: frame,
                        parent: document,
                        onPress: { [weak self] in self?.review?.toggleFile(path) })
                    out.append(el)
                case .line(let line):
                    seenKeys.insert(key)
                    let el = cachedElement(forKey: key)
                    let isSel = review.selected?.contains(globalIdx) ?? false
                    let number = (line.newLine ?? line.oldLine).map { ChatWords.reviewLines(start: $0, end: $0) }
                    let kindWord: String? = switch line.kind {
                    case .added: "added"
                    case .removed: "removed"
                    case .context: nil
                    }
                    let prefix = [number, kindWord].compactMap { $0 }.joined(separator: ", ")
                    let label = prefix.isEmpty ? line.text : "\(prefix): \(line.text)"
                    el.configure(
                        role: .staticText,
                        label: label,
                        value: [line.commented ? "commented" : nil, isSel ? "selected" : nil]
                            .compactMap { $0 }.joined(separator: " "),
                        frameInParent: frame,
                        parent: document,
                        onPress: { [weak self] in
                            guard let self, let loc = self.layoutIndex.location(ofKey: key) else { return }
                            self.review?.select(loc.globalIndex)
                        })
                    out.append(el)
                case .hunk(let hunk):
                    seenKeys.insert(key)
                    let el = cachedElement(forKey: key)
                    let label = hunk.scope.isEmpty
                        ? ChatWords.reviewLines(start: hunk.newStart, end: hunk.newStart)
                        : hunk.scope.joined(separator: " › ")
                    el.configure(role: .group, label: label, value: nil, frameInParent: frame, parent: document)
                    out.append(el)
                case .loading:
                    seenKeys.insert(key)
                    let el = cachedElement(forKey: key)
                    el.configure(role: .staticText, label: "Loading…", value: nil, frameInParent: frame, parent: document)
                    out.append(el)
                case .noLines(_, let why):
                    seenKeys.insert(key)
                    let el = cachedElement(forKey: key)
                    el.configure(
                        role: .staticText, label: ChatWords.reviewNoLines(why), value: nil,
                        frameInParent: frame, parent: document)
                    out.append(el)
                }
            }
        }
        if cachedAXElements.count > seenKeys.count + 64 {
            cachedAXElements = cachedAXElements.filter { seenKeys.contains($0.key) }
        }
        return out
    }

    private func cachedElement(forKey key: String) -> ReviewRowAccessibilityElement {
        if let existing = cachedAXElements[key] { return existing }
        let created = ReviewRowAccessibilityElement()
        cachedAXElements[key] = created
        return created
    }
}

@MainActor
private final class ReviewRowAccessibilityElement: NSAccessibilityElement {
    private var onPress: (() -> Void)?

    func configure(
        role: NSAccessibility.Role,
        label: String,
        value: String?,
        frameInParent: CGRect,
        parent: NSView,
        onPress: (() -> Void)? = nil
    ) {
        self.onPress = onPress
        setAccessibilityParent(parent)
        setAccessibilityRole(role)
        setAccessibilityLabel(label)
        setAccessibilityValue(value)
        setAccessibilityFrameInParentSpace(frameInParent)
    }

    nonisolated override func accessibilityPerformPress() -> Bool {
        nonisolated(unsafe) let element = self
        return MainActor.assumeIsolated {
            guard let onPress = element.onPress else { return false }
            onPress()
            return true
        }
    }
}

// MARK: - SwiftUI Representable & Hosted Row Helpers

/// The review's kept rows, shown in `ReviewPagePane`.
struct ReviewRows: View {
    let review: any ReviewPageSurface

    var body: some View {
        let reading = review.reading
        KeptView(view: reading.feed) {
            $0.show(review, following: reading.following, commentEdits: reading.edits)
        }
    }
}

/// Hosts `CommentWriter` (or the one-file notice) with live observation of
/// `review.words` and `review.anchor` isolated inside the hosted row.
private struct ReviewWriterContainer: View {
    let review: any ReviewPageSurface

    var body: some View {
        if let anchor = review.anchor {
            CommentWriter(
                on: anchor.start == 0
                    ? ChatWords.reviewCommentAt(.file) ?? ""
                    : ChatWords.reviewLines(start: anchor.start, end: anchor.end),
                words: Binding(get: { review.words }, set: { review.words = $0 }),
                save: { review.comment(review.words) },
                cancel: { review.writing = false })
        } else {
            Text(ChatWords.reviewOneFile)
                .font(.ui(.meta))
                .foregroundStyle(Palette.textTertiary)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
        }
    }
}

/// Measures a hosted SwiftUI row's dynamic height and reports changes back to
/// `ReviewLayoutIndex`.
private struct MeasuredRowWrapper<Content: View>: View {
    let onHeight: (CGFloat) -> Void
    @ViewBuilder let content: () -> Content

    var body: some View {
        content()
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                if height > 0 { onHeight(height) }
            }
    }
}
