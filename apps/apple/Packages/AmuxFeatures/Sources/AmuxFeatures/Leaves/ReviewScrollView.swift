import AmuxCore
import AmuxDesign
import AmuxReview
import AmuxWords
import SwiftUI
import UIKit

// MARK: - The head that stays

/// The head of the file being read, over its rows at the top of the page.
private final class ReviewStickyHead: UIView, UIContextMenuInteractionDelegate {
    private(set) var face: ReviewHeadFace?
    private var picked = false
    var painter: () -> ReviewPainter? = { nil }
    var press: (CGPoint) -> Void = { _ in }
    var menu: (ReviewFileHead) -> UIMenu? = { _ in nil }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        isAccessibilityElement = true
        accessibilityIdentifier = "review.file.sticky"
        accessibilityTraits = [.button, .header]
        layer.contentsFormat = .RGBA8Uint
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
        addInteraction(UIContextMenuInteraction(delegate: self))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ face: ReviewHeadFace, picked: Bool) {
        let same = self.face?.file == face.file && self.face?.scope == face.scope && self.picked == picked
            && self.face?.words == face.words
        self.face = face
        self.picked = picked
        guard !same else { return }
        setNeedsDisplay()
        accessibilityLabel = ([face.file.path] + face.scope).joined(separator: ", ")
        accessibilityValue = ReviewWords.headValue(face.file, picked: picked)
    }

    override func accessibilityActivate() -> Bool {
        press(CGPoint(x: 0, y: bounds.midY))
        return true
    }

    @objc private func tapped(_ tap: UITapGestureRecognizer) { press(tap.location(in: self)) }

    override func draw(_ rect: CGRect) {
        guard let face, let painter = painter(), let context = UIGraphicsGetCurrentContext() else { return }
        painter.draw(face, in: bounds, picked: picked, hovered: nil, context)
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let file = face?.file else { return nil }
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in self?.menu(file) }
    }
}

// MARK: - What the page around the rows does to them

/// What the review's page does to its rows, and reads from them.
@MainActor
@Observable
final class ReviewHands {
    @ObservationIgnored fileprivate(set) weak var view: ReviewFeedView?
    /// The file at the top of the page. Watched by the list of files alone,
    /// so scrolling past a head draws nothing else again.
    fileprivate(set) var reading: String?

    func scrollToTop() { view?.scrollToTop() }
    /// Brings a row to the top of the page under its file's head.
    func go(to key: String) { view?.go(to: key) }
    /// Brings a row into what the keyboard leaves of the page.
    func reveal(_ key: String) { view?.reveal(key) }
}

/// What the rows are drawn with.
struct ReviewHostEnvironment: Equatable {
    let design: Design
    let dynamicTypeSize: DynamicTypeSize
    let size: CGFloat
    let reportsElements: Bool
    let reportedPrefix: String?
    let reportsGeometry: Bool
}

/// What a touch on the rows asks of the page.
struct ReviewTouches {
    /// A line, or a file's head for a comment on all of it.
    var tapLine: (Int) -> Void = { _ in }
    var commentOnFile: (Int) -> Void = { _ in }
    var editComment: (ReviewCommentRow) -> Void = { _ in }
    /// All of a file, at the line being read.
    var wholeFile: (String, UInt32?) -> Void = { _, _ in }
}

// MARK: - The rows

