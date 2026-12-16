import AmuxAppCore
import AmuxDesign
import AmuxFeed
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI
import UIKit

/// The chat's rows: a collection view that lays out only the rows in view,
/// keeps the reader's place when rows land above them, and keeps the bottom
/// while they follow the newest row.
struct TranscriptList: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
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
    let chat: ChatMirror
    /// What stands above the oldest row.
    let notices: [FeedNotice]
    /// This client's prompts on their way, after the newest row.
    var landings: [FeedLanding] = []
    /// Why the agent failed, once it has.
    var ended: String?
    /// Opens the chat of an agent a row's call started.
    var openAgent: @MainActor (AgentKey) -> Void = { _ in }
    /// Opens a file a row names.
    var openFile: @MainActor (FileLink) -> Void = { _ in }
    /// Opens a web link a row holds, and the menu's preview of one.
    var links = WebLinks()

    var body: some View {
        let feed = chat.parts.feed
        let activity = feed.activity.map(Activity.init)
        let live = feed.live
        let agents = feed.agents
        let openedAgents: [[UInt8]: OpenedAgent] = agents.agents.isEmpty
            ? [:] : Dictionary(uniqueKeysWithValues: agents.agents.map { ($0.agent.agent, $0) })
        let groupStates: [String: GroupState] = agents.groups.isEmpty
            ? [:] : Dictionary(uniqueKeysWithValues: agents.groups.map { ($0.first, $0.state) })
        let attachmentRevision = chat.parts.bytes.count { $0.status == .ready }
        let standing = (activity != nil && live == nil) || ended != nil
        GeometryReader { proxy in
            ListView(
                chat: chat, phone: phone,
                notices: notices, landings: landings, standing: standing,
                environment: CellEnvironment(
                    design: design, photographed: photographed, reducesMotion: reducesMotion,
                    reducesTransparency: reducesTransparency,
                    reportsElements: reportsElements, reportedPrefix: reportedPrefix,
                    reportsGeometry: reportsGeometry, dynamicTypeSize: dynamicTypeSize,
                    codeHighlighting: codeHighlighting, chatHost: chatHost,
                    photographedAt: photographedAt),
                revision: chat.revision, orderRevision: chat.orderRevision,
                attachmentRevision: attachmentRevision,
                toNewest: Int(feed.toNewest),
                openedAgents: openedAgents, groupStates: groupStates,
                activity: activity, live: live, ended: ended,
                subagents: agents.live, insets: proxy.safeAreaInsets,
                reported: reported, openAgent: openAgent, openFile: openFile,
                links: links)
            .ignoresSafeArea()
        }
        .preference(key: IdentifiedElements.self, value: reported.elements)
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

/// The environment the screen's rows read, carried into each hosted cell.
struct CellEnvironment: Equatable {
    var design: Design
    var photographed: Bool
    var reducesMotion: Bool
    var reducesTransparency: Bool
    var reportsElements: Bool
    var reportedPrefix: String?
    var reportsGeometry: Bool
    var dynamicTypeSize: DynamicTypeSize
    var codeHighlighting: CodeHighlighting
    var chatHost: String
    var photographedAt: Date? = nil
}

/// What the native cells declare, in row order, for the driving door.
@MainActor
@Observable
final class ReportedElements {
    var elements: [IdentifiedElement] = []
}

/// Adapts a `ChatMirror` and `PhoneDoing` for native UIKit transcript cells
/// and `FeedCoordinator`.
@MainActor
final class CorePhoneChat: IOSFeedContext {
    private(set) var chat: ChatMirror
    private(set) var phone: PhoneDoing
    /// The turn line last opened or closed, held where it is on screen until
    /// the reader moves the list.
    private(set) var heldRow: String?
    private var placed: (revision: Int, ids: [String], at: [String: Int])?
    private var fetched: Set<[UInt8]> = []

    init(chat: ChatMirror, phone: PhoneDoing) {
        self.chat = chat
        self.phone = phone
    }

    func bind(_ next: ChatMirror, phone: PhoneDoing) {
        self.phone = phone
        if chat !== next {
            if chat.id != next.id {
                heldRow = nil
                fetched.removeAll()
            }
            chat = next
            placed = nil
        }
    }

    private var feed: AmuxAppCore.FeedView { chat.parts.feed }
    private func send(_ act: FeedAct) { phone.act(.feed(chat.id, act)) }

    private var places: (ids: [String], at: [String: Int]) {
        let now = chat.orderRevision
        if let placed, placed.revision == now { return (placed.ids, placed.at) }
        let ids = chat.rows.map(\.id)
        var at: [String: Int] = [:]
        at.reserveCapacity(ids.count)
        for (index, id) in ids.enumerated() { at[id] = index }
        placed = (now, ids, at)
        return (ids, at)
    }

    func row(_ id: String) -> Row? {
        places.at[id].map { chat.rows[$0] }
    }

    func row(below id: String) -> Row? {
        guard let at = places.at[id], at + 1 < chat.rows.count else { return nil }
        return chat.rows[at + 1]
    }

    func revision(of id: String) -> Int { chat.revisions[id] ?? 0 }

    func isExpanded(_ id: String) -> Bool { feed.expanded.contains(id) }

    func toggle(_ id: String) {
        send(.detail(id))
        chat.restamp(id)
    }

    func toggleRun(_ run: Run) { send(.run(run.last)) }

    func toggleGroup(_ group: SubagentGroup) { send(.group(group.first)) }

    func toggleTurn(_ turn: UInt64, at id: String) {
        heldRow = id
        send(.turn(turn))
    }

    func readerMoved() { heldRow = nil }

    func opened(by row: Row) -> OpenedAgent? {
        guard let opens = row.opens else { return nil }
        return feed.agents.agents.first { $0.agent.agent == opens }
    }

    func state(of group: SubagentGroup) -> GroupState? {
        feed.agents.groups.first { $0.first == group.first }?.state
    }

    func bytes(of blob: BlobRef) -> Data? {
        if let data = phone.blob(blob.hash) { return data }
        if fetched.insert(blob.hash).inserted,
           !chat.parts.bytes.contains(where: { $0.key == blob.hash })
        {
            send(.fetch(blob.hash))
        }
        return nil
    }

    func fetchFailed(of blob: BlobRef) -> Bool {
        guard let entry = chat.parts.bytes.first(where: { $0.key == blob.hash }) else { return false }
        if case .failed = entry.status { return true }
        return false
    }

    func open(attachment: BlobRef) { send(.open(attachment)) }

    func open(round sent: SentReviewRef, text: String) {
        phone.act(.review(chat.id, .openRound(sent: sent, text: text)))
    }

    var takesReplies: Bool { chat.composerStatic.field != nil }

    func reply(quoting words: String) {
        phone.act(.composer(chat.id, .write(.quote(words: words, at: nil))))
    }

    var following: Bool { feed.following }

    func reading(atNewest: Bool) {
        send(.reading(newest: atNewest, at: nil))
    }

    func reachedTop() { send(.older) }
}

extension Activity {
    /// The core's activity line, as the feed's cells draw it.
    init(_ notice: ActivityNotice) {
        switch notice {
        case .working(let since):
            self.init(kind: .working, sinceMs: since, turnSinceMs: since)
        case .thinking(let since):
            self.init(kind: .thinking, sinceMs: since, turnSinceMs: since)
        case .running(let key, let since, let turn):
            self.init(kind: .running(key: key), sinceMs: since, turnSinceMs: turn)
        case .subagentsWorking(let count, let since):
            self.init(kind: .subagents(count: count), sinceMs: since, turnSinceMs: since)
        case .subagentsWaiting(let summary, let since):
            self.init(kind: .subagents(count: summary.total), sinceMs: since, turnSinceMs: since)
        case .backgroundJobs(let count, let since):
            self.init(kind: .background(jobs: count), sinceMs: since, turnSinceMs: since)
        case .compacting(let since):
            self.init(kind: .compacting, sinceMs: since, turnSinceMs: since)
        case .safetyCheck(let since):
            self.init(kind: .safetyCheck, sinceMs: since, turnSinceMs: since)
        case .retrying(let attempt, let most, let at, let since):
            self.init(
                kind: .retrying(attempt: attempt, maxAttempts: most ?? 0, retryAtMs: at), sinceMs: since,
                turnSinceMs: since)
        }
    }
}

private struct ListView: UIViewRepresentable {
    let chat: ChatMirror
    let phone: PhoneDoing
    let notices: [FeedNotice]
    let landings: [FeedLanding]
    let standing: Bool
    let environment: CellEnvironment
    let revision: Int
    let orderRevision: Int
    let attachmentRevision: Int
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
        FeedCoordinator(chat: chat, phone: phone, environment: environment, reported: reported)
    }

    func makeUIView(context: Context) -> FeedView {
        context.coordinator.view
    }

    func updateUIView(_ view: FeedView, context: Context) {
        context.coordinator.openAgent = openAgent
        view.openFile = openFile
        view.links = links
        context.coordinator.update(
            chat: chat, phone: phone,
            notices: notices, landings: landings, standing: standing, environment: environment,
            revision: revision, orderRevision: orderRevision,
            attachmentRevision: attachmentRevision, toNewest: toNewest,
            openedAgents: openedAgents, groupStates: groupStates,
            activity: activity, live: live, ended: ended, subagents: subagents, insets: insets)
    }
}

