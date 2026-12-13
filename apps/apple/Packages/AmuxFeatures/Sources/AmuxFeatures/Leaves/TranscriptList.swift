import AmuxCore
import AmuxDesign
import AmuxFeed
import AmuxWords
import SwiftUI
import UIKit

/// The chat's rows: a collection view that lays out only the rows in view,
/// keeps the reader's place when rows land above them, and keeps the bottom
/// while they follow the newest row.
///
/// The rows themselves stay SwiftUI: each cell hosts the same row view the
/// screen drew before, under the app's own environment carried in here. What
/// the leaf adds is the list's mechanics, which SwiftUI's stacks could not
/// give at the streaming budget: a plain stack placed every drawn row again
/// on every arrival, and a lazy one forgot the heights above the reader, so
/// no correction could hold their place.
struct TranscriptList: View {
    @Environment(\.design) private var design
    @Environment(\.photographed) private var photographed
    @Environment(\.photographedAt) private var photographedAt
    @Environment(\.reducesMotion) private var reducesMotion
    @Environment(\.reducesTransparency) private var reducesTransparency
    @Environment(\.reportsIdentifiedElements) private var reportsElements
    @Environment(\.reportedIdentifierPrefix) private var reportedPrefix
    @Environment(\.reportsIdentifiedElementGeometry) private var reportsGeometry
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.codeHighlighting) private var codeHighlighting
    @Environment(\.chatHost) private var chatHost
    @State private var reported = ReportedElements()
    let model: ChatModel
    /// What stands above the oldest row.
    let notices: [FeedNotice]
    /// This client's prompts on their way, after the newest row.
    var landings: [FeedLanding] = []
    /// Opens the chat of an agent a row's call started.
    var openAgent: @MainActor (AgentKey) -> Void = { _ in }
    /// Opens a file a row names.
    var openFile: @MainActor (FileLink) -> Void = { _ in }
    /// Opens a web link a row holds, and the menu's preview of one.
    var links = WebLinks()

    var body: some View {
        // The list fills the space under the header and the standing card
        // and is told their insets, so its content scrolls under both and
        // its bottom is the bottom the reader sees.
        GeometryReader { proxy in
            ListView(
                model: model, items: items, notices: notices, landings: landings,
                environment: CellEnvironment(
                    design: design, photographed: photographed, reducesMotion: reducesMotion,
                    reducesTransparency: reducesTransparency,
                    reportsElements: reportsElements, reportedPrefix: reportedPrefix,
                    reportsGeometry: reportsGeometry, dynamicTypeSize: dynamicTypeSize,
                    codeHighlighting: codeHighlighting, chatHost: chatHost,
                    photographedAt: photographedAt),
                revision: model.revision, toNewest: model.toNewest,
                openedAgents: model.openedAgents, groupStates: model.groupStates,
                activity: model.activity, live: model.live, ended: ended,
                subagents: model.liveSubagents, insets: proxy.safeAreaInsets, reported: reported, openAgent: openAgent, openFile: openFile,
                links: links)
            .ignoresSafeArea()
        }
        .preference(key: IdentifiedElements.self, value: reported.elements)
    }

    /// Why the agent failed, once it has: nobody asked for it to end, and
    /// the composer under it says nothing of it.
    private var ended: String? {
        guard model.activity == nil, case .exited(.failed(let why))? = model.frame?.phase else { return nil }
        return ChatWords.exited(.failed(why))
    }

    private var items: [ListItem] {
        // `sequence` is what the list watches; `ids` is read, not watched.
        _ = model.sequence
        let standing = (model.activity != nil && model.live == nil) || ended != nil
        return notices.map { .notice($0.id) } + model.ids.map { .row($0) }
            + landings.map { .landing($0.id) } + (standing ? [.activity] : [])
    }
}

/// One thing the list draws.
enum ListItem: Hashable {
    case notice(String)
    case row(String)
    /// What the agent is doing when it is not running a step of its own,
    /// at the feed's end.
    case activity
    /// A prompt on its way, drawn where it will stand once the agent has it.
    case landing(String)
}

/// The environment the screen's rows read, carried into each hosted cell:
/// a hosted cell sits under the window's traits, not under the screen's
/// environment. A row that starts reading a new key of the app's own has
/// it added here.
struct CellEnvironment: Equatable {
    var design: Design
    var photographed: Bool
    var reducesMotion: Bool
    var reducesTransparency: Bool
    var reportsElements: Bool
    var reportedPrefix: String?
    var reportsGeometry: Bool
    /// Carried in like the rest so that a change of it, in Settings or by
    /// the driving door, compares unequal and has every height measured
    /// again: the rows would redraw at the new size regardless, inside
    /// frames cached for the old one.
    var dynamicTypeSize: DynamicTypeSize
    var codeHighlighting: CodeHighlighting
    var chatHost: String
    /// The moment a photographed screen stands at, which times counting
    /// up are read against in place of this device's clock.
    var photographedAt: Date? = nil
}

/// What the native cells declare, in row order, for the driving door.
@MainActor
@Observable
final class ReportedElements {
    var elements: [IdentifiedElement] = []
}

private struct ListView: UIViewRepresentable {
    let model: ChatModel
    let items: [ListItem]
    let notices: [FeedNotice]
    let landings: [FeedLanding]
    let environment: CellEnvironment
    let revision: Int
    let toNewest: Int
    let openedAgents: [[UInt8]: OpenedAgent]
    let groupStates: [String: GroupState]
    let activity: Activity?
    let live: LiveRow?
    let ended: String?
    let subagents: GroupState
    let insets: EdgeInsets
    let reported: ReportedElements
    let openAgent: @MainActor (AgentKey) -> Void
    let openFile: @MainActor (FileLink) -> Void
    let links: WebLinks

    func makeCoordinator() -> FeedCoordinator {
        FeedCoordinator(model: model, environment: environment, reported: reported)
    }