/// A review's rows. Code, breaks, files' heads and notices are drawn; the
/// comments among them, and what stands above them, are views. It tells the
/// runtime which files are on screen, to be read first.
@MainActor
final class ReviewFeedView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate,
    UIContextMenuInteractionDelegate
{
    private static let hostedOverscan: CGFloat = 120
    private static let unmeasuredComment: CGFloat = 72
    /// How far under the head a line gone to lands, so what leads up to it
    /// shows.
    private static let lead: CGFloat = 24
    /// How long lines just opened stay lit.
    private static let freshFor = Duration.milliseconds(1100)

    private let hosted = UIView(frame: .zero)
    private let sticky = ReviewStickyHead(frame: .zero)
    private let refresh = UIRefreshControl()
    private let selectionFeedback = UISelectionFeedbackGenerator()
    private lazy var strips = CodeStrips(self) { [weak self] context, rect in self?.draw(rect, in: context) }

    private var session: ReviewSession?
    private var env: ReviewHostEnvironment
    private(set) var index = ReviewSectionIndex(bottomPadding: 96, dropsSharedIndent: true)
    private let lineCache = ReviewLineCache()
    private var painter: ReviewPainter?
    private var digits = 4
    private var cachedElements: [String: UIAccessibilityElement] = [:]

    private weak var hands: ReviewHands?
    private var reported: ReportedElements?
    private var touches = ReviewTouches()
    private var buildAbove: (() -> AnyView)?
    private var aboveSignature = 0
    private var footHeight: CGFloat = 0

    // The rows that are views.
    private var aboveHost: UIHostingController<AnyView>?
    private var comments: [String: (kind: Int, host: UIHostingController<AnyView>)] = [:]

    private var tap: UITapGestureRecognizer!
    private var hold: UILongPressGestureRecognizer!

    // What the rows were last drawn from.
    private var lastRevision: UInt64 = .max
    private var lastSnapshot: String?
    private var lastView: ReviewView?
    private var lastRounds: UInt32 = 0
    private var lastSelected: ClosedRange<Int>?
    private var lastWidth: CGFloat = 0
    private var observation: UInt64 = 0

    /// The row asked for before the page had it: its file is folded, or
    /// still being read.
    private var going: String?
    /// Its file was asked to open.
    private var unfolding = false
    /// Lines being opened in a file: the row that keeps its place, and the
    /// lines shown before, so the new ones can be lit.
    private var opening: (path: String, hold: String, before: Set<String>)?
    private var fresh: Set<String> = []
    private var freshSince = ContinuousClock.now
    private var freshTask: Task<Void, Never>?

    // Drawing a selection with a held finger.
    private var dragSection: Int?
    private var dragReached: Int?
    private var dragFinger: CGFloat?
    private var edgeScroll: Task<Void, Never>?

    init(env: ReviewHostEnvironment) {
        self.env = env
        super.init(frame: .zero)
        alwaysBounceVertical = true
        keyboardDismissMode = .interactive
        delegate = self
        addSubview(hosted)
        sticky.isHidden = true
        sticky.painter = { [weak self] in self?.painter }
        sticky.press = { [weak self] point in
            guard let self, let face = self.sticky.face else { return }
            self.press(face, at: point)
        }
        sticky.menu = { [weak self] in self?.menu(for: $0) }
        addSubview(sticky)

        refresh.addTarget(self, action: #selector(pulled), for: .valueChanged)
        refreshControl = refresh

        tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = self
        addGestureRecognizer(tap)
        hold = UILongPressGestureRecognizer(target: self, action: #selector(held(_:)))
        hold.minimumPressDuration = ReviewScreen.hold
        hold.delegate = self
        addGestureRecognizer(hold)
        addGestureRecognizer(CodePinch(size: { [unowned self] in env.size }))
        addInteraction(UIContextMenuInteraction(delegate: self))
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitDisplayScale.self]) {
            (self: ReviewFeedView, _) in
            self.strips.rescale()
            self.paint()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    deinit {
        edgeScroll?.cancel()
        freshTask?.cancel()
    }

    /// `above` draws what stands over the files, nil when nothing does, and
    /// `aboveSignature` changes as what it says does.
    func update(
        session: ReviewSession, env: ReviewHostEnvironment, aboveSignature: Int, footHeight: CGFloat,
        hands: ReviewHands, reported: ReportedElements, touches: ReviewTouches, above: (() -> AnyView)?
    ) {
        hands.view = self
        self.hands = hands
        self.reported = reported
        self.touches = touches
        self.footHeight = footHeight
        buildAbove = above

        let restyled = self.env != env
        self.env = env
        if restyled { repaint() }
        let aboveChanged = self.aboveSignature != aboveSignature || (above == nil) != (aboveHost == nil)
        self.aboveSignature = aboveSignature
        layAbove(changed: restyled || aboveChanged)

        let switched = self.session !== session
        if switched {
            self.session = session
            forget()
            observation &+= 1
            observe(observation)
        }
        sync(force: switched || aboveChanged)
    }

    private func forget() {
        lastRevision = .max
        lastSnapshot = nil
        lastView = nil
        lastSelected = nil
        going = nil
        opening = nil
        fresh = []
        endDrag()
        lineCache.clear()
        sticky.isHidden = true
        for (_, host) in comments.values { host.view.removeFromSuperview() }
        comments.removeAll()
    }

    // MARK: - Laying out

    /// The top of what can be seen of the page, under the bar.
    private var top: CGFloat { contentOffset.y + adjustedContentInset.top }

    private func rowHeight(_ row: ReviewRow, _ measured: CGFloat?, _ dropping: Int) -> CGFloat {
        painter?.height(of: row, measured: measured, dropping: dropping, unmeasured: Self.unmeasuredComment) ?? 0
    }

    private func makePainter() {
        backgroundColor = env.design.ground.uiColor
        painter = .phone(
            width: max(bounds.width, 1), size: env.size, digits: digits, design: env.design, type: env.dynamicTypeSize,
            traits: traitCollection, lines: lineCache)
    }

    /// Draws the page again in other colours, its rows where they are.
    private func paint() {
        guard painter != nil else { return }
        makePainter()
        strips.redraw()
        sticky.setNeedsDisplay()
    }

    /// Lays the page out again at another width or size, with the line at
    /// the top staying there.
    private func repaint() {
        guard painter != nil else { return }
        let held = index.captureAnchor(atViewportMinY: top)
        makePainter()
        index.clearMeasuredHeights()
        index.rebuildAll(heightForRow: rowHeight)
        relay(holding: held)
        sticky.setNeedsDisplay()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let width = bounds.width
        guard width > 0 else { return }
        if painter == nil || abs(width - lastWidth) >= 0.5 {
            let first = painter == nil
            lastWidth = width
            if first { makePainter() }
            layAbove(changed: false)
            if first {
                index.rebuildAll(heightForRow: rowHeight)
                relay(holding: nil)
                arrive()
            } else {
                repaint()
            }
        } else {
            strips.cover()
            placeHead()
        }
    }

    /// The rows moved: the page is as tall as they are now, and what was
    /// held at the top goes on being there.
    private func relay(holding held: ReviewScrollAnchor?) {
        resize()
        if let held, let y = index.resolveAnchor(held) { shift(to: y - adjustedContentInset.top) }
        placeViews()
        strips.redraw()
    }

    private func resize() {
        let size = CGSize(width: max(bounds.width, 1), height: max(index.totalHeight, 1))
        if contentSize != size { contentSize = size }
        let frame = CGRect(origin: .zero, size: size)
        if hosted.frame != frame { hosted.frame = frame }
    }

    private func clamped(_ y: CGFloat) -> CGFloat {
        let least = -adjustedContentInset.top
        return min(max(least, contentSize.height - bounds.height + adjustedContentInset.bottom), max(least, y))
    }

    /// Moves the page under the reader without ending a drag or a fling
    /// they are in the middle of.
    private func shift(to y: CGFloat) {
        let y = clamped(y)
        guard abs(y - contentOffset.y) >= 0.5 else { return }
        if isDecelerating || isDragging {
            bounds.origin.y = y
        } else {
            setContentOffset(CGPoint(x: 0, y: y), animated: false)
        }
    }

    private func layAbove(changed: Bool) {
        guard let buildAbove else {
            aboveHost?.view.removeFromSuperview()
            aboveHost = nil
            return
        }
        let host: UIHostingController<AnyView>
        if let aboveHost {
            host = aboveHost
            if changed { host.rootView = dressed(buildAbove()) }
        } else {
            host = hosting(buildAbove())
            aboveHost = host
        }
        let width = max(bounds.width, 320)
        let height = ceil(host.sizeThatFits(in: CGSize(width: width, height: .greatestFiniteMagnitude)).height)
        host.view.frame = CGRect(x: 0, y: 0, width: width, height: height)
        if index.setAboveHeight(height) { resize() }
    }

    private func dressed(_ view: AnyView) -> AnyView { AnyView(view.environment(\.design, env.design)) }

    private func hosting(_ view: AnyView) -> UIHostingController<AnyView> {
        let host = UIHostingController(rootView: dressed(view))
        host.view.backgroundColor = .clear
        host.sizingOptions = []
        host.safeAreaRegions = []
        hosted.addSubview(host.view)
        return host
    }

    // MARK: - Following the review

    private func observe(_ generation: UInt64) {
        guard generation == observation, let session else { return }
        withObservationTracking {
            _ = session.revision
            _ = session.selected
            _ = session.page.header?.snapshot
            _ = session.page.header?.view
            _ = session.page.header?.rounds
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.observation == generation else { return }
                self.observe(generation)
                self.sync(force: false)
            }
        }
    }

    private func sync(force: Bool) {
        guard let session else { return }
        let header = session.page.header
        let before = lastSelected
        let another = header?.snapshot != lastSnapshot || header?.view != lastView
        let moved = force || session.revision != lastRevision || another || header?.rounds ?? 0 != lastRounds
        let picked = session.selected != before
        guard moved || picked else { return }
        if another { lineCache.clear() }
        lastRevision = session.revision
        lastSnapshot = header?.snapshot
        lastView = header?.view
        lastRounds = header?.rounds ?? 0
        lastSelected = session.selected

        guard moved else {
            for range in [before, session.selected].compactMap({ $0 }) { redraw(rows: range) }
            placeHead()
            if env.reportsElements { report() }
            return
        }
        // What is at the top keeps its place as files above it are read, and
        // under lines being opened the code they were opened from.
        let held = opening.flatMap { index.captureAnchor(ofKey: $0.hold, atViewportMinY: top) }
            ?? index.captureAnchor(atViewportMinY: top)
        index.sync(
            sections: session.fileSections.map {
                ReviewSectionInput(path: $0.path, revision: $0.revision, rowOffset: $0.rowOffset, rows: $0.rows)
            },
            showAbove: buildAbove != nil, forceRebuildAll: force, heightForRow: rowHeight)
        let digits = max(3, index.numberDigits)
        if digits != self.digits {
            self.digits = digits
            if painter != nil {
                makePainter()
                index.rebuildAll(heightForRow: rowHeight)
            }
        }
        light()
        relay(holding: held)
        arrive()
    }

    private func redraw(rows: ClosedRange<Int>) {
        let width = max(bounds.width, 1)
        guard let first = index.frame(ofGlobalRow: rows.lowerBound, width: width),
            let last = index.frame(ofGlobalRow: rows.upperBound, width: width)
        else { return }
        strips.redraw(first.union(last))
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        if isDragging { going = nil }
        strips.cover()
        placeViews()
    }

    @objc private func pulled() {
        Task { [weak self] in
            _ = await self?.session?.refresh()?.value
            self?.refresh.endRefreshing()
        }
    }

    // MARK: - Going somewhere

    func scrollToTop() { setContentOffset(CGPoint(x: 0, y: -adjustedContentInset.top), animated: true) }

    /// Brings the row `key` names to the top, under its file's head: a
    /// file's head itself, a definition's first changed line, or a line
    /// found. A folded file opens first.
    func go(to key: String) {
        going = key
        unfolding = false
        arrive()
    }

    func reveal(_ key: String) {
        guard let row = index.rowTop(forKey: key) else { return }
        let seen = bounds.height - adjustedContentInset.top - adjustedContentInset.bottom
        setContentOffset(
            CGPoint(x: 0, y: clamped(row - adjustedContentInset.top - max(seen * 0.3, painter?.headHeight ?? 0))),
            animated: true)
    }

    private func section(of key: String) -> ReviewSectionIndex.Section? {
        let rest = key.dropFirst(2)
        return index.sections.filter { rest == $0.path || rest.hasPrefix($0.path + "/") }
            .max { $0.path.count < $1.path.count }
    }

    /// Goes to the row asked for, once the page is laid out and has it.
    private func arrive() {
        guard let key = going, let painter, let section = section(of: key) else { return }
        let folded = section.fileHead?.folded == true
        if folded, !unfolding {
            unfolding = true
            session?.fold(section.path, false)
        }
        guard !folded, !section.isLoading, let row = index.rowTop(forKey: key) else {
            // Its file, until the row is there and the page long enough to
            // bring it to the top.
            return jump(to: section.top)
        }
        going = nil
        let isHead = key.hasPrefix("f/")
        jump(to: isHead ? row : row - painter.headHeight - Self.lead)
        if !isHead { flash([key]) }
    }

    /// `y` at the top of what can be seen.
    private func jump(to y: CGFloat) {
        setContentOffset(CGPoint(x: 0, y: clamped(y - adjustedContentInset.top)), animated: false)
        strips.cover()
        placeViews()
    }

    // MARK: - The head, and the rows that are views

    private func face(_ head: ReviewFileHead, scope: [String], _ painter: ReviewPainter) -> ReviewHeadFace {
        let header = session?.page.header
        return ReviewHeadFace(
            head, scope: scope, since: header?.view == .all && (header?.rounds ?? 0) > 0, width: max(bounds.width, 1),
            height: painter.headHeight, faces: painter.faces, compact: true)
    }

    private func face(_ gap: ReviewBreak, _ painter: ReviewPainter) -> ReviewBreakFace {
        ReviewBreakFace(
            gap, width: max(bounds.width, 1), height: painter.breakHeight, faces: painter.faces, metrics: painter.metrics,
            compact: true)
    }

    private func placeHead() {
        guard let painter else { return }
        let head = index.stickyHeader(forViewportMinY: top)
        sticky.isHidden = head == nil
        guard let head else { return }
        let read = index.lineRead(atY: top + painter.headHeight)
        let scope = read.flatMap { read -> [String]? in
            guard read.file.path == head.file.path, let at = read.line.scope.map(Int.init),
                read.file.scopes.indices.contains(at)
            else { return nil }
            return read.file.scopes[at].labels
        }
        sticky.show(face(head.file, scope: scope ?? [], painter), picked: session?.isSelected(head.globalIndex) == true)
        let frame = CGRect(x: 0, y: head.y, width: max(bounds.width, 1), height: painter.headHeight)
        if sticky.frame != frame { sticky.frame = frame }
    }

    private func placeViews() {
        guard let session, painter != nil else { return }
        let width = max(bounds.width, 1)
        func visible() -> [(key: String, section: Int, frame: CGRect, comment: ReviewCommentRow)] {
            var out: [(String, Int, CGRect, ReviewCommentRow)] = []
            index.forEachVisibleItem(
                in: max(0, contentOffset.y - Self.hostedOverscan),
                maxY: contentOffset.y + bounds.height + Self.hostedOverscan, width: width
            ) { item, frame in
                guard case .row(let section, _, _, let row) = item, case .comment(let comment) = row.of else { return }
                out.append((row.key, section, frame, comment))
            }
            return out
        }
        // A comment is as tall as its words are, known once it is drawn.
        let first = visible()
        var above: CGFloat = 0
        var grew = false
        for row in first {
            let height = host(row.comment, key: row.key, session).sizeThatFits(
                in: CGSize(width: width, height: .greatestFiniteMagnitude)
            ).height
            let update = index.setMeasuredHeight(
                height, forKey: row.key, inSection: row.section, minimum: 44, heightForRow: rowHeight)
            guard update.changed else { continue }
            grew = true
            if update.oldRowTop < top { above += update.deltaHeight }
        }
        if grew {
            resize()
            shift(to: contentOffset.y + above)
            strips.redraw()
        }
        let rows = grew ? visible() : first
        for row in rows { host(row.comment, key: row.key, session).view.frame = row.frame }
        for key in comments.keys where !rows.contains(where: { $0.key == key }) {
            comments.removeValue(forKey: key)?.host.view.removeFromSuperview()
        }

        placeHead()
        let reading = index.topFilePath(forViewportMinY: top)
        if let hands, hands.reading != reading { hands.reading = reading }
        let wanted = index.prioritizedPaths(
            overlapping: contentOffset.y, maxY: contentOffset.y + bounds.height, toFetch: session.page.toFetch)
        if !wanted.isEmpty { session.prioritize(wanted) }
        if env.reportsElements { report() }
    }

    private func host(
        _ comment: ReviewCommentRow, key: String, _ session: ReviewSession
    ) -> UIHostingController<AnyView> {
        var hasher = Hasher()
        hasher.combine(comment)
        hasher.combine(env.design.name)
        hasher.combine(env.size)
        let kind = hasher.finalize()
        let there = comments[key]
        if let there, there.kind == kind { return there.host }
        let card = AnyView(
            Button { [weak self, weak session] in
                if comment.folded { session?.toggleComment(comment.id) } else { self?.touches.editComment(comment) }
            } label: {
                ReviewCommentCard(comment: comment, size: env.size)
            }
            .buttonStyle(.amuxPush)
            .accessibilityHint(comment.folded ? "Opens the comment" : "Edits the comment")
            .identified("review.comment", label: comment.text, value: ReviewWords.commentValue(comment)))
        let host = there?.host ?? hosting(card)
        if there != nil { host.rootView = dressed(card) }
        comments[key] = (kind, host)
        return host
    }

    // MARK: - Drawing

    private func draw(_ rect: CGRect, in context: CGContext) {
        guard let painter else { return }
        context.setFillColor(painter.ink.ground)
        context.fill(rect)
        guard let session else { return }
        let selected = session.selected
        let freshness = freshness
        index.forEachVisibleItem(in: rect.minY, maxY: rect.maxY, width: max(bounds.width, 1)) { item, frame in
            guard case .row(let at, let local, let global, let row) = item else { return }
            let section = index.sections[at]
            let picked = selected?.contains(global) ?? false
            switch row.of {
            case .line(let line):
                painter.draw(
                    line, key: row.key, revision: section.revision, dropping: section.dropping(local), in: frame,
                    picked: picked, fresh: fresh.contains(row.key) ? freshness : 0, context)
            case .break(let gap): painter.draw(gap, face: face(gap, painter), in: frame, hovered: nil, context)
            case .file(let head):
                painter.draw(face(head, scope: [], painter), in: frame, picked: picked, hovered: nil, context)
            case .noLines(_, let why): painter.note(ChatWords.reviewNoLines(why), in: frame, inset: 16, context)
            case .loading: painter.note(FilesWords.loading, in: frame, inset: 16, context)
            case .comment: break
            }
        }
    }

    // MARK: - Lines just opened

    private var freshness: CGFloat {
        guard !fresh.isEmpty else { return 0 }
        return max(0, 1 - CGFloat(freshSince.duration(to: .now) / Self.freshFor))
    }

    private static func lines(of section: ReviewSectionIndex.Section) -> Set<String> {
        Set(section.rows.compactMap { if case .line = $0.of { $0.key } else { nil } })
    }

    /// Lights the lines an ask opened, once they are on the page.
    private func light() {
        guard let opening, let section = index.sections.first(where: { $0.path == opening.path }) else { return }
        let new = Self.lines(of: section).subtracting(opening.before)
        guard !new.isEmpty else { return }
        self.opening = nil
        flash(new)
    }

    private func flash(_ keys: Set<String>) {
        fresh = keys
        freshSince = .now
        freshTask?.cancel()
        freshTask = Task { [weak self] in
            while !Task.isCancelled, let self, self.freshness > 0 {
                self.strips.redraw()
                try? await Task.sleep(for: .milliseconds(33))
            }
            guard !Task.isCancelled else { return }
            self?.fresh = []
            self?.strips.redraw()
        }
    }

    // MARK: - A file's head

    private func press(_ face: ReviewHeadFace, at point: CGPoint) {
        if let part = face.part(at: point) { use(part, face.file) } else { fold(face.file) }
    }

    private func fold(_ file: ReviewFileHead) {
        if !file.folded { holdHead(of: file.path) }
        session?.fold(file.path, !file.folded)
    }

    /// Brings a file's head to the top, when its rows are about to go from
    /// under the one that stayed there.
    private func holdHead(of path: String) {
        if let head = index.sectionTop(forPath: path), top > head { jump(to: head) }
    }

    private func use(_ part: ReviewHeadFace.Part, _ file: ReviewFileHead) {
        guard let session, let painter else { return }
        switch part {
        case .onlyChanges: session.onlyChanges(file.path)
        case .wholeFile:
            let read = index.lineRead(atY: top + painter.headHeight)
            touches.wholeFile(file.path, read.flatMap { $0.file.path == file.path ? $0.line.newLine : nil })
        case .read:
            selectionFeedback.selectionChanged()
            if let next = session.mark(file.path, read: !file.read) {
                go(to: "f/\(next)")
            } else if !file.read {
                holdHead(of: file.path)
            }
        }
    }

    private func comment(on file: ReviewFileHead) {
        guard let at = index.location(ofKey: "f/\(file.path)") else { return }
        touches.commentOnFile(at.globalIndex)
    }

    private func menu(for file: ReviewFileHead) -> UIMenu {
        func action(_ title: String, _ icon: AmuxIcon, _ act: @escaping (ReviewFeedView) -> Void) -> UIAction {
            UIAction(title: title, image: icon.uiImage(size: 22)) { [weak self] _ in self.map(act) }
        }
        var items = [
            action(String(localized: "Comment on the File"), .messageSquareText) { $0.comment(on: file) },
            action(
                file.folded ? String(localized: "Show Changes") : String(localized: "Fold"),
                file.folded ? .chevronDown : .chevronRight
            ) { $0.fold(file) },
        ]
        if file.status != .deleted {
            items.append(action(ChatWords.reviewWholeFile, .fileText) { $0.use(.wholeFile, file) })
        }
        items.append(action(String(localized: "Copy Path"), .copy) { _ in UIPasteboard.general.string = file.path })
        return UIMenu(children: items)
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let at = index.row(atY: location.y),
            case .file(let head) = index.sections[at.sectionIndex].rows[at.localIndex].of
        else { return nil }
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in self?.menu(for: head) }
    }

    private func open(_ lines: ReviewLines, of path: String) {
        guard let section = index.sections.first(where: { $0.path == path }) else { return }
        opening = (path, lines.hold, Self.lines(of: section))
        session?.open(lines, of: path)
    }

    // MARK: - Touches

    private func isOverView(_ point: CGPoint) -> Bool {
        if !sticky.isHidden, sticky.frame.contains(point) { return true }
        guard let hit = hosted.hitTest(point, with: nil) else { return false }
        return hit !== hosted
    }

    private func line(at point: CGPoint) -> ReviewSectionIndex.RowLocation? {
        guard let at = index.row(atY: point.y),
            case .line = index.sections[at.sectionIndex].rows[at.localIndex].of
        else { return nil }
        return at
    }

    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        let point = recognizer.location(in: self)
        if recognizer === hold { return !isOverView(point) && line(at: point) != nil }
        if recognizer === tap { return !isOverView(point) }
        return super.gestureRecognizerShouldBegin(recognizer)
    }

    func gestureRecognizer(
        _ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
    ) -> Bool {
        recognizer === tap && other === panGestureRecognizer
    }

    @objc private func tapped(_ gesture: UITapGestureRecognizer) {
        let point = gesture.location(in: self)
        guard let painter, let at = index.row(atY: point.y) else { return }
        let section = index.sections[at.sectionIndex]
        let local = CGPoint(x: point.x, y: point.y - section.top - section.localTops[at.localIndex])
        switch section.rows[at.localIndex].of {
        case .file(let head): press(face(head, scope: [], painter), at: local)
        case .line: touches.tapLine(at.globalIndex)
        case .break(let gap):
            if let item = face(gap, painter).item(at: local) { open(item.lines, of: gap.path) }
        case .comment, .loading, .noLines: break
        }
    }

    @objc private func held(_ gesture: UILongPressGestureRecognizer) {
        let point = gesture.location(in: self)
        switch gesture.state {
        case .began:
            endDrag()
            guard let at = line(at: point) else { return }
            dragSection = at.sectionIndex
            dragReached = at.globalIndex
            dragFinger = point.y - contentOffset.y
            selectionFeedback.selectionChanged()
            session?.select(at.globalIndex)
            runAtEdge()
        case .changed:
            guard dragSection != nil else { return }
            dragFinger = point.y - contentOffset.y
            reach(point.y)
            runAtEdge()
        case .ended, .cancelled, .failed: endDrag()
        default: break
        }
    }

    private func reach(_ y: CGFloat) {
        guard let dragSection, let at = index.codeLine(atY: y, withinSection: dragSection), at.globalIndex != dragReached
        else { return }
        dragReached = at.globalIndex
        session?.extend(to: at.globalIndex)
    }

    private var edgeSpeed: CGFloat {
        guard let dragFinger, dragSection != nil else { return 0 }
        return SelectionDrag.speed(
            at: dragFinger, top: adjustedContentInset.top,
            bottom: bounds.height - adjustedContentInset.bottom - footHeight)
    }

    private func runAtEdge() {
        guard edgeScroll == nil, edgeSpeed != 0 else { return }
        edgeScroll = Task { [weak self] in
            var last = ContinuousClock.now
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(16))
                guard let self, let finger = self.dragFinger, self.edgeSpeed != 0 else { break }
                let now = ContinuousClock.now
                let next = self.clamped(self.contentOffset.y + self.edgeSpeed * CGFloat((now - last) / .seconds(1)))
                last = now
                guard abs(next - self.contentOffset.y) >= 0.5 else { break }
                self.setContentOffset(CGPoint(x: 0, y: next), animated: false)
                self.reach(next + finger)
            }
            if !Task.isCancelled { self?.edgeScroll = nil }
        }
    }

    private func endDrag() {
        edgeScroll?.cancel()
        edgeScroll = nil
        dragSection = nil
        dragReached = nil
        dragFinger = nil
    }

    // MARK: - VoiceOver, and what a driver reads

    /// What a drawn row says of itself.
    private struct Said {
        var identifier: String
        var label: String
        var value: String?
        /// Where it differs from what VoiceOver says.
        var driven: String?
        var traits: UIAccessibilityTraits = []
        var actions: [(String, (ReviewFeedView) -> Void)] = []
    }

    /// What VoiceOver offers on a file's head, where it stands among the rows
    /// and where it stays at the top.
    private func actions(on head: ReviewFileHead) -> [(String, (ReviewFeedView) -> Void)] {
        var out: [(String, (ReviewFeedView) -> Void)] = [
            (head.folded ? String(localized: "Open") : String(localized: "Fold"), { $0.fold(head) }),
            (String(localized: "Comment on the File"), { $0.comment(on: head) }),
        ]
        if head.inChange {
            out.append((head.read ? ChatWords.reviewMarkUnread : ChatWords.reviewMarkRead, { $0.use(.read, head) }))
        }
        if head.opened, !head.folded { out.append((ChatWords.reviewOnlyChanges, { $0.use(.onlyChanges, head) })) }
        if head.status != .deleted { out.append((ChatWords.reviewWholeFile, { $0.use(.wholeFile, head) })) }
        return out
    }

    private func spoken(_ actions: [(String, (ReviewFeedView) -> Void)]) -> [UIAccessibilityCustomAction] {
        actions.map { name, act in
            UIAccessibilityCustomAction(name: name) { [weak self] _ in
                self.map(act)
                return true
            }
        }
    }

    private func said(_ row: ReviewRow, at global: Int) -> Said? {
        let picked = session?.isSelected(global) == true
        switch row.of {
        case .file(let head):
            var said = Said(
                identifier: "review.file", label: head.path, value: ReviewWords.headValue(head, picked: picked),
                traits: picked ? [.button, .selected] : [.button])
            said.actions = actions(on: head)
            return said
        case .line(let line):
            let number = (line.newLine ?? line.oldLine).map { ChatWords.reviewLines(start: $0, end: $0) }
            let kind: String? = switch line.kind {
            case .added: String(localized: "added")
            case .removed: String(localized: "removed")
            case .context: nil
            }
            let lead = [number, kind].compactMap { $0 }.joined(separator: ", ")
            return Said(
                identifier: "review.line.\(row.key)", label: lead.isEmpty ? line.text : "\(lead): \(line.text)",
                value: [line.commented ? "commented" : nil, picked ? "selected" : nil].compactMap { $0 }
                    .joined(separator: " "),
                driven: line.text, traits: picked ? [.selected] : [],
                actions: [(String(localized: "Select line"), { $0.touches.tapLine(global) })])
        case .break(let gap):
            guard let painter else { return nil }
            let items = face(gap, painter).items
            return Said(
                identifier: "review.break",
                label: ([gap.scope.last, ChatWords.lines(gap.hidden)].compactMap { $0 }).joined(separator: ", "),
                value: gap.loading ? "loading" : items.map { "\($0.part)" }.joined(separator: " "),
                actions: items.map { item in (item.help, { $0.open(item.lines, of: gap.path) }) })
        case .loading: return Said(identifier: "review.loading", label: FilesWords.loading)
        case .noLines(_, let why): return Said(identifier: "review.noLines", label: ChatWords.reviewNoLines(why))
        case .comment(let comment):
            return Said(identifier: "review.comment", label: comment.text, value: ReviewWords.commentValue(comment))
        }
    }

    override var isAccessibilityElement: Bool {
        get { false }
        set {}
    }

    override var accessibilityElements: [Any]? {
        get {
            guard session != nil else { return nil }
            var out: [Any] = []
            var seen: Set<String> = []
            if let above = aboveHost?.view { out.append(above) }
            if !sticky.isHidden {
                sticky.accessibilityCustomActions = sticky.face.map { spoken(actions(on: $0.file)) }
                out.append(sticky)
            }
            index.forEachVisibleItem(
                in: contentOffset.y, maxY: contentOffset.y + bounds.height, width: max(bounds.width, 1)
            ) { item, frame in
                guard case .row(_, _, let global, let row) = item else { return }
                if let comment = comments[row.key] {
                    out.append(comment.host.view as Any)
                    return
                }
                guard let said = said(row, at: global) else { return }
                seen.insert(row.key)
                let element = cachedElements[row.key] ?? UIAccessibilityElement(accessibilityContainer: self)
                cachedElements[row.key] = element
                element.accessibilityIdentifier = said.identifier
                element.accessibilityLabel = said.label
                element.accessibilityValue = said.value
                element.accessibilityTraits = said.traits
                element.accessibilityFrameInContainerSpace = frame
                element.accessibilityCustomActions = spoken(said.actions)
                out.append(element)
            }
            if cachedElements.count > seen.count + 64 { cachedElements = cachedElements.filter { seen.contains($0.key) } }
            return out
        }
        set {}
    }

    private func report() {
        guard let reported, let session else { return }
        var items: [IdentifiedElement] = []
        func add(_ identifier: String, _ label: String?, _ value: String?, _ frame: CGRect) {
            if let prefix = env.reportedPrefix, !identifier.hasPrefix(prefix) { return }
            items.append(
                IdentifiedElement(
                    identifier: identifier, label: label, value: value,
                    frame: env.reportsGeometry ? convert(frame, to: nil) : .zero, enabled: true))
        }
        if let above = aboveHost?.view, above.frame.maxY > contentOffset.y {
            if let header = session.page.header, header.views.count > 1 {
                add("review.views", ChatWords.reviewView(header.view), header.view.rawValue, above.frame)
            }
            for banner in session.page.banners { add("review.banner", ChatWords.reviewBanner(banner), nil, above.frame) }
            if let empty = session.page.empty {
                add("review.empty", ChatWords.reviewEmpty(empty), empty.rawValue, above.frame)
            }
        }
        if !sticky.isHidden, let face = sticky.face {
            add("review.file.sticky", face.file.path, sticky.accessibilityValue, sticky.frame)
        }
        index.forEachVisibleItem(
            in: contentOffset.y, maxY: contentOffset.y + bounds.height, width: max(bounds.width, 1)
        ) { item, frame in
            guard case .row(_, _, let global, let row) = item, let said = said(row, at: global) else { return }
            add(said.identifier, said.driven ?? said.label, said.value, frame)
        }
        reported.elements = items
    }
}