/// The scroll view, keeping the reader's place in every layout pass.
final class FeedView: UICollectionView, IOSFileOpening {
    /// Opens a file a row names.
    var openFile: (FileLink) -> Void = { _ in }
    func open(file: FileLink) { openFile(file) }
    var links = WebLinks()
    func open(web url: URL) { links.open(url) }
    var previewDevice: String? { links.previewDevice }
    func openAsPreview(_ url: URL) { links.openAsPreview(url) }

    /// Whether the reader follows the newest row.
    var following: () -> Bool = { false }
    /// The list is moving itself to the bottom: not the reader.
    private(set) var pinning = false
    /// The reader's row before the cells are placed, and putting it back.
    var hold: (() -> FeedCoordinator.Held?)?
    var restore: ((FeedCoordinator.Held) -> Void)?
    var laidOut: (() -> Void)?

    override var safeAreaInsets: UIEdgeInsets { .zero }

    var keepsBottom: Bool {
        FeedFollowing.keepsBottom(following: following(), readerMoving: readerMoving)
    }

    override func layoutSubviews() {
        let keepsBottom = self.keepsBottom
        let held = keepsBottom ? nil : hold?()
        settle(keepingBottom: keepsBottom, holding: held)
        super.layoutSubviews()
        laidOut?()
    }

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

