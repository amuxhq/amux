import AmuxFeed
import AmuxValues
import AmuxWords
import AppKit
import Observation

/// One thing the feed draws, oldest first.
enum FeedItem: Hashable {
    /// What stands above the oldest row while older history is coming or
    /// cannot.
    case older
    /// The chat still empty a moment after opening.
    case loading
    /// The chat has caught up and holds nothing, so the feed says so rather
    /// than standing blank.
    case nothingYet
    case row(String)
    /// A prompt on its way, by its place among those landing.
    case landing(Int)
    /// What the agent is doing now, under the newest row.
    case activity

    var isRow: Bool {
        if case .row = self { return true }
        return false
    }
}

/// The chat's rows, as the person reads them: an AppKit scroll view that
/// places only the rows near the reader, keeps the bottom while they follow
/// the newest row and keeps their place while they read history.
///
/// The heights here are measured once per row content by the native AppKit
/// cell that draws it, and kept; the stacking, the place-holding and when
/// the reader follows are the rules the phone's list keeps (`FeedStack`,
/// `FeedFollowing`).
///
/// The app keeps a chat's feed while it keeps the chat, so going back to a
/// chat finds it laid out and the reader's place where they left it.
@MainActor
public final class ChatFeedView: NSScrollView, MacFileOpening {
    func open(file: FileLink) { context.actions.openFile(file) }
    func open(ofStep file: FileLink) { context.actions.openStep(file) }
    func open(web url: URL) { context.actions.openWeb(url) }
    var previewDevice: String? { context.actions.previewDevice() }
    func openAsPreview(_ url: URL) { context.actions.openAsPreview(url) }

    /// How tall an unmeasured row stands.
    static let estimate: CGFloat = 60
    /// How far beyond the view rows are measured ahead of the reader, and
    /// keep a hosted view: a row is measured by the view that draws it.
    static let margin: CGFloat = 600
    /// Space above the oldest row and below the newest.
    static let top: CGFloat = 24
    static let bottom: CGFloat = 12
    /// No row is taller than this; one measured taller asked for all the
    /// height it was offered.
    static let tallest: CGFloat = 100_000
    /// Where a message gone to starts, below the top of the view: its
    /// bubble, which the row leaves 6 points above, stands 64 down.
    static let landing: CGFloat = 58
    /// The furthest a message is glided to; one further away is cut to, as
    /// what went by would be a blur.
    static let furthestGlide: CGFloat = 1300
    /// The most spare native cells kept aside per cell kind.
    static let sparesPerKind = 24

    private var chat: (any ChatSurface)?
    private var context = FeedContext()
    private let document = FeedDocument()
    private var stack = FeedStack<FeedItem>(estimate: ChatFeedView.estimate, margin: ChatFeedView.margin)
    private var jumps = FeedFollowing()
    private var cells: [FeedItem: MacFeedCell] = [:]
    private var spares: [MacFeedCellKind: [MacFeedCell]] = [:]
    /// The feed has been laid out at its width: rows are measured from
    /// then on, not at whatever width it stood at before.
    private var laidOut = false
    /// Where a feed made anew puts the reader once it is first laid out.
    private var leftAt: (row: String, below: CGFloat)?
    /// The list is being moved by this code, not by the reader.
    private var moving = false
    private var settling = false
    private var reader = ReaderMotion()
    /// The chat's row revision when the feed last looked.
    private var revision: Int?
    /// The chat's attachment revision when the feed last looked.
    private var attachmentRevision: Int?
    /// The subagents and group states when the feed last looked.
    private var openedAgents: [[UInt8]: OpenedAgent] = [:]
    private var groupStates: [String: GroupState] = [:]
    /// The rail join each row was measured with.
    private var joins: [String: RailJoin] = [:]
    /// What the items around the rows drew when they were measured.
    private var older: String?
    private var landing: [SentPrompt] = []
    /// The row that shows what the agent is doing, told to that row's cell
    /// alone.
    private var live: LiveRow?
    /// The standalone activity line's last rendered inputs so streaming tokens
    /// do not tear down or reconfigure `.activity` unnecessarily.
    private var shownActivity: Activity?
    private var shownBackgroundJobs: Int = 0
    private var shownSubagents: GroupState?
    /// The column width the heights were measured at.
    private var measuredWidth: CGFloat = 0
    /// The width moved during a live resize: heights are measured again
    /// once it ends, not on every frame of it.
    private var resized = false
    private var settleAfterReader = 0
    /// The column the rows stand in, as the screen places it.
    private var column = FeedColumn()
    let ruler = MessageRuler()
    /// The marks when the feed last looked.
    private var marks: [MessageMark] = []
    /// The last of the chat's jumps the feed made.
    private var jumped: Int?
    private var glide: Glide?

    /// Coalesces observation invalidations on the main run loop without
    /// allocating a `Task` per streaming step.
    private var observeGeneration: UInt64 = 0
    private var updateScheduled = false

    /// Cached structural inputs for `items(of:)` so streaming updates to an
    /// existing row skip allocating and comparing the whole `[FeedItem]` array.
    private struct ItemsSignature: Equatable {
        var orderRevision: Int
        var hasOlderNotice: Bool
        var showLoading: Bool
        var nothingYet: Bool
        var askedKey: String?
        var landingCount: Int
        var showActivity: Bool
    }
    private var itemsSignature: ItemsSignature?

