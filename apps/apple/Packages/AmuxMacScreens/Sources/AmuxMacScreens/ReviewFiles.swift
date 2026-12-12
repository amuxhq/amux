import AmuxValues
import AmuxWords
import AppKit
import CoreText
import QuartzCore
import SwiftUI

/// The files a review lists, under their folders, in the page's own order.
struct ReviewFiles: Equatable {
    struct File: Equatable, Identifiable {
        /// Its row in the list. Not its head's key: the page's scrolling
        /// goes by that, and would move the list to it too.
        struct ID: Hashable { let key: String }

        /// Its head's row in the page, which the list goes to.
        let key: String
        var id: ID { ID(key: key) }
        let head: ReviewFileHead
        var name: String { (head.path as NSString).lastPathComponent }
    }

    struct Folder: Equatable, Identifiable {
        /// Empty for the repository's top.
        let path: String
        var files: [File]
        var id: String { files.first?.key ?? path }
    }

    let folders: [Folder]
    var count: Int { folders.reduce(0) { $0 + $1.files.count } }

    /// Exact total height of the list, matching `ReviewFileListView`'s metrics.
    var contentHeight: CGFloat {
        var h: CGFloat = ReviewFileListMetrics.padding * 2
        for folder in folders {
            if !folder.path.isEmpty { h += ReviewFileListMetrics.folderHeight }
            h += CGFloat(folder.files.count) * ReviewFileListMetrics.rowHeight
        }
        return h
    }

    init(_ rows: [ReviewRow]) {
        var folders: [Folder] = []
        for row in rows {
            guard case .file(let head) = row.of else { continue }
            let path = (head.path as NSString).deletingLastPathComponent
            let file = File(key: row.key, head: head)
            if folders.last?.path == path {
                folders[folders.count - 1].files.append(file)
            } else {
                folders.append(Folder(path: path, files: [file]))
            }
        }
        self.folders = folders
    }

    /// O(F) initializer from pre-segmented file sections (avoids scanning all
    /// code rows on every update).
    init(_ sections: [ReviewSectionSnapshot]) {
        var folders: [Folder] = []
        folders.reserveCapacity(sections.count)
        for section in sections {
            guard let first = section.rows.first, case .file(let head) = first.of else { continue }
            let path = (head.path as NSString).deletingLastPathComponent
            let file = File(key: first.key, head: head)
            if folders.last?.path == path {
                folders[folders.count - 1].files.append(file)
            } else {
                folders.append(Folder(path: path, files: [file]))
            }
        }
        self.folders = folders
    }

    /// The narrowest pane that has room for the list beside the code.
    static let room: CGFloat = 800
    static let column: CGFloat = 248
    static let floating: CGFloat = 280
}

/// Which file the page is at. Observed by the list of files alone, so the
/// page scrolling past a head redraws nothing but the list.
@MainActor
@Observable
final class FollowedFile {
    /// The file whose head stands at the top of the page, by its row's key.
    @ObservationIgnored var top: String? { didSet { light() } }
    /// The file the person went to from the list. It stays lit until they
    /// scroll: near the page's end its head can't reach the top.
    @ObservationIgnored private(set) var held: String? { didSet { light() } }
    @ObservationIgnored private var heldSince = ContinuousClock.now
    private(set) var current: String?
    /// The file gone to was folded, and its rows are on their way.
    @ObservationIgnored var unfolding = false

    func hold(_ file: String) {
        held = file
        heldSince = .now
    }

    /// The page moved. Right after a file is gone to, that is the page on
    /// its way there; later, it is the reader, by whatever they scroll with.
    func moved() {
        if held != nil, heldSince.duration(to: .now) > .milliseconds(300) {
            held = nil
            unfolding = false
        }
    }

    private func light() {
        let file = held ?? top
        if current != file { current = file }
    }
}

private enum ReviewFileListMetrics {
    static let padding: CGFloat = 6
    static let rowHeight: CGFloat = 26
    static let folderHeight: CGFloat = 25
    static let rowInsetX: CGFloat = 8
}