    func makeUIView(context: Context) -> FeedView {
        context.coordinator.view
    }

    func updateUIView(_ view: FeedView, context: Context) {
        context.coordinator.openAgent = openAgent
        view.openFile = openFile
        view.links = links
        context.coordinator.update(
            items: items, notices: notices, landings: landings, environment: environment,
            revision: revision, toNewest: toNewest,
            openedAgents: openedAgents, groupStates: groupStates,
            activity: activity, live: live, ended: ended, subagents: subagents, insets: insets)
    }
}

/// The scroll view, keeping the reader's place in every layout pass.
///
/// A chat is read from its bottom. While the reader follows, the bottom is
/// kept: rows arriving, cells taking their measured height, the keyboard
/// or a card changing the space, all land with the newest row in view and
/// nothing to catch up on a frame later. In history, the row at the top of
/// the reader's view is kept where it is on screen: cells above it taking
/// their measured height move it within the rows, and the list scrolls by
/// as much in the same pass.
///
/// The rows' heights are the leaf's own (`FeedLayout`), not UIKit's
/// self-sizing: that measured on demand from estimates, kept what it
/// measured by index path, animated each result, and measured every cell on
/// screen again whenever one moved. Under the stream at the window's cap
/// that cost most of a frame per arrival, and three times a row was drawn
/// in another row's frame. Measured here, a height is known before a row
/// is placed and changes only when its row does.
final class FeedView: UICollectionView, IOSFileOpening {
    /// Opens a file a row names.
    var openFile: (FileLink) -> Void = { _ in }
    func open(file: FileLink) { openFile(file) }
    var links = WebLinks()
    func open(web url: URL) { links.open(url) }
    var previewDevice: String? { links.previewDevice }
    func openAsPreview(_ url: URL) { links.openAsPreview(url) }

    /// Whether the reader follows the newest row, read from the model at
    /// each layout rather than handed down through SwiftUI, which would
    /// arrive a turn after a drag left the bottom and pin it again meanwhile.
    var following: () -> Bool = { false }
    /// The list is moving itself to the bottom: not the reader.
    private(set) var pinning = false
    /// The reader's row before the cells are placed, and putting it back.
    var hold: (() -> FeedCoordinator.Held?)?
    var restore: ((FeedCoordinator.Held) -> Void)?
    var laidOut: (() -> Void)?

    /// None, for the rows. The list runs under the status bar, the header
    /// and the home indicator, and a hosted cell passing under them took
    /// their safe area as padding: drawn taller than the height it was
    /// measured and placed at, over the row below. Its insets are the
    /// content insets the screen hands down, never the window's.
    override var safeAreaInsets: UIEdgeInsets { .zero }

    /// Whether the list keeps the bottom itself: the reader follows and is
    /// not moving it. A reader moving the list is not pulled down, and the
    /// pass after they let go is.
    var keepsBottom: Bool {
        FeedFollowing.keepsBottom(following: following(), readerMoving: readerMoving)
    }

    /// Heights change here and nowhere else, each change with the move that
    /// answers it, before the cells are placed. Anything reading the list
    /// between two layout passes (a scroll callback above all, deciding
    /// where the reader is) finds the rows and the offset agreeing: a row
    /// above the reader measured shorter than its estimate shrinks the list
    /// and moves the offset by as much, and read apart they say the reader
    /// has passed the bottom. The bottom is likewise set before the cells
    /// are placed, so the rows at the top are never displayed on the way
    /// to it.
    override func layoutSubviews() {
        let keepsBottom = self.keepsBottom
        let held = keepsBottom ? nil : hold?()
        settle(keepingBottom: keepsBottom, holding: held)
        super.layoutSubviews()
        laidOut?()
    }

    /// Stacks the rows and keeps the place after each row measured, until
    /// none near is unmeasured; each round measures one row, so it ends.
    private func settle(keepingBottom: Bool, holding held: FeedCoordinator.Held?) {
        guard let layout = collectionViewLayout as? FeedLayout else { return }
        var changed = false
        while true {
            layout.stackIfStale()
            if keepingBottom { keepBottom() }
            if let held { restore?(held) }
            guard layout.measureRow(around: bounds, upward: keepingBottom) else { break }
            changed = true
        }
        if changed { layout.invalidateLayout() }
    }

    private func keepBottom() {
        let bottom = bottomOffset
        guard abs(contentOffset.y - bottom) > 0.5 else { return }
        pinning = true
        contentOffset.y = bottom
        pinning = false
    }

    /// Where the newest row sits at the bottom; the top when the rows fit.
    /// The layout's own size is asked, which needs no cell placed yet.
    var bottomOffset: CGFloat {
        let inset = adjustedContentInset
        let height = collectionViewLayout.collectionViewContentSize.height
        return max(-inset.top, height + inset.bottom - bounds.height)
    }

    /// How far above the bottom the reader is, in points.
    var aboveBottom: CGFloat {
        bottomOffset - contentOffset.y
    }

    /// A headline drawn under 44 points tall answers in the gaps around it: a
    /// touch that nothing drawn there takes for itself goes to the nearest
    /// headline whose target holds it. The list decides, since the gap above a
    /// row is in the cell above, and steps in a run stand too close for each
    /// to have 44 points of its own.
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard let hit = super.hitTest(point, with: event) else { return nil }
        guard !takesItsOwnTouches(hit) else { return hit }
        func distance(_ line: IOSRowHeadline) -> CGFloat {
            abs(line.convert(CGPoint(x: 0, y: line.bounds.midY), to: self).y - point.y)
        }
        return visibleCells.compactMap { $0 as? IOSFeedCell }.flatMap(\.headlines)
            .filter { $0.isUserInteractionEnabled && $0.target.contains($0.convert(point, from: self)) }
            .min { distance($0) < distance($1) } ?? hit
    }

    /// Whether a view under a touch, or one holding it within this list, is
    /// a control, words that can be selected, or a strip that scrolls.
    private func takesItsOwnTouches(_ hit: UIView) -> Bool {
        sequence(first: hit, next: \.superview).prefix { $0 !== self }
            .contains { $0 is UIControl || $0 is UIScrollView }
    }

    /// A finger on the list, or the list still moving from one. Read from
    /// the scroll view itself each time, never kept from its callbacks:
    /// UIKit skips the one that ends a movement whenever something else
    /// stops it, and a flag waiting for it stays set.
    var readerMoving: Bool {
        isTracking || isDragging || isDecelerating
    }
}