    /// Whether this feed is the chat in front. A feed kept for a chat
    /// switched away from stops observing and keeps only the cells it last
    /// showed, so switching back lays out nothing new.
    var isActive = true {
        didSet {
            guard isActive != oldValue else { return }
            if !isActive {
                observeGeneration &+= 1
                updateScheduled = false
                endGlide()
                trimOffViewport()
            } else {
                // Keep the switch frame focused on already-warm viewport cells;
                // refill off-viewport margin cells right after the frame paints.
                deferMargin = true
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.isActive, self.deferMargin else { return }
                    self.deferMargin = false
                    self.place()
                }
                if chat != nil {
                    observe()
                    update()
                }
            }
        }
    }
    private var deferMargin = false

    public init() {
        super.init(frame: .zero)
        wantsLayer = true
        drawsBackground = false
        hasVerticalScroller = true
        hasHorizontalScroller = false
        autohidesScrollers = true
        scrollerStyle = .overlay
        verticalScrollElasticity = .allowed
        contentView = FeedClip()
        contentView.drawsBackground = false
        contentView.postsBoundsChangedNotifications = true
        documentView = document
        addSubview(ruler)
        ruler.go = { [weak self] in self?.chat?.go(to: $0) }
        let center = NotificationCenter.default
        center.addObserver(
            self, selector: #selector(clipMoved), name: NSView.boundsDidChangeNotification, object: contentView)
        center.addObserver(
            self, selector: #selector(liveScrollStarted), name: NSScrollView.willStartLiveScrollNotification,
            object: self)
        center.addObserver(
            self, selector: #selector(liveScrollEnded), name: NSScrollView.didEndLiveScrollNotification, object: self)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    /// Watching the wheel would otherwise turn off AppKit's responsive
    /// scrolling, which draws ahead of a flick; the feed only notes who is
    /// moving it and hands every event on.
    public nonisolated override class var isCompatibleWithResponsiveScrolling: Bool { true }

    /// A press anywhere in the feed is the feed's. Said for the whole feed,
    /// AppKit need not walk every row whenever it works out which parts of
    /// the window a press would drag, which it does as often as anything
    /// in the window moves.
    public nonisolated override var mouseDownCanMoveWindow: Bool { false }

    public override func makeBackingLayer() -> CALayer {
        let layer = super.makeBackingLayer()
        layer.contentsFormat = .RGBA8Uint
        return layer
    }

    public override func hitTest(_ point: NSPoint) -> NSView? {
        isActive ? super.hitTest(point) : nil
    }

    public override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyBackgroundColor()
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            observeGeneration &+= 1
            updateScheduled = false
            endGlide()
        } else {
            applyBackgroundColor()
            if isActive, chat != nil {
                observe()
            }
        }
    }

    private func applyBackgroundColor() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = Palette.nsContent.cgColor
        }
    }

    /// Drops the margin cells outside the viewport when another chat comes
    /// to the front, keeping the ones it showed for switching back.
    private func trimOffViewport() {
        guard laidOut else { return }
        let visible = inStack
        var kept = Set<FeedItem>()
        for index in stack.indices(meeting: visible) {
            if stack.frames[index].height > 0 {
                kept.insert(stack.items[index])
            }
        }
        for (item, cell) in cells where !kept.contains(item) {
            cells[item] = nil
            recycle(cell)
        }
    }

    /// The chat it draws and what its rows read from around it. A feed
    /// draws one chat for as long as it lives, though that chat may come
    /// back to it afresh, closed and opened again.
    func show(_ chat: any ChatSurface, context: FeedContext) {
        let first = self.chat == nil
        if first {
            self.chat = chat
            self.context = context
            ruler.chat = chat
            attachmentRevision = chat.attachmentRevision
            openedAgents = chat.openedAgents
            groupStates = chat.groupStates
            jumped = chat.jump?.number
            leftAt = chat.leftAt
            observe()
            update()
            return
        }
        self.context.actions = context.actions
        if let was = self.chat, was !== chat {
            again(chat, was: was)
        }
        guard context != self.context else {
            return
        }
        self.context = context
        // Code colours or the host's name: every row draws again, and is
        // measured again under it.
        stack.forgetAll()
        if let currentChat = self.chat {
            for item in Array(cells.keys) { reconfigureCell(for: item, chat: currentChat) }
        }
        settle()
    }

    /// The same chat opened again: a row that reads as it did keeps the
    /// height it was measured at and its live cell untouched, so only what
    /// changed while it was closed is laid out anew.
    private func again(_ chat: any ChatSurface, was: any ChatSurface) {
        var changed: Set<FeedItem> = []
        for case .row(let id) in stack.items {
            guard stack.measured(.row(id)) || cells[.row(id)] != nil else { continue }
            let oldRow = was.row(id)
            let newRow = chat.row(id)
            let openedChanged = newRow.map { was.opened(by: $0) != chat.opened(by: $0) } ?? false
            let groupChanged = newRow?.group.map { was.state(of: $0) != chat.state(of: $0) } ?? false
            if oldRow != newRow
                || was.isExpanded(id) != chat.isExpanded(id)
                || was.attachmentRevision(of: id) != chat.attachmentRevision(of: id)
                || openedChanged
                || groupChanged
            {
                stack.forget(.row(id))
                changed.insert(.row(id))
            }
        }
        self.chat = chat
        ruler.chat = chat
        revision = chat.revision
        itemsSignature = nil
        attachmentRevision = chat.attachmentRevision
        openedAgents = chat.openedAgents
        groupStates = chat.groupStates
        jumped = chat.jump?.number
        for (item, cell) in Array(cells) {
            if changed.contains(item) || !item.isRow {
                reconfigureCell(for: item, chat: chat)
            } else if let grid = cell as? MacGridCell {
                grid.rebind(chat: chat, openAgent: context.actions.openAgent)
            }
        }
        if isActive {
            observe()
            update()
        }
    }

    // MARK: - Watching the chat

    /// What the feed's items and heights are made from. A row's own content
    /// is watched by its cell, which draws it; the feed hears of it from
    /// the chat's revision, and measures it again.
    private func observe() {
        guard isActive, let chat else { return }
        observeGeneration &+= 1
        let token = observeGeneration
        withObservationTracking {
            _ = chat.ids
            _ = chat.revision
            _ = chat.attachmentRevision
            _ = chat.openedAgents
            _ = chat.groupStates
            _ = chat.live
            _ = chat.liveSubagents
            _ = chat.activity
            _ = chat.backgroundJobs
            _ = chat.ask
            _ = chat.landing
            _ = chat.olderNotice
            _ = chat.empty
            _ = chat.nothingYet
            _ = chat.loadingHint
            _ = chat.toNewest
            _ = chat.marks
            _ = chat.messageRead
            _ = chat.jump
        } onChange: { [weak self] in
            let notify: @MainActor () -> Void = {
                guard let self, self.isActive, self.observeGeneration == token, !self.updateScheduled else { return }
                self.updateScheduled = true
                DispatchQueue.main.async { [weak self] in
                    guard let self else { return }
                    self.updateScheduled = false
                    guard self.isActive, self.observeGeneration == token else { return }
                    self.observe()
                    self.update()
                }
            }
            if Thread.isMainThread {
                MainActor.assumeIsolated(notify)
            } else {
                DispatchQueue.main.async { MainActor.assumeIsolated(notify) }
            }
        }
    }

    /// The items the chat draws now: the feed's rows as given, but for a
    /// step the ask card shows, and around them the notices, the prompts on
    /// their way and the activity.
    private func items(of chat: any ChatSurface) -> [FeedItem] {
        var items: [FeedItem] = []
        if chat.olderNotice != nil { items.append(.older) }
        // Read from its machine and still empty is an empty chat, not one
        // on its way.
        if chat.empty, chat.loadingHint { items.append(.loading) }
        if chat.nothingYet { items.append(.nothingYet) }
        let activity = chat.activity
        let ids = chat.ids
        let asked = chat.ask?.itemKey
        items.reserveCapacity(ids.count + 4)
        for id in ids where id != asked { items.append(.row(id)) }
        for index in chat.landing.indices { items.append(.landing(index)) }
        // What the agent is doing at the end, where no row shows it.
        if activity != nil, chat.live == nil { items.append(.activity) }
        return items
    }

    private func update() {
        guard let chat, isActive else { return }
        // The reader's place, read from the frames as they stand on screen
        // before anything here moves them.
        let held = keepsBottom ? nil : hold()
        let activity = chat.activity
        let running = chat.live
        let currentLanding = chat.landing
        let currentOlder = chat.olderNotice
        let sig = ItemsSignature(
            orderRevision: chat.orderRevision,
            hasOlderNotice: currentOlder != nil,
            showLoading: chat.empty && chat.loadingHint,
            nothingYet: chat.nothingYet,
            askedKey: chat.ask?.itemKey,
            landingCount: currentLanding.count,
            showActivity: activity != nil && running == nil
        )
        let previousItems = stack.items
        let items: [FeedItem]
        let itemsChanged: Bool
        if sig == itemsSignature {
            items = previousItems
            itemsChanged = false
        } else {
            itemsSignature = sig
            items = self.items(of: chat)
            itemsChanged = items != previousItems
        }
        var redrawn: Set<FeedItem> = []
        var changedRows: Set<String> = []
        let now = chat.revision
        if let last = revision, last != now {
            if now == last + 1, let fast = chat.lastChangedIds {
                for id in fast where id != sig.askedKey {
                    stack.forget(.row(id))
                    changedRows.insert(id)
                    redrawn.insert(.row(id))
                }
            } else {
                // Every row read since the last look, however many changes
                // that took: the model stamps each row as it reads it.
                for case .row(let id) in items where chat.revision(of: id) > last {
                    stack.forget(.row(id))
                    changedRows.insert(id)
                    redrawn.insert(.row(id))
                }
            }
        }
        revision = now
        let nowAttachments = chat.attachmentRevision
        if let lastAttachments = attachmentRevision, lastAttachments != nowAttachments {
            for item in items {
                switch item {
                case .row(let id):
                    if let row = chat.row(id), Self.rowHasAttachments(row) {
                        stack.forget(item)
                        redrawn.insert(item)
                    }
                case .landing:
                    stack.forget(item)
                    redrawn.insert(item)
                default:
                    break
                }
            }
        }
        attachmentRevision = nowAttachments
        let nowOpened = chat.openedAgents
        let nowGroups = chat.groupStates
        if nowOpened != openedAgents || nowGroups != groupStates {
            let oldOpened = openedAgents
            let oldGroups = groupStates
            openedAgents = nowOpened
            groupStates = nowGroups
            for case .row(let id) in items {
                guard let row = chat.row(id) else { continue }
                let agentChanged = row.opens.map { oldOpened[$0] != nowOpened[$0] } ?? false
                let groupChanged = row.group.map { oldGroups[$0.first] != nowGroups[$0.first] } ?? false
                if agentChanged || groupChanged {
                    stack.forget(.row(id))
                    redrawn.insert(.row(id))
                }
            }
        }
        if currentOlder != older {
            older = currentOlder
            stack.forget(.older)
            redrawn.insert(.older)
        }
        if currentLanding != landing {
            for index in currentLanding.indices where index >= landing.count || landing[index] != currentLanding[index] {
                stack.forget(.landing(index))
                redrawn.insert(.landing(index))
            }
            landing = currentLanding
        }
        if running != live {
            for id in [live?.row, running?.row].compactMap({ $0 }) {
                stack.forget(.row(id))
                redrawn.insert(.row(id))
                changedRows.insert(id)
            }
            live = running
        }
        let tailAppend: Bool = {
            guard itemsChanged, items.count >= previousItems.count else { return false }
            for i in previousItems.indices where items[i] != previousItems[i] { return false }
            return true
        }()
        // A row whose neighbours moved draws again: its rail, or a turn's
        // closing words, came or went without the row changing.
        let movedJoins: [String]
        if !itemsChanged || tailAppend {
            movedJoins = forgetMovedJoinsIncremental(
                items, changedRows: changedRows, previousCount: previousItems.count)
        } else {
            movedJoins = forgetMovedJoins(items)
        }
        for id in movedJoins { redrawn.insert(.row(id)) }
        if itemsChanged { stack.set(items, width: columnWidth) }
        let standaloneActivity = running == nil ? activity : nil
        let bgJobs = chat.backgroundJobs
        let subagents = chat.liveSubagents
        if standaloneActivity != shownActivity || bgJobs != shownBackgroundJobs || subagents != shownSubagents {
            shownActivity = standaloneActivity
            shownBackgroundJobs = bgJobs
            shownSubagents = subagents
            if sig.showActivity { redrawn.insert(.activity) }
        }
        for item in redrawn where cells[item] != nil {
            reconfigureCell(for: item, chat: chat)
        }
        let nowMarks = chat.marks
        if nowMarks != marks { marks = nowMarks }
        let toEnd = jumps.jumpRequested(chat.toNewest)
        guard laidOut else {
            needsLayout = true
            return
        }
        settle(holding: toEnd ? nil : held)
        if toEnd { toNewest() }
        backToWhereLeft()
        goIfAsked()
        showRuler()
    }

    private static func rowHasAttachments(_ row: Row) -> Bool {
        switch row.kind {
        case .prose(let parts, _, _), .prompt(let parts, _):
            return parts.contains { if case .attachment = $0 { true } else { false } }
        case .image(let image, _, _):
            return image != nil
        default:
            return false
        }
    }

    /// Incremental join check when no existing row was removed or reordered:
    /// only rows whose own content changed, the row immediately above a changed
    /// row, or the old tail row before newly appended items can have a new join.
    private func forgetMovedJoinsIncremental(
        _ items: [FeedItem], changedRows: Set<String>, previousCount: Int
    ) -> [String] {
        guard let chat else { return [] }
        var candidates = changedRows
        if previousCount > 0, previousCount < items.count {
            for i in stride(from: previousCount - 1, through: 0, by: -1) {
                if case .row(let id) = items[i] {
                    candidates.insert(id)
                    break
                }
            }
        }
        for id in changedRows {
            if let above = chat.rowId(above: id) {
                candidates.insert(above)
            }
        }
        guard !candidates.isEmpty else { return [] }
        var moved: [String] = []
        for id in candidates {
            guard let was = joins[id], stack.measured(.row(id)) else { continue }
            if join(of: id, in: chat) != was {
                stack.forget(.row(id))
                joins[id] = nil
                moved.append(id)
            }
        }
        return moved
    }

    /// Forgets the height of every measured row whose rail now joins the
    /// row below differently, or under which a turn's closing words now
    /// draw or no longer do, and names them: a rail that runs on draws a
    /// shorter gap under its row, and what decides it is the row below,
    /// which can land or go without the row itself changing.
    private func forgetMovedJoins(_ items: [FeedItem]) -> [String] {
        guard let chat else { return [] }
        var moved: [String] = []
        var kept: [String: RailJoin] = [:]
        for case .row(let id) in items {
            guard let was = joins[id], stack.measured(.row(id)) else { continue }
            if join(of: id, in: chat) != was {
                stack.forget(.row(id))
                moved.append(id)
            } else {
                kept[id] = was
            }
        }
        joins = kept
        return moved
    }

    private func join(of id: String, in chat: any ChatSurface) -> RailJoin? {
        chat.row(id).map {
            RailJoin.of($0, next: chat.row(below: id))
        }
    }

    // MARK: - Placing the rows

    /// The width the rows' lines break for, and their heights are measured at.
    private var columnWidth: CGFloat { column.lines }

    /// Stands the rows in `column`. The screen decides it, for the rows and
    /// the composer alike; the feed's own width is no guide, as it takes
    /// every width on the way while the screen slides to another layout.
    func stand(in column: FeedColumn) {
        guard column != self.column else { return }
        self.column = column
        settle()
    }

    /// The view, in the stack's space.
    /// Where a row starts, below the top of the view; none while it is not
    /// laid out.
    public func top(of id: String) -> CGFloat? {
        stack.frame(of: .row(id)).map { $0.minY - inStack.minY }
    }

    private var inStack: CGRect {
        let bounds = contentView.bounds
        return CGRect(x: 0, y: bounds.minY - Self.top, width: columnWidth, height: bounds.height)
    }

    /// Whether this pass keeps the bottom: the reader follows and is not
    /// moving the list.
    private var keepsBottom: Bool {
        FeedFollowing.keepsBottom(following: chat?.following ?? true, readerMoving: reader.moving)
    }

    /// Where the newest row sits at the bottom; the top when the rows fit.
    private var bottomOffset: CGFloat {
        max(0, document.frame.height - contentView.bounds.height)
    }

    /// How far above the bottom the reader is.
    public var aboveBottom: CGFloat {
        bottomOffset - contentView.bounds.minY
    }

    /// Heights change here and nowhere else, each change with the move that
    /// answers it, before the rows are placed: the bottom kept for a reader
    /// following, the row they read held where it is on screen for a reader
    /// in history. Rows are measured one at a time, nearest the view first,
    /// with the stack and the place kept after each, until nothing near is
    /// unmeasured; each round measures one row, so it ends.
    private func settle(holding given: FeedStack<FeedItem>.Place? = nil) {
        guard !settling, laidOut, chat != nil else { return }
        let width = columnWidth
        guard width > 0 else { return }
        settling = true
        defer { settling = false }
        let keeps = keepsBottom
        let held = keeps ? nil : (given ?? hold())
        if width != measuredWidth {
            if inLiveResize, measuredWidth > 0 {
                resized = true
            } else {
                stack.forgetAll()
            }
            measuredWidth = width
        }
        while true {
            stack.stackIfStale(width: width)
            sizeDocument()
            if keeps { keepBottom() }
            if let held { restore(held) }
            guard stack.measure(around: inStack, upward: keeps, by: measure) else { break }
        }
        place()
        askOlderIfNear()
        showRuler()
    }

    private func sizeDocument() {
        let size = NSSize(width: contentView.bounds.width, height: Self.top + stack.height + Self.bottom)
        guard document.frame.size != size else { return }
        moving = true
        document.setFrameSize(size)
        moving = false
    }

    private func keepBottom() {
        let bottom = bottomOffset
        guard abs(contentView.bounds.minY - bottom) > 0.5 else { return }
        move(to: bottom)
    }

    /// The first row on screen (the one crossing the top of the view, or
    /// the first below it), and how far below the top of the view it
    /// starts. Never a notice: a notice stands above the oldest row, and a
    /// page lands between the two.
    private func hold() -> FeedStack<FeedItem>.Place? {
        let view = inStack
        // A turn line the reader opened or closed stays where they clicked
        // it, whatever its work does to the rows around it.
        if let id = chat?.heldRow,
            let held = stack.hold(.row(id), offset: view.minY, top: view.minY, bottom: view.maxY)
        {
            return held
        }
        return stack.hold(offset: view.minY, top: view.minY, bottom: view.maxY) { $0.isRow }
    }

    /// Puts a held row back where it was on screen, if the rows moved it.
    private func restore(_ held: FeedStack<FeedItem>.Place) {
        guard let target = stack.restoring(held, at: inStack.minY) else { return }
        move(to: target + Self.top)
    }

    /// Moves the list as a move of its own, which says nothing about where
    /// the reader is.
    private func move(to y: CGFloat) {
        let clamped = min(max(0, y), bottomOffset)
        guard abs(contentView.bounds.minY - clamped) > 0.01 else { return }
        moving = true
        contentView.scroll(to: NSPoint(x: 0, y: clamped))
        reflectScrolledClipView(contentView)
        moving = false
    }

    /// A send, a reset or the reader asking: the model follows again and
    /// the list is at the bottom now, as the same move that keeps it there.
    private func toNewest() {
        endGlide()
        settle()
        move(to: bottomOffset)
        settle()
    }

    /// Gives every item near the view a native cell at its frame, and puts
    /// aside those of items gone from near it.
    private func place() {
        let near = deferMargin ? inStack : inStack.insetBy(dx: 0, dy: -Self.margin)
        var shown = Set<FeedItem>()
        for index in stack.indices(meeting: near) {
            let frame = stack.frames[index]
            guard frame.height > 0 else { continue }
            let item = stack.items[index]
            shown.insert(item)
            let view = cell(for: item)
            // On the way to another width a prompt keeps to the right edge,
            // where its bubble is, and everything else to the left.
            let x = view.cellKind == .prompt ? column.right - column.lines : column.left
            view.place(at: backingAlignedRect(frame.offsetBy(dx: x, dy: Self.top), options: .alignAllEdgesNearest))
            if view.isHidden { view.isHidden = false }
        }
        for (item, cell) in cells where !shown.contains(item) {
            cells[item] = nil
            recycle(cell)
        }
    }

    private func recycle(_ cell: MacFeedCell) {
        cell.prepareForReuse()
        var bucket = spares[cell.cellKind] ?? []
        if bucket.count < Self.sparesPerKind {
            cell.isHidden = true
            bucket.append(cell)
            spares[cell.cellKind] = bucket
        } else {
            cell.removeFromSuperview()
        }
    }

    /// Reconfigures an existing live cell in place when its kind still matches
    /// (preserving streaming `NSTextStorage` layout), or swaps it for a matching cell.
    private func reconfigureCell(for item: FeedItem, chat: any ChatSurface) {
        let needed = MacFeedCell.kind(for: item, chat: chat)
        if let existing = cells[item] {
            if existing.cellKind == needed {
                configure(existing, for: item, chat: chat)
                return
            }
            cells[item] = nil
            recycle(existing)
        }
        _ = cell(for: item)
    }

    /// The item's native cell, made or taken from the reuse pool; it stands
    /// hidden until placed.
    private func cell(for item: FeedItem) -> MacFeedCell {
        guard let chat else { return MacNoticeCell() }
        let needed = MacFeedCell.kind(for: item, chat: chat)
        if let existing = cells[item] {
            if existing.cellKind == needed { return existing }
            cells[item] = nil
            recycle(existing)
        }
        let view: MacFeedCell
        if var bucket = spares[needed], let reused = bucket.popLast() {
            spares[needed] = bucket
            view = reused
        } else {
            view = makeCell(kind: needed)
            view.isHidden = true
            document.addSubview(view)
        }
        configure(view, for: item, chat: chat)
        cells[item] = view
        return view
    }

    private func makeCell(kind: MacFeedCellKind) -> MacFeedCell {
        switch kind {
        case .prose: MacProseCell()
        case .foldLine: MacFoldLineCell()
        case .grid: MacGridCell()
        case .prompt: MacPromptCell()
        case .rule: MacRuleCell()
        case .notice: MacNoticeCell()
        }
    }

    private func configure(_ cell: MacFeedCell, for item: FeedItem, chat: any ChatSurface) {
        switch item {
        case .older, .loading, .nothingYet, .activity:
            (cell as? MacNoticeCell)?.configure(item: item, chat: chat, host: context.host)
        case .landing(let index):
            guard index < chat.landing.count else { return }
            let prompt = chat.landing[index]
            (cell as? MacPromptCell)?.configure(
                parts: prompt.text,
                steered: false,
                underway: ChatWords.underway(prompt.underway, host: context.host),
                highlighting: context.highlighting,
                attachments: chat.attachmentRevision,
                links: links())
        case .row(let id):
            guard let row = chat.row(id) else { return }
            let rowLive = live?.row == id ? live : nil
            if cell is MacProseCell || cell is MacPromptCell {
                cell.reply = { [weak self] words in self?.chat?.reply(quoting: words) }
                cell.takesReplies = { [weak self] in self?.chat?.takesReplies ?? false }
            }
            switch cell {
            case let prose as MacProseCell:
                prose.configure(
                    row: row, highlighting: context.highlighting, attachments: chat.attachmentRevision(of: id),
                    links: links())
            case let fold as MacFoldLineCell:
                fold.configure(row: row, host: context.host) { [weak self] in
                    if let turn = row.foldedTurn { self?.chat?.toggleTurn(turn, at: row.id) }
                }
            case let prompt as MacPromptCell:
                if case .prompt(let text, let steered) = row.kind {
                    prompt.configure(
                        parts: text,
                        steered: steered,
                        expanded: chat.isExpanded(id),
                        toggle: { [weak self] in self?.chat?.toggle(id) },
                        highlighting: context.highlighting,
                        attachments: chat.attachmentRevision(of: id),
                        links: links())
                }
            case let rule as MacRuleCell:
                switch row.kind {
                case .compaction(let before, let after, let automatic, let idle):
                    rule.configure(label: ChatWords.compaction(
                        before: before, after: after, automatic: automatic, idle: idle))
                case .boundary(let kind, let cause):
                    rule.configure(label: ChatWords.boundary(kind, cause: cause))
                default:
                    break
                }
            case let grid as MacGridCell:
                grid.configure(
                    row: row,
                    chat: chat,
                    live: rowLive?.timed == true ? chat.activity : nil,
                    pulsing: rowLive?.timed == false,
                    host: context.host,
                    highlighting: context.highlighting,
                    openAgent: context.actions.openAgent,
                    links: links())
            default:
                break
            }
        }
    }

    /// What a message's attachments read and open in the current chat.
    private func links() -> MessageLinks {
        MessageLinks(
            bytes: { [weak self] in self?.chat?.bytes(of: $0) },
            open: { [weak self] in self?.chat?.open(attachment: $0) },
            openReview: context.actions.openSentReview)
    }

    /// The oldest rows near the view ask for the page before them, before
    /// the reader reaches them; a page landing holds their place, and if
    /// they are still near, the next is asked for.
    private func askOlderIfNear() {
        guard let chat, chat.hasOlder, revision == chat.revision, let first = stack.indices(meeting: inStack).first
        else { return }
        let near = first < FeedFollowing.nearOldest || inStack.minY < 2 * contentView.bounds.height
        let fits = document.frame.height <= contentView.bounds.height
        if FeedFollowing.asksOlder(nearOldest: near, following: chat.following, fits: fits) { chat.reachedTop() }
    }

    // MARK: - The person's messages

    private func showRuler() {
        ruler.show(marks.map(\.order), reading: chat?.messageRead)
    }

    /// A glide to a message: how much of the way is done.
    private struct Glide {
        static let duration: CFTimeInterval = 0.32
        let to: FeedStack<FeedItem>.Place
        let link: CADisplayLink
        var began: CFTimeInterval?
        var done: CGFloat = 0
    }

    /// Goes to the message the chat says to, if it has not been gone to.
    /// Puts the reader of a feed made anew where they left the chat, once,
    /// when the rows are first laid out; a row no longer loaded leaves them
    /// at the newest.
    private func backToWhereLeft() {
        guard let left = leftAt else { return }
        leftAt = nil
        guard stack.frame(of: .row(left.row)) != nil else { return }
        settle(holding: FeedStack<FeedItem>.Place(item: .row(left.row), below: Self.landing + left.below))
    }

    private func goIfAsked() {
        guard let jump = chat?.jump, jump.number != jumped, let frame = stack.frame(of: .row(jump.row))
        else { return }
        jumped = jump.number
        endGlide()
        let to = FeedStack<FeedItem>.Place(item: .row(jump.row), below: Self.landing)
        let way = abs(frame.minY - to.below - inStack.minY)
        // A window on no display is never asked for a frame.
        if way <= Self.furthestGlide, window?.screen != nil,
            !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        {
            beginGlide(to: to)
        } else {
            land(at: to)
        }
    }

    func beginGlide(to place: FeedStack<FeedItem>.Place) {
        let link = displayLink(target: self, selector: #selector(glideFrame))
        glide = Glide(to: place, link: link)
        link.add(to: .main, forMode: .common)
    }

    @objc private func glideFrame(_ link: CADisplayLink) {
        glideOn(from: link.timestamp, to: link.targetTimestamp)
    }

    /// Rows are measured as they come near and move what is below them, so
    /// each frame covers its share of the way still left, from where the
    /// message stands now.
    func glideOn(from now: CFTimeInterval, to next: CFTimeInterval) {
        guard var glide, let frame = stack.frame(of: glide.to.item) else { return endGlide() }
        let began = glide.began ?? now
        let passed = min(1, (next - began) / Glide.duration)
        guard passed < 1 else {
            endGlide()
            return land(at: glide.to)
        }
        let done = 1 - pow(1 - passed, 3)
        let left = frame.minY - glide.to.below - inStack.minY
        glide.began = began
        move(to: contentView.bounds.minY + left * (done - glide.done) / (1 - glide.done))
        glide.done = done
        self.glide = glide
        settle()
    }

    /// The glide's link keeps the feed until it ends, and gets no frames in
    /// no window.
    private func endGlide() {
        glide?.link.invalidate()
        glide = nil
    }

    /// Stands a message at its place and brightens it for a moment, so the
    /// eye finds it.
    private func land(at place: FeedStack<FeedItem>.Place) {
        settle(holding: place)
        if aboveBottom <= FeedFollowing.landing { chat?.reading(atNewest: true, at: readerAt) }
        (cells[place.item] as? MacPromptCell)?.brighten()
        showRuler()
    }

    // MARK: - Measuring

    /// A row's content at the column's width, measured natively by the AppKit
    /// cell that draws it.
    private func measure(_ item: FeedItem) -> CGFloat? {
        guard let chat else { return nil }
        let width = columnWidth
        guard width > 0 else { return nil }
        if case .row(let id) = item { joins[id] = join(of: id, in: chat) }
        let height = cell(for: item).preferredHeight(forWidth: width)
        // A row that grows to whatever it is offered stands at the estimate
        // rather than taking the feed with it.
        guard height.isFinite, height < Self.tallest else { return Self.estimate }
        return height.rounded(.up)
    }

    // MARK: - The reader

    @objc private func clipMoved() {
        guard !moving, !settling, let chat else { return }
        if let atNewest = FeedFollowing.moved(
            aboveBottom: aboveBottom, readerMoving: reader.moving, listMoving: false)
        {
            chat.reading(atNewest: atNewest, at: readerAt)
        }
        settle()
    }

    /// The row at the line the reader reads from, where a message gone to
    /// starts, and how far below that line it begins: what the chat steps
    /// to the next or previous message from, and keeps their place by.
    private var readerAt: (row: String, below: CGFloat)? {
        let line = inStack.minY + Self.landing
        guard let (item, frame) = stack.first(endingBelow: line, startingAbove: inStack.maxY, where: \.isRow),
            case .row(let id) = item
        else { return nil }
        return (id, frame.minY - line)
    }

    /// The reader's wheel or trackpad: the moves it makes are theirs, and
    /// while their gesture or its momentum lasts the bottom is not kept
    /// against them. Once it ends the list settles, keeping the bottom if
    /// they follow.
    public override func scrollWheel(with event: NSEvent) {
        reader.note(event)
        readerBegins()
        super.scrollWheel(with: event)
        readerEnds()
    }

    // The keys that page and scroll a scroll view are the reader's too.
    public override func pageUp(_ sender: Any?) {
        readerBegins()
        super.pageUp(sender)
        readerEnds()
    }

    public override func pageDown(_ sender: Any?) {
        readerBegins()
        super.pageDown(sender)
        readerEnds()
    }

    public override func scrollPageUp(_ sender: Any?) {
        readerBegins()
        super.scrollPageUp(sender)
        readerEnds()
    }

    public override func scrollPageDown(_ sender: Any?) {
        readerBegins()
        super.scrollPageDown(sender)
        readerEnds()
    }

    public override func scrollToBeginningOfDocument(_ sender: Any?) {
        readerBegins()
        super.scrollToBeginningOfDocument(sender)
        readerEnds()
    }

    public override func scrollToEndOfDocument(_ sender: Any?) {
        readerBegins()
        super.scrollToEndOfDocument(sender)
        readerEnds()
    }

    private func readerBegins() {
        readerTakesOver()
        reader.inWheel += 1
        reader.last = ProcessInfo.processInfo.systemUptime
    }

    /// Once the reader rests the list settles, keeping the bottom if they
    /// follow.
    private func readerEnds() {
        reader.inWheel -= 1
        settleAfterReader += 1
        let ticket = settleAfterReader
        DispatchQueue.main.asyncAfter(deadline: .now() + ReaderMotion.rest + 0.02) { [weak self] in
            guard let self, self.settleAfterReader == ticket, !self.reader.moving else { return }
            self.settle()
        }
    }

    @objc private func liveScrollStarted() {
        readerTakesOver()
        reader.live = true
    }

    private func readerTakesOver() {
        endGlide()
        chat?.readerMoved()
    }

    @objc private func liveScrollEnded() {
        reader.live = false
        settle()
    }

    public override func layout() {
        super.layout()
        ruler.frame = bounds
        laidOut = contentView.bounds.width > 0
        settle()
        if laidOut {
            backToWhereLeft()
            goIfAsked()
        }
    }

    public override func viewDidEndLiveResize() {
        super.viewDidEndLiveResize()
        guard resized else { return }
        resized = false
        stack.forgetAll()
        settle()
    }

}