/// The review's files, each a row that goes to it: its lines, its comments,
/// whether it is new, struck through where it was deleted, and quiet where
/// the page starts it folded. The one at the top of the page is lit.
///
/// Backed by an AppKit `NSScrollView` with a viewport-sized 8-bit CoreText
/// canvas so following the reader across 100+ files and jumping to any file
/// stays O(1) without SwiftUI `ScrollViewReader` layout passes.
struct ReviewFileList: NSViewRepresentable {
    let files: ReviewFiles
    let following: FollowedFile
    var onCard = false
    let open: @MainActor (ReviewFiles.File) -> Void

    func makeNSView(context: Context) -> ReviewFileListScrollView {
        let view = ReviewFileListScrollView(onCard: onCard)
        view.update(files: files, following: following, onCard: onCard, open: open)
        return view
    }

    func updateNSView(_ view: ReviewFileListScrollView, context: Context) {
        view.update(files: files, following: following, onCard: onCard, open: open)
    }
}

// MARK: - AppKit Viewport-Canvas File List

private final class ReviewFileListLayer: CALayer {
    nonisolated(unsafe) weak var owner: ReviewFileListCanvas?

    override func draw(in ctx: CGContext) {
        nonisolated(unsafe) let unsafeOwner = owner
        nonisolated(unsafe) let unsafeCtx = ctx
        MainActor.assumeIsolated {
            unsafeOwner?.drawLayer(in: unsafeCtx)
        }
    }
}

@MainActor
private final class ReviewFileListCanvas: NSView {
    var onDraw: ((CGContext, NSRect, Bool) -> Void)?

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func makeBackingLayer() -> CALayer {
        let layer = ReviewFileListLayer()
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
        if layer.contentsScale != scale { layer.contentsScale = scale }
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

@MainActor
private final class ReviewFileListDocumentView: NSView {
    let canvas = ReviewFileListCanvas(frame: .zero)
    var onHoverY: ((CGFloat) -> Void)?
    var onHoverExit: (() -> Void)?
    var onMouseDownY: ((CGFloat) -> Void)?
    var onMouseUpY: ((CGFloat) -> Void)?

    private var tracking: NSTrackingArea?

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        addSubview(canvas)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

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
        onHoverY?(convert(event.locationInWindow, from: nil).y)
    }

    override func mouseExited(with event: NSEvent) {
        onHoverExit?()
    }

    override func mouseDown(with event: NSEvent) {
        onMouseDownY?(convert(event.locationInWindow, from: nil).y)
    }

    override func mouseUp(with event: NSEvent) {
        onMouseUpY?(convert(event.locationInWindow, from: nil).y)
    }
}

@MainActor
private struct FileListColors {
    let isDark: Bool
    let onCard: Bool
    let ground: CGColor
    let hover: CGColor
    let pressed: CGColor
    let textNS: NSColor
    let textSecondary: CGColor
    let textSecondaryNS: NSColor
    let textTertiaryNS: NSColor
    let addedNS: NSColor
    let removedNS: NSColor
    let bodyEllipsis: CTLine
    let captionEllipsis: CTLine

    private static func blendOpaque(over base: NSColor, foreground: NSColor) -> CGColor {
        guard let b = base.usingColorSpace(.sRGB), let f = foreground.usingColorSpace(.sRGB) else {
            return base.cgColor
        }
        let a = max(0, min(1, f.alphaComponent))
        let inv = 1 - a
        return NSColor(
            srgbRed: f.redComponent * a + b.redComponent * inv,
            green: f.greenComponent * a + b.greenComponent * inv,
            blue: f.blueComponent * a + b.blueComponent * inv,
            alpha: 1
        ).cgColor
    }