// MARK: - In SwiftUI

struct ReviewFeed: UIViewRepresentable {
    let session: ReviewSession
    let env: ReviewHostEnvironment
    let aboveSignature: Int
    let footHeight: CGFloat
    let hands: ReviewHands
    let reported: ReportedElements
    let touches: ReviewTouches
    /// What stands over the files; nil when nothing does.
    let above: (() -> AnyView)?

    func makeUIView(context: Context) -> ReviewFeedView {
        let view = ReviewFeedView(env: env)
        update(view)
        return view
    }

    func updateUIView(_ view: ReviewFeedView, context: Context) { update(view) }

    private func update(_ view: ReviewFeedView) {
        view.update(
            session: session, env: env, aboveSignature: aboveSignature, footHeight: footHeight, hands: hands,
            reported: reported, touches: touches, above: above)
    }
}

// MARK: - Code among views

/// Lines of code and the breaks among them, painted as the review paints
/// them, to be read where they are: under a comment, or in a round that was
/// sent.
struct PaintedRows: UIViewRepresentable {
    let rows: [ReviewRow]
    let size: CGFloat
    /// The columns of indentation left out of every line.
    let dropping: Int
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type

    init(_ rows: [ReviewRow], size: CGFloat, dropping: Int) {
        self.rows = rows
        self.size = size
        self.dropping = dropping
    }