/// The rows stacked by their measured heights, one section, full width.
///
/// A row is measured when it first comes within a screen of the visible
/// rect, by the coordinator's measurer, at the start of a layout pass, and
/// stands at an estimate until then; a page that lands above the reader is
/// placed from estimates and measured as the reader scrolls up to it, the
/// list holding their place through each correction. A height is forgotten when its row's content
/// changes, when its rail's join to the row below does, when the width
/// changes, or when the environment does.
final class FeedLayout: UICollectionViewLayout {
    /// How tall an unmeasured row stands.
    static let estimate: CGFloat = 60
    /// How far beyond the visible rect rows are measured ahead of the
    /// reader, so a scroll meets measured rows.
    static let margin: CGFloat = 800

    /// Measures a row at the current width, or nil for one that cannot be
    /// measured yet.
    var measure: (ListItem) -> CGFloat? = { _ in nil }
    /// Stacked again as soon as they are set: a batch update asks for the
    /// new frames before any layout pass prepares them.
    var items: [ListItem] {
        get { stack.items }
        set { stack.set(newValue, width: width) }
    }
    private(set) var stack = FeedStack<ListItem>(estimate: FeedLayout.estimate, margin: FeedLayout.margin)
    private var width: CGFloat { collectionView?.bounds.width ?? 0 }

    func forget(_ item: ListItem) { stack.forget(item) }
    func forgetAll() { stack.forgetAll() }
    func measured(_ item: ListItem) -> Bool { stack.measured(item) }

    /// Where a row stands now, whatever has been drawn so far.
    func frame(of item: ListItem) -> CGRect? { stack.frame(of: item) }

    /// Measures the unmeasured row nearest a rect, and says whether there
    /// was one; `upward` from its bottom while the list keeps its bottom.
    /// The list's layout pass alone calls this: UIKit asks for rows at
    /// other moments, among them while a finger moves the list, and heights
    /// changing there would change under the reader with nothing to answer
    /// them.
    func measureRow(around rect: CGRect, upward: Bool) -> Bool {
        stack.measure(around: rect, upward: upward, by: measure)
    }

    override var collectionViewContentSize: CGSize {
        CGSize(width: width, height: stack.height)
    }

    override func prepare() {
        super.prepare()
        stackIfStale()
    }

    /// Stacks the rows if a height or the width changed; otherwise they
    /// stand where they stood.
    func stackIfStale() {
        stack.stackIfStale(width: width)
    }

    override func shouldInvalidateLayout(forBoundsChange newBounds: CGRect) -> Bool {
        guard let collectionView, newBounds.width != collectionView.bounds.width else { return false }
        forgetAll()
        return true
    }

    override func shouldInvalidateLayout(
        forPreferredLayoutAttributes preferredAttributes: UICollectionViewLayoutAttributes,
        withOriginalAttributes originalAttributes: UICollectionViewLayoutAttributes
    ) -> Bool {
        false
    }

    override func layoutAttributesForElements(in rect: CGRect) -> [UICollectionViewLayoutAttributes]? {
        stack.indices(meeting: rect).map(attributes(at:))
    }

    override func layoutAttributesForItem(at indexPath: IndexPath) -> UICollectionViewLayoutAttributes? {
        guard stack.frames.indices.contains(indexPath.item) else { return nil }
        return attributes(at: indexPath.item)
    }

    private func attributes(at index: Int) -> UICollectionViewLayoutAttributes {
        let attributes = UICollectionViewLayoutAttributes(forCellWith: IndexPath(item: index, section: 0))
        attributes.frame = stack.frames[index]
        return attributes
    }
}

/// The heights a chat's list measured its rows at, kept with the chat's
/// model (`ChatModel.listMemory`): the list is made again each time the
/// chat is opened, and measuring the rows on screen again was most of what
/// a reopen cost. A height holds for the width and environment it was
/// measured under, and for its row as read at that revision with that join
/// to the row below and those closing words under it: what forgets a
/// height in the list forgets it here. It holds heights only for rows the
/// chat holds, so it never outgrows the chat.
@MainActor
final class MeasuredRows {
    struct Height {
        let height: CGFloat
        let revision: Int
        let join: RailJoin?
    }

    private var width: CGFloat = 0
    private var environment: CellEnvironment?
    private var heights: [String: Height] = [:]

    func height(of id: String, width: CGFloat, environment: CellEnvironment, revision: Int, join: RailJoin?) -> CGFloat? {
        guard width == self.width, environment == self.environment, let kept = heights[id],
            kept.revision == revision, kept.join == join
        else { return nil }
        return kept.height
    }

    func keep(_ height: CGFloat, of id: String, width: CGFloat, environment: CellEnvironment, revision: Int, join: RailJoin?) {
        if width != self.width || environment != self.environment {
            self.width = width
            self.environment = environment
            heights = [:]
        }
        heights[id] = Height(height: height, revision: revision, join: join)
    }

    /// Forgets the heights of rows the chat no longer holds: a long chat
    /// drops its oldest rows, and the chat is kept far longer than any one
    /// list that draws it.
    func keep(only items: [ListItem]) {
        guard !heights.isEmpty else { return }
        var held = Set<String>(minimumCapacity: items.count)
        for case .row(let id) in items { held.insert(id) }
        guard heights.keys.contains(where: { !held.contains($0) }) else { return }
        heights = heights.filter { held.contains($0.key) }
    }
}