/// Whether the reader is moving the list, read from what their wheel and
/// trackpad last said: inside a wheel event, while a gesture or its
/// momentum lasts, while a scroller is dragged, and a moment after a plain
/// wheel's tick. A gesture whose end was never heard stops counting a
/// second after its last event, so nothing waits on it for ever.
private struct ReaderMotion {
    /// How long after a plain wheel tick the reader still counts as moving.
    static let rest: TimeInterval = 0.2
    var inWheel = 0
    var gesture = false
    var momentum = false
    var live = false
    var last: TimeInterval = 0

    var moving: Bool {
        if inWheel > 0 || live { return true }
        let since = ProcessInfo.processInfo.systemUptime - last
        if gesture || momentum { return since < 1 }
        return since < Self.rest
    }

    mutating func note(_ event: NSEvent) {
        last = ProcessInfo.processInfo.systemUptime
        if event.phase.contains(.began) || event.phase.contains(.mayBegin) { gesture = true }
        if event.phase.contains(.ended) || event.phase.contains(.cancelled) { gesture = false }
        if event.momentumPhase.contains(.began) { momentum = true }
        if event.momentumPhase.contains(.ended) || event.momentumPhase.contains(.cancelled) { momentum = false }
    }
}

/// What a feed's rows read from around them: the host's name, how code is
/// coloured, and what a row's links open.
struct FeedContext: Equatable {
    var host = ""
    var highlighting = CodeHighlighting.shared
    var actions = FeedActions()