    init(isDark: Bool, onCard: Bool) {
        self.isDark = isDark
        self.onCard = onCard
        let baseRaw = onCard ? Palette.nsCard : Palette.nsContent
        let base = baseRaw.usingColorSpace(.sRGB) ?? baseRaw
        self.ground = base.cgColor
        self.hover = Self.blendOpaque(over: base, foreground: Palette.nsHover)
        self.pressed = Self.blendOpaque(over: base, foreground: Palette.nsPressed)
        self.textNS = NSColor(cgColor: Palette.nsText.cgColor) ?? Palette.nsText
        self.textSecondaryNS = NSColor(cgColor: Palette.nsTextSecondary.cgColor) ?? Palette.nsTextSecondary
        self.textSecondary = textSecondaryNS.cgColor
        self.textTertiaryNS = NSColor(cgColor: Palette.nsTextTertiary.cgColor) ?? Palette.nsTextTertiary
        self.addedNS = NSColor(cgColor: Palette.nsAdded.cgColor) ?? Palette.nsAdded
        self.removedNS = NSColor(cgColor: Palette.nsRemoved.cgColor) ?? Palette.nsRemoved
        self.bodyEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(string: "…", attributes: [.font: Faces.ui(.body), .foregroundColor: textNS]))
        self.captionEllipsis = CTLineCreateWithAttributedString(
            NSAttributedString(
                string: "…", attributes: [.font: Faces.ui(.caption), .foregroundColor: textTertiaryNS]))
    }
}

@MainActor
final class ReviewFileListScrollView: NSScrollView {
    private enum Entry {
        case folder(String)
        case file(ReviewFiles.File)
    }

    private struct Row {
        let entry: Entry
        let top: CGFloat
        let height: CGFloat
        var bottom: CGFloat { top + height }
    }

    private let document = ReviewFileListDocumentView(frame: .zero)
    private var files = ReviewFiles([ReviewRow]())
    private var rows: [Row] = []
    private var indexByFileKey: [String: Int] = [:]
    private var totalHeight: CGFloat = ReviewFileListMetrics.padding * 2
    private var onCard: Bool
    private var openHandler: (@MainActor (ReviewFiles.File) -> Void)?
    private weak var following: FollowedFile?
    private var observationGeneration: UInt64 = 0

    private var litKey: String?
    private var hoveredIndex: Int?
    private var pressedIndex: Int?
    private var cachedColors: FileListColors?

    private static let bodyFont = Faces.ui(.body)
    private static let captionFont = Faces.ui(.caption)
    private static let captionDigitFont = Faces.ui(.caption, digits: true)
    private static let bodyBaselineOffset: CGFloat = {
        let ct = bodyFont as CTFont
        let asc = CTFontGetAscent(ct)
        let desc = CTFontGetDescent(ct)
        return floor((ReviewFileListMetrics.rowHeight - (asc + desc)) * 0.5 + asc)
    }()
    private static let captionBaselineOffset: CGFloat = {
        let ct = captionFont as CTFont
        let asc = CTFontGetAscent(ct)
        let desc = CTFontGetDescent(ct)
        return floor((ReviewFileListMetrics.rowHeight - (asc + desc)) * 0.5 + asc)
    }()
    private static let folderBaselineOffset: CGFloat = {
        let ct = captionFont as CTFont
        return floor(9 + CTFontGetAscent(ct))
    }()

