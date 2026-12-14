import AmuxReview
import AmuxValues
import AmuxWords
import AppKit
import CoreText
import SwiftUI

extension ReviewPainter {
    /// The painter for a pane `width` wide, in the appearance that is
    /// current. `digits` is the longest line number on the page.
    static func mac(width: CGFloat, size: CGFloat, digits: Int, dark: Bool, lines: ReviewLineCache) -> ReviewPainter {
        let code = Faces.code(size) as CTFont
        let faces = ReviewFaces(
            code: code, number: Faces.code(size * CodeMetrics.numberScale) as CTFont,
            name: Faces.ui(.body, weight: .medium) as CTFont, words: Faces.ui(.meta) as CTFont,
            digits: Faces.ui(.meta, digits: true) as CTFont, place: Faces.mono(.small) as CTFont)
        var syntax: [TokenKind: CGColor] = [:]
        for kind in HighlightedCode.tokenKinds {
            syntax[kind] = Palette.nsSyntax(kind)?.cgColor
        }
        let ink = ReviewInk(
            dark: dark, ground: Palette.nsContent.cgColor, line: Palette.nsLine.cgColor, hover: Palette.nsHover.cgColor,
            text: Palette.nsText.cgColor, secondary: Palette.nsTextSecondary.cgColor,
            tertiary: Palette.nsTextTertiary.cgColor, accent: Palette.nsAccent.cgColor, added: Palette.nsAdded.cgColor,
            removed: Palette.nsRemoved.cgColor, syntax: syntax)
        return ReviewPainter(
            faces: faces, ink: ink, metrics: CodeMetrics(size: size, font: code, digits: digits, compact: false),
            width: width, compact: false, lines: lines)
    }
}

// MARK: - The head that stays

/// The head of the file being read, over its rows at the top of the pane.
@MainActor
private final class ReviewStickyHeaderView: NSView {
    /// What the head shows, which is all that has it drawn again.
    struct Shown: Equatable {
        let file: ReviewFileHead
        let scope: [String]
        let key: String
        let picked: Bool
        let since: Bool
        let width: CGFloat
        let words: CTFont
    }

    private var shown: Shown?
    private(set) var face: ReviewHeadFace?
    private var key: String { shown?.key ?? "" }
    private var picked: Bool { shown?.picked ?? false }
    private var hovered: ReviewHeadFace.Part? { didSet { if hovered != oldValue { needsDisplay = true } } }
    private var tracking: NSTrackingArea?

    var painter: () -> ReviewPainter? = { nil }
    /// The head pressed, away from its buttons.
    var fold: (ReviewFileHead) -> Void = { _ in }
    var use: (ReviewHeadFace.Part, ReviewFileHead) -> Void = { _, _ in }
    var contextMenu: (ReviewFileHead, String) -> NSMenu? = { _, _ in nil }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        wantsLayer = true
        layer?.isOpaque = true
        layer?.contentsFormat = .RGBA8Uint
    }

    func show(_ next: Shown, face make: () -> ReviewHeadFace) {
        guard shown != next else { return }
        shown = next
        let face = make()
        self.face = face
        needsDisplay = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(([face.file.path] + face.scope).joined(separator: ", "))
        setAccessibilityValue(
            [face.file.folded ? "folded" : "open", face.file.read ? "read" : nil].compactMap { $0 }.joined(separator: ", "))
        setAccessibilityCustomActions(face.actions { [weak self] part in self.map { $0.use(part, face.file) } })
    }

    override func accessibilityPerformPress() -> Bool {
        guard let file = face?.file else { return false }
        fold(file)
        return true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
    }

    private func part(_ event: NSEvent) -> ReviewHeadFace.Part? {
        face?.part(at: convert(event.locationInWindow, from: nil))
    }

    override func mouseMoved(with event: NSEvent) {
        hovered = part(event)
        toolTip = hovered.flatMap { face?.help($0) }
    }

    override func mouseExited(with event: NSEvent) { hovered = nil }
    override func mouseDown(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {
        guard bounds.contains(convert(event.locationInWindow, from: nil)), let file = face?.file else { return }
        if let part = part(event) { use(part, file) } else { fold(file) }
    }

    override func menu(for event: NSEvent) -> NSMenu? { face.flatMap { contextMenu($0.file, key) } }

    override func draw(_ dirtyRect: NSRect) {
        guard let face, let painter = painter(), let context = NSGraphicsContext.current?.cgContext else { return }
        painter.draw(face, in: bounds, picked: picked, hovered: hovered, context)
    }
}

