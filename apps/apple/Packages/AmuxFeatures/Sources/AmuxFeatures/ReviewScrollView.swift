import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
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
    /// Brings a row into what the keyboard leaves of the page.
    func reveal(_ key: String) { view?.reveal(key) }
}

/// What the rows are drawn with.
struct ReviewHostEnvironment: Equatable {
    let design: Design
    let size: CGFloat
    let contentSizeCategory: UIContentSizeCategory
}

// MARK: - The rows

/// A review's rows. Code, breaks, files' heads and notices are drawn; the
/// comments among them, and what stands above them, are native UIKit views.
/// It tells the core which files are on screen, to be read first, and follows
/// jumps from the core.
@MainActor
final class ReviewFeedView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate,
    UIContextMenuInteractionDelegate
{
    private static let hostedOverscan: CGFloat = 120
    private static let unmeasuredComment: CGFloat = 72
    /// How long lines just opened stay lit.
    private static let freshFor = Duration.milliseconds(1100)
    /// How long the scroll rests before telling the core where the reader is.
    private static let rest = Duration.milliseconds(120)

    private let hosted = UIView(frame: .zero)
    private let sticky = ReviewStickyHead(frame: .zero)
    private let refresh = UIRefreshControl()
    private let selectionFeedback = UISelectionFeedbackGenerator()
    private lazy var strips = CodeStrips(self) { [weak self] context, rect in self?.draw(rect, in: context) }

    var onPinch: ((CGFloat) -> Void)?

    private var chat: ChatMirror?
    private var id: ChatId?
    private var page: ReviewPageView?
    private var phone: PhoneDoing?
    private var env: ReviewHostEnvironment
    private(set) var index = ReviewSectionIndex(bottomPadding: 96, dropsSharedIndent: true)
    private let lineCache = ReviewLineCache()
    private var painter: ReviewPainter?
    private var digits = 4
    private var cachedElements: [String: UIAccessibilityElement] = [:]

    private weak var hands: ReviewHands?
    private var hasAbove = false
    private var aboveSignature = 0
    var footHeight: CGFloat = 0

    // The rows that are native UIKit views.
    private var aboveView: ReviewAboveView?
    private var comments: [String: (kind: Int, button: AmuxButton, card: ReviewCommentCardView)] = [:]

    private var tap: UITapGestureRecognizer!
    private var hold: UILongPressGestureRecognizer!

    // Incremental section revision cache.
    private var known: [String: (rows: [ReviewRow], revision: UInt64)] = [:]
    private var revisions: UInt64 = 0
    private var places: [String: Int] = [:]
    private var laid: [(String, UInt64)] = []
    private var selected: ClosedRange<Int>?

    // What the rows were last drawn from.
    private var lastSnapshot: String?
    private var lastView: ReviewView?
    private var lastRounds: UInt32 = 0
    private var lastComments: [ReviewCommentOffers] = []
    private var lastWidth: CGFloat = 0

    /// The core's last jump, once gone to, and the one waiting for its row.
    private var goneTo: UInt64 = 0
    private var waitingJump: ReviewJump?
    /// Where the reader was last said to be, so the same is not said again.
    private var said: (at: ReviewSpot?, files: [String], jump: UInt64)?
    private var resting: Task<Void, Never>?

    /// Lines being opened in a file: the row that keeps its place, and the
    /// lines shown before, so the new ones can be lit.
    private var opening: (path: String, hold: String, before: Set<String>)?
    private var freshOverlays: [UIView] = []
    private var settleDeadline: ContinuousClock.Instant?

    // Drawing a selection with a held finger.
    private var dragSection: Int?
    private var dragReached: Int?
    private var dragFinger: CGFloat?
    private var edgeScroll: Task<Void, Never>?

    init(env: ReviewHostEnvironment) {
        self.env = env
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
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
        hold.minimumPressDuration = ReviewScreenController.hold
        hold.delegate = self
        addGestureRecognizer(hold)
        addGestureRecognizer(CodePinch(size: { [unowned self] in self.env.size }) { [weak self] next, _ in
            CodePinch.keep(next)
            self?.onPinch?(next)
        })
        addInteraction(UIContextMenuInteraction(delegate: self))
        registerForTraitChanges([
            UITraitUserInterfaceStyle.self,
            UITraitDisplayScale.self,
            UITraitPreferredContentSizeCategory.self,
        ]) { (self: ReviewFeedView, _) in
            self.strips.rescale()
            self.paint()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    deinit {
        edgeScroll?.cancel()
        resting?.cancel()
    }

    /// Updates the feed against the latest core state and visual environment.
    func update(
        chat: ChatMirror, id: ChatId, page: ReviewPageView, phone: PhoneDoing,
        env: ReviewHostEnvironment, hasAbove: Bool, aboveSignature: Int, footHeight: CGFloat,
        hands: ReviewHands
    ) {
        hands.view = self
        self.hands = hands
        self.phone = phone
        self.id = id
        self.page = page
        self.footHeight = footHeight
        self.hasAbove = hasAbove

        let restyled = self.env != env
        self.env = env
        if restyled { repaint() }
        let aboveChanged = self.aboveSignature != aboveSignature || hasAbove != (aboveView != nil)
        self.aboveSignature = aboveSignature
        layAbove(changed: restyled || aboveChanged)

        let switched = self.chat !== chat
        if switched {
            self.chat = chat
            forget()
        }
        sync(force: switched || aboveChanged)
    }

    private func send(_ act: ReviewAct) {
        guard let id else { return }
        phone?.act(.review(id, act))
    }

    private func forget() {
        known.removeAll()
        places.removeAll()
        laid.removeAll()
        selected = nil
        lastSnapshot = nil
        lastView = nil
        lastRounds = 0
        lastComments = []
        goneTo = 0
        waitingJump = nil
        said = nil
        resting?.cancel()
        resting = nil
        settleDeadline = nil
        opening = nil
        clearFreshOverlays()
        endDrag()
        lineCache.clear()
        sticky.isHidden = true
        for entry in comments.values { entry.button.removeFromSuperview() }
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
            width: max(bounds.width, 1), size: env.size, digits: digits, design: env.design,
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
                settle()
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
        guard hasAbove, let page else {
            aboveView?.removeFromSuperview()
            aboveView = nil
            if index.setAboveHeight(0) { resize() }
            return
        }
        let view: ReviewAboveView
        if let existing = aboveView {
            view = existing
            if changed { configureAbove(view, page: page) }
        } else {
            let created = ReviewAboveView(design: env.design)
            created.translatesAutoresizingMaskIntoConstraints = true
            configureAbove(created, page: page)
            hosted.addSubview(created)
            aboveView = created
            view = created
        }
        let width = max(bounds.width, 320)
        let height = view.preferredHeight(forWidth: width)
        view.frame = CGRect(x: 0, y: 0, width: width, height: height)
        view.layoutIfNeeded()
        if index.setAboveHeight(height) { resize() }
    }

    private func configureAbove(_ view: ReviewAboveView, page: ReviewPageView) {
        view.configure(
            page: page,
            onSelectView: { [weak self] selected in
                self?.send(.view(selected))
            },
            onBannerAction: { [weak self] banner in
                guard let self, let currentPage = self.page else { return }
                switch banner {
                case .changedSinceYouStarted, .changedSince, .snapshotFailed:
                    self.phone?.press(currentPage.refresh)
                default:
                    break
                }
            }
        )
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

    private func sync(force: Bool) {
        guard let chat, let page else { return }
        let header = page.header
        let another = header?.snapshot != lastSnapshot || header?.view != lastView
        if another { lineCache.clear() }
        let sections = sections(chat.review)
        let laid = sections.map { ($0.path, $0.revision) }
        let picked = page.picked.flatMap { picked -> ClosedRange<Int>? in
            guard let first = places[picked.first], let last = places[picked.last] else { return nil }
            return min(first, last)...max(first, last)
        }
        let before = selected
        let rowsChanged = force || !laid.elementsEqual(self.laid, by: { $0 == $1 }) || another
            || header?.rounds ?? 0 != lastRounds
        let pickChanged = picked != before
        let commentsChanged = page.comments != lastComments

        self.laid = laid
        lastSnapshot = header?.snapshot
        lastView = header?.view
        lastRounds = header?.rounds ?? 0
        selected = picked
        lastComments = page.comments

        if rowsChanged {
            let held = opening.flatMap { index.captureAnchor(ofKey: $0.hold, atViewportMinY: top) }
                ?? index.captureAnchor(atViewportMinY: top)
            index.sync(
                sections: sections, showAbove: hasAbove, forceRebuildAll: force, heightForRow: rowHeight)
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
        } else if pickChanged {
            for range in [before, picked].compactMap({ $0 }) { redraw(rows: range) }
            placeHead()
        }
        if commentsChanged, !rowsChanged {
            placeViews()
        }
        if let jump = page.jump, jump.n > goneTo { waitingJump = jump }
        arrive()
        if rowsChanged { settle() }
    }

    private func redraw(rows: ClosedRange<Int>) {
        let width = max(bounds.width, 1)
        guard let first = index.frame(ofGlobalRow: rows.lowerBound, width: width),
            let last = index.frame(ofGlobalRow: rows.upperBound, width: width)
        else { return }
        strips.redraw(first.union(last))
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        if isDragging { waitingJump = nil }
        strips.cover()
        placeViews()
        settle()
    }

    @objc private func pulled() {
        if let offer = page?.refresh { phone?.press(offer) }
        refresh.endRefreshing()
    }

    // MARK: - Where the reader is & jumps

    func scrollToTop() { setContentOffset(CGPoint(x: 0, y: -adjustedContentInset.top), animated: true) }

    func reveal(_ key: String) {
        guard let row = index.rowTop(forKey: key) else { return }
        let seen = bounds.height - adjustedContentInset.top - adjustedContentInset.bottom
        setContentOffset(
            CGPoint(x: 0, y: clamped(row - adjustedContentInset.top - max(seen * 0.3, painter?.headHeight ?? 0))),
            animated: true)
    }

    private func settle() {
        let deadline = ContinuousClock.now + Self.rest
        settleDeadline = deadline
        guard resting == nil else { return }
        resting = Task { @MainActor [weak self] in
            while let self, !Task.isCancelled, let target = self.settleDeadline {
                let remaining = ContinuousClock.now.duration(to: target)
                if remaining <= .zero {
                    self.settleDeadline = nil
                    self.resting = nil
                    self.tellReading()
                    return
                }
                try? await Task.sleep(for: remaining)
            }
            self?.resting = nil
        }
    }

    private func tellReading() {
        guard let painter, page != nil else { return }
        let files = index.sectionRange(overlapping: contentOffset.y, maxY: contentOffset.y + bounds.height).map { range in
            index.sections[range].map(\.path).filter { !$0.isEmpty }
        } ?? []
        let at = spot(atTop: top, head: painter.headHeight)
        if let said, said.at == at, said.files == files, said.jump == goneTo { return }
        said = (at, files, goneTo)
        send(.reading(at: at, files: files, jump: goneTo))
    }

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
        self.jump(to: rowTop - CGFloat(jump.below) - (isHead ? 0 : painter.headHeight))
        if !isHead { flash(run(from: row.key), in: section) }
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

    /// `y` at the top of what can be seen.
    private func jump(to y: CGFloat) {
        setContentOffset(CGPoint(x: 0, y: clamped(y - adjustedContentInset.top)), animated: false)
        strips.cover()
        placeViews()
    }

    // MARK: - The head, and the rows that are views

    private func face(_ head: ReviewFileHead, scope: [String], _ painter: ReviewPainter) -> ReviewHeadFace {
        let header = page?.header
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
        sticky.show(
            face(head.file, scope: scope ?? [], painter),
            picked: selected?.contains(head.globalIndex) == true)
        let frame = CGRect(x: 0, y: head.y, width: max(bounds.width, 1), height: painter.headHeight)
        if sticky.frame != frame { sticky.frame = frame }
    }

    private func placeViews() {
        guard painter != nil else { return }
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
        // A comment is as tall as its words are, known once it is measured.
        let first = visible()
        var above: CGFloat = 0
        var grew = false
        for row in first {
            let entry = commentEntry(row.comment, key: row.key)
            let height = entry.card.preferredHeight(forWidth: width)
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
        for row in rows {
            let entry = commentEntry(row.comment, key: row.key)
            if entry.button.frame != row.frame {
                entry.button.frame = row.frame
                entry.button.layoutIfNeeded()
            }
        }
        for key in comments.keys where !rows.contains(where: { $0.key == key }) {
            comments.removeValue(forKey: key)?.button.removeFromSuperview()
        }

        placeHead()
        let reading = index.topFilePath(forViewportMinY: top)
        if let hands, hands.reading != reading { hands.reading = reading }
    }

    private func commentEntry(
        _ comment: ReviewCommentRow, key: String
    ) -> (kind: Int, button: AmuxButton, card: ReviewCommentCardView) {
        let editOffer = page?.comments.first(where: { $0.id == comment.id })?.edit
        var hasher = Hasher()
        hasher.combine(comment)
        hasher.combine(env.design.name)
        hasher.combine(env.size)
        hasher.combine(env.contentSizeCategory)
        hasher.combine(editOffer?.ready != nil)
        let kind = hasher.finalize()
        if let there = comments[key], there.kind == kind { return there }

        let card: ReviewCommentCardView
        let button: AmuxButton
        if let existing = comments[key] {
            card = existing.card
            button = existing.button
        } else {
            card = ReviewCommentCardView(design: env.design)
            button = AmuxButton(
                identifier: "review.comment",
                label: comment.text,
                style: .push,
                design: env.design,
                content: card
            )
            button.translatesAutoresizingMaskIntoConstraints = true
            hosted.addSubview(button)
        }
        card.configure(comment: comment, size: env.size)
        button.accessibilityLabel = comment.text
        button.accessibilityValue = ReviewWords.commentValue(comment)
        button.accessibilityHint = comment.folded
            ? String(localized: "Opens the comment")
            : String(localized: "Edits the comment")
        button.onTap = { [weak self] in
            guard let self else { return }
            if comment.folded {
                self.send(.toggle(comment.id))
            } else if let edit = self.page?.comments.first(where: { $0.id == comment.id })?.edit, edit.ready != nil {
                self.phone?.press(edit)
                self.reveal(key)
            }
        }
        let entry = (kind, button, card)
        comments[key] = entry
        return entry
    }

    // MARK: - Drawing

    private func draw(_ rect: CGRect, in context: CGContext) {
        guard let painter else { return }
        context.setFillColor(painter.ink.ground)
        context.fill(rect)
        let selected = selected
        index.forEachVisibleItem(in: rect.minY, maxY: rect.maxY, width: max(bounds.width, 1)) { item, frame in
            guard case .row(let at, let local, let global, let row) = item else { return }
            let section = index.sections[at]
            let picked = selected?.contains(global) ?? false
            switch row.of {
            case .line(let line):
                painter.draw(
                    line, key: row.key, revision: section.revision, dropping: section.dropping(local), in: frame,
                    picked: picked, fresh: 0, context)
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

    private static func lines(of section: ReviewSectionIndex.Section) -> Set<String> {
        Set(section.rows.compactMap { if case .line = $0.of { $0.key } else { nil } })
    }

    /// Lights the lines an ask opened, once they are on the page.
    private func light() {
        guard let opening, let section = index.sections.first(where: { $0.path == opening.path }) else { return }
        let new = Self.lines(of: section).subtracting(opening.before)
        guard !new.isEmpty else { return }
        self.opening = nil
        flash(new, in: section)
    }

    private func clearFreshOverlays() {
        for view in freshOverlays {
            view.layer.removeAllAnimations()
            view.removeFromSuperview()
        }
        freshOverlays.removeAll()
    }

    private func flash(_ keys: Set<String>, in section: ReviewSectionIndex.Section) {
        clearFreshOverlays()
        guard !keys.isEmpty else { return }
        let width = max(bounds.width, 1)
        var bands: [CGRect] = []
        for (localIndex, row) in section.rows.enumerated() where keys.contains(row.key) {
            let y = section.top + section.localTops[localIndex]
            let h = section.localHeights[localIndex]
            guard h > 0 else { continue }
            let rect = CGRect(x: 0, y: y, width: width, height: h)
            if let last = bands.last, abs(last.maxY - rect.minY) <= 0.5 {
                bands[bands.count - 1] = last.union(rect)
            } else {
                bands.append(rect)
            }
        }
        guard !bands.isEmpty else { return }
        let dark = traitCollection.userInterfaceStyle == .dark
        let tint = env.design.ink.uiColor.withAlphaComponent(dark ? 0.14 : 0.08)
        let views = bands.map { rect -> UIView in
            let overlay = UIView(frame: rect)
            overlay.backgroundColor = tint
            overlay.isUserInteractionEnabled = false
            insertSubview(overlay, belowSubview: sticky)
            return overlay
        }
        freshOverlays = views
        let duration = Double(Self.freshFor.components.seconds)
            + Double(Self.freshFor.components.attoseconds) / 1e18
        UIView.animate(
            withDuration: duration,
            delay: 0,
            options: [.curveLinear, .allowUserInteraction],
            animations: {
                for overlay in views { overlay.alpha = 0 }
            },
            completion: { [weak self] _ in
                for overlay in views { overlay.removeFromSuperview() }
                self?.freshOverlays.removeAll { candidate in views.contains { $0 === candidate } }
            }
        )
    }

    // MARK: - A file's head

    private func press(_ face: ReviewHeadFace, at point: CGPoint) {
        if let part = face.part(at: point) { use(part, face.file) } else { fold(face.file) }
    }

    private func fold(_ file: ReviewFileHead) {
        if !file.folded { holdHead(of: file.path) }
        send(.fold(path: file.path, folded: !file.folded))
    }

    /// Brings a file's head to the top, when its rows are about to go from
    /// under the one that stayed there.
    private func holdHead(of path: String) {
        if let head = index.sectionTop(forPath: path), top > head { jump(to: head) }
    }

    private func use(_ part: ReviewHeadFace.Part, _ file: ReviewFileHead) {
        guard let painter else { return }
        switch part {
        case .onlyChanges:
            send(.onlyChanges(file.path))
        case .comment:
            comment(on: file)
        case .wholeFile:
            guard let id else { return }
            let line = index.lineLeft(atY: top + painter.headHeight, in: file.path)
            phone?.act(.files(.agent(id), .openChanged(path: file.path, line: line)))
        case .read:
            selectionFeedback.selectionChanged()
            if !file.read { holdHead(of: file.path) }
            send(.read(path: file.path, read: !file.read))
        }
    }

    private func comment(on file: ReviewFileHead) {
        send(.commentOn("f/\(file.path)"))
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
        items.append(action(String(localized: "Copy Path"), .copy) { $0.phone?.copy(file.path) })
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
        send(.lines(path: path, start: lines.start, end: lines.end))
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
        let row = section.rows[at.localIndex]
        let local = CGPoint(x: point.x, y: point.y - section.top - section.localTops[at.localIndex])
        switch row.of {
        case .file(let head): press(face(head, scope: [], painter), at: local)
        case .line: send(.tap(row.key))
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
            let row = index.sections[at.sectionIndex].rows[at.localIndex]
            dragSection = at.sectionIndex
            dragReached = at.globalIndex
            dragFinger = point.y - contentOffset.y
            selectionFeedback.selectionChanged()
            send(.select(row.key))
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
        let row = index.sections[at.sectionIndex].rows[at.localIndex]
        send(.extend(row.key))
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

    // MARK: - VoiceOver

    /// What a drawn row says of itself.
    private struct Said {
        var identifier: String
        var label: String
        var value: String?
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
        let picked = selected?.contains(global) == true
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
                traits: picked ? [.selected] : [],
                actions: [(String(localized: "Select line"), { $0.send(.tap(row.key)) })])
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
            guard page != nil else { return nil }
            var out: [Any] = []
            var seen: Set<String> = []
            if let above = aboveView { out.append(above) }
            if !sticky.isHidden {
                sticky.accessibilityCustomActions = sticky.face.map { spoken(actions(on: $0.file)) }
                out.append(sticky)
            }
            index.forEachVisibleItem(
                in: contentOffset.y, maxY: contentOffset.y + bounds.height, width: max(bounds.width, 1)
            ) { item, frame in
                guard case .row(_, _, let global, let row) = item else { return }
                if let comment = comments[row.key] {
                    out.append(comment.button)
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
}

// MARK: - Code among views

/// Lines of code and the breaks among them, painted as the review paints
/// them, to be read where they are: under a comment, or in a round that was
/// sent.
final class PaintedRowsView: UIView {
    private var rows: [ReviewRow] = []
    private var size: CGFloat = 0
    private var design: Design?
    private let lineCache = ReviewLineCache()
    private var dropping = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        contentMode = .redraw
        isAccessibilityElement = true
        registerForTraitChanges([
            UITraitUserInterfaceStyle.self,
            UITraitPreferredContentSizeCategory.self,
        ]) { (self: PaintedRowsView, _) in
            self.lineCache.clear()
            self.setNeedsDisplay()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ rows: [ReviewRow], size: CGFloat, dropping: Int, design: Design) {
        guard self.rows != rows || self.size != size || self.design?.name != design.name || self.dropping != dropping else {
            return
        }
        self.rows = rows
        self.size = size
        self.design = design
        self.dropping = dropping
        accessibilityLabel = rows.compactMap { if case .line(let line) = $0.of { line.text } else { nil } }
            .joined(separator: "\n")
        lineCache.clear()
        setNeedsDisplay()
    }

    func show(code: [ReviewCodeLine], size: CGFloat, design: Design) {
        let rows = code.enumerated().map { ReviewRow(key: "\($0.offset)", of: .line($0.element)) }
        show(rows, size: size, dropping: CodeWrap.shared(code.lazy.map(\.text)), design: design)
    }

    private func painter(width: CGFloat) -> ReviewPainter? {
        guard let design, width > 0 else { return nil }
        let most = rows.compactMap { row -> UInt32? in
            if case .line(let line) = row.of { max(line.newLine ?? 0, line.oldLine ?? 0) } else { nil }
        }.max()
        return .phone(
            width: width, size: size, digits: max(3, String(most ?? 0).count), design: design,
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