@MainActor
final class FeedCoordinator: NSObject, UICollectionViewDelegate {
    /// The row at the top of the reader's view and how far below the top
    /// of the list's bounds it starts.
    typealias Held = FeedStack<ListItem>.Place
    let model: ChatModel
    let view: FeedView
    /// Opens an agent a row's call started. The cells call it through the
    /// coordinator, so a cell configured before the screen handed down a
    /// newer one still reaches it.
    var openAgent: @MainActor (AgentKey) -> Void = { _ in }
    private let reported: ReportedElements
    private var dataSource: UICollectionViewDiffableDataSource<Int, ListItem>!
    private var items: [ListItem] = []
    private var notices: [String: FeedNotice] = [:]
    private var landings: [String: FeedLanding] = [:]
    /// Moves when a picture in a message on its way has its bytes at last.
    /// A message on its way is no row, so the runtime hands nothing over
    /// when they land: the list looks for them itself.
    private var landingBytes = 0
    private var awaitingLandingBytes: Task<Void, Never>?
    private var environment: CellEnvironment
    /// Whether the model asked for the newest row since the last update.
    private var jumps = FeedFollowing()
    private var revision: Int?
    /// The rail join each row was measured with.
    private var joins: [String: RailJoin] = [:]
    /// The rail join each row's cell was last drawn with. A cell can be
    /// drawn before its row is measured, and the two may read different
    /// moments: a row landing under it in between leaves the cell drawing
    /// another gap below than its measured height has room for.
    private var drawnJoins: [String: RailJoin] = [:]
    private var insets: EdgeInsets?
    private let layout = FeedLayout()
    private var theme: IOSFeedTheme
    /// One reusable scratch cell per kind for off-screen height measurement
    /// (zero UIHostingController / SwiftUI overhead).
    private var scratchCells: [IOSFeedCellKind: IOSFeedCell] = [:]
    private let measured: MeasuredRows
    /// The list is being moved by this code, not by the reader.
    private var moving = false
    /// Last observed fleet subagent maps so grid rows redraw when subagent status moves.
    private var lastOpenedAgents: [[UInt8]: OpenedAgent] = [:]
    private var lastGroupStates: [String: GroupState] = [:]
    /// What the agent is doing, and how its subagents stand, as last drawn.
    private var activity: Activity?
    private var ended: String?
    private var subagents: GroupState = .empty
    /// The row carrying the live mark: it pulses, and counts up when timed.
    private var live: LiveRow?
    /// Something on screen changed since the last reported-element publish.
    private var stale = false

    init(model: ChatModel, environment: CellEnvironment, reported: ReportedElements) {
        self.model = model
        self.environment = environment
        self.reported = reported
        self.theme = IOSFeedTheme.of(design: environment.design, dynamicTypeSize: environment.dynamicTypeSize)
        if let kept = model.listMemory as? MeasuredRows {
            measured = kept
        } else {
            measured = MeasuredRows()
            model.listMemory = measured
        }
        view = FeedView(frame: .zero, collectionViewLayout: layout)
        super.init()
        layout.measure = { [weak self] in self?.measure($0) }
        view.backgroundColor = .clear
        view.showsVerticalScrollIndicator = false
        view.showsHorizontalScrollIndicator = false
        view.alwaysBounceVertical = true
        view.keyboardDismissMode = .interactive
        view.contentInsetAdjustmentBehavior = .never
        view.topEdgeEffect.style = .soft
        view.selfSizingInvalidation = .disabled
        view.allowsSelection = false
        view.delegate = self
        view.following = { [model] in model.following }
        view.hold = { [weak self] in self?.hold() }
        view.restore = { [weak self] in self?.restore($0) }
        view.laidOut = { [weak self] in self?.publishIfStale() }

        let proseReg = UICollectionView.CellRegistration<IOSProseCell, ListItem> { [weak self] cell, _, item in
            self?.configureCell(cell, for: item)
        }
        let foldReg = UICollectionView.CellRegistration<IOSFoldLineCell, ListItem> { [weak self] cell, _, item in
            self?.configureCell(cell, for: item)
        }
        let gridReg = UICollectionView.CellRegistration<IOSGridCell, ListItem> { [weak self] cell, _, item in
            self?.configureCell(cell, for: item)
        }
        let promptReg = UICollectionView.CellRegistration<IOSPromptCell, ListItem> { [weak self] cell, _, item in
            self?.configureCell(cell, for: item)
        }
        let ruleReg = UICollectionView.CellRegistration<IOSRuleCell, ListItem> { [weak self] cell, _, item in
            self?.configureCell(cell, for: item)
        }
        let noticeReg = UICollectionView.CellRegistration<IOSNoticeCell, ListItem> { [weak self] cell, _, item in
            self?.configureCell(cell, for: item)
        }
        let activityReg = UICollectionView.CellRegistration<IOSActivityCell, ListItem> { [weak self] cell, _, item in
            self?.configureCell(cell, for: item)
        }

        dataSource = UICollectionViewDiffableDataSource(collectionView: view) { [weak self] view, path, item in
            let kind = self.map { IOSFeedCellKind.of(item, model: $0.model) } ?? .notice
            switch kind {
            case .prose: return view.dequeueConfiguredReusableCell(using: proseReg, for: path, item: item)
            case .foldLine: return view.dequeueConfiguredReusableCell(using: foldReg, for: path, item: item)
            case .grid: return view.dequeueConfiguredReusableCell(using: gridReg, for: path, item: item)
            case .prompt: return view.dequeueConfiguredReusableCell(using: promptReg, for: path, item: item)
            case .rule: return view.dequeueConfiguredReusableCell(using: ruleReg, for: path, item: item)
            case .notice: return view.dequeueConfiguredReusableCell(using: noticeReg, for: path, item: item)
            case .activity: return view.dequeueConfiguredReusableCell(using: activityReg, for: path, item: item)
            }
        }
    }

