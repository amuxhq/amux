import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The main window as the core has it: the rail, the list beside the chat,
/// the chat or the page in the middle, and the tool window, under one title
/// row. What shows where is the core's; how wide each column is, and
/// whether the list fits beside the rest, is the window's, which tells the
/// core.
///
/// The columns are placed by hand in `layout()`: their widths come from one
/// sum (`ColumnLayout`) over the window's width and the widths the person
/// dragged, which constraints would only restate.
public final class DeskScreenView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let feeds: Feeds

    private let ground = MacWindowGroundView()
    private let titleRow: TitleRowView
    private let rail: DeskRailView
    /// One rounded window on the frame: the list, the chat and the tools,
    /// hairlines between them.
    private let workspace = MacView()
    private let workspaceEdge = WorkspaceEdgeView()
    private let sidebarSlot = MacSurfaceDeck<Rail>(ground: Palette.nsSidebar)
    private let detailSlot = MacSurfaceDeck<DetailSurface>(ground: Palette.nsContent)
    private let inspectorSlot = MacSurfaceView(fill: Palette.nsContent, clipsToBounds: true)
    private let sidebarEdge: MacColumnEdge
    private let inspectorEdge: MacColumnEdge
    private let goToFile: GoToFileOverlayView
    private let agentQuestions: AgentQuestionsObserverView

    private weak var lastChat: ChatMirror?
    private var toolsView: ToolsPartView?
    private var lastTools: ToolsView?
    private weak var lastToolsChat: ChatMirror?

    private var chrome: MacWindowChrome?
    private var fullScreen = false
    private var reportedFits: Bool?

    /// What last decided the columns, so a change to them slides and a
    /// change of chat does not.
    private var shape: Shape?
    private var animateNextLayout = false

    private enum DetailSurface: Hashable {
        case chat
        case newAgent
        case devices
        case usage
    }

    private struct Shape: Equatable {
        var sidebar: Bool
        /// The list has the chat's place, where both do not fit.
        var alone: Bool
        var inspecting: Bool
        var wide: Bool
        var chat: ChatId?
    }

    /// The columns' widths as the person last dragged them, kept across
    /// launches.
    private static var storedSidebar: CGFloat {
        get { width("sidebarWidth", or: Metrics.sidebar) }
        set { UserDefaults.standard.set(Double(newValue), forKey: "sidebarWidth") }
    }
    private static var storedInspector: CGFloat {
        get { width("inspectorWidth", or: Metrics.inspector) }
        set { UserDefaults.standard.set(Double(newValue), forKey: "inspectorWidth") }
    }

    private static func width(_ key: String, or usual: CGFloat) -> CGFloat {
        UserDefaults.standard.object(forKey: key) == nil ? usual : CGFloat(UserDefaults.standard.double(forKey: key))
    }

    public init(mirror: DeskMirror, desk: DeskDoing, feeds: Feeds = Feeds()) {
        self.mirror = mirror
        self.desk = desk
        self.feeds = feeds
        self.titleRow = TitleRowView(mirror: mirror, desk: desk)
        self.rail = DeskRailView(mirror: mirror, desk: desk)
        self.goToFile = GoToFileOverlayView(mirror: mirror, desk: desk)
        self.agentQuestions = AgentQuestionsObserverView(mirror: mirror, desk: desk)
        var layoutSelf: (() -> Void)?
        self.sidebarEdge = MacColumnEdge(
            range: Metrics.sidebarRange,
            getWidth: { DeskScreenView.storedSidebar },
            setWidth: { DeskScreenView.storedSidebar = $0; layoutSelf?() })
        self.inspectorEdge = MacColumnEdge(
            range: Metrics.inspectorRange, trailing: true,
            getWidth: { DeskScreenView.storedInspector },
            setWidth: { DeskScreenView.storedInspector = $0; layoutSelf?() })
        super.init(frame: .zero)
        layoutSelf = { [weak self] in self?.needsLayout = true }

        for view: NSView in [
            ground, titleRow, rail, workspace, workspaceEdge, sidebarSlot, detailSlot, inspectorSlot,
            sidebarEdge, inspectorEdge, goToFile,
        ] {
            view.translatesAutoresizingMaskIntoConstraints = true
        }
        ground.wantsLayer = true
        addSubview(ground)
        addSubview(titleRow)
        addSubview(workspace)
        // The usage glance is drawn out beside the rail, over the workspace
        // drawn before it.
        addSubview(rail)
        addSubview(workspaceEdge)
        workspace.layer?.cornerRadius = Radius.window
        workspace.layer?.cornerCurve = .continuous
        workspace.layer?.masksToBounds = true
        workspace.addSubview(sidebarSlot)
        workspace.addSubview(inspectorSlot)
        workspace.addSubview(detailSlot)
        workspace.addSubview(sidebarEdge)
        workspace.addSubview(inspectorEdge)
        addSubview(goToFile)
        goToFile.translatesAutoresizingMaskIntoConstraints = true
        addSubview(agentQuestions)
        applyAppearance()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        ground.layer?.backgroundColor = resolvedCGColor(Palette.nsFrame)
        workspace.layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            chrome = MacWindowChrome(window: window) { [weak self] now in
                guard let self, self.fullScreen != now else { return }
                self.fullScreen = now
                self.titleRow.fullScreen = now
                self.needsLayout = true
            }
        } else {
            chrome = nil
            // A link holds the view it calls: the slide ends where it was
            // going rather than keep this view alive.
            if slide != nil { endSlide() }
        }
    }

    // MARK: - What shows where

    public override func updateProperties() {
        super.updateProperties()
        let frame = mirror.frame
        let tools = frame.tools
        let inspecting = tools?.open == true
        let currentChat = frame.rail == .agents ? mirror.chat : nil
        let next = Shape(
            sidebar: frame.sidebar.on, alone: frame.sidebar.alone, inspecting: inspecting,
            wide: tools?.wide == true, chat: currentChat?.id)
        let shapeChanged = shape != next
        if let shape, shape.chat == next.chat, shape != next {
            // Another chat comes with its own tool window, open or shut, at
            // once: only opening or shutting it slides. The slide runs under
            // Reduce Motion too: it is a short move of the columns, which
            // shows where the opened pane came from, not a screen-wide one.
            animateNextLayout = true
        }
        shape = next

        placeSidebar(frame.rail)
        placeDetail(frame.rail, chat: currentChat)
        placeTools(tools)
        if shapeChanged {
            needsLayout = true
        }
    }

    private func placeSidebar(_ rail: Rail) {
        guard sidebarSlot.activeKey != rail else { return }
        sidebarSlot.show(rail) {
            switch rail {
            case .agents: DeskSidebarView(mirror: mirror, desk: desk)
            case .devices: DevicesSidebarPartView(mirror: mirror, desk: desk)
            case .usage: UsageSidebarPartView(mirror: mirror, desk: desk)
            }
        }
    }

    private func placeDetail(_ rail: Rail, chat: ChatMirror?) {
        let surface: DetailSurface =
            switch rail {
            case .agents: chat != nil ? .chat : .newAgent
            case .devices: .devices
            case .usage: .usage
            }
        switch surface {
        case .chat:
            guard let chat else { return }
            let view = detailSlot.show(.chat) {
                ChatPartView(chat: chat, mirror: mirror, desk: desk, feeds: feeds)
            }
            if let part = view as? ChatPartView, lastChat !== chat {
                part.update(chat: chat, mirror: mirror)
            }
            lastChat = chat
        case .newAgent:
            _ = detailSlot.show(.newAgent) { NewAgentPartView(mirror: mirror, desk: desk) }
        case .devices:
            _ = detailSlot.show(.devices) { DevicesPartView(mirror: mirror, desk: desk) }
        case .usage:
            _ = detailSlot.show(.usage) { UsagePartView(mirror: mirror, desk: desk) }
        }
    }

    private func placeTools(_ tools: ToolsView?) {
        guard let tools, let chat = mirror.shared.chats[tools.chat] else {
            toolsView?.removeFromSuperview()
            toolsView = nil
            lastTools = nil
            lastToolsChat = nil
            return
        }
        // A shut tool window is not drawn: bringing its tabs up to date, or
        // making them for a chat just opened, waits until it opens.
        guard tools.open else {
            toolsView?.setSurfaceActive(false)
            return
        }
        if let toolsView {
            toolsView.setSurfaceActive(true)
            if lastTools != tools || lastToolsChat !== chat {
                toolsView.update(tools: tools, chat: chat, mirror: mirror)
            }
        } else {
            let made = ToolsPartView(tools: tools, chat: chat, mirror: mirror, desk: desk)
            inspectorSlot.addPinnedSubview(made)
            toolsView = made
        }
        lastTools = tools
        lastToolsChat = chat
    }

    // MARK: - The columns

    public override func layout() {
        super.layout()
        let size = bounds.size
        guard size.width > 0, size.height > 0 else { return }
        // The columns as `updateProperties` last took them, not as the core
        // has them now: a change reaching the core marks this view for
        // layout before `updateProperties` sees it and asks for a slide.
        let frame = mirror.frame
        let shape = self.shape ?? Shape(
            sidebar: frame.sidebar.on, alone: frame.sidebar.alone, inspecting: frame.tools?.open == true,
            wide: frame.tools?.wide == true, chat: mirror.chat?.id)
        let inspecting = shape.inspecting
        let columns = ColumnLayout(
            width: size.width - Metrics.rail - Metrics.gap,
            sidebar: Self.storedSidebar + 1,
            inspector: inspecting ? Self.storedInspector + 1 : 0,
            wide: shape.wide)
        if reportedFits != columns.showsSidebar {
            reportedFits = columns.showsSidebar
            let fits = columns.showsSidebar
            let desk = desk
            DispatchQueue.main.async { desk.send(.sidebar(.fits(fits))) }
        }
        // Too narrow for both, the list has the chat's place when asked for.
        let alone = shape.sidebar && shape.alone && !columns.showsSidebar
        let shows = shape.sidebar && columns.showsSidebar || alone

        ground.frame = bounds
        titleRow.frame = NSRect(x: 0, y: 0, width: size.width - Metrics.gap, height: Metrics.titleRow)
        titleRow.place(columns, sidebar: shows, inspecting: inspecting, sliding: animateNextLayout)
        rail.frame = NSRect(
            x: 0, y: Metrics.titleRow, width: Metrics.rail, height: size.height - Metrics.titleRow - Metrics.gap)
        let window = NSRect(
            x: Metrics.rail, y: Metrics.titleRow,
            width: size.width - Metrics.rail - Metrics.gap,
            height: size.height - Metrics.titleRow - Metrics.gap)
        workspace.frame = window
        // Straddling the edge, so it reads on the frame's side too.
        workspaceEdge.frame = window.insetBy(dx: -0.5, dy: -0.5)
        goToFile.frame = NSRect(x: 0, y: 0, width: bounds.width - Metrics.gap, height: bounds.height)

        let room = window.width
        let height = window.height
        let sidebarWidth = alone ? room : shows ? columns.sidebar : 0
        let inspectorWidth = inspecting ? (columns.wide ? room - sidebarWidth : columns.inspector) : 0

        var frames: [(NSView, NSRect)] = []
        frames.append((sidebarSlot, NSRect(x: 0, y: 0, width: alone ? room : max(0, columns.sidebar - 1), height: height)))
        let grab = MacColumnEdge.grab
        frames.append((sidebarEdge, NSRect(x: sidebarWidth - 1 - grab, y: 0, width: 1 + 2 * grab, height: height)))
        let detailWidth = columns.wide ? 0 : room - sidebarWidth - inspectorWidth
        frames.append((detailSlot, NSRect(x: sidebarWidth, y: 0, width: max(detailWidth, ColumnLayout.centre), height: height)))
        let toolsX = room - inspectorWidth
        frames.append((inspectorEdge, NSRect(x: toolsX - grab, y: 0, width: 1 + 2 * grab, height: height)))
        let inspectorX = columns.wide ? toolsX : toolsX + 1
        frames.append((inspectorSlot, NSRect(x: inspectorX, y: 0, width: max(0, room - inspectorX), height: height)))

        sidebarEdge.isHidden = !shows || alone
        inspectorEdge.isHidden = !inspecting || columns.wide
        // Moving the tool column takes its whole tree out of the window and
        // back, so it only moves when it is on the wrong side of the chat.
        let order = workspace.subviews
        if (order.firstIndex(of: inspectorSlot)! > order.firstIndex(of: detailSlot)!) != columns.wide {
            inspectorSlot.removeFromSuperview()
            workspace.addSubview(inspectorSlot, positioned: columns.wide ? .above : .below, relativeTo: detailSlot)
        }

        let visible: [(NSView, Bool)] = [
            (sidebarSlot, shows), (detailSlot, !columns.wide && !alone), (inspectorSlot, inspecting),
        ]
        if animateNextLayout {
            animateNextLayout = false
            for (view, on) in visible where on { view.isHidden = false }
            (detailSlot.activeContent as? ChatPartView)?.slidingTo = max(detailWidth, ColumnLayout.centre)
            var from = frames.map(\.0.frame)
            // The tools stand still at their width while the chat's edge
            // passes over them, rather than lay out a terminal or a review
            // at every width between.
            if let tools = frames.firstIndex(where: { $0.0 === inspectorSlot }), !columns.wide {
                if from[tools].width == 0 {
                    from[tools] = frames[tools].1
                } else if !inspecting {
                    frames[tools].1 = from[tools]
                }
            }
            slide = Slide(from: from, to: frames, start: CACurrentMediaTime())
            // A window on no display is never asked for a frame: there the
            // columns go straight where they end.
            if slideLink == nil, self.window?.screen != nil {
                let link = displayLink(target: self, selector: #selector(slideFrame))
                link.add(to: .main, forMode: .common)
                slideLink = link
            }
            if slideLink == nil { endSlide() }
            // A sleeping display calls no link: the slide ends on time anyway.
            let start = slide?.start
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.slideTime + 0.1) { [weak self] in
                guard let self, let start, self.slide?.start == start else { return }
                self.endSlide()
            }
        } else if slide != nil {
            // The columns change again on the way: the slide heads there.
            slide?.to = frames
        } else {
            for (view, rect) in frames where view.frame != rect { view.frame = rect }
            for (view, on) in visible { view.isHidden = !on }
        }
    }

    /// The columns on their way from one layout to another.
    private struct Slide {
        var from: [NSRect]
        var to: [(NSView, NSRect)]
        let start: CFTimeInterval
    }

    private var slide: Slide?
    private var slideLink: CADisplayLink?
    private static let slideTime: CFTimeInterval = 0.2
    private static let slideCurve = TimingCurve(x1: 0.2, y1: 0.9, x2: 0.3, y2: 1)

    /// One frame of the slide. The chat is laid out at every step, as it is
    /// drawn; moving only its layer would leave what it holds where it ends,
    /// with the edges passing over it.
    @objc private func slideFrame(_ link: CADisplayLink) {
        guard let slide else { return }
        let gone = (link.targetTimestamp - slide.start) / Self.slideTime
        let along = Self.slideCurve(gone)
        for ((view, to), from) in zip(slide.to, slide.from) {
            let rect = NSRect(
                x: (from.minX + (to.minX - from.minX) * along).rounded(),
                y: from.minY + (to.minY - from.minY) * along,
                width: (from.width + (to.width - from.width) * along).rounded(),
                height: from.height + (to.height - from.height) * along)
            if view.frame != rect { view.frame = rect }
        }
        titleRow.slide(along)
        guard gone >= 1 else { return }
        endSlide()
    }

    /// The columns where the slide was taking them, and the slots it no
    /// longer needs hidden.
    private func endSlide() {
        slideLink?.invalidate()
        slideLink = nil
        slide?.to.forEach { view, rect in if view.frame != rect { view.frame = rect } }
        slide = nil
        titleRow.slide(1)
        (detailSlot.activeContent as? ChatPartView)?.slidingTo = nil
        let still = shape
        let alone = still?.alone == true && reportedFits == false
        sidebarSlot.isHidden = !(still?.sidebar == true && (reportedFits == true || alone))
        detailSlot.isHidden = still?.wide == true && still?.inspecting == true || alone
        inspectorSlot.isHidden = still?.inspecting != true
    }

    /// What settling it cuts short, and whether its conversation can go on.
    static func settling(_ card: FleetCard, _ warning: SettleWarning) -> String {
        let cuts = ChatWords.closeCuts(name: card.name, warning)
        let after =
            ChatWords.settleEndsForGood(provider: card.providerName, warning)
            ?? "Its chat and edits stay, and a message resumes it."
        return [cuts, "Settling stops it now.", after].compactMap { $0 }.joined(separator: " ")
    }
}