    var bottomOffset: CGFloat {
        let inset = adjustedContentInset
        let height = collectionViewLayout.collectionViewContentSize.height
        return max(-inset.top, height + inset.bottom - bounds.height)
    }

    var aboveBottom: CGFloat {
        bottomOffset - contentOffset.y
    }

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

    private func takesItsOwnTouches(_ hit: UIView) -> Bool {
        sequence(first: hit, next: \.superview).prefix { $0 !== self }
            .contains { $0 is UIControl || $0 is UIScrollView }
    }

    var readerMoving: Bool {
        isTracking || isDragging || isDecelerating
    }
}

/// The rows stacked by their measured heights, one section, full width.
final class FeedLayout: UICollectionViewLayout {
    static let estimate: CGFloat = 60
    static let margin: CGFloat = 800

    var measure: (ListItem) -> CGFloat? = { _ in nil }
    var items: [ListItem] {
        get { stack.items }
        set { stack.set(newValue, width: width) }
    }
    private(set) var stack = FeedStack<ListItem>(estimate: FeedLayout.estimate, margin: FeedLayout.margin)
    private var width: CGFloat { collectionView?.bounds.width ?? 0 }

    func forget(_ item: ListItem) { stack.forget(item) }
    func forgetAll() { stack.forgetAll() }
    func measured(_ item: ListItem) -> Bool { stack.measured(item) }

    func frame(of item: ListItem) -> CGRect? { stack.frame(of: item) }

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

/// The heights a chat's list measured its rows at, kept across reopens.
@MainActor
final class MeasuredRows {
    struct Height {
        let height: CGFloat
        let revision: Int
        let attachmentRevision: Int
        let join: RailJoin?
    }