    private func scratchCell(for kind: IOSFeedCellKind) -> IOSFeedCell {
        if let existing = scratchCells[kind] { return existing }
        let created: IOSFeedCell = switch kind {
        case .prose: IOSProseCell(frame: .zero)
        case .foldLine: IOSFoldLineCell(frame: .zero)
        case .grid: IOSGridCell(frame: .zero)
        case .prompt: IOSPromptCell(frame: .zero)
        case .rule: IOSRuleCell(frame: .zero)
        case .notice: IOSNoticeCell(frame: .zero)
        case .activity: IOSActivityCell(frame: .zero)
        }
        scratchCells[kind] = created
        return created
    }

    private func configureCell(_ cell: IOSFeedCell, for item: ListItem) {
        if case .row(let id) = item { drawnJoins[id] = join(of: id) }
        cell.backgroundConfiguration = .clear()
        applyContent(to: cell, for: item)
        if environment.reportsElements { stale = true }
    }

    private func applyContent(to cell: IOSFeedCell, for item: ListItem) {
        switch item {
        case .notice:
            (cell as? IOSNoticeCell)?.configure(notice: notice(for: item), theme: theme)
        case .activity:
            let standing = live == nil ? activity : nil
            (cell as? IOSActivityCell)?.configure(
                activity: standing, ended: ended, subagents: subagents,
                still: environment.photographed,
                at: environment.photographedAt, theme: theme)
        case .landing:
            if let landing = landing(for: item) {
                (cell as? IOSPromptCell)?.configure(
                    segments: landing.text, steered: false, landing: landing, closing: nil,
                    attachmentRevision: landingBytes, model: model, environment: environment, theme: theme)
            }
        case .row(let id):
            let rowCell = model.cell(for: id)
            guard let row = rowCell.row else {
                (cell as? IOSNoticeCell)?.configure(notice: nil, theme: theme)
                return
            }
            let attRev = rowCell.attachmentRevision
            switch cell {
            case let prose as IOSProseCell:
                prose.configure(row: row, model: model, attachmentRevision: attRev, environment: environment, theme: theme)
            case let fold as IOSFoldLineCell:
                fold.configure(row: row, host: environment.chatHost, theme: theme) { [weak self] in
                    if let turn = row.foldedTurn { self?.model.toggleTurn(turn, at: row.id) }
                }
            case let prompt as IOSPromptCell:
                if case .prompt(let text, let steered) = row.kind {
                    prompt.configure(
                        segments: text, steered: steered, landing: nil, closing: row.closing,
                        expanded: model.isExpanded(id), toggle: { [weak model] in model?.toggle(id) },
                        attachmentRevision: attRev, model: model, environment: environment, theme: theme)
                }
            case let rule as IOSRuleCell:
                switch row.kind {
                case .compaction(let before, let after, let automatic, let idle):
                    rule.configure(
                        kind: "compaction",
                        text: ChatWords.compaction(before: before, after: after, automatic: automatic, idle: idle),
                        theme: theme)
                case .boundary(let kind, let cause):
                    rule.configure(kind: "boundary", text: ChatWords.boundary(kind, cause: cause), theme: theme)
                default:
                    break
                }
            case let grid as IOSGridCell:
                grid.configure(
                    row: row, model: model, attachmentRevision: attRev,
                    environment: environment, theme: theme,
                    live: live?.row == id && live?.timed == true ? activity : nil,
                    pulsing: live?.row == id && live?.timed == false,
                    openAgent: { [weak self] in self?.openAgent($0) })
            case let notice as IOSNoticeCell:
                notice.configure(notice: nil, theme: theme)
            default:
                break
            }
        }
    }

    /// Returns the live on-screen native cell for `item` if it is already visible
    /// and matches `kind`, avoiding duplicate `NSTextStorage` builds while streaming.
    private func liveCell(for item: ListItem, kind: IOSFeedCellKind) -> IOSFeedCell? {
        guard let indexPath = dataSource.indexPath(for: item),
              let cell = view.cellForItem(at: indexPath) as? IOSFeedCell,
              cell.cellKind == kind
        else { return nil }
        return cell
    }

    private func measure(_ item: ListItem) -> CGFloat? {
        let width = view.bounds.width
        guard width > 0 else { return nil }
        var row: (id: String, revision: Int, join: RailJoin?)?
        if case .row(let id) = item {
            let join = join(of: id)
            joins[id] = join
            row = (id, model.cell(for: id).revision, join)
            if let row, let height = measured.height(
                of: id, width: width, environment: environment, revision: row.revision, join: join)
            {
                return height
            }
        }
        let kind = IOSFeedCellKind.of(item, model: model)
        let height: CGFloat
        if let live = liveCell(for: item, kind: kind) {
            applyContent(to: live, for: item)
            height = live.preferredHeight(forWidth: width)
        } else {
            let scratch = scratchCell(for: kind)
            applyContent(to: scratch, for: item)
            height = scratch.preferredHeight(forWidth: width)
        }
        if let row {
            measured.keep(height, of: row.id, width: width, environment: environment, revision: row.revision, join: row.join)
        }
        return height
    }

    private func notice(for item: ListItem) -> FeedNotice? {
        if case .notice(let id) = item { return notices[id] }
        return nil
    }

    private func landing(for item: ListItem) -> FeedLanding? {
        if case .landing(let id) = item { return landings[id] }
        return nil
    }

    // MARK: - What the screen hands down