/// Asks what the agent list and the open chat's review want answered. The
/// review's is asked here because both its page and the chat's composer can
/// raise it, and either may be on screen without the other. Observed in
/// isolation so `DeskScreenView` does not re-run layout on every question or
/// badge change.
private final class AgentQuestionsObserverView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let questions = AlertSlot()
    private let questionSheets = SheetSlot()
    private let reviewQuestions = AlertSlot()

    init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        super.init(frame: .zero)
        isHidden = true
    }

    isolated deinit {
        questions.dismiss()
        questionSheets.dismiss()
        reviewQuestions.dismiss()
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            questions.dismiss()
            questionSheets.dismiss()
            reviewQuestions.dismiss()
        }
    }

    override func updateProperties() {
        super.updateProperties()
        askOfReview()
        let pages = mirror.shared.pages
        let desk = desk
        switch pages.agents?.question {
        case .settle(let card, let warning, let settle, let cancel)?:
            questionSheets.dismiss()
            questions.show(
                "settle|\(card.name)", on: window,
                title: "Settle \(card.name)?",
                message: DeskScreenView.settling(card, warning),
                buttons: [
                    .init(title: "Settle", role: .destructive) { desk.press(settle) },
                    .init(title: "Cancel", role: .cancel) { desk.press(cancel) },
                ])
        case .rename(let card, let name, let refused, let rename, let cancel)?:
            questions.dismiss()
            let profile = pages.agents?.profile ?? ByteKey()
            questionSheets.show(
                "rename", on: window,
                make: {
                    RenameSheetView(
                        profile: profile, card: card, name: name, refused: refused, rename: rename, cancel: cancel,
                        desk: desk)
                },
                update: {
                    $0.update(profile: profile, card: card, name: name, refused: refused, rename: rename, cancel: cancel)
                })
        case .delete(let card, let warning, let delete, let cancel)?:
            questions.dismiss()
            questionSheets.show(
                "delete", on: window,
                make: { DeleteSheetView(card: card, warning: warning, delete: delete, cancel: cancel, desk: desk) },
                update: { $0.update(card: card, warning: warning, delete: delete, cancel: cancel) })
        case nil:
            questions.dismiss()
            questionSheets.dismiss()
        }
    }

    private func askOfReview() {
        let desk = desk
        let ask = { [reviewQuestions, window] (key: String, title: String, detail: String, verb: String, confirm: Offer, cancel: Offer) in
            reviewQuestions.show(
                key, on: window, title: title, message: detail,
                buttons: [
                    .init(title: verb, role: .destructive) { desk.press(confirm) },
                    .init(title: "Cancel", role: .cancel) { desk.press(cancel) },
                ])
        }
        switch mirror.chat?.parts.review?.question {
        case .discard(let comments, let confirm, let cancel)?:
            ask(
                "discard-\(comments)", ChatWords.discardDrafts(comments), ChatWords.discardDraftsDetail,
                "Discard Drafts", confirm, cancel)
        case .startOver(_, let confirm, let cancel)?:
            ask("startOver", ChatWords.startOverQuestion, ChatWords.startOverDetail, "Start Over", confirm, cancel)
        case .delete(let confirm, let cancel)?:
            ask("delete", ChatWords.deleteCommentQuestion, ChatWords.deleteCommentDetail, "Delete", confirm, cancel)
        case nil:
            reviewQuestions.dismiss()
        }
    }
}

