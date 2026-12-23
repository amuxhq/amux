import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The list of agents beside the chat: the New Agent row, the agents in the
/// core's order, those at work in a line each at the foot, and the way to
/// the settled ones and back. The list takes the arrow keys, and the core
/// opens the chat each comes to.
public final class DeskSidebarView: MacView {
    /// The shortest sidebar whose offer keeps its picture: under this it
    /// would leave the list two agents.
    private static let pictured: CGFloat = 560

    private let mirror: DeskMirror
    private let desk: DeskDoing

    // Root states
    private let loadingSpinner = NSProgressIndicator()
    private let mainStack = MacVStackView(spacing: 0, alignment: .leading)

    // Top bar
    private let settledBar: MacWindowBar
    private let searchBar: MacWindowBar
    private let idleBar: MacWindowBar
    private let searchSlot = NSView()
    private var searchField: CoreFindFieldView?
    private var searchFieldProfile: ByteKey?

    // New agent row
    private let newAgentContainer = NSView()
    private let newAgentRow: NewAgentRowView

    // Middle area (agents list or empty state)
    private let middleContainer = NSView()
    private let scrollView = NSScrollView()
    private let listDocView = MacView()
    private let listStack = MacVStackView(spacing: 2, alignment: .leading)
    private var listedRowViews: [AgentKey: FleetRowView] = [:]
    private let listEmptySpinner = NSProgressIndicator()
    private let emptyContainer = MacVStackView(spacing: 12, alignment: .centerX)
    private let placesToCome = PlacesToComeView()
    private let emptyLabel = MacLabel("", size: .meta, color: Palette.nsTextTertiary, lines: 0, alignment: .center)

    // Setup offer slot
    private let setupOffer: SetupOfferCardView

    // Working section
    private let workingSection = MacVStackView(spacing: 0, alignment: .leading)
    private let workingHairline = MacHairlineView(axis: .horizontal)
    private let workingHeadingContainer = NSView()
    private let workingHeading: WorkingHeadingView
    private let workingScrollView = NSScrollView()
    private let workingDocView = MacView()
    private let workingStack = MacVStackView(spacing: 2, alignment: .leading)
    private var workingScrollHeightConstraint: NSLayoutConstraint?
    private var workingRowViews: [AgentKey: FleetRowView] = [:]
    private var lastWorkingCount = 0
    private var lastWorkingFolded: Bool?
    /// The rows at work are on their way open or shut, and hold until then.
    private var workingMoves = false

    // Foot row
    private let footRow: FootRowView

    // Keyboard & refresh state
    private weak var registeredKeys: FocusFollower<KeysTarget>?
    private var currentBackOffer: DeskOffer = .hidden
    private var currentNewAgentOffer: DeskOffer = .hidden
    private var currentWorkingFoldOffer: Offer = .hidden
    private var currentFootOffer: DeskOffer = .hidden
    private var lastLit: AgentKey?
    private var lastPictured: Bool?
    private var ageTimer: Timer?

    public init(
        mirror: DeskMirror,
        desk: DeskDoing
    ) {
        self.mirror = mirror
        self.desk = desk

        let settledTitle = MacLabel("Settled", size: .row, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
        let settledSpacer = NSView()
        settledSpacer.translatesAutoresizingMaskIntoConstraints = false
        settledSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        self.settledBar = MacWindowBar(leading: 14, rule: false, arrangedSubviews: [settledTitle, settledSpacer])

        self.searchBar = MacWindowBar(leading: 8, rule: false, arrangedSubviews: [searchSlot])

        let searchIcon = MacIconView(.search, size: 16, tint: Palette.nsTextSecondary)
        let searchLabel = MacLabel("Search", size: .row, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
        let idleSpacer = NSView()
        idleSpacer.translatesAutoresizingMaskIntoConstraints = false
        idleSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let idleContent = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6),
            arrangedSubviews: [searchIcon, searchLabel, idleSpacer]
        )
        let findButton = MacButton(label: "Search", help: "Search agents (⌘F)", cornerRadius: Radius.row, content: idleContent)
        findButton.constrainSize(height: 28)
        findButton.onClick = { desk.send(.sidebar(.find)) }
        self.idleBar = MacWindowBar(leading: 8, rule: false, arrangedSubviews: [findButton])

        self.newAgentRow = NewAgentRowView(waiting: nil, selected: false) {}
        self.workingHeading = WorkingHeadingView(count: 0, open: false) {}
        self.footRow = FootRowView(title: "Settled", count: 0, back: false) {}
        self.setupOffer = SetupOfferCardView(mirror: mirror, desk: desk)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        setupViews()
    }