    func update(
        items: [ListItem], notices: [FeedNotice], landings: [FeedLanding] = [],
        environment: CellEnvironment, revision: Int, toNewest: Int,
        openedAgents: [[UInt8]: OpenedAgent] = [:], groupStates: [String: GroupState] = [:],
        activity: Activity? = nil, live: LiveRow? = nil, ended: String? = nil,
        subagents: GroupState = .empty, insets: EdgeInsets
    ) {
        if self.insets != insets {
            let grown = insets.bottom - (self.insets?.bottom ?? insets.bottom)
            self.insets = insets
            moving = true
            view.contentInset = UIEdgeInsets(
                top: insets.top + 8, left: 0, bottom: insets.bottom, right: 0)
            // The keyboard, a notice or a taller card changing the space under
            // the rows. A reader following the newest row keeps it above
            // them, which the next layout pass does. A reader in history keeps
            // their distance from the bottom, as the rows they were reading
            // are lifted with the composer rather than covered by it; not
            // under a finger, which the rows stay with.
            if let y = FeedFollowing.offset(
                afterInsetGrew: grown, at: view.contentOffset.y, top: -view.adjustedContentInset.top,
                bottom: view.bottomOffset, following: model.following, touched: view.isTracking)
            {
                view.contentOffset.y = y
            }
            moving = false
            if model.following { view.setNeedsLayout() }
        }
        var reconfigure: [ListItem] = []
        var remeasure = false
        if environment != self.environment {
            self.environment = environment
            self.theme = IOSFeedTheme.of(design: environment.design, dynamicTypeSize: environment.dynamicTypeSize)
            reconfigure = self.items
            layout.forgetAll()
            remeasure = true
            if environment.reportsElements { stale = true }
        }
        let byId = Dictionary(uniqueKeysWithValues: notices.map { ($0.id, $0) })
        for (id, notice) in byId where self.notices[id] != nil && self.notices[id] != notice {
            reconfigure.append(.notice(id))
            layout.forget(.notice(id))
            remeasure = true
        }
        self.notices = byId
        let landingById = Dictionary(uniqueKeysWithValues: landings.map { ($0.id, $0) })
        for (id, landing) in landingById where self.landings[id] != nil && self.landings[id] != landing {
            reconfigure.append(.landing(id))
            layout.forget(.landing(id))
            remeasure = true
        }
        self.landings = landingById
        if !landingPicturesWaiting.isEmpty { awaitLandingBytes() }
        var changedRows: Set<String> = []
        if let last = self.revision, last != revision {
            // Every row read since the last layout, however many wakes
            // that took: the model stamps each cell as it reads it.
            for case .row(let id) in items where model.revision(of: id) > last {
                layout.forget(.row(id))
                changedRows.insert(id)
                reconfigure.append(.row(id))
            }
            remeasure = true
        }
        self.revision = revision
        // The live mark moved, or the activity its time counts from did: the
        // row it left and the row it reached draw again.
        if live != self.live || (live?.timed == true && activity != self.activity) {
            for id in [self.live?.row, live?.row].compactMap({ $0 }) {
                layout.forget(.row(id))
                reconfigure.append(.row(id))
                changedRows.insert(id)
            }
            self.live = live
            remeasure = true
        }
        if activity != self.activity || ended != self.ended || subagents != self.subagents {
            self.activity = activity
            self.ended = ended
            self.subagents = subagents
            if items.contains(.activity) {
                layout.forget(.activity)
                reconfigure.append(.activity)
                remeasure = true
            }
        }
        if openedAgents != lastOpenedAgents || groupStates != lastGroupStates {
            lastOpenedAgents = openedAgents
            lastGroupStates = groupStates
            for path in view.indexPathsForVisibleItems {
                if let item = dataSource.itemIdentifier(for: path), case .row(let id) = item,
                   let row = model.cell(for: id).row, row.opens != nil || row.group != nil
                {
                    layout.forget(item)
                    reconfigure.append(item)
                    remeasure = true
                }
            }
        }
        let itemsChanged = items != self.items
        // Detect pure tail append (common during streaming): every previous
        // item kept its exact index, so nothing was removed and only changed
        // rows, their predecessors, and the previous tail can change joins.
        let tailAppend: Bool = {
            guard itemsChanged, items.count >= self.items.count else { return false }
            for i in self.items.indices where items[i] != self.items[i] { return false }
            return true
        }()
        if remeasure || itemsChanged {
            // A row whose neighbours moved draws again: its rail, or a
            // turn's closing words, came or went without the row changing.
            let moved: [String]
            if !itemsChanged || tailAppend {
                moved = forgetMovedJoinsIncremental(
                    items, changedRows: changedRows, previousCount: self.items.count)
            } else {
                moved = forgetMovedJoins(items)
            }
            if !moved.isEmpty {
                remeasure = true
                reconfigure += moved.map { .row($0) }
            }
        }
        if itemsChanged {
            apply(items, reconfiguring: reconfigure, pruned: !tailAppend)
        } else {
            var reloadItems: [ListItem] = []
            if !reconfigure.isEmpty {
                var seen = Set<ListItem>()
                for item in reconfigure where seen.insert(item).inserted {
                    guard let indexPath = dataSource.indexPath(for: item),
                          let cell = view.cellForItem(at: indexPath) as? IOSFeedCell
                    else { continue }
                    let needed = IOSFeedCellKind.of(item, model: model)
                    if cell.cellKind == needed {
                        configureCell(cell, for: item)
                    } else {
                        reloadItems.append(item)
                    }
                }
            }
            if !reloadItems.isEmpty {
                var snapshot = dataSource.snapshot()
                snapshot.reloadItems(reloadItems.filter { snapshot.indexOfItem($0) != nil })
                dataSource.apply(snapshot, animatingDifferences: false)
            }
            if remeasure { replace() }
        }
        if jumps.jumpRequested(toNewest) { scrollToNewest() }
    }