/// The workspace's edge, drawn over it so it is not clipped by its corner.
private final class WorkspaceEdgeView: MacView {
    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        layer?.cornerRadius = Radius.window + 0.5
        layer?.cornerCurve = .continuous
        layer?.borderWidth = 1
        applyAppearance()
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.borderColor = resolvedCGColor(Palette.nsEdge)
    }
}

// MARK: - The title row

/// The frame's top, its parts over the columns under them: over the rail
/// and sidebar, the sidebar toggle and back and forward; over the chat, the
/// open agent's name and menu; over the tool column, past a short divider,
/// the tools' tabs. The empty parts are the frame, and drag the window.
private final class TitleRowView: MacWindowGroundView {
    private let mirror: DeskMirror
    private let desk: DeskDoing

    private let sidebarButton = MacBarButton(symbol: .panelLeftOpen, help: "Show sidebar (⌃⌘S)")
    private let backButton = MacBarButton(symbol: .arrowLeft, help: "Back (⌘[)")
    private let forwardButton = MacBarButton(symbol: .arrowRight, help: "Forward (⌘])")
    private let name: TitleNameView
    private let restart = MacPillButton("Restart to Update", style: .accent, small: true)
    private let divider = MacHairlineView(axis: .vertical)
    private let strip: ToolStripView
    private let wideButton = MacBarButton(symbol: .maximize2, help: "Expand tools (⇧⌥⌘I)")
    private let toggleInStrip = MacBarButton(symbol: .panelRight, help: "Show tools (⌥⌘I)")
    private let toggleAlone = MacBarButton(symbol: .panelRight, help: "Show tools (⌥⌘I)")