extension ReviewHeadFace {
    /// Its buttons, for VoiceOver.
    func actions(_ use: @escaping @MainActor (Part) -> Void) -> [NSAccessibilityCustomAction] {
        [(Part.read, tick), (.wholeFile, whole), (.onlyChanges, only)].filter { $0.1 != nil }.map { part, _ in
            NSAccessibilityCustomAction(name: help(part)) {
                MainActor.assumeIsolated { use(part) }
                return true
            }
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

    var onMouseMoved: ((NSPoint) -> Void)?
    var onMouseExited: (() -> Void)?
    var onMouseDown: ((NSPoint, NSEvent.ModifierFlags) -> Void)?
    var onMouseDragged: ((CGFloat, NSPoint) -> Void)?
    var onMouseUp: ((NSPoint) -> Void)?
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
        onMouseMoved?(convert(event.locationInWindow, from: nil))
    }

    override func mouseExited(with event: NSEvent) {
        onMouseExited?()
    }

    override func mouseDown(with event: NSEvent) {
        onMouseDown?(convert(event.locationInWindow, from: nil), event.modifierFlags)
    }

    override func mouseDragged(with event: NSEvent) {
        onMouseDragged?(convert(event.locationInWindow, from: nil).y, event.locationInWindow)
    }

    override func mouseUp(with event: NSEvent) {
        onMouseUp?(convert(event.locationInWindow, from: nil))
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
/// Draws code, breaks, files' heads and notices directly on a single
/// CoreText canvas clipped to the dirty rect; keeps one pinned head; hosts
/// SwiftUI only for the few rows that are written in (`CommentCard`,
/// `CommentWriter`, `NothingSince`); and tells the runtime which files are
/// on screen, to be read first.
@MainActor
final class ReviewFeedView: NSScrollView {
    private static let hostedOverscan: CGFloat = 120
    private static let unmeasuredComment: CGFloat = 68
    /// How far under the head a line gone to lands, so what leads up to it
    /// shows.
    private static let lead: CGFloat = 26
    /// How deep the band at each edge is where a pick runs the page on.
    private static let edge: CGFloat = 36
    /// How fast it runs with the pointer at or past the edge, in points a
    /// second, and as the pointer enters the band.
    private static let fastest: CGFloat = 1200
    private static let slowest: CGFloat = 120
    /// How long lines just opened stay lit.
    private static let freshFor = Duration.milliseconds(1100)

    private var review: (any ReviewPageSurface)?
    private let document = ReviewDocumentView(frame: .zero)
    private let lineCache = ReviewLineCache()
    private(set) var index = ReviewSectionIndex(defaultWriterHeight: 112, bottomPadding: 12)
    private var painter: ReviewPainter?
    private var size: CGFloat = CodeSize.usual
    private var digits = 4
    private var cachedAXElements: [String: ReviewRowAccessibilityElement] = [:]

    private var activeHostedCells: [String: NSHostingView<AnyView>] = [:]
    private var activeHostedKinds: [String: Int] = [:]

    private lazy var sticky: ReviewStickyHeaderView = {
        let view = ReviewStickyHeaderView(frame: .zero)
        view.isHidden = true
        view.painter = { [weak self] in self?.painter }
        view.fold = { [weak self] in self?.fold($0) }
        view.use = { [weak self] in self?.use($0, $1) }
        view.contextMenu = { [weak self] in self?.menu(for: $0, key: $1) }
        return view
    }()
    private var writerHost: NSHostingView<AnyView>?
    private var writerAnchorKey: String?
    private var nothingSinceHost: NSHostingView<AnyView>?

    // What the pointer and the keys are on.
    private enum Spot: Equatable {
        case line(Int)
        case head(Int, ReviewHeadFace.Part)
        case gap(Int, ReviewBreakFace.Part)

        var row: Int {
            switch self {
            case .line(let row), .head(let row, _), .gap(let row, _): row
            }
        }
    }
    private var hovered: Spot?
    private var pressed: Spot?
    private var keyboardHeadKey: String?
    private var pressedFilePath: String?
    private var dragSectionIndex: Int?
    private var dragReachedGlobal: Int?
    private var dragPointerY: CGFloat?
    private var edgeScrollTask: Task<Void, Never>?

    /// The row asked for before the page had it: its file is folded, or
    /// still being read.
    private var going: String?
    /// Its file was asked to open.
    private var unfolding = false
    /// The change the ⌥ arrows went to last, until the page is scrolled.
    private var change: String?
    /// Lines being opened in a file: the row that keeps its place, and the
    /// lines shown before, so the new ones can be lit.
    private var opening: (path: String, hold: String, before: Set<String>)?
    private var fresh: Set<String> = []
    private var freshSince = ContinuousClock.now
    private var freshTask: Task<Void, Never>?

    // Sync deduplication.
    private var lastPageRevision: UInt64 = .max
    private var lastSnapshot: String?
    private var lastSelected: ClosedRange<Int>?
    private var lastWriting = false
    private var lastEmpty: ReviewEmpty?
    private var lastView: ReviewView?
    private var lastRounds: UInt32 = 0
    private var observationGeneration: UInt64 = 0
    private var following: FollowedFile? { review?.reading.following }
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
        document.stickyContainer.addSubview(sticky)

        document.canvas.onDraw = { [weak self] context, dirty, _ in self?.drawCanvas(in: context, dirtyRect: dirty) }
        document.onMouseMoved = { [weak self] in self?.hover($0) }
        document.onMouseExited = { [weak self] in self?.setHovered(nil) }
        document.onMouseDown = { [weak self] point, flags in self?.handleMouseDown(point, modifiers: flags) }
        document.onMouseDragged = { [weak self] y, winPt in self?.handleDragMove(atY: y, windowPoint: winPt) }
        document.onMouseUp = { [weak self] in self?.handleMouseUp($0) }
        document.onContextMenu = { [weak self] y in
            guard let self, let at = index.row(atY: y) else { return nil }
            let row = index.sections[at.sectionIndex].rows[at.localIndex]
            guard case .file(let head) = row.of else { return nil }
            return menu(for: head, key: row.key)
        }
        document.accessibilityChildrenProvider = { [weak self] in self?.buildAccessibilityChildren() ?? [] }

        NotificationCenter.default.addObserver(
            self, selector: #selector(clipBoundsChanged), name: NSView.boundsDidChangeNotification, object: contentView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    public override class var isCompatibleWithResponsiveScrolling: Bool { true }
    public override var acceptsFirstResponder: Bool { true }

    deinit {
        edgeScrollTask?.cancel()
        freshTask?.cancel()
    }

    /// Draws `review` with its code at `size`.
    func show(_ review: any ReviewPageSurface, size: CGFloat) {
        let switched = self.review !== review
        if switched {
            self.review = review
            resetForNewReview()
            observationGeneration &+= 1
            observe(generation: observationGeneration)
        }
        if self.size != size {
            self.size = size
            repaint()
        }
        syncFromReview(force: switched)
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
        going = nil
        change = nil
        opening = nil
        fresh = []
        hovered = nil
        endDrag()
        lineCache.clear()
        cachedAXElements.removeAll()
        index = ReviewSectionIndex(defaultWriterHeight: 112, bottomPadding: 12)
        sticky.isHidden = true
        for host in activeHostedCells.values { host.removeFromSuperview() }
        activeHostedCells.removeAll()
        activeHostedKinds.removeAll()
        writerHost?.removeFromSuperview()
        writerHost = nil
        writerAnchorKey = nil
        nothingSinceHost?.removeFromSuperview()
        nothingSinceHost = nil
        scrollTo(y: 0)
    }

    // MARK: - Laying out

    /// How wide the page was when it was laid out.
    private var paintedWidth: CGFloat = 0
    private var dark: Bool { effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua }

    private func rowHeight(_ row: ReviewRow, _ measured: CGFloat?, _ dropping: Int) -> CGFloat {
        painter?.height(of: row, measured: measured, dropping: dropping, unmeasured: Self.unmeasuredComment) ?? 0
    }

    private func makePainter() {
        paintedWidth = max(contentView.bounds.width, 1)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            painter = .mac(width: paintedWidth, size: size, digits: digits, dark: dark, lines: lineCache)
        }
    }

    /// Lays the page out again at another width or size, with the line at
    /// the top staying there.
    private func repaint() {
        guard painter != nil else { return }
        let held = index.captureAnchor(atViewportMinY: contentView.bounds.minY)
        makePainter()
        index.rebuildAll(heightForRow: rowHeight)
        updateDocumentFrame()
        if let held, let y = index.resolveAnchor(held) { scrollTo(y: y, programmatic: true) }
        syncOverlayAndHostedViews()
        invalidateCanvas()
        sticky.needsDisplay = true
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
        if width > 0, painter == nil || abs(width - paintedWidth) >= 0.5 {
            if painter == nil {
                makePainter()
                index.rebuildAll(heightForRow: rowHeight)
                updateDocumentFrame()
                syncOverlayAndHostedViews()
                invalidateCanvas()
                arrive()
            } else {
                repaint()
            }
        } else {
            syncCanvasFrame()
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        guard painter != nil else { return }
        makePainter()
        invalidateCanvas()
        sticky.needsDisplay = true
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
        let headerMetaChanged = force || empty != lastEmpty || rounds != lastRounds

        guard pageChanged || selectionChanged || writerChanged || headerMetaChanged else { return }
        if snapshotOrViewChanged { lineCache.clear() }

        lastPageRevision = pageRev
        lastSnapshot = snapshot
        lastSelected = selected
        lastWriting = writing
        lastEmpty = empty
        lastView = viewMode
        lastRounds = rounds

        if pageChanged || writerChanged || headerMetaChanged {
            let top = contentView.bounds.minY
            // What is at the top keeps its place as files above it are read,
            // and under lines being opened the code they were opened from.
            let held = opening.flatMap { index.captureAnchor(ofKey: $0.hold, atViewportMinY: top) }
                ?? index.captureAnchor(atViewportMinY: top)

            index.sync(
                sections: review.sections.map {
                    ReviewSectionInput(path: $0.path, revision: $0.revision, rowOffset: $0.rowOffset, rows: $0.rows)
                },
                showAbove: empty == .nothingSince, writerAfterGlobal: writing ? selected?.upperBound : nil,
                forceRebuildAll: force || pageRev == 0, heightForRow: rowHeight)
            let digits = max(4, index.numberDigits)
            if digits != self.digits {
                self.digits = digits
                if painter != nil {
                    makePainter()
                    index.rebuildAll(heightForRow: rowHeight)
                }
            }
            updateDocumentFrame()
            if let held, let y = index.resolveAnchor(held) { scrollTo(y: y, programmatic: true) }
            light()
            arrive()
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
        document.canvas.layer?.setNeedsDisplay(clipped.offsetBy(dx: -canvasFrame.minX, dy: -canvasFrame.minY))
    }

    private func invalidate(row: Int) {
        if let rect = index.frame(ofGlobalRow: row, width: document.bounds.width) { invalidateCanvas(inDocRect: rect) }
    }

    private func invalidateSelectionDiff(old: ClosedRange<Int>?, new: ClosedRange<Int>?) {
        let width = document.bounds.width
        for range in [old, new].compactMap({ $0 }) {
            guard let top = index.frame(ofGlobalRow: range.lowerBound, width: width),
                let bottom = index.frame(ofGlobalRow: range.upperBound, width: width)
            else { continue }
            invalidateCanvas(inDocRect: top.union(bottom))
        }
    }

    private func updateDocumentFrame() {
        let width = max(contentView.bounds.width, 1)
        let height = max(index.totalHeight, contentView.bounds.height)
        let target = CGRect(x: 0, y: 0, width: width, height: height)
        if document.frame != target { document.frame = target }
        syncCanvasFrame()
    }

    @objc private func clipBoundsChanged() {
        if !programmaticScroll {
            following?.moved()
            change = nil
            going = nil
        }
        syncCanvasFrame()
        syncOverlayAndHostedViews()
    }

    // MARK: - Drawing

    private func drawCanvas(in context: CGContext, dirtyRect: NSRect) {
        guard let painter else { return }
        context.setFillColor(painter.ink.ground)
        context.fill(dirtyRect)
        guard let review else { return }
        let width = document.bounds.width
        let selected = review.selected
        let freshness = freshness
        index.forEachVisibleItem(in: dirtyRect.minY, maxY: dirtyRect.maxY, width: width) { kind, frame in
            guard case .row(let sectionIndex, let local, let global, let row) = kind else { return }
            let section = index.sections[sectionIndex]
            let picked = selected?.contains(global) ?? false
            switch row.of {
            case .line(let line):
                painter.draw(
                    line, key: row.key, revision: section.revision, dropping: section.dropping(local), in: frame,
                    picked: picked, hovered: hovered == .line(global),
                    fresh: fresh.contains(row.key) ? freshness : 0, context)
            case .break(let gap):
                painter.draw(
                    gap, face: face(gap, painter), in: frame,
                    hovered: hovered.flatMap { if case .gap(global, let part) = $0 { part } else { nil } }, context)
            case .file(let head):
                painter.draw(
                    face(head, scope: [], painter), in: frame, picked: picked,
                    hovered: hovered.flatMap { if case .head(global, let part) = $0 { part } else { nil } }, context)
            case .noLines(_, let why):
                painter.note(ChatWords.reviewNoLines(why), in: frame, inset: 14, context)
            case .loading:
                painter.note(FilesWords.loading, in: frame, inset: 14, context)
            case .comment:
                break
            }
        }
    }

    private func face(_ head: ReviewFileHead, scope: [String], _ painter: ReviewPainter) -> ReviewHeadFace {
        ReviewHeadFace(
            head, scope: scope, since: marksSince, width: document.bounds.width,
            height: painter.headHeight, faces: painter.faces, compact: false)
    }

    private var marksSince: Bool {
        guard let header = review?.page.header else { return false }
        return header.view == .all && header.rounds > 0
    }

    private func face(_ gap: ReviewBreak, _ painter: ReviewPainter) -> ReviewBreakFace {
        ReviewBreakFace(
            gap, width: document.bounds.width, height: painter.breakHeight, faces: painter.faces,
            metrics: painter.metrics, compact: false)
    }

    // MARK: - Lines just opened

    private var freshness: CGFloat {
        guard !fresh.isEmpty else { return 0 }
        return max(0, 1 - CGFloat(freshSince.duration(to: .now) / Self.freshFor))
    }

    /// Lights the lines an ask opened, once they are on the page.
    private func light() {
        guard let opening, let section = index.sections.first(where: { $0.path == opening.path }) else { return }
        let now = Self.lines(of: section)
        let new = now.subtracting(opening.before)
        guard !new.isEmpty else { return }
        self.opening = nil
        flash(new)
    }

    private static func lines(of section: ReviewSectionIndex.Section) -> Set<String> {
        Set(section.rows.compactMap { if case .line = $0.of { $0.key } else { nil } })
    }

    private func flash(_ keys: Set<String>) {
        fresh = keys
        freshSince = .now
        freshTask?.cancel()
        freshTask = Task { @MainActor [weak self] in
            while !Task.isCancelled, let self, self.freshness > 0 {
                self.invalidateCanvas()
                try? await Task.sleep(for: .milliseconds(33))
            }
            guard !Task.isCancelled else { return }
            self?.fresh = []
            self?.invalidateCanvas()
        }
    }

    // MARK: - The head, and the rows that are views

    /// The definitions around the line at the top, and the ones the pinned
    /// head names, which keep up at a pace that can be read.
    private var around: [String] = []
    private var named: (path: String, scope: [String]) = ("", [])
    private let paced = Paced()

    private func syncStickyHeader() {
        guard let review, let painter else { return }
        let visible = contentView.bounds
        if let head = index.stickyHeader(forViewportMinY: visible.minY) {
            let read = index.lineRead(atY: visible.minY + painter.headHeight)
            let scope = read.flatMap { $0.file.path == head.file.path ? Self.scope(of: $0.line, in: $0.file) : nil } ?? []
            following?.scope = scope
            around = scope
            if named.path != head.file.path {
                named = (head.file.path, scope)
            } else if named.scope != scope {
                paced.run { [weak self] in
                    guard let self else { return }
                    named.scope = around
                    syncStickyHeader()
                }
            }
            sticky.show(
                .init(
                    file: head.file, scope: named.scope, key: head.row.key,
                    picked: review.selected?.contains(head.globalIndex) ?? false, since: marksSince,
                    width: document.bounds.width, words: painter.faces.words)
            ) { face(head.file, scope: named.scope, painter) }
            let target = CGRect(x: 0, y: head.y, width: max(visible.width, 1), height: painter.headHeight)
            if sticky.frame != target { sticky.frame = target }
            sticky.isHidden = false
        } else {
            following?.scope = []
            sticky.isHidden = true
        }
    }

    /// The definitions around a line of a file.
    static func scope(of line: ReviewCodeLine, in file: ReviewFileHead) -> [String] {
        guard let at = line.scope.map(Int.init), file.scopes.indices.contains(at) else { return [] }
        return file.scopes[at].labels
    }

    private func syncOverlayAndHostedViews() {
        guard let review, painter != nil else { return }
        let visibleRect = contentView.bounds
        let width = max(visibleRect.width, 1)
        let minY = max(0, visibleRect.minY - Self.hostedOverscan)
        let maxY = visibleRect.maxY + Self.hostedOverscan

        syncStickyHeader()
        if let following {
            let top = index.topFileKey(forViewportMinY: visibleRect.minY)
            if following.top != top { following.top = top }
        }

        var seenHosted: Set<String> = []
        var sawWriter = false
        var sawNothingSince = false
        func place(_ host: NSView, _ frame: CGRect) {
            if host.frame != frame { host.frame = frame }
            if host.isHidden { host.isHidden = false }
        }
        index.forEachVisibleItem(in: minY, maxY: maxY, width: width) { kind, frame in
            switch kind {
            case .above:
                sawNothingSince = true
                place(ensureNothingSinceHost(review: review), frame)
            case .writer(let after):
                sawWriter = true
                place(ensureWriterHost(review: review, afterGlobal: after), frame)
            case .row(_, _, _, let row):
                guard case .comment(let comment) = row.of else { return }
                seenHosted.insert(row.key)
                place(host(comment, key: row.key, review: review), frame)
            }
        }
        for key in Array(activeHostedCells.keys) where !seenHosted.contains(key) {
            activeHostedCells.removeValue(forKey: key)?.removeFromSuperview()
            activeHostedKinds.removeValue(forKey: key)
        }
        if !sawWriter { writerHost?.isHidden = true }
        if !sawNothingSince { nothingSinceHost?.isHidden = true }

        let wanted = index.prioritizedPaths(
            overlapping: visibleRect.minY, maxY: visibleRect.maxY, toFetch: review.page.toFetch)
        if !wanted.isEmpty { review.prioritize(wanted) }
    }

    private func host(_ root: AnyView) -> NSHostingView<AnyView> {
        let host = NSHostingView(rootView: root)
        host.translatesAutoresizingMaskIntoConstraints = true
        document.hostedContainer.addSubview(host)
        return host
    }

    private func host(_ comment: ReviewCommentRow, key: String, review: any ReviewPageSurface) -> NSView {
        let kind = comment.hashValue
        if let there = activeHostedCells[key], activeHostedKinds[key] == kind { return there }
        let root = AnyView(
            MeasuredRowWrapper(onHeight: { [weak self] in self?.commentMeasured($0, key: key) }) { [weak review] in
                CommentCard(
                    comment: comment, edits: review?.reading.edits,
                    toggle: { review?.toggleComment(comment.id) },
                    reword: { review?.reword(comment.id, as: $0) },
                    delete: { review?.delete(comment.id) })
            })
        activeHostedKinds[key] = kind
        if let there = activeHostedCells[key] {
            there.rootView = root
            return there
        }
        let made = host(root)
        activeHostedCells[key] = made
        return made
    }

    private func ensureWriterHost(review: any ReviewPageSurface, afterGlobal: Int) -> NSHostingView<AnyView> {
        let anchorKey =
            "\(afterGlobal)/\(review.anchor?.path ?? "")/\(review.anchor?.start ?? 0)-\(review.anchor?.end ?? 0)"
        guard writerHost == nil || writerAnchorKey != anchorKey else { return writerHost! }
        writerAnchorKey = anchorKey
        let root = AnyView(
            MeasuredRowWrapper(onHeight: { [weak self] height in
                guard let self else { return }
                relaid(index.setWriterHeight(height, heightForRow: rowHeight))
            }) { ReviewWriterContainer(review: review) })
        if let writerHost {
            writerHost.rootView = root
            return writerHost
        }
        let made = host(root)
        writerHost = made
        return made
    }

    private func ensureNothingSinceHost(review: any ReviewPageSurface) -> NSHostingView<AnyView> {
        if let nothingSinceHost { return nothingSinceHost }
        let made = host(
            AnyView(
                MeasuredRowWrapper(onHeight: { [weak self] height in
                    guard let self else { return }
                    relaid(index.setAboveHeight(height, minimum: 24))
                }) { [weak review] in NothingSince { review?.show(.all) } }))
        nothingSinceHost = made
        return made
    }

    private func commentMeasured(_ height: CGFloat, key: String) {
        guard let at = index.location(ofKey: key) else { return }
        let top = contentView.bounds.minY
        let update = index.setMeasuredHeight(
            height, forKey: key, inSection: at.sectionIndex, minimum: 20, heightForRow: rowHeight)
        guard update.changed else { return }
        updateDocumentFrame()
        if update.oldRowTop < top, abs(update.deltaHeight) >= 0.5 {
            scrollTo(y: top + update.deltaHeight, programmatic: true)
        }
        relaid(true)
    }

    private func relaid(_ changed: Bool) {
        guard changed else { return }
        updateDocumentFrame()
        syncOverlayAndHostedViews()
        invalidateCanvas()
    }

    // MARK: - Going somewhere

    /// Brings the row `key` names to the top, under its file's head: a
    /// file's head itself, a definition's first changed line, or a line
    /// found. A folded file opens first.
    func go(to key: String) {
        going = key
        unfolding = false
        arrive()
    }

    private func section(of key: String) -> ReviewSectionIndex.Section? {
        let rest = key.dropFirst(2)
        return index.sections.filter { rest == $0.path || rest.hasPrefix($0.path + "/") }.max { $0.path.count < $1.path.count }
    }

    /// Goes to the row asked for, once the page is laid out and has it.
    private func arrive() {
        guard let key = going, let painter, let section = section(of: key) else { return }
        following?.hold("f/\(section.path)")
        let folded = section.fileHead?.folded == true
        if folded, !unfolding {
            unfolding = true
            review?.fold(section.path, false)
        }
        guard !folded, !section.isLoading, let top = index.rowTop(forKey: key) else {
            // Its file, until the row is there and the page long enough to
            // bring it to the top.
            return scrollTo(y: section.top, programmatic: true)
        }
        going = nil
        let isHead = key.hasPrefix("f/")
        scrollTo(y: isHead ? top : top - painter.headHeight - Self.lead, programmatic: true)
        if !isHead { flash([key]) }
    }

    /// Goes to the next run of changed lines down the page, or the one
    /// before.
    func step(change forward: Bool) {
        guard let painter else { return }
        let under = painter.headHeight + Self.lead
        let from = change.flatMap { index.rowTop(forKey: $0) } ?? contentView.bounds.minY + under
        guard let next = index.change(after: from, forward: forward) else { return }
        scrollTo(y: next.top - under, programmatic: true)
        change = next.key
        flash(run(from: next.key))
    }

    private func run(from key: String) -> Set<String> {
        guard let at = index.location(ofKey: key) else { return [] }
        let rows = index.sections[at.sectionIndex].rows[at.localIndex...]
        return Set(rows.prefix { if case .line(let line) = $0.of { line.kind != .context } else { false } }.map(\.key))
    }

    /// Goes to the next file down the page, or the one before: the one being
    /// read, when it is scrolled into.
    func step(file forward: Bool) {
        let top = contentView.bounds.minY
        let next = forward
            ? index.sections.first { $0.top > top + 1 } : index.sections.last { $0.top < top - 1 }
        guard let next else { return }
        following?.hold("f/\(next.path)")
        scrollTo(y: next.top, programmatic: true)
    }

    // MARK: - A file's head

    private func fold(_ file: ReviewFileHead) {
        guard let review else { return }
        if !file.folded, let top = index.sectionTop(forPath: file.path), contentView.bounds.minY > top {
            scrollTo(y: top, programmatic: true)
        }
        review.fold(file.path, !file.folded)
    }

    private func use(_ part: ReviewHeadFace.Part, _ file: ReviewFileHead) {
        guard let review, let painter else { return }
        switch part {
        case .onlyChanges:
            review.onlyChanges(file.path)
        case .wholeFile:
            // The same line, at the same height: the file opens where the
            // reader was.
            review.reading.wholeFile(
                file.path, index.lineLeft(atY: contentView.bounds.minY + painter.headHeight, in: file.path))
        case .read:
            if let next = review.mark(file.path, read: !file.read) {
                go(to: "f/\(next)")
            } else if !file.read, let top = index.sectionTop(forPath: file.path), contentView.bounds.minY > top {
                scrollTo(y: top, programmatic: true)
            }
        }
    }

    private func comment(onFile key: String) {
        guard let review, let at = index.location(ofKey: key) else { return }
        review.select(at.globalIndex)
        keyboardHeadKey = key
        review.writing = true
    }

    private func menu(for file: ReviewFileHead, key: String) -> NSMenu {
        let menu = NSMenu()
        menu.addItem(ActionItem("Comment on the File") { [weak self] in self?.comment(onFile: key) })
        menu.addItem(ActionItem(file.folded ? "Show Changes" : "Fold") { [weak self] in self?.fold(file) })
        if file.status != .deleted {
            menu.addItem(ActionItem(ChatWords.reviewWholeFile) { [weak self] in self?.use(.wholeFile, file) })
        }
        menu.addItem(.separator())
        menu.addItem(ActionItem("Copy Path") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(file.path, forType: .string)
        })
        return menu
    }

    private func open(_ lines: ReviewLines, of path: String) {
        guard let section = index.sections.first(where: { $0.path == path }) else { return }
        opening = (path, lines.hold, Self.lines(of: section))
        review?.open(lines, of: path)
    }

    // MARK: - The pointer

    private func spot(_ point: NSPoint) -> Spot? {
        guard let painter, let at = index.row(atY: point.y) else { return nil }
        let section = index.sections[at.sectionIndex]
        let local = CGPoint(x: point.x, y: point.y - section.top - section.localTops[at.localIndex])
        switch section.rows[at.localIndex].of {
        case .line: return .line(at.globalIndex)
        case .file(let head):
            return face(head, scope: [], painter).part(at: local).map { .head(at.globalIndex, $0) }
        case .break(let gap): return face(gap, painter).item(at: local).map { .gap(at.globalIndex, $0.part) }
        case .comment, .loading, .noLines: return nil
        }
    }

    private func hover(_ point: NSPoint) {
        let next = spot(point)
        guard next != hovered else { return }
        setHovered(next)
        guard let next, let painter, let at = index.location(ofGlobalRow: next.row) else {
            document.toolTip = nil
            return
        }
        document.toolTip = switch (next, index.sections[at.sectionIndex].rows[at.localIndex].of) {
        case (.head(_, let part), .file(let head)): face(head, scope: [], painter).help(part)
        case (.gap(_, let part), .break(let gap)): face(gap, painter).items.first { $0.part == part }?.help
        default: nil
        }
    }

    private func setHovered(_ next: Spot?) {
        let old = hovered
        guard old != next else { return }
        hovered = next
        if let old { invalidate(row: old.row) }
        if let next, next.row != old?.row { invalidate(row: next.row) }
    }

    private func handleMouseDown(_ point: NSPoint, modifiers: NSEvent.ModifierFlags) {
        pressedFilePath = nil
        pressed = spot(point)
        guard let review, let at = index.row(atY: point.y) else { return }
        let row = index.sections[at.sectionIndex].rows[at.localIndex]
        switch row.of {
        case .file(let head):
            pressedFilePath = head.path
        case .line:
            window?.makeFirstResponder(self)
            dragSectionIndex = at.sectionIndex
            dragReachedGlobal = at.globalIndex
            if modifiers.contains(.shift), review.selected != nil {
                review.extend(to: at.globalIndex)
            } else {
                review.select(at.globalIndex)
            }
            keyboardHeadKey = row.key
        default:
            break
        }
    }

    private func handleMouseUp(_ point: NSPoint) {
        let pressed = pressed, path = pressedFilePath
        self.pressed = nil
        pressedFilePath = nil
        if dragSectionIndex != nil {
            endDrag()
            review?.writing = true
            return
        }
        guard let at = index.row(atY: point.y), let painter, spot(point) == pressed else { return }
        switch index.sections[at.sectionIndex].rows[at.localIndex].of {
        case .file(let head) where head.path == path:
            if case .head(_, let part)? = pressed { use(part, head) } else { fold(head) }
        case .break(let gap):
            guard case .gap(_, let part)? = pressed else { return }
            if let item = face(gap, painter).items.first(where: { $0.part == part }) { open(item.lines, of: gap.path) }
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
        if edgeScrollTask == nil, edgeSpeed(for: pointerInViewport) != 0 { startEdgeScroll() }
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
        guard let review, let at = index.codeLine(atY: y, withinSection: secIdx), at.globalIndex != dragReachedGlobal
        else { return }
        dragReachedGlobal = at.globalIndex
        review.extend(to: at.globalIndex)
        keyboardHeadKey = index.sections[at.sectionIndex].rows[at.localIndex].key
    }

    private func edgeSpeed(for pointer: CGFloat) -> CGFloat {
        guard dragSectionIndex != nil else { return 0 }
        let height = contentView.bounds.height
        let into: CGFloat
        if pointer < Self.edge {
            into = -(Self.edge - pointer)
        } else if pointer > height - Self.edge {
            into = pointer - (height - Self.edge)
        } else {
            return 0
        }
        let speed = Self.slowest + (Self.fastest - Self.slowest) * min(1, abs(into) / Self.edge)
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
                let seconds = (now - last) / .seconds(1)
                last = now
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

    // MARK: - The keys

    override func keyDown(with event: NSEvent) {
        guard let review else {
            super.keyDown(with: event)
            return
        }
        let shift = event.modifierFlags.contains(.shift)
        switch event.keyCode {
        case 125, 126:
            let down = event.keyCode == 125
            if !event.modifierFlags.contains(.option) {
                moveSelection(by: down ? 1 : -1, extending: shift)
            } else if shift {
                step(file: down)
            } else {
                step(change: down)
            }
        case 36 where review.anchor != nil, 76 where review.anchor != nil: review.writing = true
        case 53 where review.selected != nil: review.clearSelection()
        default: super.keyDown(with: event)
        }
    }

    private func moveSelection(by step: Int, extending: Bool) {
        guard let review, let last = index.sections.last else { return }
        let total = last.rowOffset + last.rows.count
        let from = keyboardHeadKey.flatMap { index.location(ofKey: $0)?.globalIndex }
            ?? review.selected.map { step > 0 ? $0.upperBound : $0.lowerBound }
            ?? index.row(atY: contentView.bounds.minY + (painter?.headHeight ?? 0)).map { $0.globalIndex - step }
        var at = from.map { $0 + step } ?? (step > 0 ? 0 : total - 1)
        while at >= 0 && at < total {
            if let loc = index.location(ofGlobalRow: at) {
                let row = index.sections[loc.sectionIndex].rows[loc.localIndex]
                switch row.of {
                case .line, .file:
                    keyboardHeadKey = row.key
                    if extending, review.selected != nil {
                        review.extend(to: at)
                    } else {
                        review.writing = false
                        review.select(at)
                    }
                    scrollRowIntoView(at)
                    return
                default: break
                }
            }
            at += step
        }
    }

    private func scrollRowIntoView(_ globalIndex: Int) {
        guard let frame = index.frame(ofGlobalRow: globalIndex, width: 1) else { return }
        scrollIntoView(frame, under: 0)
    }

    private func scrollWriterIntoView() {
        guard let frame = index.writerFrame(width: 1) else { return }
        scrollIntoView(frame, under: 8)
    }

    private func scrollIntoView(_ frame: CGRect, under: CGFloat) {
        let visible = contentView.bounds, head = painter?.headHeight ?? 0
        if frame.maxY > visible.maxY {
            scrollTo(y: max(0, frame.maxY - visible.height + under))
        } else if frame.minY < visible.minY + head {
            scrollTo(y: max(0, frame.minY - head))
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

    // MARK: - VoiceOver

    private func buildAccessibilityChildren() -> [Any] {
        guard let review, let painter else { return [] }
        let visible = contentView.bounds
        let width = max(document.bounds.width, 1)
        var out: [Any] = []
        var seenKeys: Set<String> = []
        func element(
            _ key: String, _ role: NSAccessibility.Role, _ label: String, _ value: [String?] = [], _ frame: CGRect,
            _ actions: [NSAccessibilityCustomAction] = [], press: (@MainActor () -> Void)? = nil
        ) {
            seenKeys.insert(key)
            let made = cachedElement(forKey: key)
            made.configure(
                role: role, label: label, value: value.compactMap { $0 }.joined(separator: " "), frameInParent: frame,
                parent: document, actions: actions, onPress: press)
            out.append(made)
        }
        if !sticky.isHidden { out.append(sticky) }
        index.forEachVisibleItem(in: visible.minY, maxY: visible.maxY, width: width) { item, frame in
            switch item {
            case .above:
                if let host = nothingSinceHost, !host.isHidden { out.append(host) }
            case .writer:
                if let host = writerHost, !host.isHidden { out.append(host) }
            case .row(_, _, let global, let row):
                let picked = review.selected?.contains(global) ?? false ? "selected" : nil
                switch row.of {
                case .comment:
                    if let host = activeHostedCells[row.key] { out.append(host) }
                case .file(let head):
                    element(
                        row.key, .button, head.path,
                        [head.folded ? "folded" : "open", head.read ? "read" : nil, picked], frame,
                        face(head, scope: [], painter).actions { [weak self] in self?.use($0, head) },
                        press: { [weak self] in self?.fold(head) })
                case .line(let line):
                    let number = (line.newLine ?? line.oldLine).map { ChatWords.reviewLines(start: $0, end: $0) }
                    let kind: String? = switch line.kind {
                    case .added: "added"
                    case .removed: "removed"
                    case .context: nil
                    }
                    let prefix = [number, kind].compactMap { $0 }.joined(separator: ", ")
                    element(
                        row.key, .staticText, prefix.isEmpty ? line.text : "\(prefix): \(line.text)",
                        [line.commented ? "commented" : nil, picked], frame,
                        press: { [weak self] in
                            guard let self, let at = index.location(ofKey: row.key) else { return }
                            self.review?.select(at.globalIndex)
                        })
                case .break(let gap):
                    let items = face(gap, painter).items
                    if items.isEmpty || !gap.scope.isEmpty {
                        element(
                            row.key, .staticText,
                            (gap.scope + [ChatWords.lines(gap.hidden)]).joined(separator: ", "), [], frame)
                    }
                    for item in items {
                        element(
                            "\(row.key)/\(item.part)", .button, item.help, [],
                            item.rect.offsetBy(dx: frame.minX, dy: frame.minY),
                            press: { [weak self] in self?.open(item.lines, of: gap.path) })
                    }
                case .loading:
                    element(row.key, .staticText, FilesWords.loading, [], frame)
                case .noLines(_, let why):
                    element(row.key, .staticText, ChatWords.reviewNoLines(why), [], frame)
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
        actions: [NSAccessibilityCustomAction],
        onPress: (() -> Void)?
    ) {
        self.onPress = onPress
        setAccessibilityParent(parent)
        setAccessibilityRole(role)
        setAccessibilityLabel(label)
        setAccessibilityValue(value)
        setAccessibilityFrameInParentSpace(frameInParent)
        setAccessibilityCustomActions(actions)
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

// MARK: - Hosted rows

/// The review's kept rows, shown in `ReviewPagePane`.
struct ReviewRows: View {
    let review: any ReviewPageSurface
    @AppStorage(CodeSize.key) private var size = CodeSize.usual

    var body: some View {
        KeptView(view: review.reading.feed) { $0.show(review, size: CGFloat(CodeSize.clamped(size))) }
    }
}

/// Where a comment on what is picked is written, or why none can be.
private struct ReviewWriterContainer: View {
    let review: any ReviewPageSurface

    var body: some View {
        if let anchor = review.anchor {
            CommentWriter(
                on: ChatWords.reviewCommentOn(start: anchor.start, end: anchor.end),
                words: Binding(get: { review.words }, set: { review.words = $0 }),
                save: { review.comment(review.words) },
                cancel: {
                    review.writing = false
                    review.clearSelection()
                })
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
/// the layout.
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