    /// Incremental join check when no existing row was removed or reordered:
    /// only rows whose own content changed, the row immediately above a changed
    /// row, or the old tail row before newly appended items can have a new join.
    private func forgetMovedJoinsIncremental(
        _ items: [ListItem], changedRows: Set<String>, previousCount: Int
    ) -> [String] {
        var candidates: Set<String> = changedRows
        if previousCount > 0, previousCount < items.count {
            for i in stride(from: previousCount - 1, through: 0, by: -1) {
                if case .row(let id) = items[i] {
                    candidates.insert(id)
                    break
                }
            }
        }
        if !changedRows.isEmpty {
            var prevRow: String?
            for item in items {
                guard case .row(let id) = item else { continue }
                if let prevRow, changedRows.contains(id) {
                    candidates.insert(prevRow)
                }
                prevRow = id
            }
        }
        var moved: [String] = []
        for id in candidates {
            var changed = false
            if let was = joins[id], layout.measured(.row(id)) {
                if join(of: id) != was {
                    layout.forget(.row(id))
                    joins[id] = nil
                    changed = true
                }
            }
            if !changed, let was = drawnJoins[id], join(of: id) != was {
                changed = true
            }
            if changed { moved.append(id) }
        }
        return moved
    }

    /// Forgets the height of every measured row whose rail now joins the
    /// row below differently, or under which a turn's closing words now
    /// draw or no longer do, and names them. A rail that runs on draws a
    /// shorter gap under its row, and what decides it is the row below: one
    /// landing under the newest row, or going, changes the height of a row
    /// that did not itself change.
    private func forgetMovedJoins(_ items: [ListItem]) -> [String] {
        var moved: [String] = []
        var kept: [String: RailJoin] = [:]
        for case .row(let id) in items {
            guard let was = joins[id], layout.measured(.row(id)) else { continue }
            if join(of: id) != was {
                layout.forget(.row(id))
                moved.append(id)
            } else {
                kept[id] = was
            }
        }
        joins = kept
        // A cell drawn with another join than its row has now draws again,
        // whether or not its height moved.
        var drawn: [String: RailJoin] = [:]
        for case .row(let id) in items {
            guard let was = drawnJoins[id] else { continue }
            if !moved.contains(id), join(of: id) != was { moved.append(id) }
            drawn[id] = was
        }
        drawnJoins = drawn
        return moved
    }

    private func join(of id: String) -> RailJoin? {
        model.cell(for: id).row.map {
            RailJoin.of($0, next: model.row(below: id))
        }
    }

    /// Rows whose heights were forgotten are measured and placed again,
    /// the reader's place held through it.
    /// The pictures in messages on their way whose bytes are not here.
    private var landingPicturesWaiting: Set<[UInt8]> {
        var waiting: Set<[UInt8]> = []
        for landing in landings.values {
            for case .attachment(let view) in landing.text {
                guard let blob = view.pictured, blob.size <= Thumbnail.sizeLimit else { continue }
                if model.bytes(of: blob) == nil { waiting.insert(blob.hash) }
            }
        }
        return waiting
    }

    /// Looks again every little while, as long as a message on its way
    /// waits for a picture's bytes, and draws the messages on their way
    /// again each time some arrive.
    private func awaitLandingBytes() {
        guard awaitingLandingBytes == nil else { return }
        awaitingLandingBytes = Task { @MainActor [weak self] in
            var waiting = self?.landingPicturesWaiting ?? []
            while !waiting.isEmpty {
                try? await Task.sleep(for: .milliseconds(400))
                guard let self, !Task.isCancelled else { return }
                let now = self.landingPicturesWaiting
                if !waiting.isSubset(of: now) { self.landingPicturesArrived() }
                waiting = now
            }
            self?.awaitingLandingBytes = nil
        }
    }

    private func landingPicturesArrived() {
        landingBytes += 1
        for id in landings.keys {
            let item = ListItem.landing(id)
            layout.forget(item)
            if let indexPath = dataSource.indexPath(for: item),
               let cell = view.cellForItem(at: indexPath) as? IOSFeedCell
            {
                configureCell(cell, for: item)
            }
        }
        replace()
    }

    private func replace() {
        let held = view.keepsBottom ? nil : hold()
        layout.invalidateLayout()
        view.layoutIfNeeded()
        if let held {
            restore(held)
            view.layoutIfNeeded()
        }
    }

    /// The new sequence, with the row at the top of a reader's view left
    /// where it was on screen: a page landing, a notice coming or going,
    /// the window dropping rows move nothing the reader is looking at. The
    /// rows that landed are measured as they are placed, which each layout
    /// pass holds the row through.
    private func apply(_ items: [ListItem], reconfiguring reconfigure: [ListItem] = [], pruned: Bool = true) {
        let held = view.keepsBottom ? nil : hold()
        self.items = items
        if pruned { measured.keep(only: items) }
        layout.items = items
        var snapshot = NSDiffableDataSourceSnapshot<Int, ListItem>()
        snapshot.appendSections([0])
        snapshot.appendItems(items)
        if !reconfigure.isEmpty {
            var toReload: [ListItem] = []
            var seen = Set<ListItem>()
            for item in reconfigure where seen.insert(item).inserted {
                guard snapshot.indexOfItem(item) != nil else { continue }
                if let indexPath = dataSource.indexPath(for: item),
                   let cell = view.cellForItem(at: indexPath) as? IOSFeedCell
                {
                    if cell.cellKind == IOSFeedCellKind.of(item, model: model) {
                        configureCell(cell, for: item)
                    } else {
                        toReload.append(item)
                    }
                }
            }
            if !toReload.isEmpty { snapshot.reloadItems(toReload) }
        }
        dataSource.apply(snapshot, animatingDifferences: false)
        view.layoutIfNeeded()
        if let held {
            restore(held)
            view.layoutIfNeeded()
        }
    }