    var fullScreen = false {
        didSet { needsLayout = true }
    }

    private var columns = ColumnLayout(width: 0, sidebar: 0, inspector: 0)
    private var showsSidebar = false
    private var inspecting = false

    init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        self.name = TitleNameView(mirror: mirror, desk: desk)
        let end = MacHStackView(spacing: 2, arrangedSubviews: [wideButton, toggleInStrip])
        self.strip = ToolStripView(endView: end)
        super.init(frame: .zero)
        for view: NSView in [sidebarButton, backButton, forwardButton, name, restart, divider, strip, toggleAlone] {
            view.translatesAutoresizingMaskIntoConstraints = true
            addSubview(view)
        }
        divider.removeConstraints(divider.constraints)
        let menu = { mirror.frame.menu }
        sidebarButton.onClick = { desk.press(menu().sidebar) }
        backButton.onClick = { desk.press(menu().back) }
        forwardButton.onClick = { desk.press(menu().forward) }
        wideButton.onClick = { desk.press(menu().wide) }
        toggleInStrip.onClick = { desk.press(menu().tools) }
        toggleAlone.onClick = { desk.press(menu().tools) }
        restart.onClick = { if let update = mirror.shared.pages.update { desk.press(update.restart) } }
    }

    func place(_ columns: ColumnLayout, sidebar: Bool, inspecting: Bool, sliding: Bool) {
        if sliding {
            let moving: [NSView] = [name, restart, divider, strip]
            slideFrom = moving.filter { !$0.isHidden }.map { ($0, $0.frame) }
            along = 0
        }
        self.columns = columns
        if showsSidebar != sidebar {
            self.showsSidebar = sidebar
            setNeedsUpdateProperties()
        }
        self.inspecting = inspecting
        needsLayout = true
    }

    /// Where the row's parts were when the columns began to slide, and how
    /// far they have come since: they keep over the columns they belong to.
    private var slideFrom: [(NSView, NSRect)] = []
    private var along: CGFloat = 1

    func slide(_ along: CGFloat) {
        guard self.along != along else { return }
        self.along = along
        if along >= 1 { slideFrom = [] }
        needsLayout = true
    }

    /// Puts a part where it goes, or on its way there. One that was not
    /// showing fades in where it stays.
    private func put(_ view: NSView, at rect: NSRect) {
        guard along < 1 else {
            view.alphaValue = 1
            view.frame = rect
            return
        }
        guard let from = slideFrom.first(where: { $0.0 === view })?.1 else {
            view.alphaValue = along
            view.frame = rect
            return
        }
        view.frame = NSRect(
            x: (from.minX + (rect.minX - from.minX) * along).rounded(), y: rect.minY,
            width: (from.width + (rect.width - from.width) * along).rounded(), height: rect.height)
    }

    /// The room the window's buttons, the sidebar toggle and history take.
    private static var leftCluster: CGFloat { Metrics.windowButtons + 3 * 28 + 2 * 6 + 8 }

    override func updateProperties() {
        super.updateProperties()
        let frame = mirror.frame
        let menu = frame.menu
        let open = showsSidebar
        sidebarButton.symbol = open ? .panelLeftClose : .panelLeftOpen
        sidebarButton.helpText = open ? "Hide sidebar (⌃⌘S)" : "Show sidebar (⌃⌘S)"
        backButton.helpText = menu.back.why.map(ChatWords.why) ?? "Back (⌘[)"
        backButton.isEnabled = menu.back.ready != nil
        forwardButton.helpText = menu.forward.why.map(ChatWords.why) ?? "Forward (⌘])"
        forwardButton.isEnabled = menu.forward.ready != nil
        restart.isHidden = mirror.shared.pages.update == nil

        let tools = frame.tools
        let inspecting = tools?.open == true
        for toggle in [toggleInStrip, toggleAlone] {
            toggle.helpText =
                menu.tools.why.map(ChatWords.why) ?? (inspecting ? "Hide tools (⌥⌘I)" : "Show tools (⌥⌘I)")
            toggle.active = inspecting
            toggle.isEnabled = menu.tools.ready != nil
            toggle.isHidden = !menu.tools.shown
        }
        if let tools {
            wideButton.symbol = tools.wide ? .minimize2 : .maximize2
            wideButton.helpText = tools.wide ? "Show the chat (⇧⌥⌘I)" : "Expand tools (⇧⌥⌘I)"
            let desk = desk
            strip.update(
                tabs: ToolTabNames.items(tools, chat: mirror.chat, desk: desk),
                selected: tools.tabs.first(where: \.front)?.id,
                select: { id in if let tab = tools.tabs.first(where: { $0.id == id }) { desk.press(tab.show) } },
                newTab: { desk.press(tools.newTab) })
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let width = bounds.width
        let height = bounds.height
        let wide = columns.wide
        let shown = showsSidebar ? columns.sidebar : 0
        let left = max(
            Metrics.rail + shown, fullScreen ? Self.leftCluster - Metrics.windowButtons + 12 : Self.leftCluster)

        var x = fullScreen ? 12 : Metrics.windowButtons
        for button in [sidebarButton, backButton, forwardButton] {
            button.frame = NSRect(x: x, y: ((height - 26) / 2).rounded(), width: 28, height: 26)
            x += 28 + 6
        }

        // From the right: the tools' tabs or their toggle, then restarting.
        var right = width
        let tools = mirror.frame.tools
        strip.isHidden = !(wide || inspecting) || tools == nil
        divider.isHidden = strip.isHidden
        toggleAlone.isHidden = !strip.isHidden || !mirror.frame.menu.tools.shown
        if !strip.isHidden && !wide {
            let column = columns.inspector
            put(divider, at: NSRect(x: width - column, y: (height - 16) / 2, width: 1, height: 16))
            put(strip, at: NSRect(x: width - column + 1, y: (height - 28) / 2, width: column - 1 - 4, height: 28))
            right = width - column
        } else if strip.isHidden {
            if !toggleAlone.isHidden {
                toggleAlone.frame = NSRect(x: width - 4 - 28, y: ((height - 26) / 2).rounded(), width: 28, height: 26)
                right = width - 4 - 28
            }
        }
        if !restart.isHidden {
            let size = restart.fittingSize
            let restartX = (wide ? width - 10 - size.width : right - 10 - size.width)
            put(
                restart,
                at: NSRect(x: restartX, y: ((height - size.height) / 2).rounded(), width: size.width, height: size.height))
            right = restartX
        }

        if wide {
            let nameWidth = min(420, name.fittingSize.width, max(0, right - left - 18))
            name.behindTools = true
            put(name, at: NSRect(x: left + 10, y: 0, width: nameWidth, height: height))
            let dividerX = left + 10 + nameWidth + 8
            if !strip.isHidden {
                let stripEnd = restart.isHidden ? width : right - 10
                put(divider, at: NSRect(x: dividerX, y: (height - 16) / 2, width: 1, height: 16))
                put(
                    strip,
                    at: NSRect(
                        x: dividerX + 1, y: (height - 28) / 2, width: max(0, stripEnd - dividerX - 1 - 4), height: 28))
            }
        } else {
            name.behindTools = false
            let trailing: CGFloat = 6
            put(name, at: NSRect(x: left + 10, y: 0, width: max(0, right - left - 10 - trailing), height: height))
        }

        // The tools' tabs fade where they were as the chat covers the tools.
        if strip.isHidden, along < 1 {
            for (view, from) in slideFrom where view === strip || view === divider {
                view.isHidden = false
                view.alphaValue = 1 - along
                view.frame = from
            }
        }
    }
}

