import AmuxCore
import AmuxDesign
import AmuxReview
import AmuxWords
import CoreText
import Observation
import QuartzCore
import SwiftUI
import UIKit

// MARK: - O(log F) Sectioned Layout Index for iOS (delegated to AmuxReview)

/// Thin Dynamic-Type wrapper over the shared O(log F) `AmuxReview.ReviewSectionIndex`.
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

    typealias SectionLayout = ReviewSectionIndex.Section
    typealias VisibleItem = ReviewSectionIndex.VisibleItem
    typealias StickyHeader = ReviewSectionIndex.StickyHeader
    typealias RowLocation = ReviewSectionIndex.RowLocation

    private(set) var metrics: Metrics
    private(set) var marksSince = true
    private var core: ReviewSectionIndex

    var sections: [SectionLayout] { core.sections }
    var totalHeight: CGFloat { core.totalHeight }

    init(metrics: Metrics) {
        self.metrics = metrics
        self.core = ReviewSectionIndex(bottomPadding: metrics.bottomPadding)
    }

    private func rowHeight(_ row: ReviewRow, measured: CGFloat?) -> CGFloat {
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
            return measured ?? metrics.defaultCommentHeight
        case .loading, .noLines:
            return metrics.noteHeight
        }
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
            core.clearMeasuredHeights()
        }
        metrics = next
        self.marksSince = nextMarks
        core.setBottomPadding(next.bottomPadding)
        let measure = rowHeight
        core.rebuildAll(heightForRow: measure)
        return true
    }

    mutating func setAboveHeight(_ height: CGFloat) -> Bool {
        core.setAboveHeight(height, minimum: 0)
    }

    mutating func setMeasuredCommentHeight(
        _ height: CGFloat, forKey key: String, inSection secIdx: Int
    ) -> ReviewHeightUpdate {
        let measure = rowHeight
        return core.setMeasuredHeight(height, forKey: key, inSection: secIdx, minimum: 44, heightForRow: measure)
    }

    mutating func sync(sections incoming: [ReviewFileSection], hasAbove: Bool = false, forceRebuildAll: Bool = false) {
        let inputs = incoming.map {
            ReviewSectionInput(path: $0.path, revision: $0.revision, rowOffset: $0.rowOffset, rows: $0.rows)
        }
        let measure = rowHeight
        _ = core.sync(
            sections: inputs,
            showAbove: hasAbove,
            writerAfterGlobal: nil,
            forceRebuildAll: forceRebuildAll,
            heightForRow: measure)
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

    func forEachVisibleItem(
        in minY: CGFloat, maxY: CGFloat, width: CGFloat,
        _ body: (VisibleItem, CGRect) -> Void
    ) {
        core.forEachVisibleItem(in: minY, maxY: maxY, width: width, body)
    }

    func stickyHeader(forViewportMinY minY: CGFloat) -> StickyHeader? {
        core.stickyHeader(forViewportMinY: minY, requireScrolledPastHead: false)
    }

    func topFilePath(forViewportMinY minY: CGFloat) -> String? {
        core.topFilePath(forViewportMinY: minY)
    }

    func row(atY y: CGFloat) -> RowLocation? {
        core.row(atY: y)
    }

    func codeLine(atY y: CGFloat, withinSection secIdx: Int) -> Int? {
        core.codeLine(atY: y, withinSection: secIdx)?.globalIndex
    }

    func frame(ofGlobalRow globalIndex: Int, width: CGFloat) -> CGRect? {
        core.frame(ofGlobalRow: globalIndex, width: width)
    }

    func sectionTop(forPath path: String) -> CGFloat? {
        core.sectionTop(forPath: path)
    }

    func location(ofKey key: String) -> RowLocation? {
        core.location(ofKey: key)
    }

    func rowTop(forKey key: String) -> CGFloat? {
        core.rowTop(forKey: key)
    }

    func captureAnchor(atViewportMinY minY: CGFloat) -> ReviewScrollAnchor? {
        core.captureAnchor(atViewportMinY: minY)
    }

    func resolveAnchor(_ anchor: ReviewScrollAnchor) -> CGFloat? {
        core.resolveAnchor(anchor)
    }

    func prioritizedPaths(overlapping minY: CGFloat, maxY: CGFloat, toFetch: [String]) -> [String] {
        core.prioritizedPaths(overlapping: minY, maxY: maxY, toFetch: toFetch, lookahead: 4, lookbehind: 1)
    }
}