    /// The first row on screen (the one crossing the top of the view, or
    /// the first below it), and how far below the top of the list's bounds
    /// it starts. Read from the layout, whose heights change only with the
    /// move that answers them; a cell can still stand where the last pass
    /// left it. Never a notice: a notice stands above the oldest row, and a
    /// page lands between the two.
    private func hold() -> Held? {
        let top = view.contentOffset.y + view.adjustedContentInset.top
        // A turn line the reader opened or closed stays where they tapped
        // it, whatever its work does to the rows around it.
        if let id = model.heldRow,
            let held = layout.stack.hold(.row(id), offset: view.contentOffset.y, top: top, bottom: view.bounds.maxY)
        {
            return held
        }
        return layout.stack.hold(offset: view.contentOffset.y, top: top, bottom: view.bounds.maxY) {
            if case .row = $0 { return true }
            return false
        }
    }

    /// Puts the held row back where it was on screen, if the rows moved it.
    private func restore(_ held: Held) {
        guard let target = layout.stack.restoring(held, at: view.contentOffset.y) else { return }
        move(to: target)
    }

    private func move(to y: CGFloat) {
        moving = true
        view.contentOffset.y = y
        moving = false
    }

    /// A send, a reset or the reader asking: the model follows again, and
    /// the list is at the bottom now. Going there is the same move that
    /// keeps the bottom, so asking while already there is nothing.
    ///
    /// A flick still decelerating is stopped first. Setting the offset
    /// alone leaves UIKit's deceleration running: it carried the list on
    /// from the bottom by the flick's remaining speed, the reader left the
    /// bottom again by that motion, and following turned off a frame after
    /// the jump turned it on.
    ///
    /// The flick also goes on between the tap and this pass, and each of its
    /// moves says the reader left the bottom, undoing the follow the jump
    /// began. They asked for the newest row and the list is there, so the
    /// model is told so last: the list's own moves say nothing, and the way
    /// back would stay offered at the bottom.
    private func scrollToNewest() {
        if view.isDecelerating {
            moving = true
            view.setContentOffset(view.contentOffset, animated: false)
            moving = false
        }
        view.layoutIfNeeded()
        move(to: view.bottomOffset)
        model.reading(atNewest: true)
    }

    // MARK: - Where the reader is

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        // A scroll is followed by a layout pass, which publishes the moved
        // frames. A move the list made itself (the bottom kept, a place
        // held, an inset changing) says nothing about where the reader
        // wants to be.
        stale = true
        // The rules are the shared ones (`FeedFollowing`): the reader near
        // the bottom follows again mid-flick, anything else only by landing
        // on it, and only the reader leaves it. An animation leaving it, the
        // status bar's to the top, passes through the slack first.
        if let atNewest = FeedFollowing.moved(
            aboveBottom: view.aboveBottom, readerMoving: view.readerMoving, listMoving: moving || view.pinning)
        {
            model.reading(atNewest: atNewest)
        }
    }

    /// A tap on the status bar is the reader leaving the bottom too, by an
    /// animation rather than a finger, which the bottom would otherwise be
    /// kept against.
    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        model.readerMoved()
    }

    func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool {
        model.readerMoved()
        model.reading(atNewest: false)
        return true
    }

    /// The list at rest again: rows that arrived while the reader moved
    /// it are placed, the bottom kept if they follow.
    func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate: Bool) {
        if !willDecelerate { view.setNeedsLayout() }
    }

    func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
        view.setNeedsLayout()
    }

    /// The oldest rows coming on screen: a reader in history has scrolled
    /// up to them, or the whole chat fits and older rows would show above
    /// it. A follower of a longer chat sees them only on the way to the
    /// bottom, which is not reaching the top.
    func collectionView(
        _ collectionView: UICollectionView, willDisplay cell: UICollectionViewCell, forItemAt path: IndexPath
    ) {
        guard path.item < FeedFollowing.nearOldest else { return }
        let inset = view.adjustedContentInset
        let fits = view.contentSize.height + inset.top + inset.bottom <= view.bounds.height
        if FeedFollowing.asksOlder(nearOldest: true, following: model.following, fits: fits) { model.reachedTop() }
    }

    func collectionView(
        _ collectionView: UICollectionView, didEndDisplaying cell: UICollectionViewCell,
        forItemAt path: IndexPath
    ) {
        if environment.reportsElements { stale = true }
    }

    // MARK: - What the cells declare

    private func publishIfStale() {
        guard stale else { return }
        stale = false
        publish()
    }

    /// Collects reported elements directly from visible native cells in row order,
    /// with zero SwiftUI GeometryReader or preference overhead.
    private func publish() {
        guard environment.reportsElements else {
            if !reported.elements.isEmpty { reported.elements = [] }
            return
        }
        var visibleByItem: [ListItem: IOSFeedCell] = [:]
        for path in view.indexPathsForVisibleItems {
            if let item = dataSource.itemIdentifier(for: path),
               let cell = view.cellForItem(at: path) as? IOSFeedCell,
               cell.window != nil
            {
                visibleByItem[item] = cell
            }
        }
        var all: [IdentifiedElement] = []
        for item in items {
            guard let cell = visibleByItem[item] else { continue }
            // Ensure newly dequeued or reconfigured cells have laid out their
            // subviews before reading reported frames in window coordinates.
            cell.layoutIfNeeded()
            cell.collectReportedElements(
                prefix: environment.reportedPrefix,
                includeGeometry: environment.reportsGeometry,
                into: &all)
        }
        if reported.elements != all { reported.elements = all }
    }
}

/// What a chat does with its web links: opens them, and offers to open one
/// as a preview on the agent's device when the agent can be previewed.
public struct WebLinks {
    public var open: @MainActor (URL) -> Void
    /// The device the agent's pages preview on; nil when they cannot.
    public var previewDevice: String?
    public var openAsPreview: @MainActor (URL) -> Void

    public init(
        open: @escaping @MainActor (URL) -> Void = { UIApplication.shared.open($0) },
        previewDevice: String? = nil, openAsPreview: @escaping @MainActor (URL) -> Void = { _ in }
    ) {
        self.open = open
        self.previewDevice = previewDevice
        self.openAsPreview = openAsPreview
    }
}