/// What the title row says over the middle: the open agent's place and
/// name, a menu of what can be done to it, and its device when that is not
/// this Mac; else what the middle shows.
private final class TitleNameView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing

    /// The name is as wide as the room between the row's buttons; past its
    /// words the row is the frame's ground, which moves the window.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }

    private let page = MacLabel("", size: .row, weight: .medium, lines: 1)
    private let tile = RepositoryTileView(repository: nil, size: 16)
    private let place = MacLabel("", size: .row, color: Palette.nsTextSecondary, lines: 1)
    private let placeSlash = MacLabel("/", size: .row, color: Palette.nsTextQuaternary, lines: 1)
    private let parentButton: MacButton
    private let parentLabel = MacLabel("", size: .row, color: Palette.nsTextSecondary, lines: 1)
    private let parentSlash = MacLabel("/", size: .row, color: Palette.nsTextQuaternary, lines: 1)
    private let agentName = MacLabel("", size: .row, weight: .medium, lines: 1)
    private let waits = NeedsYouMarkView()
    private let menuButton: MacMenuButton
    private let host = MacLabel("", size: .caption, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
    private let hostTag = MacSurfaceView(fill: Palette.nsWell, cornerRadius: Radius.tag)
    private let row = MacHStackView(spacing: 6)
    private var openParent: ChatId?

    /// The chat is behind the tools, so the name says when the agent needs
    /// the person.
    var behindTools = false {
        didSet { if behindTools != oldValue { setNeedsUpdateProperties() } }
    }

    init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        parentButton = MacButton(label: "", help: "Open the agent that started it", content: parentLabel)
        parentButton.hoverFill = nil
        parentButton.pressedFill = nil
        let chevron = MacIconView(.chevronDown, size: 12, tint: Palette.nsTextTertiary)
        let label = MacHStackView(
            spacing: 4, insets: NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6),
            arrangedSubviews: [agentName, waits, chevron])
        menuButton = MacMenuButton(label: "", content: label)
        super.init(frame: .zero)

        hostTag.addPinnedSubview(host, insets: NSEdgeInsets(top: 1, left: 6, bottom: 1, right: 6))
        hostTag.constrainSize(height: 18)
        menuButton.constrainSize(height: 28)
        for view in [page, tile, place, placeSlash, parentButton, parentSlash, menuButton, hostTag] {
            row.addArrangedSubview(view)
        }
        row.setCustomSpacing(10, after: menuButton)
        for view in [place, parentButton] {
            view.setContentCompressionResistancePriority(.defaultLow - 1, for: .horizontal)
        }
        menuButton.setContentCompressionResistancePriority(.required, for: .horizontal)
        menuButton.setContentHuggingPriority(.required, for: .horizontal)
        hostTag.setContentCompressionResistancePriority(.required, for: .horizontal)
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor),
            row.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            row.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])

        parentButton.onClick = { [weak self] in
            guard let self, let parent = self.openParent else { return }
            self.desk.send(.openChat(parent))
        }
        menuButton.buildMenu = { [weak self] in
            guard let self, let menu = self.mirror.chat?.parts.agent.menu else { return nil }
            return AgentMenuBuilder.makeMenu(menu, desk: self.desk)
        }
    }

    override var fittingSize: NSSize { row.fittingSize }

    override func updateProperties() {
        super.updateProperties()
        let frame = mirror.frame
        let agentParts: [NSView] = [tile, place, placeSlash, parentButton, parentSlash, menuButton, hostTag]
        guard frame.rail == .agents, let chat = mirror.chat else {
            page.isHidden = false
            for view in agentParts { view.isHidden = true }
            page.stringValue =
                switch frame.rail {
                case .agents: "New Agent"
                case .devices: "Devices"
                case .usage: "Usage"
                }
            return
        }
        page.isHidden = true
        let agent = chat.parts.agent
        let card = agent.card
        tile.isHidden = card == nil
        place.isHidden = card == nil
        placeSlash.isHidden = card == nil
        if let card {
            tile.update(repository: card.repository, native: card.native)
            place.stringValue = card.place
        }
        if let parent = agent.parent {
            parentButton.isHidden = false
            parentSlash.isHidden = false
            parentLabel.stringValue = parent.name.isEmpty ? String(localized: "New agent") : parent.name
            parentButton.setAccessibilityLabel(parentLabel.stringValue)
            openParent = ChatId(profile: chat.id.profile, agent: parent.agent)
        } else {
            parentButton.isHidden = true
            parentSlash.isHidden = true
            openParent = nil
        }
        // The menu pulls back over the gap, so its hover reaches the name.
        row.setCustomSpacing(agent.parent == nil ? 0 : 6, after: placeSlash)
        row.setCustomSpacing(0, after: parentSlash)
        menuButton.isHidden = false
        // Its device has not named one that was only just started.
        let name = agent.name.isEmpty ? String(localized: "New agent") : agent.name
        agentName.stringValue = name
        menuButton.button.setAccessibilityLabel(name)
        waits.isHidden = !(behindTools && card?.state == .needsYou)
        menuButton.isEnabled = agent.menu != nil
        if let card, !card.host.isEmpty, card.hostReach != .online(.local) {
            hostTag.isHidden = false
            host.stringValue = PlaceNames.host(card.host)
        } else {
            hostTag.isHidden = true
        }
    }
}