// MARK: - Pre-resolved Opaque Palette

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
    let syntaxCG: [TokenKind: CGColor]
    let monoEllipsis: CTLine
    let hunkEllipsis: CTLine
    let headEllipsis: CTLine
    let captionEllipsis: CTLine

    init(theme: IOSFeedTheme, traits: UITraitCollection, identifierFont: UIFont) {
        self.style = traits.userInterfaceStyle
        self.designName = theme.design.name

        func resolve(_ color: UIColor) -> UIColor {
            color.resolvedColor(with: traits)
        }

        let groundCG = resolve(theme.design.ground.uiColor).cgColor
        let sunkenCG = resolve(theme.sunkenColor).cgColor
        let hairlineCG = resolve(theme.hairlineColor).cgColor
        let accentCG = resolve(theme.accentColor).cgColor
        let inkResolved = resolve(theme.inkColor)
        let inkMutedResolved = resolve(theme.inkMutedColor)
        let inkFaintResolved = resolve(theme.inkFaintColor)
        let addedResolved = resolve(theme.addedColor)
        let removedResolved = resolve(theme.removedColor)

        self.ground = groundCG
        self.sunken = ReviewColorBlend.blendOpaqueSRGB(over: groundCG, foreground: sunkenCG)
        self.hairline = ReviewColorBlend.blendOpaqueSRGB(over: groundCG, foreground: hairlineCG)
        self.accent = accentCG
        self.accentCommentBar = ReviewColorBlend.blendOpaqueSRGB(
            over: groundCG, foreground: accentCG, alphaOverride: 0.6)
        self.ink = inkResolved.cgColor
        self.inkUI = inkResolved
        self.inkMutedUI = inkMutedResolved
        self.inkFaint = inkFaintResolved.cgColor
        self.inkFaintUI = inkFaintResolved
        self.added = addedResolved.cgColor
        self.addedUI = addedResolved
        self.removed = removedResolved.cgColor
        self.removedUI = removedResolved

        let addedWashCG = ReviewColorBlend.blendOpaqueSRGB(
            over: groundCG, foreground: addedResolved.cgColor, alphaOverride: 0.12)
        let removedWashCG = ReviewColorBlend.blendOpaqueSRGB(
            over: groundCG, foreground: removedResolved.cgColor, alphaOverride: 0.12)
        self.addedWash = addedWashCG
        self.removedWash = removedWashCG
        self.extraWash = ReviewColorBlend.blendOpaqueSRGB(over: groundCG, foreground: sunkenCG, alphaOverride: 0.5)
        self.selectedWash = ReviewColorBlend.blendOpaqueSRGB(
            over: groundCG, foreground: accentCG, alphaOverride: 0.18)
        self.addedMark = ReviewColorBlend.blendOpaqueSRGB(
            over: addedWashCG, foreground: addedResolved.cgColor, alphaOverride: 0.30)
        self.removedMark = ReviewColorBlend.blendOpaqueSRGB(
            over: removedWashCG, foreground: removedResolved.cgColor, alphaOverride: 0.30)

        var syn: [TokenKind: CGColor] = [:]
        for kind in HighlightedCode.tokenKinds {
            syn[kind] = resolve(theme.design.ink(kind).uiColor).cgColor
        }
        self.syntaxCG = syn

        self.monoEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(string: "…", attributes: [.font: theme.monoSmallFont, .foregroundColor: inkFaintResolved]))
        self.hunkEllipsis = monoEllipsis
        self.headEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(string: "…", attributes: [.font: identifierFont, .foregroundColor: inkResolved]))
        self.captionEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(string: "…", attributes: [.font: theme.captionFont, .foregroundColor: inkFaintResolved]))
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

/// One strip of `IOSReviewFeedView`'s code, the width of the screen and
/// `height` tall: an 8-bit opaque `CALayer`, far inside iOS Metal's 8192px
/// backing-store limit and clear of `ARGB16F` software blending. It stays
/// where it is in the document, so scrolling moves what it has drawn and
/// draws only the strips that come on screen.
@MainActor
private final class IOSReviewCanvasView: UIView {
    static let height: CGFloat = 128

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
    private var rowKey: String = ""
    private var marksSince = true
    private var selected = false