    private static var kept: [(id: ChatId, rows: MeasuredRows)] = []
    private static let cap = 12

    static func forChat(_ id: ChatId) -> MeasuredRows {
        if let at = kept.firstIndex(where: { $0.id == id }) {
            let entry = kept.remove(at: at)
            kept.append(entry)
            return entry.rows
        }
        let rows = MeasuredRows()
        kept.append((id, rows))
        if kept.count > cap { kept.removeFirst() }
        return rows
    }

    private var width: CGFloat = 0
    private var environment: CellEnvironment?
    private var heights: [String: Height] = [:]

    func height(
        of id: String, width: CGFloat, environment: CellEnvironment,
        revision: Int, attachmentRevision: Int, join: RailJoin?
    ) -> CGFloat? {
        guard width == self.width, environment == self.environment, let kept = heights[id],
            kept.revision == revision, kept.attachmentRevision == attachmentRevision, kept.join == join
        else { return nil }
        return kept.height
    }

    func keep(
        _ height: CGFloat, of id: String, width: CGFloat, environment: CellEnvironment,
        revision: Int, attachmentRevision: Int, join: RailJoin?
    ) {
        if width != self.width || environment != self.environment {
            self.width = width
            self.environment = environment
            heights = [:]
        }
        heights[id] = Height(
            height: height, revision: revision, attachmentRevision: attachmentRevision, join: join)
    }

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
    typealias Held = FeedStack<ListItem>.Place
    let feed: CorePhoneChat
    let view: FeedView
    var openAgent: @MainActor (AgentKey) -> Void = { _ in }
    private let reported: ReportedElements
    private var dataSource: UICollectionViewDiffableDataSource<Int, ListItem>!
    private var items: [ListItem] = []
    private var notices: [String: FeedNotice] = [:]
    private var landings: [String: FeedLanding] = [:]
    private var landingBytes = 0
    private var environment: CellEnvironment
    private var jumps = FeedFollowing()
    private var revision: Int?
    private var orderRevision: Int?
    private var standing = false
    private var lastNoticeIds: [String] = []
    private var lastLandingIds: [String] = []
    private var attachmentRevision = 0
    private var joins: [String: RailJoin] = [:]
    private var drawnJoins: [String: RailJoin] = [:]
    private var insets: EdgeInsets?
    private let layout = FeedLayout()
    private var theme: IOSFeedTheme
    private var scratchCells: [IOSFeedCellKind: IOSFeedCell] = [:]
    private var measured: MeasuredRows
    private var moving = false
    private var lastOpenedAgents: [[UInt8]: OpenedAgent] = [:]
    private var lastGroupStates: [String: GroupState] = [:]
    private var activity: Activity?
    private var ended: String?
    private var subagents: GroupState = .empty
    private var live: LiveRow?
    private var stale = false