// MARK: - The rail

/// The frame's left column: Agents and Devices as tiles, the one in front
/// drawn as a small window of the same stuff as the windows beside it, with
/// usage, Settings and the profile at its foot. It has no ground of its
/// own: it is the frame, and the window drags from its empty part.
private final class DeskRailView: MacWindowGroundView {
    private let mirror: DeskMirror
    private let agents: RailTileView
    private let devices: RailTileView
    private let settings: RailTileView
    private let usage: UsageRailButtonView
    private let profile: ProfileMenuView

    init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        let menu = { mirror.frame.menu }
        agents = RailTileView(symbol: .home, title: "Agents", shortcut: 1) { desk.press(menu().agents) }
        devices = RailTileView(symbol: .devices, title: "Devices", shortcut: 2) { desk.press(menu().devices) }
        settings = RailTileView(symbol: .settings, title: "Settings", shortcut: nil) { desk.press(menu().settings) }
        usage = UsageRailButtonView(mirror: mirror, desk: desk)
        profile = ProfileMenuView(mirror: mirror, desk: desk)
        super.init(frame: .zero)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.init(1), for: .vertical)
        let column = MacVStackView(
            spacing: 8, alignment: .centerX,
            // The first button centres on the sidebar's search row.
            insets: NSEdgeInsets(top: (Metrics.bar - Metrics.railButton) / 2, left: 0, bottom: Metrics.gap, right: 0),
            arrangedSubviews: [agents, devices, spacer, usage, settings, profile])
        column.detachesHiddenViews = false
        addSubview(column)
        NSLayoutConstraint.activate([
            column.topAnchor.constraint(equalTo: topAnchor),
            column.bottomAnchor.constraint(equalTo: bottomAnchor),
            column.centerXAnchor.constraint(equalTo: centerXAnchor),
            column.widthAnchor.constraint(equalToConstant: Metrics.railButton),
        ])
    }

    override func updateProperties() {
        super.updateProperties()
        let frame = mirror.frame
        let pages = mirror.shared.pages
        agents.update(selected: frame.rail == .agents, waiting: (pages.agents?.needYou ?? 0) > 0)
        devices.update(
            selected: frame.rail == .devices,
            waiting: !pages.devicesAround.asks.isEmpty || pages.devicesAround.new)
        settings.update(selected: false, waiting: false)
    }
}