    init(onCard: Bool) {
        self.onCard = onCard
        super.init(frame: .zero)
        drawsBackground = true
        backgroundColor = onCard ? Palette.nsCard : Palette.nsContent
        hasVerticalScroller = true
        hasHorizontalScroller = false
        autohidesScrollers = true
        scrollerStyle = .overlay
        verticalScrollElasticity = .automatic
        contentView.drawsBackground = true
        contentView.backgroundColor = backgroundColor
        contentView.postsBoundsChangedNotifications = true
        documentView = document

        document.canvas.onDraw = { [weak self] ctx, dirtyRect, isDark in
            self?.drawCanvas(in: ctx, dirtyRect: dirtyRect, isDark: isDark)
        }
        document.onHoverY = { [weak self] y in self?.handleHover(atY: y) }
        document.onHoverExit = { [weak self] in self?.clearHover() }
        document.onMouseDownY = { [weak self] y in self?.handleMouseDown(atY: y) }
        document.onMouseUpY = { [weak self] y in self?.handleMouseUp(atY: y) }

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(clipBoundsChanged),
            name: NSView.boundsDidChangeNotification,
            object: contentView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func update(
        files: ReviewFiles,
        following: FollowedFile,
        onCard: Bool,
        open: @escaping @MainActor (ReviewFiles.File) -> Void
    ) {
        self.openHandler = open
        if self.onCard != onCard {
            self.onCard = onCard
            backgroundColor = onCard ? Palette.nsCard : Palette.nsContent
            contentView.backgroundColor = backgroundColor
            cachedColors = nil
            invalidateCanvas()
        }
        if self.files != files {
            self.files = files
            rebuildRows()
            updateDocumentFrame()
            invalidateCanvas()
        }
        if self.following !== following {
            self.following = following
            observationGeneration &+= 1
            observeFollowing(generation: observationGeneration)
        }
        syncLitKey(scrollIfNeeded: false)
    }

    override func layout() {
        super.layout()
        updateDocumentFrame()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        cachedColors = nil
        invalidateCanvas()
    }

    private func observeFollowing(generation: UInt64) {
        guard generation == observationGeneration, let following else { return }
        withObservationTracking {
            _ = following.current
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.observationGeneration == generation else { return }
                self.observeFollowing(generation: generation)
                self.syncLitKey(scrollIfNeeded: true)
            }
        }
    }

    private func rebuildRows() {
        var out: [Row] = []
        var map: [String: Int] = [:]
        out.reserveCapacity(files.count + files.folders.count)
        map.reserveCapacity(files.count)
        var y = ReviewFileListMetrics.padding
        for folder in files.folders {
            if !folder.path.isEmpty {
                out.append(Row(entry: .folder(folder.path), top: y, height: ReviewFileListMetrics.folderHeight))
                y += ReviewFileListMetrics.folderHeight
            }
            for file in folder.files {
                map[file.key] = out.count
                out.append(Row(entry: .file(file), top: y, height: ReviewFileListMetrics.rowHeight))
                y += ReviewFileListMetrics.rowHeight
            }
        }
        rows = out
        indexByFileKey = map
        totalHeight = y + ReviewFileListMetrics.padding
        hoveredIndex = nil
        pressedIndex = nil
    }

    private func syncLitKey(scrollIfNeeded: Bool) {
        let next = following?.current ?? files.folders.first?.files.first?.key
        guard next != litKey else { return }
        let old = litKey
        litKey = next
        if let old, let idx = indexByFileKey[old] {
            invalidateRow(at: idx)
        }
        if let next, let idx = indexByFileKey[next] {
            invalidateRow(at: idx)
            if scrollIfNeeded {
                ensureRowVisible(at: idx)
            }
        }
    }

    private func ensureRowVisible(at idx: Int) {
        guard idx >= 0, idx < rows.count else { return }
        let row = rows[idx]
        let vis = contentView.bounds
        guard vis.height > 0 else { return }
        let margin: CGFloat = 12
        var targetY: CGFloat?
        if row.top < vis.minY {
            targetY = max(0, row.top - margin)
        } else if row.bottom > vis.maxY {
            targetY = row.bottom - vis.height + margin
        }
        guard let y = targetY else { return }
        let maxY = max(0, document.bounds.height - vis.height)
        let clamped = min(maxY, max(0, y))
        guard abs(clamped - vis.minY) >= 0.5 else { return }
        contentView.scroll(to: NSPoint(x: 0, y: clamped))
        reflectScrolledClipView(contentView)
    }