    isolated deinit {
        ageTimer?.invalidate()
        ageTimer = nil
    }

    public override var acceptsFirstResponder: Bool { true }

    public override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok {
            (registeredKeys ?? MacEnvironment.current.keys)?.took(.agents)
        }
        return ok
    }

    public override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok {
            (registeredKeys ?? MacEnvironment.current.keys)?.lost(.agents)
        }
        return ok
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncActiveState()
    }

    public override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        syncActiveState()
    }

    private func syncActiveState() {
        if window != nil && isSurfaceActive {
            let keys = MacEnvironment.current.keys
            registeredKeys = keys
            keys?.mount(.agents) { [weak self] in
                guard let self, self.isSurfaceActive, let window = self.window else { return false }
                return window.makeFirstResponder(self)
            }
            startAgeTimer()
        } else {
            registeredKeys?.unmount(.agents)
            registeredKeys = nil
            ageTimer?.invalidate()
            ageTimer = nil
        }
    }

    public override func layout() {
        super.layout()
        let showPicture = bounds.height >= Self.pictured
        if showPicture != lastPictured {
            lastPictured = showPicture
            setupOffer.pictured = showPicture
        }
        updateWorkingScrollHeight()
    }

    public override func keyDown(with event: NSEvent) {
        switch event.keyCode {
        case 126: // Up arrow
            desk.send(.sidebar(.walk(.up)))
        case 125: // Down arrow
            desk.send(.sidebar(.walk(.down)))
        case 36, 76: // Return, Enter
            desk.send(.sidebar(.enter))
        case 53: // Escape
            if currentBackOffer.ready != nil {
                desk.press(currentBackOffer)
            } else if mirror.frame.sidebar.alone {
                // In the chat's place, Escape goes back to that.
                desk.send(.sidebar(.enter))
            } else {
                super.keyDown(with: event)
            }
        default:
            super.keyDown(with: event)
        }
    }

    private func startAgeTimer() {
        ageTimer?.invalidate()
        ageTimer = Timer.scheduledTimer(withTimeInterval: 10, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                let now = Date(timeIntervalSinceReferenceDate: floor(Date().timeIntervalSinceReferenceDate / 10) * 10)
                for view in self.listedRowViews.values { view.refreshAge(now: now) }
                for view in self.workingRowViews.values { view.refreshAge(now: now) }
            }
        }
    }

    private func setupViews() {
        loadingSpinner.translatesAutoresizingMaskIntoConstraints = false
        loadingSpinner.style = .spinning
        loadingSpinner.controlSize = .small
        loadingSpinner.isDisplayedWhenStopped = false
        addSubview(loadingSpinner)
        loadingSpinner.center(in: self)

        searchSlot.translatesAutoresizingMaskIntoConstraints = false
        searchSlot.setContentHuggingPriority(.defaultLow, for: .horizontal)

        newAgentContainer.translatesAutoresizingMaskIntoConstraints = false
        newAgentContainer.addPinnedSubview(newAgentRow, insets: NSEdgeInsets(top: 0, left: 8, bottom: 2, right: 8))
        newAgentRow.onOpen = { [weak self] in
            guard let self else { return }
            self.desk.press(self.currentNewAgentOffer)
        }

        // Scroll view for listed agents
        middleContainer.translatesAutoresizingMaskIntoConstraints = false
        middleContainer.setContentHuggingPriority(.defaultLow, for: .vertical)
        middleContainer.setContentCompressionResistancePriority(.defaultLow, for: .vertical)

        configureScrollView(scrollView, documentView: listDocView, stack: listStack, insets: NSEdgeInsets(top: 4, left: 8, bottom: 8, right: 8))
        middleContainer.addPinnedSubview(scrollView)

        listEmptySpinner.translatesAutoresizingMaskIntoConstraints = false
        listEmptySpinner.style = .spinning
        listEmptySpinner.controlSize = .small
        listEmptySpinner.isDisplayedWhenStopped = false
        middleContainer.addSubview(listEmptySpinner)
        listEmptySpinner.center(in: middleContainer)

        emptyContainer.edgeInsets = NSEdgeInsets(top: 14, left: 8, bottom: 0, right: 8)
        emptyContainer.addArrangedSubview(placesToCome)
        emptyContainer.setCustomSpacing(16, after: placesToCome)
        emptyContainer.addArrangedSubview(emptyLabel)
        placesToCome.widthAnchor.constraint(equalTo: emptyContainer.widthAnchor, constant: -16).isActive = true
        emptyLabel.widthAnchor.constraint(lessThanOrEqualTo: emptyContainer.widthAnchor, constant: -16).isActive = true
        middleContainer.addSubview(emptyContainer)
        NSLayoutConstraint.activate([
            emptyContainer.topAnchor.constraint(equalTo: middleContainer.topAnchor),
            emptyContainer.leadingAnchor.constraint(equalTo: middleContainer.leadingAnchor),
            emptyContainer.trailingAnchor.constraint(equalTo: middleContainer.trailingAnchor),
        ])

        // Setup offer slot

        // Working section
        workingHeadingContainer.translatesAutoresizingMaskIntoConstraints = false
        workingHeadingContainer.addPinnedSubview(workingHeading, insets: NSEdgeInsets(top: 4, left: 8, bottom: 4, right: 8))
        workingHeading.onToggle = { [weak self] in
            guard let self else { return }
            self.desk.press(self.currentWorkingFoldOffer)
        }
        configureScrollView(workingScrollView, documentView: workingDocView, stack: workingStack, insets: NSEdgeInsets(top: 0, left: 8, bottom: 6, right: 8))
        let hConstraint = workingScrollView.heightAnchor.constraint(equalToConstant: 0)
        hConstraint.isActive = true
        workingScrollHeightConstraint = hConstraint

        workingSection.addArrangedSubview(workingHairline)
        workingSection.addArrangedSubview(workingHeadingContainer)
        workingSection.addArrangedSubview(workingScrollView)
        workingHairline.widthAnchor.constraint(equalTo: workingSection.widthAnchor).isActive = true
        workingHeadingContainer.widthAnchor.constraint(equalTo: workingSection.widthAnchor).isActive = true
        workingScrollView.widthAnchor.constraint(equalTo: workingSection.widthAnchor).isActive = true

        // Foot row
        footRow.onOpen = { [weak self] in
            guard let self else { return }
            self.desk.press(self.currentFootOffer)
        }

        // Assemble main stack
        for bar in [settledBar, searchBar, idleBar] {
            mainStack.addArrangedSubview(bar)
            bar.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true
        }
        mainStack.addArrangedSubview(newAgentContainer)
        newAgentContainer.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true
        mainStack.addArrangedSubview(middleContainer)
        middleContainer.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true
        mainStack.addArrangedSubview(setupOffer)
        setupOffer.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true
        mainStack.addArrangedSubview(workingSection)
        workingSection.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true
        mainStack.addArrangedSubview(footRow)
        footRow.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true

        addPinnedSubview(mainStack)
    }

    private func configureScrollView(
        _ scroll: NSScrollView,
        documentView: MacView,
        stack: MacVStackView,
        insets: NSEdgeInsets
    ) {
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.drawsBackground = false
        scroll.borderType = .noBorder
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = false
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay

        documentView.translatesAutoresizingMaskIntoConstraints = false
        stack.edgeInsets = insets
        documentView.addPinnedSubview(stack)
        scroll.documentView = documentView

        let clip = scroll.contentView
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: clip.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
            documentView.widthAnchor.constraint(equalTo: clip.widthAnchor),
        ])
    }

    public override func updateProperties() {
        let side = mirror.frame.sidebar
        currentBackOffer = side.showOthers

        guard let list = mirror.shared.pages.fleet else {
            mainStack.isHidden = true
            loadingSpinner.startAnimation(nil)
            unmountSearchField()
            return
        }
        loadingSpinner.stopAnimation(nil)
        mainStack.isHidden = false

        // 1. Top bar
        settledBar.isHidden = !side.settled
        searchBar.isHidden = side.settled || !side.search
        idleBar.isHidden = side.settled || side.search

        if !side.settled && side.search {
            mountOrUpdateSearchField(list: list)
        } else {
            unmountSearchField()
        }

        // 2. New Agent row
        currentNewAgentOffer = side.newAgent
        newAgentContainer.isHidden = !side.newAgent.shown
        if side.newAgent.shown {
            newAgentRow.update(
                waiting: mirror.frame.waiting,
                selected: side.lit == nil && mirror.frame.chat == nil
            )
        }

        // 3. Agents rows
        let rows = mirror.shared.agents
        let working = list.sections.first { $0.kind == .working }
        let listed = rows.filter { $0.section != .working }
        let atWork = rows.filter { $0.section == .working }
        let now = Date(timeIntervalSinceReferenceDate: floor(Date().timeIntervalSinceReferenceDate / 10) * 10)

        if listed.isEmpty {
            scrollView.isHidden = true
            if atWork.isEmpty {
                if case .unknown? = list.nothing {
                    emptyContainer.isHidden = true
                    listEmptySpinner.startAnimation(nil)
                } else {
                    listEmptySpinner.stopAnimation(nil)
                    emptyContainer.isHidden = false
                    if case .none? = list.nothing, !side.settled {
                        placesToCome.isHidden = false
                    } else {
                        placesToCome.isHidden = true
                    }
                    emptyLabel.stringValue = emptyWords(list, side)
                }
            } else {
                listEmptySpinner.stopAnimation(nil)
                emptyContainer.isHidden = true
            }
            reconcileRows([], into: listStack, cache: &listedRowViews, shape: .card, side: side, now: now)
        } else {
            listEmptySpinner.stopAnimation(nil)
            emptyContainer.isHidden = true
            scrollView.isHidden = false
            reconcileRows(
                listed,
                into: listStack,
                cache: &listedRowViews,
                shape: side.settled ? .settled : .card,
                side: side,
                now: now
            )
        }

        // 4. Working section
        if let working {
            workingSection.isHidden = false
            currentWorkingFoldOffer = working.fold
            workingHeading.update(count: Int(working.count), open: !working.folded)
            let turned = lastWorkingFolded.map { $0 != working.folded } ?? false
            lastWorkingFolded = working.folded
            if turned { workingMoves = true }
            // Folded, its rows are still there to be covered.
            if !(workingMoves && atWork.isEmpty) {
                reconcileRows(atWork, into: workingStack, cache: &workingRowViews, shape: .working, side: side, now: now)
                workingScrollView.isHidden = atWork.isEmpty
            }
            lastWorkingCount = atWork.count
            if turned { moveWorkingScroll() } else { updateWorkingScrollHeight() }
        } else {
            workingSection.isHidden = true
            lastWorkingFolded = nil
            workingMoves = false
            lastWorkingCount = 0
            reconcileRows([], into: workingStack, cache: &workingRowViews, shape: .working, side: side, now: now)
        }

        // 5. Foot row
        let settledCount = list.sections.first { $0.kind == .closed }.map { Int($0.count) } ?? 0
        let othersCount = list.sections.filter { $0.kind != .closed }.reduce(0) { $0 + Int($1.count) }
        if side.showOthers.shown {
            footRow.isHidden = false
            currentFootOffer = side.showOthers
            footRow.update(title: "Agents", count: othersCount, back: true)
            footRow.helpText = "Back (Esc)"
        } else if side.showSettled.shown {
            footRow.isHidden = false
            currentFootOffer = side.showSettled
            footRow.update(title: "Settled", count: settledCount, back: false)
            footRow.helpText = nil
        } else {
            footRow.isHidden = true
        }

        // 6. Scroll to lit row when selection changes
        if let lit = side.lit, lit != lastLit {
            lastLit = lit
            if let target = listedRowViews[lit] {
                DispatchQueue.main.async { [weak self, weak target] in
                    guard let self, let target, target.superview != nil else { return }
                    let rect = self.listDocView.convert(target.bounds, from: target)
                    self.listDocView.scrollToVisible(rect)
                }
            }
        } else if side.lit == nil {
            lastLit = nil
        }
    }

    private func mountOrUpdateSearchField(list: AgentListView) {
        if searchField == nil || searchFieldProfile != list.profile {
            unmountSearchField()
            let field = CoreFindFieldView(
                field: .agentSearch(list.profile),
                given: list.search,
                prompt: "Search",
                hint: "⌘F",
                desk: desk,
                move: { [desk] delta in
                    if delta > 0 { desk.send(.sidebar(.intoList)) }
                },
                enter: { [weak self] _ in
                    guard let self else { return }
                    self.desk.press(self.mirror.frame.sidebar.openFound)
                },
                escape: { [desk] in
                    desk.send(.sidebar(.leaveSearch))
                }
            )
            searchSlot.addPinnedSubview(field)
            searchField = field
            searchFieldProfile = list.profile
        } else {
            searchField?.update(given: list.search)
        }
    }

    private func unmountSearchField() {
        searchField?.removeFromSuperview()
        searchField = nil
        searchFieldProfile = nil
    }

    private var workingScrollHeight: CGFloat {
        guard lastWorkingCount > 0 else { return 0 }
        let under: CGFloat = 6
        let tall = CGFloat(lastWorkingCount) * (FleetRowView.line + 2) - 2 + under
        let cap = max(bounds.height / 3, FleetRowView.line + under)
        return min(tall, cap)
    }

    private func updateWorkingScrollHeight() {
        guard !workingMoves else { return }
        workingScrollHeightConstraint?.constant = workingScrollHeight
    }

    /// Opens or shuts the rows at work under their heading.
    private func moveWorkingScroll() {
        let height = workingScrollHeight
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0.2
            context.timingFunction = CAMediaTimingFunction(controlPoints: 0.2, 0.9, 0.3, 1)
            workingScrollHeightConstraint?.animator().constant = height
        } completionHandler: { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.workingScrollHeight == height else { return }
                self.workingMoves = false
                self.setNeedsUpdateProperties()
            }
        }
    }

    private func reconcileRows(
        _ rows: [AgentRow],
        into stack: MacVStackView,
        cache: inout [AgentKey: FleetRowView],
        shape: FleetRowView.Shape,
        side: SidebarView,
        now: Date
    ) {
        let before = stack.arrangedSubviews
        let keep = Set(rows.map(\.row.card.agent))
        for (id, view) in cache where !keep.contains(id) {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
            cache.removeValue(forKey: id)
        }

        var ordered: [FleetRowView] = []
        ordered.reserveCapacity(rows.count)
        for agentRow in rows {
            let id = agentRow.row.card.agent
            let selected = side.lit == id
            let actions = quick(agentRow.menu)
            let view: FleetRowView
            if let existing = cache[id] {
                existing.update(row: agentRow.row, now: now, selected: selected, quick: actions, shape: shape)
                view = existing
            } else {
                let created = FleetRowView(row: agentRow.row, now: now, selected: selected, quick: actions, shape: shape)
                cache[id] = created
                view = created
            }
            let menu = agentRow.menu
            view.onSelect = { [weak self] in
                guard let self else { return }
                self.desk.press(menu.open)
                self.window?.makeFirstResponder(self)
            }
            view.buildContextMenu = { [desk] in
                AgentMenuBuilder.makeMenu(menu, desk: desk)
            }
            ordered.append(view)
        }

        // Rows move within the stack and are never taken out of it, which
        // would lose the pointer over one and a press under way.
        for (index, view) in ordered.enumerated() {
            let arranged = stack.arrangedSubviews
            if index < arranged.count, arranged[index] === view { continue }
            let new = view.superview !== stack
            stack.insertArrangedSubview(view, at: index)
            if new {
                view.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -16).isActive = true
            }
        }
        if before != ordered {
            DispatchQueue.main.async { [weak self] in
                self?.layoutSubtreeIfNeeded()
                for view in ordered { view.findPointer() }
            }
        }
    }

    /// What a row offers under the pointer: pinning and settling, the two
    /// things done to many rows in a row.
    private func quick(_ menu: AmuxAppCore.AgentMenu) -> [QuickAction] {
        let desk = desk
        let offered: [(Offer, AmuxIcon, String)] = [
            (menu.unpin, .pinOff, "Unpin"),
            (menu.pin, .pin, "Pin"),
            (menu.putBack, .archiveRestore, "Unsettle"),
            (menu.settle, .settled, "Settle"),
        ]
        return offered.compactMap { offer, symbol, help in
            offer.ready == nil ? nil : QuickAction(symbol: symbol, help: help) {
                // A double click's second was meant for the row that has gone.
                if let event = NSApp.currentEvent, event.type == .leftMouseUp, event.clickCount > 1 { return }
                desk.press(offer)
            }
        }
    }

    private func emptyWords(_ list: AgentListView, _ side: SidebarView) -> String {
        if side.settled { return "Nothing settled yet." }
        if case .noneFound? = list.nothing { return "No name, folder or device matches “\(list.search.words.text)”. Chats aren’t searched." }
        return "Your agents will show up here."
    }
}