    var onDrawHead: ((CGContext, CGRect, ReviewFileHead, Bool, Bool) -> Void)?
    var onToggle: ((String) -> Void)?
    var onCommentOnFile: ((String) -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        isAccessibilityElement = true
        accessibilityTraits = [.button, .header]
        layer.isOpaque = true
        layer.contentsFormat = .RGBA8Uint
        let tap = UITapGestureRecognizer(target: self, action: #selector(handleTap))
        addGestureRecognizer(tap)
        addInteraction(UIContextMenuInteraction(delegate: self))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(file: ReviewFileHead, rowKey: String, marksSince: Bool, selected: Bool) {
        let changed = self.file != file || self.rowKey != rowKey
            || self.marksSince != marksSince || self.selected != selected
        self.file = file
        self.rowKey = rowKey
        self.marksSince = marksSince
        self.selected = selected
        accessibilityIdentifier = "review.file.sticky"
        accessibilityLabel = file.path
        accessibilityValue = [file.folded ? "folded" : "open", selected ? "selected" : nil]
            .compactMap { $0 }.joined(separator: " ")
        accessibilityTraits = selected ? [.button, .header, .selected] : [.button, .header]
        let path = file.path
        let key = rowKey
        let foldName = file.folded ? String(localized: "Open") : String(localized: "Fold")
        accessibilityCustomActions = [
            UIAccessibilityCustomAction(name: foldName) { [weak self] _ in
                self?.onToggle?(path)
                return true
            },
            UIAccessibilityCustomAction(name: String(localized: "Comment on the File")) { [weak self] _ in
                self?.onCommentOnFile?(key)
                return true
            },
        ]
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
        let key = rowKey
        let path = file.path
        let folded = file.folded
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            let comment = UIAction(
                title: String(localized: "Comment on the File"),
                image: AmuxIcon.messageSquareText.uiImage(size: 22)
            ) { _ in self?.onCommentOnFile?(key) }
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

    /// The strips on screen, by their place from the document's top.
    private var strips: [Int: IOSReviewCanvasView] = [:]
    private var spareStrips: [IOSReviewCanvasView] = []
    private let hostedContainer = UIView(frame: .zero)
    private let stickyHeader = IOSReviewStickyHeaderView(frame: .zero)
    private let refresh = UIRefreshControl()
    private let selectionFeedback = UISelectionFeedbackGenerator()

    private var session: ReviewSession?
    private var theme: IOSFeedTheme
    private var env: ReviewHostEnvironment
    private var layoutIndex: IOSReviewLayoutIndex
    private let lineCache = ReviewLineCache()
    private var resolvedColors: ResolvedIOSReviewColors?
    private var glyphs: ReviewGlyphTable?
    private var cachedAXElements: [String: UIAccessibilityElement] = [:]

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

        addSubview(hostedContainer)
        stickyHeader.isHidden = true
        addSubview(stickyHeader)

        refresh.addTarget(self, action: #selector(handleRefresh), for: .valueChanged)
        refreshControl = refresh

        stickyHeader.onDrawHead = { [weak self] ctx, rect, file, marksSince, selected in
            self?.drawHead(in: ctx, rect: rect, file: file, marksSince: marksSince, selected: selected)
        }
        stickyHeader.onToggle = { [weak self] path in self?.toggleFileFromSticky(path) }
        stickyHeader.onCommentOnFile = { [weak self] key in self?.commentOnFile(key: key) }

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
            for strip in self.strips.values { strip.syncScale() }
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
        if let sec = layoutIndex.sections.first(where: { $0.path == path }), sec.fileHead?.folded == false {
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
            let heldAnchor = layoutIndex.captureAnchor(atViewportMinY: visMinY)

            layoutIndex.sync(sections: session.fileSections, hasAbove: hasAbove, forceRebuildAll: force)
            updateContentSize()

            if let heldAnchor, let newVisMinY = layoutIndex.resolveAnchor(heldAnchor) {
                adjustScrollOffsetPreservingMomentum(to: clampOffsetY(newVisMinY - adjustedContentInset.top))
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

    /// Shifts vertical scroll position without killing an active drag or fling
    /// deceleration when background batches or comment measurements expand
    /// content above the viewport.
    private func adjustScrollOffsetPreservingMomentum(to targetY: CGFloat) {
        let clamped = clampOffsetY(targetY)
        guard abs(clamped - contentOffset.y) >= 0.5 else { return }
        if isDecelerating || isDragging {
            bounds.origin.y = clamped
        } else {
            setContentOffset(CGPoint(x: 0, y: clamped), animated: false)
        }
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

    /// Puts a strip over every part of the screen, those already there left
    /// as they are drawn.
    private func syncCanvasFrame() {
        guard bounds.width > 0, bounds.height > 0 else { return }
        let height = IOSReviewCanvasView.height
        let first = Int((contentOffset.y / height).rounded(.down))
        let last = Int(((contentOffset.y + bounds.height) / height).rounded(.up)) - 1
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for (index, strip) in strips where index < first || index > last {
            strips[index] = nil
            strip.isHidden = true
            spareStrips.append(strip)
        }
        for index in first...last {
            let target = CGRect(x: 0, y: CGFloat(index) * height, width: bounds.width, height: height)
            let strip = strips[index] ?? newStrip()
            strips[index] = strip
            if strip.frame != target || strip.isHidden {
                strip.frame = target
                strip.isHidden = false
                strip.layer.setNeedsDisplay()
            }
        }
        CATransaction.commit()
    }

    private func newStrip() -> IOSReviewCanvasView {
        if let spare = spareStrips.popLast() {
            spare.syncScale()
            return spare
        }
        let strip = IOSReviewCanvasView(frame: .zero)
        strip.onDraw = { [weak self] ctx, dirtyRect in
            self?.drawCanvas(in: ctx, dirtyRect: dirtyRect)
        }
        insertSubview(strip, at: 0)
        return strip
    }

    private func invalidateCanvas(inDocRect docRect: CGRect? = nil) {
        syncCanvasFrame()
        for strip in strips.values {
            guard let docRect else {
                strip.layer.setNeedsDisplay()
                continue
            }
            let clipped = docRect.intersection(strip.frame)
            guard !clipped.isNull, !clipped.isEmpty else { continue }
            strip.layer.setNeedsDisplay(clipped.offsetBy(dx: 0, dy: -strip.frame.minY))
        }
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
                file: sticky.file, rowKey: sticky.row.key, marksSince: marksSince, selected: selected)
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
        // then adjust scroll offset for any comment above the viewport top,
        // reposition hosted views, and redraw the canvas.
        if !measuredCommentUpdates.isEmpty {
            let viewportTop = contentOffset.y + adjustedContentInset.top
            var anyHeightChanged = false
            var aboveViewportDelta: CGFloat = 0
            for update in measuredCommentUpdates {
                let res = layoutIndex.setMeasuredCommentHeight(
                    update.height, forKey: update.key, inSection: update.secIdx)
                if res.changed {
                    anyHeightChanged = true
                    if res.oldRowTop < viewportTop {
                        aboveViewportDelta += res.deltaHeight
                    }
                }
            }
            if anyHeightChanged {
                updateContentSize()
                if abs(aboveViewportDelta) >= 0.5 {
                    adjustScrollOffsetPreservingMomentum(to: contentOffset.y + aboveViewportDelta)
                }
                let updatedMinY = max(0, contentOffset.y - Self.hostedOverscan)
                let updatedMaxY = contentOffset.y + bounds.height + Self.hostedOverscan
                layoutIndex.forEachVisibleItem(in: updatedMinY, maxY: updatedMaxY, width: width) { item, frame in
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
        let visibleWanted = layoutIndex.prioritizedPaths(
            overlapping: minY, maxY: maxY, toFetch: session.page.toFetch)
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

    private func glyphTable() -> ReviewGlyphTable {
        if let glyphs { return glyphs }
        let built = ReviewGlyphTable(
            monoFont: theme.monoSmallFont as CTFont,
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
        selected: Bool, metrics: IOSReviewLayoutIndex.Metrics, glyphs: ReviewGlyphTable,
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

        let cached = lineCache.codeLine(
            for: key, sectionRevision: sectionRevision, code: line,
            font: glyphs.monoCTFont, defaultColor: colors.ink, syntaxColors: colors.syntaxCG)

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
        metrics: IOSReviewLayoutIndex.Metrics, glyphs: ReviewGlyphTable,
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
            for: key, sectionRevision: sectionRevision, hunk: hunk,
            font: glyphs.monoCTFont, color: colors.inkFaint)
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

    private func commentOnFile(key: String) {
        guard let loc = layoutIndex.location(ofKey: key) else { return }
        onCommentOnFile?(loc.globalIndex)
    }

    private func tapLine(key: String) {
        guard let loc = layoutIndex.location(ofKey: key) else { return }
        onTapLine?(loc.globalIndex)
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let loc = layoutIndex.row(atY: location.y) else { return nil }
        let row = layoutIndex.sections[loc.sectionIndex].rows[loc.localIndex]
        guard case .file(let head) = row.of else { return nil }
        let key = row.key
        let path = head.path
        let folded = head.folded
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            let comment = UIAction(
                title: String(localized: "Comment on the File"),
                image: AmuxIcon.messageSquareText.uiImage(size: 22)
            ) { _ in self?.commentOnFile(key: key) }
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

    private func cachedAccessibilityElement(forKey key: String) -> UIAccessibilityElement {
        if let existing = cachedAXElements[key] { return existing }
        let el = UIAccessibilityElement(accessibilityContainer: self)
        cachedAXElements[key] = el
        return el
    }

    override var accessibilityElements: [Any]? {
        get {
            guard let session else { return nil }
            let visMinY = contentOffset.y
            let visMaxY = contentOffset.y + bounds.height
            let width = max(bounds.width, 1)
            var out: [Any] = []
            var seenKeys: Set<String> = []
            if let aboveView = aboveHost?.view, aboveView.superview != nil {
                out.append(aboveView)
            }
            if !stickyHeader.isHidden {
                out.append(stickyHeader)
            }
            layoutIndex.forEachVisibleItem(in: visMinY, maxY: visMaxY, width: width) { item, frame in
                guard case .row(_, _, let globalIdx, let row) = item else { return }
                let key = row.key
                switch row.of {
                case .file(let head):
                    seenKeys.insert(key)
                    let el = cachedAccessibilityElement(forKey: key)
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
                            self?.commentOnFile(key: key)
                            return true
                        },
                    ]
                    out.append(el)
                case .line(let line):
                    seenKeys.insert(key)
                    let el = cachedAccessibilityElement(forKey: key)
                    el.accessibilityIdentifier = "review.line.\(key)"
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
                            self?.tapLine(key: key)
                            return true
                        },
                    ]
                    out.append(el)
                case .hunk(let hunk):
                    seenKeys.insert(key)
                    let el = cachedAccessibilityElement(forKey: key)
                    el.accessibilityIdentifier = "review.hunk"
                    el.accessibilityLabel = hunk.scope.isEmpty
                        ? ChatWords.reviewLines(start: hunk.newStart, end: hunk.newStart)
                        : hunk.scope.joined(separator: " \u{203A} ")
                    el.accessibilityFrameInContainerSpace = frame
                    out.append(el)
                case .loading:
                    seenKeys.insert(key)
                    let el = cachedAccessibilityElement(forKey: key)
                    el.accessibilityIdentifier = "review.loading"
                    el.accessibilityLabel = String(localized: "Loading…")
                    el.accessibilityFrameInContainerSpace = frame
                    out.append(el)
                case .noLines(_, let why):
                    seenKeys.insert(key)
                    let el = cachedAccessibilityElement(forKey: key)
                    el.accessibilityIdentifier = "review.noLines"
                    el.accessibilityLabel = ChatWords.reviewNoLines(why)
                    el.accessibilityFrameInContainerSpace = frame
                    out.append(el)
                case .gap, .comment:
                    if let hosted = activeHosted[key]?.view {
                        out.append(hosted)
                    }
                }
            }
            if cachedAXElements.count > seenKeys.count + 64 {
                cachedAXElements = cachedAXElements.filter { seenKeys.contains($0.key) }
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