    private func updateDocumentFrame() {
        let width = max(contentView.bounds.width, 1)
        let height = max(totalHeight, contentView.bounds.height)
        let target = CGRect(x: 0, y: 0, width: width, height: height)
        if document.frame != target {
            document.frame = target
        }
        syncCanvasFrame()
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

    private func invalidateCanvas() {
        syncCanvasFrame()
        document.canvas.layer?.setNeedsDisplay()
    }

    private func invalidateRow(at idx: Int) {
        guard idx >= 0, idx < rows.count else { return }
        syncCanvasFrame()
        let row = rows[idx]
        let docRect = CGRect(x: 0, y: row.top, width: document.bounds.width, height: row.height)
        let canvasFrame = document.canvas.frame
        let clipped = docRect.intersection(canvasFrame)
        guard !clipped.isNull, !clipped.isEmpty else { return }
        let local = clipped.offsetBy(dx: -canvasFrame.minX, dy: -canvasFrame.minY)
        document.canvas.layer?.setNeedsDisplay(local)
    }

    @objc private func clipBoundsChanged() {
        syncCanvasFrame()
    }

    // MARK: - Hit Testing & Input

    private func rowIndex(atY y: CGFloat) -> Int? {
        guard !rows.isEmpty else { return nil }
        var lo = 0
        var hi = rows.count - 1
        while lo <= hi {
            let mid = (lo + hi) >> 1
            let row = rows[mid]
            if y < row.top {
                hi = mid - 1
            } else if y >= row.bottom {
                lo = mid + 1
            } else {
                return mid
            }
        }
        return nil
    }

    private func handleHover(atY y: CGFloat) {
        let next = rowIndex(atY: y)
        if next != hoveredIndex {
            let old = hoveredIndex
            hoveredIndex = next
            if let old { invalidateRow(at: old) }
            if let next {
                invalidateRow(at: next)
                switch rows[next].entry {
                case .folder(let path): document.toolTip = path
                case .file(let file): document.toolTip = file.head.path
                }
            } else {
                document.toolTip = nil
            }
        }
    }

    private func clearHover() {
        guard let old = hoveredIndex else { return }
        hoveredIndex = nil
        document.toolTip = nil
        invalidateRow(at: old)
    }

    private func handleMouseDown(atY y: CGFloat) {
        guard let idx = rowIndex(atY: y), case .file = rows[idx].entry else {
            pressedIndex = nil
            return
        }
        pressedIndex = idx
    }

    private func handleMouseUp(atY y: CGFloat) {
        let down = pressedIndex
        pressedIndex = nil
        guard let down, let up = rowIndex(atY: y), down == up,
            case .file(let file) = rows[up].entry
        else { return }
        openHandler?(file)
    }

    // MARK: - CoreText Drawing

    private func colors(isDark: Bool) -> FileListColors {
        if let cached = cachedColors, cached.isDark == isDark, cached.onCard == onCard { return cached }
        let built = FileListColors(isDark: isDark, onCard: onCard)
        cachedColors = built
        return built
    }

    private func drawCanvas(in ctx: CGContext, dirtyRect: NSRect, isDark: Bool) {
        let colors = self.colors(isDark: isDark)
        ctx.setFillColor(colors.ground)
        ctx.fill(dirtyRect)
        guard !rows.isEmpty else { return }

        let width = document.bounds.width
        let pad = ReviewFileListMetrics.padding
        let rowWidth = max(0, width - pad * 2)
        guard rowWidth > 0 else { return }

        // Binary-search first row whose bottom > dirtyRect.minY.
        var lo = 0
        var hi = rows.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if rows[mid].bottom <= dirtyRect.minY {
                lo = mid + 1
            } else {
                hi = mid
            }
        }

        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        var idx = lo
        while idx < rows.count {
            let row = rows[idx]
            if row.top >= dirtyRect.maxY { break }
            let rect = CGRect(x: pad, y: row.top, width: rowWidth, height: row.height)
            switch row.entry {
            case .folder(let path):
                drawFolder(path, in: rect, colors: colors, ctx: ctx)
            case .file(let file):
                let isCurrent = file.key == litKey
                let isHovered = hoveredIndex == idx
                drawFile(file, in: rect, current: isCurrent, hovering: isHovered, colors: colors, ctx: ctx)
            }
            idx += 1
        }
    }