private final class RailTileView: MacView {
    private let title: String
    private let icon: MacIconView
    private let button: MacButton
    /// The dot's core and the ring of frame that lifts it off the tile.
    private let dot = MacSurfaceView(
        fill: Palette.nsAccent, border: Palette.nsFrame, borderWidth: 1.5, cornerRadius: 4.75)

    init(symbol: AmuxIcon, title: String, shortcut: Int?, action: @escaping @MainActor () -> Void) {
        self.title = title
        icon = MacIconView(symbol, size: 18, tint: Palette.nsTextTertiary)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(icon)
        icon.center(in: holder)
        button = MacButton(
            label: title, help: shortcut.map { "\(title) (⌘\($0))" } ?? title, cornerRadius: Radius.rail,
            content: holder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick = action
        addPinnedSubview(button)
        constrainSize(width: Metrics.railButton, height: Metrics.railButton)
        // A dot and nothing to read: the list says how many.
        addSubview(dot)
        dot.frame = NSRect(x: Metrics.railButton - 5 - 8.75, y: 4.25, width: 9.5, height: 9.5)
        dot.translatesAutoresizingMaskIntoConstraints = true
        dot.isHidden = true
    }

    func update(selected: Bool, waiting: Bool) {
        button.isActive = selected
        icon.solid = selected
        icon.tint = selected ? Palette.nsText : Palette.nsTextTertiary
        dot.isHidden = !waiting
        button.setAccessibilityLabel(waiting ? "\(title), waiting for you" : title)
        button.setAccessibilitySelected(selected)
    }
}

/// The profile in front's picture: switches profiles, and signs in or out.
private final class ProfileMenuView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let picture = ProfilePictureView(size: 24)
    private let menuButton: MacMenuButton