    init(chat: ChatMirror, phone: PhoneDoing, environment: CellEnvironment, reported: ReportedElements) {
        self.feed = CorePhoneChat(chat: chat, phone: phone)
        self.environment = environment
        self.reported = reported
        self.theme = IOSFeedTheme.of(design: environment.design, dynamicTypeSize: environment.dynamicTypeSize)
        self.measured = MeasuredRows.forChat(chat.id)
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
        view.following = { [feed] in feed.following }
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
            let kind = self.map { IOSFeedCellKind.of(item, feed: $0.feed) } ?? .notice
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
                    attachmentRevision: landingBytes, feed: feed, environment: environment, theme: theme)
            }
        case .row(let id):
            guard let row = feed.row(id) else {
                (cell as? IOSNoticeCell)?.configure(notice: nil, theme: theme)
                return
            }
            let attRev = attachmentRevision
            switch cell {
            case let prose as IOSProseCell:
                prose.configure(row: row, feed: feed, attachmentRevision: attRev, environment: environment, theme: theme)
            case let fold as IOSFoldLineCell:
                fold.configure(row: row, host: environment.chatHost, theme: theme) { [weak self] in
                    if let turn = row.foldedTurn { self?.feed.toggleTurn(turn, at: row.id) }
                }
            case let prompt as IOSPromptCell:
                if case .prompt(let text, let steered) = row.kind {
                    prompt.configure(
                        segments: text, steered: steered, landing: nil, closing: row.closing,
                        expanded: feed.isExpanded(id), toggle: { [weak feed] in feed?.toggle(id) },
                        attachmentRevision: attRev, feed: feed, environment: environment, theme: theme)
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
                    row: row, feed: feed, attachmentRevision: attRev,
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
            let rev = feed.revision(of: id)
            row = (id, rev, join)
            if let height = measured.height(
                of: id, width: width, environment: environment,
                revision: rev, attachmentRevision: attachmentRevision, join: join)
            {
                return height
            }
        }
        let kind = IOSFeedCellKind.of(item, feed: feed)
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
            measured.keep(
                height, of: row.id, width: width, environment: environment,
                revision: row.revision, attachmentRevision: attachmentRevision, join: row.join)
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
        chat: ChatMirror, phone: PhoneDoing,
        notices: [FeedNotice], landings: [FeedLanding] = [], standing: Bool = false,
        environment: CellEnvironment, revision: Int, orderRevision: Int,
        attachmentRevision: Int, toNewest: Int,
        openedAgents: [[UInt8]: OpenedAgent] = [:], groupStates: [String: GroupState] = [:],
        activity: Activity? = nil, live: LiveRow? = nil, ended: String? = nil,
        subagents: GroupState = .empty, insets: EdgeInsets
    ) {
        let switched = feed.chat.id != chat.id
        feed.bind(chat, phone: phone)
        if switched {
            measured = MeasuredRows.forChat(chat.id)
            self.revision = nil
            self.orderRevision = nil
            layout.forgetAll()
        }

        let noticeIds = notices.isEmpty ? [] : notices.map(\.id)
        let landingIds = landings.isEmpty ? [] : landings.map(\.id)
        let orderChanged = switched
            || self.orderRevision != orderRevision
            || self.standing != standing
            || noticeIds != lastNoticeIds
            || landingIds != lastLandingIds
        let items: [ListItem]
        if orderChanged {
            var built: [ListItem] = []
            built.reserveCapacity(noticeIds.count + chat.rows.count + landingIds.count + (standing ? 1 : 0))
            for id in noticeIds { built.append(.notice(id)) }
            for row in chat.rows { built.append(.row(row.id)) }
            for id in landingIds { built.append(.landing(id)) }
            if standing { built.append(.activity) }
            items = built
            self.orderRevision = orderRevision
            self.standing = standing
            self.lastNoticeIds = noticeIds
            self.lastLandingIds = landingIds
        } else {
            items = self.items
        }

        if self.insets != insets {
            let grown = insets.bottom - (self.insets?.bottom ?? insets.bottom)
            self.insets = insets
            moving = true
            view.contentInset = UIEdgeInsets(
                top: insets.top + 8, left: 0, bottom: insets.bottom, right: 0)
            if let y = FeedFollowing.offset(
                afterInsetGrew: grown, at: view.contentOffset.y, top: -view.adjustedContentInset.top,
                bottom: view.bottomOffset, following: feed.following, touched: view.isTracking)
            {
                view.contentOffset.y = y
            }
            moving = false
            if feed.following { view.setNeedsLayout() }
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
        if !notices.isEmpty || !self.notices.isEmpty {
            let byId = Dictionary(uniqueKeysWithValues: notices.map { ($0.id, $0) })
            for (id, notice) in byId where self.notices[id] != nil && self.notices[id] != notice {
                reconfigure.append(.notice(id))
                layout.forget(.notice(id))
                remeasure = true
            }
            self.notices = byId
        }
        if !landings.isEmpty || !self.landings.isEmpty {
            let landingById = Dictionary(uniqueKeysWithValues: landings.map { ($0.id, $0) })
            for (id, landing) in landingById where self.landings[id] != nil && self.landings[id] != landing {
                reconfigure.append(.landing(id))
                layout.forget(.landing(id))
                remeasure = true
            }
            self.landings = landingById
        }
        if self.attachmentRevision != attachmentRevision {
            self.attachmentRevision = attachmentRevision
            landingBytes += 1
            for item in items {
                switch item {
                case .row(let id):
                    if let row = feed.row(id), rowHasAttachments(row) {
                        layout.forget(item)
                        reconfigure.append(item)
                        remeasure = true
                    }
                case .landing:
                    layout.forget(item)
                    reconfigure.append(item)
                    remeasure = true
                default:
                    break
                }
            }
        }
        var changedRows: Set<String> = []
        if let last = self.revision, last != revision {
            if !orderChanged, revision == last + 1 {
                for id in chat.lastChangedIds {
                    layout.forget(.row(id))
                    changedRows.insert(id)
                    reconfigure.append(.row(id))
                }
            } else {
                for case .row(let id) in items where feed.revision(of: id) > last {
                    layout.forget(.row(id))
                    changedRows.insert(id)
                    reconfigure.append(.row(id))
                }
            }
            remeasure = true
        }
        self.revision = revision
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
            if standing {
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
                   let row = feed.row(id), row.opens != nil || row.group != nil
                {
                    layout.forget(item)
                    reconfigure.append(item)
                    remeasure = true
                }
            }
        }
        let itemsChanged = orderChanged && items != self.items
        let tailAppend: Bool = {
            guard itemsChanged, items.count >= self.items.count else { return false }
            for i in self.items.indices where items[i] != self.items[i] { return false }
            return true
        }()
        if remeasure || itemsChanged {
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
                    let needed = IOSFeedCellKind.of(item, feed: feed)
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

    private func rowHasAttachments(_ row: Row) -> Bool {
        switch row.kind {
        case .prose(let parts, _, _), .prompt(let parts, _):
            return parts.contains { if case .attachment = $0 { true } else { false } }
        default:
            return false
        }
    }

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
        feed.row(id).map {
            RailJoin.of($0, next: feed.row(below: id))
        }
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
                    if cell.cellKind == IOSFeedCellKind.of(item, feed: feed) {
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

    private func hold() -> Held? {
        let top = view.contentOffset.y + view.adjustedContentInset.top
        if let id = feed.heldRow,
            let held = layout.stack.hold(.row(id), offset: view.contentOffset.y, top: top, bottom: view.bounds.maxY)
        {
            return held
        }
        return layout.stack.hold(offset: view.contentOffset.y, top: top, bottom: view.bounds.maxY) {
            if case .row = $0 { return true }
            return false
        }
    }

    private func restore(_ held: Held) {
        guard let target = layout.stack.restoring(held, at: view.contentOffset.y) else { return }
        move(to: target)
    }

    private func move(to y: CGFloat) {
        moving = true
        view.contentOffset.y = y
        moving = false
    }

    private func scrollToNewest() {
        if view.isDecelerating {
            moving = true
            view.setContentOffset(view.contentOffset, animated: false)
            moving = false
        }
        view.layoutIfNeeded()
        move(to: view.bottomOffset)
        feed.reading(atNewest: true)
    }

    // MARK: - Where the reader is

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        stale = true
        if let atNewest = FeedFollowing.moved(
            aboveBottom: view.aboveBottom, readerMoving: view.readerMoving, listMoving: moving || view.pinning)
        {
            feed.reading(atNewest: atNewest)
        }
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        feed.readerMoved()
    }

    func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool {
        feed.readerMoved()
        feed.reading(atNewest: false)
        return true
    }

    func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate: Bool) {
        if !willDecelerate { view.setNeedsLayout() }
    }

    func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
        view.setNeedsLayout()
    }

    func collectionView(
        _ collectionView: UICollectionView, willDisplay cell: UICollectionViewCell, forItemAt path: IndexPath
    ) {
        guard path.item < FeedFollowing.nearOldest else { return }
        let inset = view.adjustedContentInset
        let fits = view.contentSize.height + inset.top + inset.bottom <= view.bounds.height
        if FeedFollowing.asksOlder(nearOldest: true, following: feed.following, fits: fits) { feed.reachedTop() }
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