    private func drawFolder(_ path: String, in rect: CGRect, colors: FileListColors, ctx: CGContext) {
        let leftX = rect.minX + ReviewFileListMetrics.rowInsetX
        let avail = max(0, rect.width - ReviewFileListMetrics.rowInsetX * 2)
        guard avail > 0 else { return }
        let ct = CTLineCreateWithAttributedString(
            NSAttributedString(
                string: path,
                attributes: [.font: Self.captionFont, .foregroundColor: colors.textTertiaryNS]))
        let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
        ctx.textPosition = CGPoint(x: leftX, y: rect.minY + Self.folderBaselineOffset)
        if w > avail, let truncated = CTLineCreateTruncatedLine(ct, Double(avail), .start, colors.captionEllipsis) {
            CTLineDraw(truncated, ctx)
        } else {
            CTLineDraw(ct, ctx)
        }
    }

    private func drawFile(
        _ file: ReviewFiles.File,
        in rect: CGRect,
        current: Bool,
        hovering: Bool,
        colors: FileListColors,
        ctx: CGContext
    ) {
        if current || hovering {
            let path = CGPath(
                roundedRect: rect, cornerWidth: Radius.row, cornerHeight: Radius.row, transform: nil)
            ctx.setFillColor(current ? colors.pressed : colors.hover)
            ctx.addPath(path)
            ctx.fillPath()
        }

        let head = file.head
        let quiet = head.status == .deleted || !head.flags.isEmpty
        var rightX = rect.maxX - ReviewFileListMetrics.rowInsetX
        let captionBaseY = rect.minY + Self.captionBaselineOffset

        func drawBadge(_ text: String, font: NSFont, color: NSColor) {
            let ct = CTLineCreateWithAttributedString(
                NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color]))
            let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
            rightX -= w
            ctx.textPosition = CGPoint(x: rightX, y: captionBaseY)
            CTLineDraw(ct, ctx)
            rightX -= 5
        }

        if head.removed > 0 { drawBadge("−\(head.removed)", font: Self.captionDigitFont, color: colors.removedNS) }
        if head.added > 0 { drawBadge("+\(head.added)", font: Self.captionDigitFont, color: colors.addedNS) }
        if head.status == .added { drawBadge("new", font: Self.captionFont, color: colors.addedNS) }
        if head.comments > 0 {
            drawBadge("\(head.comments)", font: Self.captionDigitFont, color: colors.textSecondaryNS)
            let iconW: CGFloat = 10
            let iconH: CGFloat = 9
            rightX -= iconW - 2
            let iy = rect.minY + floor((rect.height - iconH) * 0.5)
            ctx.saveGState()
            ctx.setStrokeColor(colors.textSecondary)
            ctx.setLineWidth(1.0)
            let bubble = CGRect(x: rightX, y: iy, width: iconW, height: iconH - 2)
            ctx.addPath(CGPath(roundedRect: bubble, cornerWidth: 2, cornerHeight: 2, transform: nil))
            ctx.strokePath()
            ctx.restoreGState()
            rightX -= 5
        }

        let leftX = rect.minX + ReviewFileListMetrics.rowInsetX
        let avail = max(0, rightX - leftX - 4)
        guard avail > 0 else { return }

        var attrs: [NSAttributedString.Key: Any] = [
            .font: Self.bodyFont,
            .foregroundColor: quiet ? colors.textTertiaryNS : colors.textNS,
        ]
        if head.status == .deleted {
            attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        let ct = CTLineCreateWithAttributedString(NSAttributedString(string: file.name, attributes: attrs))
        let w = CGFloat(CTLineGetTypographicBounds(ct, nil, nil, nil))
        ctx.textPosition = CGPoint(x: leftX, y: rect.minY + Self.bodyBaselineOffset)
        if w > avail, let truncated = CTLineCreateTruncatedLine(ct, Double(avail), .middle, colors.bodyEllipsis) {
            CTLineDraw(truncated, ctx)
        } else {
            CTLineDraw(ct, ctx)
        }
    }
}