    static func == (a: FeedContext, b: FeedContext) -> Bool {
        a.host == b.host && a.highlighting == b.highlighting
    }
}

struct FeedActions {
    var openAgent: @MainActor (AgentKey) -> Void = { _ in }
    var openFile: @MainActor (FileLink) -> Void = { _ in }
    var openStep: @MainActor (FileLink) -> Void = { _ in }
    var openSentReview: @MainActor (SentReviewChip.Sent) -> Void = { _ in }
    var openWeb: @MainActor (URL) -> Void = { Outside.current.open($0) }
    var openAsPreview: @MainActor (URL) -> Void = { _ in }
    var previewDevice: @MainActor () -> String? = { nil }
}

/// The rows' document: top-down, as a chat is laid out.
private final class FeedDocument: NSView {
    // AppKit asks this of every view between a row and the window each time
    // it maps a point or draws, many times a frame; overridden on the main
    // actor, each answer would first check which thread asked.
    nonisolated override var isFlipped: Bool { true }

    override func makeBackingLayer() -> CALayer {
        let layer = super.makeBackingLayer()
        layer.contentsFormat = .RGBA8Uint
        return layer
    }
}

private final class FeedClip: NSClipView {
    nonisolated override var isFlipped: Bool { true }

    override func makeBackingLayer() -> CALayer {
        let layer = super.makeBackingLayer()
        layer.contentsFormat = .RGBA8Uint
        return layer
    }
}

/// Where a feed's rows stand, from the feed's left edge.
///
/// While the screen slides to another layout the edges are on their way
/// there and the width the lines break for is already the one they end at,
/// so the lines break once and the rows then only move.
struct FeedColumn: Equatable {
    var left: CGFloat = 0
    var right: CGFloat = 0
    var lines: CGFloat = 0

    init(left: CGFloat = 0, right: CGFloat = 0, lines: CGFloat = 0) {
        self.left = left
        self.right = right
        self.lines = lines
    }

    init(_ column: ChatColumn) {
        self.left = column.x
        self.right = column.x + column.width
        self.lines = column.width
    }
}
