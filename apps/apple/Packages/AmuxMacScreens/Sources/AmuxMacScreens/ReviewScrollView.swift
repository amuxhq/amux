import AmuxAppCore
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
import AppKit
import CoreText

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

    nonisolated override var isFlipped: Bool { true }
    nonisolated override var isOpaque: Bool { true }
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
        [(Part.read, tick), (.wholeFile, whole), (.comment, comment), (.onlyChanges, only)].filter { $0.1 != nil }.map { part, _ in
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

    nonisolated override var isFlipped: Bool { true }
    nonisolated override var isOpaque: Bool { true }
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
/// owns the viewport-sized `canvas`, native AppKit embedded row views,
/// sticky header container, and pointer/context-menu hit testing in document
/// coordinates.
@MainActor
private final class ReviewDocumentView: NSView {
    let canvas = ReviewCanvasView(frame: .zero)
    let embeddedContainer = FlippedContainerView()
    let stickyContainer = FlippedContainerView()

    var onMouseMoved: ((NSPoint) -> Void)?
    var onMouseExited: (() -> Void)?
    var onMouseDown: ((NSPoint, NSEvent.ModifierFlags) -> Void)?
    var onMouseDragged: ((CGFloat, NSPoint) -> Void)?
    var onMouseUp: ((NSPoint) -> Void)?
    var onContextMenu: ((CGFloat) -> NSMenu?)?
    var accessibilityChildrenProvider: (() -> [Any])?

    private var tracking: NSTrackingArea?

    nonisolated override var isFlipped: Bool { true }
    nonisolated override var isOpaque: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func accessibilityChildren() -> [Any]? {
        accessibilityChildrenProvider?() ?? super.accessibilityChildren()
    }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        addSubview(canvas)
        addSubview(embeddedContainer)
        addSubview(stickyContainer)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func layout() {
        super.layout()
        if embeddedContainer.frame != bounds { embeddedContainer.frame = bounds }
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
    nonisolated override var isFlipped: Bool { true }

    /// Pass hits outside child subviews through to underlying containers and the
    /// document canvas so `stickyContainer` never intercepts clicks meant for
    /// comments, gaps, or the comment editor.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }
}

// MARK: - Virtualized Review Scroll View

/// What the review's list draws, as the core gives it: its rows, and the
/// page around them.
struct ReviewFeedInput {
    let chat: ChatId
    let rows: [ReviewRow]
    let page: ReviewPageView
    let size: CGFloat
    let desk: DeskDoing
    let keys: FocusFollower<KeysTarget>?
}

/// Pure-AppKit virtualized `NSScrollView` for the Mac Review pane.
///
/// Draws code, breaks, files' heads and notices directly on a single
/// CoreText canvas clipped to the dirty rect; keeps one pinned head; embeds
/// native AppKit views (`ReviewCommentCardView`, `ReviewCommentEditorView`,
/// `ReviewNothingSinceView`) directly inside `embeddedContainer`. Where the reader is, and which files are on screen, go
/// to the core each time the list comes to rest; where it goes, the core
/// says.
@MainActor
final class ReviewFeedView: NSScrollView {
    private static let embeddedOverscan: CGFloat = 120
    private static let unmeasuredComment: CGFloat = 68
    /// How deep the band at each edge is where a pick runs the page on.
    private static let edge: CGFloat = 36
    /// How fast it runs with the pointer at or past the edge, in points a
    /// second, and as the pointer enters the band.
    private static let fastest: CGFloat = 1200
    private static let slowest: CGFloat = 120
    /// How long lines just opened stay lit.
    private static let freshFor = Duration.milliseconds(1100)
    /// How long the list stands still before it counts as at rest.
    private static let rest = Duration.milliseconds(150)

    private var input: ReviewFeedInput? { didSet { mountKeys() } }
    private weak var mountedKeys: FocusFollower<KeysTarget>?
    private var mountedTarget: KeysTarget?
    /// The file at the top of the page, which the list of files lights.
    var following: FollowedFile?
    private let document = ReviewDocumentView(frame: .zero)
    private let lineCache = ReviewLineCache()
    private(set) var index = ReviewSectionIndex(defaultWriterHeight: 112, bottomPadding: 12)
    private var painter: ReviewPainter?
    private var size: CGFloat = CodeSize.usual
    private var digits = 4
    private var cachedAXElements: [String: ReviewRowAccessibilityElement] = [:]

    private var activeCommentViews: [String: ReviewCommentCardView] = [:]
    private var activeCommentKinds: [String: Int] = [:]

    private lazy var sticky: ReviewStickyHeaderView = {
        let view = ReviewStickyHeaderView(frame: .zero)
        view.isHidden = true
        view.painter = { [weak self] in self?.painter }
        view.fold = { [weak self] in self?.fold($0) }
        view.use = { [weak self] in self?.use($0, $1) }
        view.contextMenu = { [weak self] in self?.menu(for: $0, key: $1) }
        return view
    }()
    private var writerView: ReviewCommentEditorView?
    private var nothingSinceView: ReviewNothingSinceView?

    // What the pointer and the keys are on.
    private enum Spot: Equatable {
        /// `true` on its plus.
        case line(Int, Bool)
        case head(Int, ReviewHeadFace.Part)
        case gap(Int, ReviewBreakFace.Part)

        var row: Int {
            switch self {
            case .line(let row, _), .head(let row, _), .gap(let row, _): row
            }
        }
    }
    private var hovered: Spot?
    private var pressed: Spot?
    private var keyboardHeadKey: String?
    private var pressedFilePath: String?
    /// A press on a line: where it began, and whether it has dragged yet.
    private var pressedLine: (key: String, shift: Bool)?
    private var dragged = false
    private var dragSectionIndex: Int?
    private var dragReachedGlobal: Int?
    private var dragPointerY: CGFloat?
    private var edgeScrollTask: Task<Void, Never>?

    /// The core's last jump, once gone to, and the one waiting for its row.
    private var goneTo: UInt64 = 0
    private var waitingJump: ReviewJump?
    /// Where the reader was last said to be, so the same is not said again.
    private var said: (at: ReviewSpot?, files: [String], jump: UInt64)?
    private var resting: Task<Void, Never>?
    /// Lines being opened in a file: the row that keeps its place, and the
    /// lines shown before, so the new ones can be lit.
    private var opening: (path: String, hold: String, before: Set<String>)?
    private var fresh: Set<String> = []
    private var freshSince = ContinuousClock.now
    private var freshTask: Task<Void, Never>?

    // What the rows were made from last, file by file, with the number each
    // was given, so a file whose rows did not move is not measured again.
    private var known: [String: (rows: [ReviewRow], revision: UInt64)] = [:]
    private var revisions: UInt64 = 0
    private var laid: [(path: String, revision: UInt64)] = []
    /// Each row's place on the page, by its key.
    private var places: [String: Int] = [:]
    private var selected: ClosedRange<Int>?
    private var writerAfter: Int?
    private var lastSnapshot: String?
    private var lastView: ReviewView?
    private var lastEmpty: ReviewEmpty?
    private var lastRounds: UInt32 = 0
    private var lastComments: [ReviewCommentOffers] = []
    private var programmaticScroll = false

    public init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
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

    public nonisolated override class var isCompatibleWithResponsiveScrolling: Bool { true }
    public override var acceptsFirstResponder: Bool { true }

    public override func becomeFirstResponder() -> Bool {
        let took = super.becomeFirstResponder()
        if took, let input { input.keys?.took(.review(input.chat)) }
        return took
    }

    public override func resignFirstResponder() -> Bool {
        let left = super.resignFirstResponder()
        if left, let input { input.keys?.lost(.review(input.chat)) }
        return left
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        mountKeys()
    }

    /// Tells what hands out the keys that the lines can have them.
    private func mountKeys() {
        let target = window == nil ? nil : input.map { KeysTarget.review($0.chat) }
        guard target != mountedTarget || mountedKeys !== input?.keys else { return }
        if let mountedTarget { mountedKeys?.unmount(mountedTarget) }
        (mountedKeys, mountedTarget) = (input?.keys, target)
        guard let target else { return }
        mountedKeys?.mount(target) { [weak self] in
            guard let self, let window = self.window else { return false }
            return window.makeFirstResponder(self)
        }
    }

    isolated deinit {
        edgeScrollTask?.cancel()
        freshTask?.cancel()
        resting?.cancel()
        NotificationCenter.default.removeObserver(self)
    }

    private var page: ReviewPageView? { input?.page }

    private func send(_ act: ReviewAct) {
        guard let input else { return }
        input.desk.act(.review(input.chat, act))
    }

    /// Draws the review as the core has it now.
    func show(_ next: ReviewFeedInput) {
        input = next
        if size != next.size {
            size = next.size
            activeCommentKinds.removeAll()
            repaint()
        }
        if let writing = next.page.writing, let writerView {
            writerView.update(
                chat: next.chat, writing: writing, desk: next.desk, keys: next.keys, codeSize: size
            )
        }
        sync()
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
        syncOverlayAndEmbeddedViews()
        invalidateCanvas()
        sticky.needsDisplay = true
    }

    override func layout() {
        super.layout()
        let width = contentView.bounds.width
        if width > 0, painter == nil || abs(width - paintedWidth) >= 0.5 {
            if painter == nil {
                makePainter()
                index.rebuildAll(heightForRow: rowHeight)
                updateDocumentFrame()
                syncOverlayAndEmbeddedViews()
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

    // MARK: - Keeping level with the core

    /// The rows in files, each file numbered anew only when its rows moved.
    private func sections(_ rows: [ReviewRow]) -> [ReviewSectionInput] {
        var out: [ReviewSectionInput] = []
        var places: [String: Int] = [:]
        places.reserveCapacity(rows.count)
        var start = 0
        func close(_ end: Int) {
            guard end > start else { return }
            let slice = Array(rows[start..<end])
            let path: String = if case .file(let head) = slice[0].of { head.path } else { "" }
            let revision: UInt64
            if let was = known[path], was.rows == slice {
                revision = was.revision
            } else {
                revisions += 1
                revision = revisions
                known[path] = (slice, revision)
            }
            out.append(ReviewSectionInput(path: path, revision: revision, rowOffset: start, rows: slice))
        }
        for (at, row) in rows.enumerated() {
            places[row.key] = at
            if case .file = row.of, at > start {
                close(at)
                start = at
            }
        }
        close(rows.count)
        self.places = places
        let paths = Set(out.map(\.path))
        known = known.filter { paths.contains($0.key) }
        return out
    }

    private func sync() {
        guard let input else { return }
        let page = input.page
        let snapshot = page.header?.snapshot
        let view = page.header?.view
        if snapshot != lastSnapshot || view != lastView { lineCache.clear() }
        let sections = sections(input.rows)
        let laid = sections.map { ($0.path, $0.revision) }
        let picked = page.picked.flatMap { picked -> ClosedRange<Int>? in
            guard let first = places[picked.first], let last = places[picked.last] else { return nil }
            return min(first, last)...max(first, last)
        }
        let after = page.writing?.under.flatMap { places[$0] }
        let empty = page.empty
        let rounds = page.header?.rounds ?? 0

        let rowsChanged = !laid.elementsEqual(self.laid, by: { $0 == $1 }) || snapshot != lastSnapshot
            || view != lastView
        let writerChanged = after != writerAfter
        let metaChanged = empty != lastEmpty || rounds != lastRounds
        let pickChanged = picked != selected
        let wasWriting = writerAfter != nil
        let oldSelected = selected

        self.laid = laid
        lastSnapshot = snapshot
        lastView = view
        lastEmpty = empty
        lastRounds = rounds
        selected = picked
        writerAfter = after

        if rowsChanged || writerChanged || metaChanged {
            let top = contentView.bounds.minY
            // What is at the top keeps its place as files above it are read,
            // and under lines being opened the code they were opened from.
            let held = opening.flatMap { index.captureAnchor(ofKey: $0.hold, atViewportMinY: top) }
                ?? index.captureAnchor(atViewportMinY: top)
            index.sync(
                sections: sections, showAbove: empty == .nothingSince, writerAfterGlobal: after,
                heightForRow: rowHeight)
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
            syncOverlayAndEmbeddedViews()
            invalidateCanvas()
        } else if pickChanged {
            invalidateSelectionDiff(old: oldSelected, new: picked)
            syncStickyHeader()
        } else if page.writing != nil {
            syncOverlayAndEmbeddedViews()
        }
        // What a comment offers changes with no row moving: the one being
        // written can't be edited again, and one being deleted is busy.
        if page.comments != lastComments {
            lastComments = page.comments
            syncOverlayAndEmbeddedViews()
        }
        if let jump = page.jump, jump.n > goneTo { waitingJump = jump }
        arrive()
        if after != nil, !wasWriting { scrollWriterIntoView() }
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
        if !programmaticScroll { following?.moved() }
        syncCanvasFrame()
        syncOverlayAndEmbeddedViews()
        settle()
    }

    // MARK: - Where the reader is

    /// Once the list stands still, tells the core where the reader is.
    private func settle() {
        resting?.cancel()
        resting = Task { @MainActor [weak self] in
            try? await Task.sleep(for: Self.rest)
            guard let self, !Task.isCancelled else { return }
            resting = nil
            tellReading()
        }
    }

    private func tellReading() {
        guard let painter, input != nil else { return }
        let visible = contentView.bounds
        let files = index.sectionRange(overlapping: visible.minY, maxY: visible.maxY).map { range in
            index.sections[range].map(\.path).filter { !$0.isEmpty }
        } ?? []
        let at = spot(atTop: visible.minY, head: painter.headHeight)
        if let said, said.at == at, said.files == files, said.jump == goneTo { return }
        said = (at, files, goneTo)
        send(.reading(at: at, files: files, jump: goneTo))
    }

    /// The row the reader is at, and how far below the top it stands: a
    /// file's head at the very top, else the row under the head that stays,
    /// which hides what is above it.
    private func spot(atTop top: CGFloat, head: CGFloat) -> ReviewSpot? {
        func row(at y: CGFloat) -> (ReviewRow, CGFloat)? {
            guard let at = index.row(atY: y) else { return nil }
            let section = index.sections[at.sectionIndex]
            return (section.rows[at.localIndex], section.top + section.localTops[at.localIndex])
        }
        if let (row, rowTop) = row(at: top + 0.5), case .file = row.of {
            return ReviewSpot(row: row.key, below: Int32((rowTop - top).rounded()))
        }
        guard let (row, rowTop) = row(at: top + head) else { return nil }
        let under: CGFloat = if case .file = row.of { 0 } else { head }
        return ReviewSpot(row: row.key, below: Int32((rowTop - top - under).rounded()))
    }

    /// Goes where the core said, once the page has the row.
    private func arrive() {
        guard let jump = waitingJump, let painter, let at = index.location(ofKey: jump.row) else { return }
        let section = index.sections[at.sectionIndex]
        let row = section.rows[at.localIndex]
        let rowTop = section.top + section.localTops[at.localIndex]
        let isHead: Bool = if case .file = row.of { true } else { false }
        waitingJump = nil
        goneTo = jump.n
        following?.hold("f/\(section.path)")
        scrollTo(y: rowTop - CGFloat(jump.below) - (isHead ? 0 : painter.headHeight), programmatic: true)
        if !isHead { flash(run(from: row.key)) }
        settle()
    }

    /// The row and the changed lines straight after it, which a jump to a
    /// change lights together.
    private func run(from key: String) -> Set<String> {
        guard let at = index.location(ofKey: key) else { return [key] }
        let rows = index.sections[at.sectionIndex].rows[at.localIndex...]
        let changed = rows.prefix { if case .line(let line) = $0.of { line.kind != .context } else { false } }
        return changed.isEmpty ? [key] : Set(changed.map(\.key))
    }

    // MARK: - Drawing

    private func drawCanvas(in context: CGContext, dirtyRect: NSRect) {
        guard let painter else { return }
        context.setFillColor(painter.ink.ground)
        context.fill(dirtyRect)
        let width = document.bounds.width
        let selected = selected
        let freshness = freshness
        index.forEachVisibleItem(in: dirtyRect.minY, maxY: dirtyRect.maxY, width: width) { kind, frame in
            guard case .row(let sectionIndex, let local, let global, let row) = kind else { return }
            let section = index.sections[sectionIndex]
            let picked = selected?.contains(global) ?? false
            switch row.of {
            case .line(let line):
                painter.draw(
                    line, key: row.key, revision: section.revision, dropping: section.dropping(local), in: frame,
                    picked: picked, hovered: hovered.map { if case .line(global, _) = $0 { true } else { false } } ?? false,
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
        guard let header = page?.header else { return false }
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

    // MARK: - The head, and the rows that are native AppKit views

    /// The definitions around the line at the top, and the ones the pinned
    /// head names, which keep up at a pace that can be read.
    private var around: [String] = []
    private var named: (path: String, scope: [String]) = ("", [])
    private let paced = Paced()

    private func syncStickyHeader() {
        guard let painter else { return }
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
                    picked: selected?.contains(head.globalIndex) ?? false, since: marksSince,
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

    private func syncOverlayAndEmbeddedViews(measureHeights: Bool = true) {
        guard input != nil, painter != nil else { return }
        let visibleRect = contentView.bounds
        let width = max(visibleRect.width, 1)
        let minY = max(0, visibleRect.minY - Self.embeddedOverscan)
        let maxY = visibleRect.maxY + Self.embeddedOverscan

        syncStickyHeader()
        if let following {
            let top = index.topFileKey(forViewportMinY: visibleRect.minY)
            if following.top != top { following.top = top }
        }

        var seenComments: Set<String> = []
        var sawWriter = false
        var sawNothingSince = false

        var measuredAbove: CGFloat?
        var measuredWriter: CGFloat?
        var measuredComments: [(key: String, height: CGFloat)] = []

        func place(_ view: NSView, _ frame: CGRect) {
            if view.frame != frame { view.frame = frame }
            if view.isHidden { view.isHidden = false }
        }

        index.forEachVisibleItem(in: minY, maxY: maxY, width: width) { kind, frame in
            switch kind {
            case .above:
                sawNothingSince = true
                let view = ensureNothingSinceView()
                place(view, frame)
                if measureHeights {
                    let h = view.preferredHeight(forWidth: width)
                    if abs(h - frame.height) >= 0.5 { measuredAbove = h }
                }
            case .writer:
                sawWriter = true
                let view = ensureWriterView()
                place(view, frame)
                if measureHeights {
                    let h = view.preferredHeight(forWidth: width)
                    if abs(h - frame.height) >= 0.5 { measuredWriter = h }
                }
            case .row(_, _, _, let row):
                guard case .comment(let comment) = row.of else { return }
                seenComments.insert(row.key)
                let view = commentView(for: comment, key: row.key)
                place(view, frame)
                if measureHeights {
                    let h = view.preferredHeight(forWidth: width)
                    if abs(h - frame.height) >= 0.5 { measuredComments.append((row.key, h)) }
                }
            }
        }

        for key in Array(activeCommentViews.keys) where !seenComments.contains(key) {
            activeCommentViews.removeValue(forKey: key)?.removeFromSuperview()
            activeCommentKinds.removeValue(forKey: key)
        }
        if !sawWriter { writerView?.isHidden = true }
        if !sawNothingSince { nothingSinceView?.isHidden = true }

        guard measureHeights else { return }

        var anyChanged = false
        var scrollDelta: CGFloat = 0
        let top = contentView.bounds.minY

        if let h = measuredAbove, index.setAboveHeight(h, minimum: 24) {
            anyChanged = true
        }
        if let h = measuredWriter, index.setWriterHeight(h, heightForRow: rowHeight) {
            anyChanged = true
        }
        for (key, h) in measuredComments {
            guard let at = index.location(ofKey: key) else { continue }
            let update = index.setMeasuredHeight(
                h, forKey: key, inSection: at.sectionIndex, minimum: 20, heightForRow: rowHeight)
            if update.changed {
                anyChanged = true
                if update.oldRowTop < top, abs(update.deltaHeight) >= 0.5 {
                    scrollDelta += update.deltaHeight
                }
            }
        }
        if anyChanged {
            updateDocumentFrame()
            if abs(scrollDelta) >= 0.5 {
                scrollTo(y: top + scrollDelta, programmatic: true)
            }
            syncOverlayAndEmbeddedViews(measureHeights: false)
            invalidateCanvas()
        }
    }

    private func commentView(for comment: ReviewCommentRow, key: String) -> ReviewCommentCardView {
        let offers = page?.comments.first { $0.id == comment.id }
        var hasher = Hasher()
        hasher.combine(comment)
        hasher.combine(offers)
        hasher.combine(size)
        let kind = hasher.finalize()
        if let existing = activeCommentViews[key], activeCommentKinds[key] == kind {
            return existing
        }
        let desk = input?.desk ?? DeskDoing()
        let view: ReviewCommentCardView
        if let existing = activeCommentViews[key] {
            view = existing
        } else {
            view = ReviewCommentCardView()
            view.translatesAutoresizingMaskIntoConstraints = true
            document.embeddedContainer.addSubview(view)
            activeCommentViews[key] = view
        }
        activeCommentKinds[key] = kind
        view.update(
            comment: comment,
            offers: offers,
            desk: desk,
            codeSize: size,
            toggle: { [weak self] in self?.send(.toggle(comment.id)) }
        )
        return view
    }

    private func ensureWriterView() -> ReviewCommentEditorView {
        let view: ReviewCommentEditorView
        if let existing = writerView {
            view = existing
        } else {
            let made = ReviewCommentEditorView()
            made.translatesAutoresizingMaskIntoConstraints = true
            made.onHeightChanged = { [weak self] height in
                guard let self else { return }
                self.relaid(self.index.setWriterHeight(height, heightForRow: self.rowHeight))
            }
            document.embeddedContainer.addSubview(made)
            writerView = made
            view = made
        }
        if let input, let writing = input.page.writing {
            view.update(
                chat: input.chat, writing: writing, desk: input.desk, keys: input.keys, codeSize: size
            )
        }
        return view
    }

    private func ensureNothingSinceView() -> ReviewNothingSinceView {
        if let nothingSinceView { return nothingSinceView }
        let made = ReviewNothingSinceView { [weak self] in self?.send(.view(.all)) }
        made.translatesAutoresizingMaskIntoConstraints = true
        document.embeddedContainer.addSubview(made)
        nothingSinceView = made
        return made
    }

    private func relaid(_ changed: Bool) {
        guard changed else { return }
        updateDocumentFrame()
        syncOverlayAndEmbeddedViews(measureHeights: false)
        invalidateCanvas()
    }

    // MARK: - A file's head

    private func fold(_ file: ReviewFileHead) {
        if !file.folded, let top = index.sectionTop(forPath: file.path), contentView.bounds.minY > top {
            scrollTo(y: top, programmatic: true)
        }
        send(.fold(path: file.path, folded: !file.folded))
    }

    private func use(_ part: ReviewHeadFace.Part, _ file: ReviewFileHead) {
        guard let input, let painter else { return }
        switch part {
        case .onlyChanges:
            send(.onlyChanges(file.path))
        case .comment:
            guard let head = index.sections.first(where: { $0.path == file.path })?.rows.first else { return }
            send(.commentOn(head.key))
        case .wholeFile:
            // The same line, at the same height: the file opens where the
            // reader was.
            let line = index.lineLeft(atY: contentView.bounds.minY + painter.headHeight, in: file.path)
            input.desk.act(.files(.agent(input.chat), .openChanged(path: file.path, line: line)))
        case .read:
            send(.read(path: file.path, read: !file.read))
        }
    }

    private func menu(for file: ReviewFileHead, key: String) -> NSMenu {
        let menu = NSMenu()
        menu.addItem(ActionItem("Comment on the File") { [weak self] in self?.send(.commentOn(key)) })
        menu.addItem(ActionItem(file.folded ? "Show Changes" : "Fold") { [weak self] in self?.fold(file) })
        if file.status != .deleted {
            menu.addItem(ActionItem("Open the Whole File") { [weak self] in self?.use(.wholeFile, file) })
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
        send(.lines(path: path, start: lines.start, end: lines.end))
    }

    // MARK: - The pointer

    private func spot(_ point: NSPoint) -> Spot? {
        guard let painter, let at = index.row(atY: point.y) else { return nil }
        let section = index.sections[at.sectionIndex]
        let local = CGPoint(x: point.x, y: point.y - section.top - section.localTops[at.localIndex])
        switch section.rows[at.localIndex].of {
        case .line: return .line(at.globalIndex, painter.onPlus(local))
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
        case (.line(let row, true), .line): selected?.contains(row) == true ? "Comment on what is selected" : "Comment on this line"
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

    /// A press on a line picks nothing until it drags or lets go: a drag
    /// picks from where it began, and a press let go where it was is the
    /// core's tap, which picks a line, stretches to it, or lets go of it.
    private func handleMouseDown(_ point: NSPoint, modifiers: NSEvent.ModifierFlags) {
        pressedFilePath = nil
        pressed = spot(point)
        guard let at = index.row(atY: point.y) else { return }
        let row = index.sections[at.sectionIndex].rows[at.localIndex]
        switch row.of {
        case .file(let head):
            pressedFilePath = head.path
        case .line:
            window?.makeFirstResponder(self)
            dragSectionIndex = at.sectionIndex
            dragReachedGlobal = at.globalIndex
            pressedLine = (row.key, modifiers.contains(.shift))
            dragged = false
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
            if let line = pressedLine, !dragged, let pressed, case .line(let row, true) = pressed, spot(point) == pressed {
                send(selected?.contains(row) == true ? .comment : .commentOn(line.key))
            } else if let line = pressedLine, !dragged {
                send(line.shift && selected != nil ? .extend(line.key) : .tap(line.key))
            }
            endDrag()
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
        pressedLine = nil
        dragged = false
    }

    private func reachLine(atY y: CGFloat, inSection secIdx: Int) {
        guard let at = index.codeLine(atY: y, withinSection: secIdx), at.globalIndex != dragReachedGlobal
        else { return }
        dragReachedGlobal = at.globalIndex
        if let line = pressedLine, !dragged {
            dragged = true
            if !(line.shift && selected != nil) { send(.select(line.key)) }
        }
        let key = index.sections[at.sectionIndex].rows[at.localIndex].key
        send(.extend(key))
        keyboardHeadKey = key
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

    /// The arrows pick a line at a time, Shift with them stretching what is
    /// picked; Return begins a comment on it, and so do words typed, with
    /// themselves in it.
    override func keyDown(with event: NSEvent) {
        let shift = event.modifierFlags.contains(.shift)
        switch event.keyCode {
        case 125 where !event.modifierFlags.contains(.option), 126 where !event.modifierFlags.contains(.option):
            moveSelection(by: event.keyCode == 125 ? 1 : -1, extending: shift)
        case 36 where page?.picked?.comment.ready != nil, 76 where page?.picked?.comment.ready != nil:
            if let comment = page?.picked?.comment { input?.desk.press(comment) }
        default:
            if let input, page?.picked?.comment.ready != nil,
                event.modifierFlags.isDisjoint(with: [.command, .control]),
                let words = event.characters, !words.isEmpty, words.unicodeScalars.allSatisfy(Self.types)
            {
                input.desk.act(.review(input.chat, .write(words)))
            } else {
                super.keyDown(with: event)
            }
        }
    }

    /// Whether a key's character is one to write: the arrows and the like
    /// have ones of their own, for private use.
    private static func types(_ scalar: Unicode.Scalar) -> Bool {
        !CharacterSet.controlCharacters.contains(scalar) && !(0xF700...0xF8FF).contains(scalar.value)
    }

    private func moveSelection(by step: Int, extending: Bool) {
        guard let last = index.sections.last else { return }
        let total = last.rowOffset + last.rows.count
        let from = keyboardHeadKey.flatMap { index.location(ofKey: $0)?.globalIndex }
            ?? selected.map { step > 0 ? $0.upperBound : $0.lowerBound }
            ?? index.row(atY: contentView.bounds.minY + (painter?.headHeight ?? 0)).map { $0.globalIndex - step }
        var at = from.map { $0 + step } ?? (step > 0 ? 0 : total - 1)
        while at >= 0 && at < total {
            if let loc = index.location(ofGlobalRow: at) {
                let row = index.sections[loc.sectionIndex].rows[loc.localIndex]
                switch row.of {
                case .line, .file:
                    keyboardHeadKey = row.key
                    send(extending && selected != nil ? .extend(row.key) : .select(row.key))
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
        guard let painter else { return [] }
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
                if let view = nothingSinceView, !view.isHidden { out.append(view) }
            case .writer:
                if let view = writerView, !view.isHidden { out.append(view) }
            case .row(_, _, let global, let row):
                let picked = selected?.contains(global) ?? false ? "selected" : nil
                switch row.of {
                case .comment:
                    if let view = activeCommentViews[row.key] { out.append(view) }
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
                        press: { [weak self] in self?.send(.select(row.key)) })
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