    init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(picture)
        picture.center(in: holder)
        picture.constrainSize(width: 24, height: 24)
        menuButton = MacMenuButton(label: "Profile", content: holder)
        menuButton.button.hoverFill = nil
        menuButton.button.pressedFill = nil
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(menuButton)
        constrainSize(width: Metrics.railButton, height: Metrics.railButton)
        menuButton.buildMenu = { [weak self] in self?.makeMenu() }
    }

    private var lines: [ProfileLine] {
        let pages = mirror.shared.pages
        return pages.accounts?.accounts ?? pages.account.map { [$0.account] } ?? []
    }

    private var front: ProfileLine? {
        lines.first(where: \.inFront) ?? mirror.shared.pages.account?.account
    }

    override func updateProperties() {
        super.updateProperties()
        let front = front
        let name = front.map(Self.name) ?? "?"
        picture.update(url: front?.pictureUrl ?? "", name: name)
        menuButton.button.toolTip = front.map(Self.name) ?? "Profile"
        menuButton.button.setAccessibilityLabel("Profile: \(front.map(Self.name) ?? "none")")
    }

    private func makeMenu() -> NSMenu {
        let menu = NSMenu()
        let pages = mirror.shared.pages
        if let front {
            menu.addItem(.sectionHeader(title: front.email.isEmpty ? Self.name(front) : front.email))
            if let signing = pages.account?.signingIn {
                let saying = NSMenuItem(
                    title: signing.code.map { "Signing in (\($0.code))…" } ?? "Signing in…", action: nil,
                    keyEquivalent: "")
                saying.isEnabled = false
                menu.addItem(saying)
                if let item = desk.menuItem("Cancel Sign In", offer: signing.cancel) { menu.addItem(item) }
            }
            if let item = desk.menuItem("Sign In…", offer: front.signIn) { menu.addItem(item) }
            if let item = desk.menuItem("Sign Out", offer: front.signOut) { menu.addItem(item) }
        }
        let lines = lines
        if lines.count > 1 {
            menu.addItem(.sectionHeader(title: "Profiles"))
            for line in lines {
                if let item = desk.menuItem(Self.name(line) + (line.inFront ? "  ✓" : ""), offer: line.switch) {
                    menu.addItem(item)
                }
            }
        }
        return menu
    }

    static func name(_ line: ProfileLine) -> String { line.name.isEmpty ? line.label : line.name }
}