    init(code: [ReviewCodeLine], size: CGFloat) {
        self.init(
            code.enumerated().map { ReviewRow(key: "\($0.offset)", of: .line($0.element)) }, size: size,
            dropping: CodeWrap.shared(code.lazy.map(\.text)))
    }

    func makeUIView(context: Context) -> PaintedRowsView { PaintedRowsView() }

    func updateUIView(_ view: PaintedRowsView, context: Context) {
        view.show(rows, size: size, dropping: dropping, design: design, type: type)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: PaintedRowsView, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite else { return nil }
        return CGSize(width: width, height: uiView.height(forWidth: width))
    }
}

final class PaintedRowsView: UIView {
    private var rows: [ReviewRow] = []
    private var size: CGFloat = 0
    private var design: Design?
    private var type = DynamicTypeSize.large
    private let lineCache = ReviewLineCache()
    private var dropping = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        contentMode = .redraw
        isAccessibilityElement = true
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: PaintedRowsView, _) in self.setNeedsDisplay() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ rows: [ReviewRow], size: CGFloat, dropping: Int, design: Design, type: DynamicTypeSize) {
        guard self.rows != rows || self.size != size || self.design?.name != design.name || self.type != type else { return }
        self.rows = rows
        self.size = size
        self.design = design
        self.type = type
        self.dropping = dropping
        accessibilityLabel = rows.compactMap { if case .line(let line) = $0.of { line.text } else { nil } }
            .joined(separator: "\n")
        lineCache.clear()
        setNeedsDisplay()
    }

    private func painter(width: CGFloat) -> ReviewPainter? {
        guard let design else { return nil }
        let most = rows.compactMap { row -> UInt32? in
            if case .line(let line) = row.of { max(line.newLine ?? 0, line.oldLine ?? 0) } else { nil }
        }.max()
        return .phone(
            width: width, size: size, digits: max(3, String(most ?? 0).count), design: design, type: type,
            traits: traitCollection, lines: lineCache)
    }

    private func height(_ row: ReviewRow, _ painter: ReviewPainter) -> CGFloat {
        painter.height(of: row, measured: nil, dropping: dropping, unmeasured: 0)
    }

    func height(forWidth width: CGFloat) -> CGFloat {
        guard let painter = painter(width: width) else { return 0 }
        return rows.reduce(0) { $0 + height($1, painter) }
    }

    override func draw(_ rect: CGRect) {
        guard let painter = painter(width: bounds.width), let context = UIGraphicsGetCurrentContext() else { return }
        context.setFillColor(painter.ink.ground)
        context.fill(rect)
        var y: CGFloat = 0
        for row in rows {
            let frame = CGRect(x: 0, y: y, width: bounds.width, height: height(row, painter))
            y = frame.maxY
            guard frame.intersects(rect) else { continue }
            switch row.of {
            case .line(let line):
                painter.draw(line, key: row.key, revision: 1, dropping: dropping, in: frame, picked: false, context)
            case .break(let gap):
                let face = ReviewBreakFace(
                    gap, width: frame.width, height: frame.height, faces: painter.faces, metrics: painter.metrics,
                    compact: true)
                painter.draw(gap, face: face, in: frame, hovered: nil, context)
            case .noLines(_, let why): painter.note(ChatWords.reviewNoLines(why), in: frame, inset: 16, context)
            case .file, .comment, .loading: break
            }
        }
    }
}
