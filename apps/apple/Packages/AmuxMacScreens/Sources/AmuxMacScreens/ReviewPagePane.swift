import AmuxAppCore
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
import AppKit
import CoreText

/// The tool window's Review tab over the agent's review, read and written
/// at the agent's host, drawn as the core has it: what it compares and how
/// much is read in the bar, then each file under a head that stays, with
/// its changes, the lines left out between them, and the comments where
/// they sit. A list of the files and the definitions touched stands beside
/// it where there is room, and floats over it where there is not. A round
/// that was sent takes the page's place while it is looked at.
final class ReviewPagePaneView: MacView {
    /// The narrowest pane that has room for the list beside the code.
    private static let room: CGFloat = 800
    private static let columnDefaultsKey = "reviewFileColumn"

    private var chat: ChatMirror
    private var wide: Bool
    private var deskMenu: MenuView
    private var keysWanted: KeysWanted?
    private let desk: DeskDoing

    private var kept = ReviewKept()
    private var floating = false
    /// The files whose definitions the person opened in the list, or shut;
    /// the rest list them while they are read.
    private var outlined: [String: Bool] = [:]
    private var column: Bool {
        get { UserDefaults.standard.object(forKey: Self.columnDefaultsKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: Self.columnDefaultsKey) }
    }
    private var roomy = false
    private var lastKeysAsked: UInt64?

    // Root views
    private let openingView = MacView()
    private let openingSpinner = NSProgressIndicator()
    private let openingLabel = MacLabel(ChatWords.reviewOpening, size: .meta, color: Palette.nsTextSecondary, lines: 1)

    private var roundPaneView: ReviewRoundPaneView?

    private let pageStack = MacVStackView(spacing: 0, alignment: .width)
    private let barView = MacWindowBar(leading: 8)
    private let viewSwitchHolder = MacView()
    private let viewSwitchLabel = MacLabel("", size: .body, weight: .medium, lines: 1)
    private let viewSwitchChevron = MacIconView(.chevronDown, size: 11, tint: Palette.nsTextTertiary)
    private let viewSwitchButton: MacMenuButton
    private let countsView = CountsView()
    private let unopenedLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let barSpacer = NSView()
    private let workingSpinner = NSProgressIndicator()
    private let readLabel = MacLabel("", size: .meta, digits: true, color: Palette.nsTextSecondary, lines: 1)
    private let refreshButton: MacBarButton
    private let listToggleButton: MacBarButton
    private let moreMenuButton: MacMenuButton

    private let bannersStack = MacVStackView(spacing: 0, alignment: .width)
    private let splitStack = MacHStackView(spacing: 0, alignment: .height)
    private let mainArea = MacView()
    private let emptyOpeningSpinner = NSProgressIndicator()
    private let emptyOpeningLabel = MacLabel(ChatWords.reviewOpening, size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let emptyOpeningBox = MacVStackView(spacing: 10, alignment: .centerX)
    private let centerNotesStack = MacVStackView(spacing: 14, alignment: .centerX)

    private let floatingFooterWriter = ReviewCommentEditorView()
    private let pickedBar = BottomBarView()
    private let pickedCommentButton = MacPillButton("Comment", style: .prominent, small: true)
    private let waitingBar = BottomBarView()
    private let waitingMessageButton = MacPillButton(ChatWords.reviewWriteMessage, style: .prominent, small: true)

    private var floatingOverlay: FloatingListView?
    private var floatingMapView: ReviewMapPaneView?

    private let columnSeparator = MacHairlineView(axis: .vertical)
    private let columnContainer = MacView()
    private var columnMapView: ReviewMapPaneView?

    private let troubleContainer = MacView()
    private let troubleLabel = MacLabel("", size: .meta, color: Palette.nsFailure, lines: 0, lineBreakMode: .byWordWrapping)

    private var currentHeader: ReviewHeader?
    private var currentShown: ReviewShown?
    private var currentPage: ReviewPageView?
    private var shownBanners: [ReviewBanner] = []
    private var shownNotes: CentreNotes?

    init(chat: ChatMirror, wide: Bool, menu: MenuView, keysWanted: KeysWanted?, desk: DeskDoing) {
        self.chat = chat
        self.wide = wide
        self.deskMenu = menu
        self.keysWanted = keysWanted
        self.desk = desk

        let switchRow = MacHStackView(
            spacing: 4, alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6),
            arrangedSubviews: [viewSwitchLabel, viewSwitchChevron]
        )
        switchRow.constrainSize(height: 28)
        // In a narrow window the words shorten; the chevron keeps its size.
        viewSwitchLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        self.viewSwitchButton = MacMenuButton(
            label: "Review view",
            help: "Switch between all changes and what changed since your last review",
            cornerRadius: Radius.row,
            content: switchRow
        )

        self.refreshButton = MacBarButton(symbol: .refreshCw, help: FilesWords.refresh, size: 14)
        self.listToggleButton = MacBarButton(symbol: .list, help: "Show the files", size: 15)

        let moreIcon = MacIconView(.ellipsis, size: 15, tint: Palette.nsTextSecondary, optical: false)
        let moreHolder = NSView()
        moreHolder.translatesAutoresizingMaskIntoConstraints = false
        moreHolder.constrainSize(width: 28, height: 26)
        moreHolder.addSubview(moreIcon)
        moreIcon.center(in: moreHolder)
        self.moreMenuButton = MacMenuButton(label: "More", help: "More", cornerRadius: Radius.row, content: moreHolder)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        applyAppearance()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    func update(chat: ChatMirror, wide: Bool, menu: MenuView, keysWanted: KeysWanted?) {
        let chatChanged = self.chat.id != chat.id
        self.chat = chat
        self.wide = wide
        self.deskMenu = menu
        self.keysWanted = keysWanted
        if chatChanged {
            kept.feed.removeFromSuperview()
            kept = ReviewKept()
            outlined = [:]
            floating = false
            columnMapView?.removeFromSuperview()
            columnMapView = nil
            floatingMapView = nil
            floatingOverlay?.removeFromSuperview()
            floatingOverlay = nil
            mainArea.addSubview(kept.feed, positioned: .below, relativeTo: emptyOpeningBox)
            kept.feed.pin(to: mainArea)
        }
        handleKeysWanted()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    private func setupViews() {
        // Opening state
        openingView.translatesAutoresizingMaskIntoConstraints = false
        openingSpinner.translatesAutoresizingMaskIntoConstraints = false
        openingSpinner.style = .spinning
        openingSpinner.controlSize = .small
        let openStack = MacVStackView(spacing: 10, alignment: .centerX, arrangedSubviews: [openingSpinner, openingLabel])
        openingView.addSubview(openStack)
        openStack.center(in: openingView)

        // Bar
        viewSwitchHolder.translatesAutoresizingMaskIntoConstraints = false
        viewSwitchHolder.addPinnedSubview(viewSwitchButton)
        viewSwitchButton.buildMenu = { [weak self] in self?.buildViewSwitchMenu() }

        unopenedLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        barSpacer.translatesAutoresizingMaskIntoConstraints = false
        barSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        workingSpinner.translatesAutoresizingMaskIntoConstraints = false
        workingSpinner.style = .spinning
        workingSpinner.controlSize = .mini

        readLabel.setContentHuggingPriority(.required, for: .horizontal)
        readLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        refreshButton.onClick = { [weak self] in
            self?.refresh()
        }
        listToggleButton.onClick = { [weak self] in
            guard let self else { return }
            if self.roomy {
                self.column.toggle()
            } else {
                self.floating.toggle()
            }
            self.syncAll()
        }
        moreMenuButton.buildMenu = { [weak self] in self?.buildMoreMenu() }

        for item in [
            viewSwitchHolder, countsView, unopenedLabel, barSpacer,
            workingSpinner, readLabel, refreshButton, listToggleButton, moreMenuButton,
        ] as [NSView] {
            barView.contentStack.addArrangedSubview(item)
        }
        barView.contentStack.setCustomSpacing(barView.contentStack.spacing + 4, after: readLabel)

        // Main area
        mainArea.translatesAutoresizingMaskIntoConstraints = false
        mainArea.setContentHuggingPriority(.defaultLow, for: .horizontal)
        mainArea.setContentHuggingPriority(.defaultLow, for: .vertical)

        mainArea.addPinnedSubview(kept.feed)

        emptyOpeningSpinner.translatesAutoresizingMaskIntoConstraints = false
        emptyOpeningSpinner.style = .spinning
        emptyOpeningSpinner.controlSize = .small
        emptyOpeningBox.addArrangedSubview(emptyOpeningSpinner)
        emptyOpeningBox.addArrangedSubview(emptyOpeningLabel)
        mainArea.addSubview(emptyOpeningBox)
        emptyOpeningBox.center(in: mainArea)

        mainArea.addSubview(centerNotesStack)
        NSLayoutConstraint.activate([
            centerNotesStack.centerXAnchor.constraint(equalTo: mainArea.centerXAnchor),
            centerNotesStack.centerYAnchor.constraint(equalTo: mainArea.centerYAnchor),
            centerNotesStack.leadingAnchor.constraint(greaterThanOrEqualTo: mainArea.leadingAnchor, constant: 24),
            centerNotesStack.trailingAnchor.constraint(lessThanOrEqualTo: mainArea.trailingAnchor, constant: -24),
        ])

        // Footers over mainArea
        mainArea.addSubview(floatingFooterWriter)
        let writerPrefWidth = floatingFooterWriter.widthAnchor.constraint(equalToConstant: 560)
        writerPrefWidth.priority = .defaultHigh
        NSLayoutConstraint.activate([
            floatingFooterWriter.centerXAnchor.constraint(equalTo: mainArea.centerXAnchor),
            floatingFooterWriter.bottomAnchor.constraint(equalTo: mainArea.bottomAnchor, constant: -12),
            writerPrefWidth,
            floatingFooterWriter.widthAnchor.constraint(lessThanOrEqualToConstant: 560),
            floatingFooterWriter.widthAnchor.constraint(lessThanOrEqualTo: mainArea.widthAnchor, constant: -16),
        ])

        pickedBar.setButtons([pickedCommentButton])
        mainArea.addSubview(pickedBar)
        NSLayoutConstraint.activate([
            pickedBar.centerXAnchor.constraint(equalTo: mainArea.centerXAnchor),
            pickedBar.bottomAnchor.constraint(equalTo: mainArea.bottomAnchor, constant: -16),
        ])

        waitingBar.setButtons([waitingMessageButton])
        mainArea.addSubview(waitingBar)
        NSLayoutConstraint.activate([
            waitingBar.centerXAnchor.constraint(equalTo: mainArea.centerXAnchor),
            waitingBar.bottomAnchor.constraint(equalTo: mainArea.bottomAnchor, constant: -16),
        ])

        // Right column
        columnContainer.translatesAutoresizingMaskIntoConstraints = false
        columnContainer.constrainSize(width: ReviewMapPaneView.column - 1)

        splitStack.setContentHuggingPriority(.defaultLow, for: .vertical)
        splitStack.addArrangedSubview(mainArea)
        splitStack.addArrangedSubview(columnSeparator)
        splitStack.addArrangedSubview(columnContainer)

        // Trouble footer
        troubleContainer.translatesAutoresizingMaskIntoConstraints = false
        let troubleLine = MacHairlineView(axis: .horizontal)
        troubleContainer.addSubview(troubleLine)
        troubleContainer.addSubview(troubleLabel)
        NSLayoutConstraint.activate([
            troubleLine.topAnchor.constraint(equalTo: troubleContainer.topAnchor),
            troubleLine.leadingAnchor.constraint(equalTo: troubleContainer.leadingAnchor),
            troubleLine.trailingAnchor.constraint(equalTo: troubleContainer.trailingAnchor),
            troubleLabel.topAnchor.constraint(equalTo: troubleContainer.topAnchor, constant: 8),
            troubleLabel.bottomAnchor.constraint(equalTo: troubleContainer.bottomAnchor, constant: -8),
            troubleLabel.leadingAnchor.constraint(equalTo: troubleContainer.leadingAnchor, constant: 12),
            troubleLabel.trailingAnchor.constraint(equalTo: troubleContainer.trailingAnchor, constant: -12),
        ])

        pageStack.addArrangedSubview(barView)
        pageStack.addArrangedSubview(bannersStack)
        pageStack.addArrangedSubview(splitStack)
        pageStack.addArrangedSubview(troubleContainer)

        addPinnedSubview(pageStack)
        addPinnedSubview(openingView)
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    override func layout() {
        super.layout()
        let nowRoomy = bounds.width >= Self.room
        if nowRoomy != roomy {
            roomy = nowRoomy
            if nowRoomy { floating = false }
            setNeedsUpdateProperties()
        }
        handleKeysWanted()
    }

    override func updateProperties() {
        super.updateProperties()
        syncAll()
    }

    private func handleKeysWanted() {
        // Which list has the search field follows from the width.
        guard bounds.width > 0, let keysWanted, keysWanted.asked != lastKeysAsked else { return }
        lastKeysAsked = keysWanted.asked
        guard keysWanted.target == .field(.reviewSearch(chat.id)) else { return }
        if roomy { column = true } else { floating = true }
        setNeedsUpdateProperties()
    }

    private func syncAll() {
        let shown = chat.parts.review
        let rows = chat.review
        let mapFiles = chat.parts.reviewMap
        let codeSize = CGFloat(CodeSize.clamped(MacEnvironment.current.codeSize))
        let keys = MacEnvironment.current.keys
        currentShown = shown

        if let round = shown?.round {
            openingSpinner.stopAnimation(nil)
            openingView.isHidden = true
            pageStack.isHidden = true
            if let roundPaneView {
                roundPaneView.update(round: round, rows: rows, codeSize: codeSize)
                roundPaneView.isHidden = false
            } else {
                let pane = ReviewRoundPaneView(round: round, rows: rows, desk: desk, codeSize: codeSize)
                addPinnedSubview(pane)
                roundPaneView = pane
            }
            return
        }

        roundPaneView?.isHidden = true

        guard let shown, let page = shown.page else {
            currentPage = nil
            pageStack.isHidden = true
            openingView.isHidden = false
            openingSpinner.startAnimation(nil)
            return
        }

        currentPage = page
        openingSpinner.stopAnimation(nil)
        openingView.isHidden = true
        pageStack.isHidden = false

        let lists = page.header != nil && !rows.isEmpty
        syncBar(shown: shown, page: page, lists: lists)
        syncBanners(page: page)
        syncContent(page: page, rows: rows, codeSize: codeSize, keys: keys)
        syncFoot(page: page, rows: rows, codeSize: codeSize, keys: keys)
        syncMaps(page: page, mapFiles: mapFiles, lists: lists)

        if let trouble = shown.trouble {
            troubleLabel.stringValue = NoticeWords.notDone(trouble.why)
            troubleContainer.isHidden = false
        } else {
            troubleContainer.isHidden = true
        }
    }

    private func syncBar(shown: ReviewShown, page: ReviewPageView, lists: Bool) {
        let working = page.refresh == .disabled(.working)
        currentHeader = page.header
        if let header = page.header {
            viewSwitchHolder.isHidden = false
            let multiView = header.views.count > 1
            viewSwitchLabel.stringValue = multiView
                ? ChatWords.reviewView(header.view)
                : ChatWords.reviewAgainst(header)
            viewSwitchChevron.isHidden = !multiView
            viewSwitchButton.isEnabled = multiView
            viewSwitchButton.button.hoverFill = multiView ? Palette.nsHover : nil
            viewSwitchButton.button.pressedFill = multiView ? Palette.nsPressed : nil

            countsView.update(changed: LinesChanged(added: header.added, removed: header.removed))
            countsView.toolTip = ChatWords.reviewCounts(header)
            countsView.isHidden = false

            unopenedLabel.isHidden = true

            if working {
                workingSpinner.isHidden = false
                workingSpinner.startAnimation(nil)
            } else {
                workingSpinner.stopAnimation(nil)
                workingSpinner.isHidden = true
            }

            if header.files > 0 {
                readLabel.stringValue = ChatWords.reviewRead(header)
                readLabel.isHidden = false
            } else {
                readLabel.isHidden = true
            }

            refreshButton.isHidden = false
            refreshButton.isEnabled = page.refresh.ready != nil
            refreshButton.helpText = page.refresh.why.map(ChatWords.why) ?? FilesWords.refresh

            listToggleButton.isHidden = !lists
            if lists {
                let on = roomy ? column : floating
                listToggleButton.active = on
                listToggleButton.helpText = on ? "Hide the files" : "Show the files"
            }

            moreMenuButton.isHidden = false
        } else if !page.opening {
            viewSwitchHolder.isHidden = true
            countsView.isHidden = true
            readLabel.isHidden = true
            listToggleButton.isHidden = true
            moreMenuButton.isHidden = true

            unopenedLabel.stringValue = Self.unopened(page.banners)
            unopenedLabel.isHidden = false

            if working {
                workingSpinner.isHidden = false
                workingSpinner.startAnimation(nil)
            } else {
                workingSpinner.stopAnimation(nil)
                workingSpinner.isHidden = true
            }

            refreshButton.isHidden = false
            refreshButton.isEnabled = page.refresh.ready != nil
            refreshButton.helpText = page.refresh.why.map(ChatWords.why) ?? FilesWords.refresh
        } else {
            viewSwitchHolder.isHidden = true
            countsView.isHidden = true
            unopenedLabel.isHidden = true
            workingSpinner.stopAnimation(nil)
            workingSpinner.isHidden = true
            readLabel.isHidden = true
            refreshButton.isHidden = true
            listToggleButton.isHidden = true
            moreMenuButton.isHidden = true
        }
    }

    private func syncBanners(page: ReviewPageView) {
        let banners = page.header == nil ? [] : page.banners
        bannersStack.isHidden = banners.isEmpty
        guard banners != shownBanners else { return }
        shownBanners = banners
        for sub in bannersStack.arrangedSubviews {
            bannersStack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }
        for banner in banners {
            bannersStack.addArrangedSubview(ReviewBannerView(banner: banner) { [weak self] in self?.refresh() })
        }
    }

    private func refresh() {
        guard let currentPage else { return }
        desk.press(currentPage.refresh)
    }

    /// What the page says in its middle when it has no files to show.
    private enum CentreNotes: Equatable {
        case banners([ReviewBanner])
        case empty(ReviewEmpty)
    }

    private func syncCentre(_ notes: CentreNotes?) {
        centerNotesStack.isHidden = notes == nil
        guard notes != shownNotes else { return }
        shownNotes = notes
        for sub in centerNotesStack.arrangedSubviews {
            centerNotesStack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }
        switch notes {
        case .banners(let banners):
            for banner in banners {
                let note = CentreNoteView(
                    symbol: ReviewBannerView.symbol(banner),
                    text: ChatWords.reviewBanner(banner),
                    action: ChatWords.reviewBannerAction(banner)
                ) { [weak self] in self?.refresh() }
                centerNotesStack.addArrangedSubview(note)
            }
        case .empty(let empty):
            let note = CentreNoteView(
                symbol: empty == .nothing ? .circleCheck : .diff,
                text: ChatWords.reviewEmpty(empty),
                action: empty == .nothingSince ? ChatWords.reviewView(.all) : nil
            ) { [weak self] in
                guard let self else { return }
                desk.act(.review(chat.id, .view(.all)))
            }
            centerNotesStack.addArrangedSubview(note)
        case nil: break
        }
    }

    private func syncContent(
        page: ReviewPageView, rows: [ReviewRow], codeSize: CGFloat, keys: FocusFollower<KeysTarget>?
    ) {
        if page.header == nil {
            kept.feed.isHidden = true
            if page.opening {
                syncCentre(nil)
                emptyOpeningBox.isHidden = false
                emptyOpeningSpinner.startAnimation(nil)
            } else {
                emptyOpeningSpinner.stopAnimation(nil)
                emptyOpeningBox.isHidden = true
                syncCentre(.banners(page.banners))
            }
        } else if rows.isEmpty, let empty = page.empty {
            kept.feed.isHidden = true
            emptyOpeningSpinner.stopAnimation(nil)
            emptyOpeningBox.isHidden = true
            syncCentre(.empty(empty))
        } else {
            emptyOpeningSpinner.stopAnimation(nil)
            emptyOpeningBox.isHidden = true
            syncCentre(nil)
            kept.feed.isHidden = false
            kept.feed.show(
                ReviewFeedInput(
                    chat: chat.id, rows: rows, page: page, size: codeSize, desk: desk, keys: keys
                )
            )
        }
    }

    private func syncFoot(
        page: ReviewPageView, rows: [ReviewRow], codeSize: CGFloat, keys: FocusFollower<KeysTarget>?
    ) {
        if let writing = page.writing {
            // One written under its lines is in the page itself.
            floatingFooterWriter.isHidden = writing.under != nil
            if writing.under == nil {
                floatingFooterWriter.update(chat: chat.id, writing: writing, desk: desk, keys: keys, codeSize: codeSize)
            }
            pickedBar.isHidden = true
            waitingBar.isHidden = true
        } else if let picked = page.picked {
            floatingFooterWriter.isHidden = true
            waitingBar.isHidden = true
            pickedBar.isHidden = false
            pickedBar.words = pickedWords(picked, rows: rows)
            pickedBar.clear = { [desk, id = chat.id] in desk.act(.review(id, .unselect)) }
            pickedCommentButton.isHidden = !picked.comment.shown
            pickedCommentButton.isEnabled = picked.comment.ready != nil
            pickedCommentButton.toolTip = picked.comment.why.map(ChatWords.why)
            pickedCommentButton.onClick = { [desk, offer = picked.comment] in desk.press(offer) }
        } else if wide, page.toMessage.shown, let drafts = page.header?.drafts, drafts > 0 {
            floatingFooterWriter.isHidden = true
            pickedBar.isHidden = true
            waitingBar.isHidden = false
            waitingBar.words = ChatWords.reviewWaiting(drafts: drafts)
            waitingMessageButton.isHidden = !page.toMessage.shown
            waitingMessageButton.isEnabled = page.toMessage.ready != nil
            waitingMessageButton.toolTip = page.toMessage.why.map(ChatWords.why)
            waitingMessageButton.onClick = { [desk, offer = page.toMessage] in desk.press(offer) }
        } else {
            floatingFooterWriter.isHidden = true
            pickedBar.isHidden = true
            waitingBar.isHidden = true
        }
    }

    private func syncMaps(page: ReviewPageView, mapFiles: [ReviewMapFile], lists: Bool) {
        let showColumn = column && roomy && lists
        columnSeparator.isHidden = !showColumn
        columnContainer.isHidden = !showColumn
        if showColumn {
            if let existing = columnMapView {
                existing.update(files: mapFiles, page: page, ground: Palette.nsContent)
            } else {
                let map = makeMapView(page: page, files: mapFiles, ground: Palette.nsContent) {}
                columnContainer.addPinnedSubview(map)
                columnMapView = map
            }
        }

        let showFloating = floating && !roomy && lists
        if showFloating {
            let map: ReviewMapPaneView
            if let existing = floatingMapView {
                existing.update(files: mapFiles, page: page, ground: Palette.nsCard) { [weak self] in
                    self?.floating = false
                    self?.syncAll()
                }
                map = existing
            } else {
                map = makeMapView(page: page, files: mapFiles, ground: Palette.nsCard) { [weak self] in
                    self?.floating = false
                    self?.syncAll()
                }
                floatingMapView = map
            }
            let h = max(map.height, 220)
            if let overlay = floatingOverlay {
                overlay.maxCardHeight = h
                overlay.isHidden = false
            } else {
                let overlay = FloatingListView(maxHeight: h, content: map) { [weak self] in
                    self?.floating = false
                    self?.syncAll()
                }
                mainArea.addPinnedSubview(overlay)
                floatingOverlay = overlay
            }
        } else {
            floatingOverlay?.isHidden = true
        }
    }

    private func makeMapView(
        page: ReviewPageView, files: [ReviewMapFile], ground: NSColor, went: @escaping @MainActor () -> Void
    ) -> ReviewMapPaneView {
        ReviewMapPaneView(
            chat: chat.id,
            files: files,
            page: page,
            following: kept.following,
            getOutlined: { [weak self] in self?.outlined ?? [:] },
            setOutlined: { [weak self] path, open in self?.outlined[path] = open },
            ground: ground,
            desk: desk,
            went: went
        )
    }

    private func pickedWords(_ picked: ReviewPicked, rows: [ReviewRow]) -> String {
        func number(_ key: String) -> UInt32? {
            guard let row = rows.first(where: { $0.key == key }) else { return nil }
            if case .line(let line) = row.of { return line.newLine ?? line.oldLine }
            return nil
        }
        guard let first = number(picked.first) else { return ChatWords.reviewCommentOn(start: 0, end: 0) }
        return ChatWords.reviewLines(start: first, end: number(picked.last) ?? first)
    }

    private func buildViewSwitchMenu() -> NSMenu? {
        guard let header = currentHeader, header.views.count > 1 else { return nil }
        let menu = NSMenu()
        for tab in header.views {
            let item = NSMenuItem(
                title: "\(ChatWords.reviewView(tab.view))  (\(ChatWords.files(Int(tab.files))))",
                state: tab.view == header.view ? .on : .off
            ) { [desk, chatId = chat.id, view = tab.view] in
                desk.act(.review(chatId, .view(view)))
            }
            menu.addItem(item)
        }
        return menu
    }

    private func buildMoreMenu() -> NSMenu {
        let nsMenu = NSMenu()
        if let item = desk.menuItem("Next Change", offer: deskMenu.nextChange) { nsMenu.addItem(item) }
        if let item = desk.menuItem("Previous Change", offer: deskMenu.previousChange) { nsMenu.addItem(item) }
        if let item = desk.menuItem("Next File", offer: deskMenu.nextFile) { nsMenu.addItem(item) }
        if let item = desk.menuItem("Previous File", offer: deskMenu.previousFile) { nsMenu.addItem(item) }
        nsMenu.addItem(.separator())
        if let shown = currentShown, let item = desk.menuItem("Discard Drafts…", offer: shown.discard) {
            nsMenu.addItem(item)
        }
        if let page = currentPage, let item = desk.menuItem("Start Over…", offer: page.startOver) {
            nsMenu.addItem(item)
        }
        return nsMenu
    }

    static func unopened(_ banners: [ReviewBanner]) -> String {
        switch banners.first {
        case .notARepository?: "Not a git repository"
        case .unreachable?: "The device can’t be reached"
        case .snapshotFailed?: "No snapshot of the changes"
        default: "No review"
        }
    }
}

/// What a review tab keeps of its own while it is on screen: its list,
/// laid out and scrolled, and which file that list is at.
@MainActor
final class ReviewKept {
    let following = FollowedFile()
    private(set) lazy var feed: ReviewFeedView = {
        let feed = ReviewFeedView()
        feed.following = following
        return feed
    }()
}

// MARK: - Round pane & header

/// A round that was sent, in the review's place: each comment it sent under
/// its file with the code it was written on, or the text the agent read
/// when that is all there is, and the way on to the review as it is now.
final class ReviewRoundPaneView: MacView {
    private var round: ReviewRoundView
    private var rows: [ReviewRow]
    private let desk: DeskDoing
    private var codeSize: CGFloat

    private let rootStack = MacVStackView(spacing: 0, alignment: .width)
    private let barView = MacWindowBar(leading: 12)
    private let titleLabel = MacLabel("", size: .body, weight: .medium, lines: 1)
    private let openReviewButton = MacPillButton(
        ChatWords.reviewOpenReview, style: .quiet, small: true,
        help: "Show the agent’s changes as they are now"
    )
    private let bodyContainer = MacView()
    private let openingBox = MacVStackView(spacing: 10, alignment: .centerX)
    private let openingSpinner = NSProgressIndicator()
    private let scrollView = NSScrollView()
    private let documentView = FlippedRoundDocumentView()

    init(round: ReviewRoundView, rows: [ReviewRow], desk: DeskDoing, codeSize: CGFloat) {
        self.round = round
        self.rows = rows
        self.desk = desk
        self.codeSize = codeSize
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let icon = MacIconView(.messageSquareText, size: 15, tint: Palette.nsTextSecondary)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        for view in [icon, titleLabel, spacer, openReviewButton] as [NSView] {
            barView.contentStack.addArrangedSubview(view)
        }

        bodyContainer.translatesAutoresizingMaskIntoConstraints = false
        bodyContainer.setContentHuggingPriority(.defaultLow, for: .vertical)

        openingSpinner.translatesAutoresizingMaskIntoConstraints = false
        openingSpinner.style = .spinning
        openingSpinner.controlSize = .small
        openingBox.addArrangedSubview(openingSpinner)
        openingBox.addArrangedSubview(MacLabel(ChatWords.reviewOpening, size: .meta, color: Palette.nsTextSecondary, lines: 1))
        bodyContainer.addSubview(openingBox)
        openingBox.center(in: bodyContainer)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.contentView.drawsBackground = false
        scrollView.documentView = documentView
        bodyContainer.addPinnedSubview(scrollView)

        rootStack.addArrangedSubview(barView)
        rootStack.addArrangedSubview(bodyContainer)
        addPinnedSubview(rootStack)

        applyAppearance()
        rebuild()
    }

    func update(round: ReviewRoundView, rows: [ReviewRow], codeSize: CGFloat) {
        guard round != self.round || rows != self.rows || codeSize != self.codeSize else { return }
        self.round = round
        self.rows = rows
        self.codeSize = codeSize
        rebuild()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    override func layout() {
        super.layout()
        documentView.layoutForWidth(scrollView.contentView.bounds.width)
    }

    private func rebuild() {
        titleLabel.stringValue = ChatWords.reviewRound(round.number)
        openReviewButton.isHidden = !round.toReview.shown
        openReviewButton.isEnabled = round.toReview.ready != nil
        openReviewButton.toolTip = round.toReview.why.map(ChatWords.why) ?? "Show the agent’s changes as they are now"
        openReviewButton.onClick = { [desk, offer = round.toReview] in desk.press(offer) }

        if round.opening {
            scrollView.isHidden = true
            openingBox.isHidden = false
            openingSpinner.startAnimation(nil)
            return
        }

        openingSpinner.stopAnimation(nil)
        openingBox.isHidden = true
        scrollView.isHidden = false

        var items: [FlippedRoundDocumentView.Item] = []
        if let why = round.why {
            let instead = why == .unreachable ? ChatWords.reviewRoundUnreachable : ChatWords.reviewRoundGone
            let textView = ReviewRoundFallbackTextView(instead: instead, text: round.text ?? "")
            items.append(.autoLayout(textView))
        } else {
            for banner in round.banners {
                items.append(.autoLayout(ReviewBannerView(banner: banner, act: {})))
            }
            for file in RoundFile.of(rows) {
                if let head = file.head {
                    items.append(.head(ReviewRoundHeaderView(path: head.path, from: head.oldPath, inChange: head.inChange)))
                }
                for part in file.parts {
                    switch part {
                    case .comment(let comment):
                        let card = ReviewCommentCardView()
                        card.update(comment: comment, offers: nil, desk: desk, codeSize: codeSize, toggle: {})
                        items.append(.comment(card))
                    case .code(let codeRows):
                        let painted = PaintedRowsView()
                        painted.show(codeRows, size: codeSize, ground: Palette.nsContent)
                        items.append(.painted(painted))
                    }
                }
            }
        }
        documentView.setItems(items)
        documentView.layoutForWidth(scrollView.contentView.bounds.width)
    }
}

/// The files of a round down the page. The name of the file being read stays
/// at the top until the next one's pushes it off.
private final class FlippedRoundDocumentView: NSView {
    enum Item {
        case autoLayout(NSView)
        case head(ReviewRoundHeaderView)
        case comment(ReviewCommentCardView)
        case painted(PaintedRowsView)

        var view: NSView {
            switch self {
            case .autoLayout(let v): v
            case .head(let v): v
            case .comment(let v): v
            case .painted(let v): v
            }
        }
    }

    private var items: [Item] = []
    private var heads: [(view: ReviewRoundHeaderView, y: CGFloat)] = []
    private var laidWidth: CGFloat = 0
    nonisolated override var isFlipped: Bool { true }

    // The clip view gets its width only after the pane has laid out, so the
    // document follows the clip view's width and lays itself out again when
    // it changes.
    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        autoresizingMask = [.width]
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        if newSize.width != laidWidth { layoutForWidth(newSize.width) }
    }

    func setItems(_ next: [Item]) {
        for item in items { item.view.removeFromSuperview() }
        items = next
        for item in items {
            item.view.translatesAutoresizingMaskIntoConstraints = true
            // Code passes under the names.
            if case .head = item { addSubview(item.view) } else { addSubview(item.view, positioned: .below, relativeTo: nil) }
        }
    }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        NotificationCenter.default.removeObserver(self, name: NSView.boundsDidChangeNotification, object: nil)
        guard let clip = superview as? NSClipView else { return }
        clip.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(placeHeads), name: NSView.boundsDidChangeNotification, object: clip)
    }

    @objc private func placeHeads() {
        let top = superview?.bounds.minY ?? 0
        for (index, head) in heads.enumerated() {
            let end = index + 1 < heads.count ? heads[index + 1].y : frame.height
            head.view.setFrameOrigin(
                NSPoint(x: 0, y: max(head.y, min(top, end - ReviewRoundHeaderView.height))))
        }
    }

    func layoutForWidth(_ width: CGFloat) {
        guard width > 0 else { return }
        laidWidth = width
        heads = []
        var y: CGFloat = 0
        for item in items {
            let h: CGFloat
            switch item {
            case .head(let head):
                h = ReviewRoundHeaderView.height
                head.frame = CGRect(x: 0, y: y, width: width, height: h)
                heads.append((head, y))
            case .comment(let card):
                h = card.preferredHeight(forWidth: width)
                card.frame = CGRect(x: 0, y: y, width: width, height: h)
            case .painted(let painted):
                h = painted.height(width: width)
                painted.frame = CGRect(x: 0, y: y, width: width, height: h)
            case .autoLayout(let v):
                v.frame = CGRect(x: 0, y: y, width: width, height: 10)
                h = max(v.fittingHeight(forWidth: width), 24)
                v.frame = CGRect(x: 0, y: y, width: width, height: h)
            }
            y += h
        }
        frame = CGRect(x: 0, y: 0, width: width, height: y + 12)
        placeHeads()
    }
}

/// File header inside a sent review round (replaces `RoundRows` header + `FileName`).
final class ReviewRoundHeaderView: MacView {
    static let height: CGFloat = 34

    private let nameLabel = MacLabel("", size: .meta, lines: 1, lineBreakMode: .byTruncatingHead)
    private let outsideLabel = MacLabel(ChatWords.reviewOutsideChange, size: .meta, color: Palette.nsTextTertiary, lines: 1)
    private let hairline = MacHairlineView(axis: .horizontal)

    init(path: String, from: String?, inChange: Bool) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: Self.height)

        nameLabel.attributedStringValue = Self.attributedFileName(path: path, from: from)
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        outsideLabel.isHidden = inChange
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 6, alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12),
            arrangedSubviews: [nameLabel, outsideLabel, spacer]
        )
        addPinnedSubview(row)
        addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    static func attributedFileName(path: String, from: String?) -> NSAttributedString {
        let folder = (path as NSString).deletingLastPathComponent
        let name = (path as NSString).lastPathComponent
        let out = NSMutableAttributedString()
        let baseFont = Faces.ui(.meta)
        let medFont = Faces.ui(.meta, weight: .medium)
        if let from {
            out.append(NSAttributedString(string: "\(from) → ", attributes: [.font: baseFont, .foregroundColor: Palette.nsTextTertiary]))
        }
        if !folder.isEmpty {
            out.append(NSAttributedString(string: folder + "/", attributes: [.font: baseFont, .foregroundColor: Palette.nsTextTertiary]))
        }
        out.append(NSAttributedString(string: name, attributes: [.font: medFont, .foregroundColor: Palette.nsText]))
        return out
    }
}

/// The text the agent read of a round, and why it is shown in place of the round.
private final class ReviewRoundFallbackTextView: MacView {
    init(instead: String, text: String) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let insteadLabel = MacLabel(instead, size: .body, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
        let bodyLabel = MacLabel(text, size: .small, mono: true, color: Palette.nsText, lines: 0, lineBreakMode: .byWordWrapping, selectable: true)
        let stack = MacVStackView(
            spacing: 12, alignment: .leading,
            insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20),
            arrangedSubviews: [insteadLabel, bodyLabel]
        )
        addPinnedSubview(stack)
    }
}

// MARK: - Shared Review & Files Chrome Views

/// The lines a change added and took away.
final class CountsView: MacView {
    private let addedLabel = MacLabel("", size: .meta, digits: true, color: Palette.nsAdded, lines: 1)
    private let removedLabel = MacLabel("", size: .meta, digits: true, color: Palette.nsRemoved, lines: 1)

    init(changed: LinesChanged = LinesChanged(added: 0, removed: 0)) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addedLabel.setContentHuggingPriority(.required, for: .horizontal)
        addedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        removedLabel.setContentHuggingPriority(.required, for: .horizontal)
        removedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        let stack = MacHStackView(spacing: 5, alignment: .centerY, arrangedSubviews: [addedLabel, removedLabel])
        addPinnedSubview(stack)
        update(changed: changed)
    }

    func update(changed: LinesChanged) {
        if changed.added > 0 {
            addedLabel.stringValue = "+\(changed.added)"
            addedLabel.isHidden = false
        } else {
            addedLabel.isHidden = true
        }
        if changed.removed > 0 {
            removedLabel.stringValue = "−\(changed.removed)"
            removedLabel.isHidden = false
        } else {
            removedLabel.isHidden = true
        }
    }
}

/// A list over the pane it is of, where there is no room for it beside:
/// gone with a click anywhere else, or Escape.
final class FloatingListView: MacView {
    private let onClose: @MainActor () -> Void
    private let shadowBox = MacView()
    private let cardSurface = MacSurfaceView(fill: Palette.nsCard, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.card, clipsToBounds: true)
    private var maxHeightConstraint: NSLayoutConstraint?

    var maxCardHeight: CGFloat {
        didSet {
            maxHeightConstraint?.constant = maxCardHeight.isFinite ? maxCardHeight : 10_000
        }
    }

    init(maxHeight: CGFloat, content: NSView, close: @escaping @MainActor () -> Void) {
        self.maxCardHeight = maxHeight
        self.onClose = close
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        shadowBox.translatesAutoresizingMaskIntoConstraints = false
        shadowBox.layer?.cornerRadius = Radius.card
        shadowBox.layer?.cornerCurve = .continuous
        shadowBox.elevation = .floating

        cardSurface.addPinnedSubview(content)
        shadowBox.addPinnedSubview(cardSurface)
        addSubview(shadowBox)

        // The list inside scrolls and so has no height of its own: the card
        // is as tall as the list would be, short of the pane's bottom, and
        // with no height given it runs to the bottom.
        let maxH = shadowBox.heightAnchor.constraint(equalToConstant: maxHeight.isFinite ? maxHeight : 10_000)
        maxH.priority = .defaultHigh
        maxH.isActive = true
        maxHeightConstraint = maxH

        NSLayoutConstraint.activate([
            shadowBox.topAnchor.constraint(equalTo: topAnchor, constant: 8),
            shadowBox.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            shadowBox.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor, constant: -12),
            shadowBox.widthAnchor.constraint(equalToConstant: 284),
        ])
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if !shadowBox.frame.contains(point) {
            onClose()
        }
    }

    // The keys may be anywhere in the window when the list is up.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if event.keyCode == 53, mods.isEmpty, isSurfaceActive, !isHiddenOrHasHiddenAncestor {
            onClose()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }
}

/// What can be done with what is picked or waiting, over the foot of a
/// page of code. What is picked can be let go, by its cross or Escape.
final class BottomBarView: MacView {
    private let card = MacSurfaceView(fill: Palette.nsCard, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.card)
    private let stack = MacHStackView(spacing: 6, alignment: .centerY, insets: NSEdgeInsets(top: 6, left: 6, bottom: 6, right: 6))
    private let wordsLabel = MacLabel("", size: .body, digits: true, color: Palette.nsTextSecondary, lines: 1)
    private let clearButton: MacButton
    private var buttonViews: [NSView] = []

    /// Lets go of what is picked; without it the bar offers no way out.
    var clear: (@MainActor () -> Void)? {
        didSet {
            clearButton.isHidden = clear == nil
            clearButton.onClick = clear
        }
    }

    var words: String {
        get { wordsLabel.stringValue }
        set { wordsLabel.stringValue = newValue }
    }

    init(words: String = "", buttons: [NSView] = []) {
        let cross = MacIconView(.x, size: 13, tint: Palette.nsTextSecondary, optical: false)
        let crossHolder = NSView()
        crossHolder.translatesAutoresizingMaskIntoConstraints = false
        crossHolder.addSubview(cross)
        cross.center(in: crossHolder)
        crossHolder.constrainSize(width: 24, height: 24)
        clearButton = MacButton(label: "Cancel", help: "Cancel (Esc)", content: crossHolder)
        clearButton.isHidden = true
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        elevation = .floating
        stack.addArrangedSubview(clearButton)
        stack.setCustomSpacing(0, after: clearButton)

        let labelHolder = NSView()
        labelHolder.translatesAutoresizingMaskIntoConstraints = false
        labelHolder.addPinnedSubview(wordsLabel, insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8))
        stack.addArrangedSubview(labelHolder)

        card.addPinnedSubview(stack)
        addPinnedSubview(card)
        self.words = words
        setButtons(buttons)
    }

    func setButtons(_ buttons: [NSView]) {
        for view in buttonViews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        buttonViews = buttons
        for view in buttons {
            stack.addArrangedSubview(view)
        }
    }

    // The keys may be on the code, or nowhere once the person has been in
    // another tab. A field being typed in, and anything outside the page,
    // keeps Escape for itself.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if event.keyCode == 53, mods.isEmpty, let clear, isSurfaceActive, !isHiddenOrHasHiddenAncestor, hasKeys {
            clear()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    private var hasKeys: Bool {
        guard let holder = window?.firstResponder as? NSView else { return true }
        if (holder as? NSTextView)?.isEditable == true { return false }
        return superview.map(holder.isDescendant(of:)) ?? false
    }
}

/// Something the page says above the files, with what can be done about it.
final class ReviewBannerView: MacView {
    private let hairline = MacHairlineView(axis: .horizontal)

    init(banner: ReviewBanner, act: @escaping @MainActor () -> Void) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let tone: NSColor = if case .snapshotFailed = banner { Palette.nsFailure } else { Palette.nsTextSecondary }
        let icon = MacIconView(Self.symbol(banner), size: 13, tint: tone)
        let label = MacLabel(ChatWords.reviewBanner(banner), size: .meta, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
        let actions = ChatWords.reviewBannerAction(banner).map {
            [MacPillButton($0, style: .quiet, small: true, action: act)]
        }
        addPinnedSubview(
            MacNoticeRow(
                mark: icon, words: label, line: label, actions: actions ?? [],
                insets: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)))
        addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsInset)
    }

    static func symbol(_ banner: ReviewBanner) -> AmuxIcon {
        switch banner {
        case .changedSinceYouStarted, .changedSince: .refreshCw
        case .movedDrafts: .cornerDownRight
        case .mergeUnderway: .gitBranch
        case .roundGone: .triangleAlert
        case .snapshotFailed: .circleAlert
        case .unreachable: .offline
        case .notARepository: .folder
        }
    }
}

/// A page with nothing in it, said in its middle, with what to do next.
final class CentreNoteView: MacView {
    init(symbol: AmuxIcon, text: String, action: String? = nil, act: @escaping @MainActor () -> Void = {}) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let icon = MacIconView(symbol, size: 22, tint: Palette.nsTextTertiary)
        let label = MacLabel(text, size: .body, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping, alignment: .center)
        var items: [NSView] = [icon, label]
        if let action {
            items.append(MacPillButton(action, style: .quiet, small: true, action: act))
        }
        let stack = MacVStackView(spacing: 10, alignment: .centerX, arrangedSubviews: items)
        addPinnedSubview(stack)
        label.widthAnchor.constraint(lessThanOrEqualToConstant: 320).isActive = true
    }
}

/// Over the earlier comments when nothing changed since the last review.
final class ReviewNothingSinceView: MacView {
    init(all: @escaping @MainActor () -> Void) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let label = MacLabel(ChatWords.reviewEmpty(.nothingSince), size: .meta, color: Palette.nsTextSecondary, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let button = MacPillButton(ChatWords.reviewView(.all), style: .quiet, small: true, action: all)
        let row = MacHStackView(
            spacing: 8, alignment: .centerY,
            insets: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12),
            arrangedSubviews: [label, spacer, button]
        )
        addPinnedSubview(row)
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat { 40 }
}

// MARK: - Painted Code Rows (Native AppKit)

/// Rows of a change drawn as the page draws them, to read only: the code a
/// comment was written on, and the changes a round sent.
final class PaintedRowsView: NSView {
    private var rows: [ReviewRow] = []
    private var size: CGFloat = 0
    private var ground = Palette.nsContent
    private let lines = ReviewLineCache()
    private var index = ReviewSectionIndex(bottomPadding: 0)
    private var painter: ReviewPainter?
    private var painted: CGFloat = 0

    nonisolated override var isFlipped: Bool { true }

    func show(_ rows: [ReviewRow], size: CGFloat, ground: NSColor) {
        guard self.rows != rows || self.size != size || self.ground != ground else { return }
        self.rows = rows
        self.size = size
        self.ground = ground
        painter = nil
        lines.clear()
        invalidateIntrinsicContentSize()
        needsDisplay = true
    }

    func show(code: [ReviewCodeLine], size: CGFloat, ground: NSColor) {
        let mapped = code.enumerated().map { ReviewRow(key: "\($0)", of: .line($1)) }
        show(mapped, size: size, ground: ground)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        painter = nil
        needsDisplay = true
    }

    func height(width: CGFloat) -> CGFloat {
        lay(width)
        return index.totalHeight
    }

    private func lay(_ width: CGFloat) {
        guard width > 0, painter == nil || painted != width else { return }
        painted = width
        let digits = rows.reduce(0) { most, row in
            if case .line(let line) = row.of { max(most, String(line.newLine ?? line.oldLine ?? 0).count) } else { most }
        }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            painter = .mac(
                width: width, size: size, digits: digits,
                dark: effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua, lines: lines)
        }
        index.sync(
            sections: [ReviewSectionInput(path: "", revision: 0, rowOffset: 0, rows: rows)], forceRebuildAll: true
        ) { [painter] row, measured, dropping in
            painter?.height(of: row, measured: measured, dropping: dropping, unmeasured: 0) ?? 0
        }
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(
            rows.compactMap { if case .line(let line) = $0.of { line.text } else { nil } }.joined(separator: "\n"))
    }

    override func draw(_ dirty: NSRect) {
        lay(bounds.width)
        guard let painter, let context = NSGraphicsContext.current?.cgContext else { return }
        index.forEachVisibleItem(in: dirty.minY, maxY: dirty.maxY, width: bounds.width) { item, frame in
            guard case .row(_, _, _, let row) = item else { return }
            switch row.of {
            case .line(let line):
                painter.draw(line, key: row.key, revision: 0, dropping: 0, in: frame, picked: false, context)
            case .break(let gap):
                let face = ReviewBreakFace(
                    gap, width: frame.width, height: frame.height, faces: painter.faces, metrics: painter.metrics,
                    compact: false)
                painter.draw(gap, face: face, in: frame, hovered: nil, context)
            case .noLines(_, let why): painter.note(ChatWords.reviewNoLines(why), in: frame, inset: 14, context)
            case .file, .loading, .comment: break
            }
        }
    }
}

// MARK: - Native AppKit Comment Card

/// A comment where the page places it: whether it is a draft or which
/// round sent it, where it sits when not under its lines, the code it was
/// written on when that is not drawn above it, and its words. An outdated
/// one is folded to a line until opened. Under the pointer it offers to
/// edit or delete it, as the review offers.
final class ReviewCommentCardView: MacView {
    private var comment: ReviewCommentRow?
    private var offers: ReviewCommentOffers?
    private var desk = DeskDoing()
    private var toggleAction: @MainActor () -> Void = {}
    private var hovered = false
    private var trackingArea: NSTrackingArea?

    private let cardSurface = MacSurfaceView(fill: Palette.nsRaised, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.well)
    private let stack = MacVStackView(spacing: 6, alignment: .width, insets: NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10))

    private let headingRow = MacView()
    private let chevronIcon = MacIconView(.chevronDown, size: 11, tint: Palette.nsTextTertiary)
    private let chevronButton: MacButton
    private let bubbleIcon = MacIconView(.messageSquareText, size: 13, tint: Palette.nsTextTertiary)
    private let wordsLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let foldedPreviewLabel = MacLabel("", size: .meta, color: Palette.nsTextTertiary, lines: 1)
    private let editButton: MacButton
    private let deleteButton: MacButton

    private let scopeLabel = MacLabel("", size: .caption, mono: true, color: Palette.nsTextTertiary, lines: 1, lineBreakMode: .byTruncatingHead)
    private let snippetWell = MacSurfaceView(fill: Palette.nsInset, cornerRadius: Radius.well, clipsToBounds: true)
    private let snippetView = PaintedRowsView()
    private var snippetHeightConstraint: NSLayoutConstraint?
    private let bodyLabel = MacLabel("", size: .body, color: Palette.nsText, lines: 0, lineBreakMode: .byWordWrapping, selectable: true)

    override init(frame frameRect: NSRect = .zero) {
        let chevHolder = NSView()
        chevHolder.translatesAutoresizingMaskIntoConstraints = false
        chevHolder.constrainSize(width: 12, height: 14)
        chevHolder.addSubview(chevronIcon)
        chevronIcon.center(in: chevHolder)
        self.chevronButton = MacButton(label: "Toggle comment", cornerRadius: 0, content: chevHolder)
        chevronButton.hoverFill = nil
        chevronButton.pressedFill = nil

        let editIcon = MacIconView(.pencil, size: 12, tint: Palette.nsTextSecondary)
        let editHolder = NSView()
        editHolder.translatesAutoresizingMaskIntoConstraints = false
        editHolder.constrainSize(width: 16, height: 14)
        editHolder.addSubview(editIcon)
        editIcon.center(in: editHolder)
        self.editButton = MacButton(label: "Edit", help: "Edit", cornerRadius: Radius.tag, content: editHolder)

        let delIcon = MacIconView(.trash, size: 12, tint: Palette.nsTextSecondary)
        let delHolder = NSView()
        delHolder.translatesAutoresizingMaskIntoConstraints = false
        delHolder.constrainSize(width: 16, height: 14)
        delHolder.addSubview(delIcon)
        delIcon.center(in: delHolder)
        self.deleteButton = MacButton(label: "Delete", help: "Delete", cornerRadius: Radius.tag, content: delHolder)

        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
    }

    private func setupViews() {
        chevronButton.onClick = { [weak self] in self?.toggleAction() }

        wordsLabel.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        wordsLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        foldedPreviewLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let headStack = MacHStackView(
            spacing: 6, alignment: .centerY,
            arrangedSubviews: [chevronButton, bubbleIcon, wordsLabel, foldedPreviewLabel, spacer, editButton, deleteButton]
        )
        headingRow.translatesAutoresizingMaskIntoConstraints = false
        headingRow.addPinnedSubview(headStack)

        snippetView.translatesAutoresizingMaskIntoConstraints = false
        snippetWell.addPinnedSubview(snippetView, insets: NSEdgeInsets(top: 4, left: 0, bottom: 4, right: 0))
        let sh = snippetView.heightAnchor.constraint(equalToConstant: 0)
        sh.isActive = true
        snippetHeightConstraint = sh

        stack.addArrangedSubview(headingRow)
        stack.addArrangedSubview(scopeLabel)
        stack.addArrangedSubview(snippetWell)
        stack.addArrangedSubview(bodyLabel)

        cardSurface.addPinnedSubview(stack)
        addPinnedSubview(cardSurface, insets: NSEdgeInsets(top: 4, left: 10, bottom: 4, right: 10))
    }

    func update(
        comment: ReviewCommentRow,
        offers: ReviewCommentOffers?,
        desk: DeskDoing,
        codeSize: CGFloat,
        toggle: @escaping @MainActor () -> Void
    ) {
        self.comment = comment
        self.offers = offers
        self.desk = desk
        self.toggleAction = toggle

        let outdated = comment.at == .outdated
        chevronButton.isHidden = !outdated
        if outdated {
            chevronIcon.glyph = .icon(comment.folded ? .chevronRight : .chevronDown)
            chevronButton.toolTip = comment.folded ? "Show the comment" : "Fold the comment"
        }

        bubbleIcon.tint = comment.state == .draft ? Palette.nsAccent : Palette.nsTextTertiary
        wordsLabel.stringValue = Self.words(comment)
        foldedPreviewLabel.stringValue = comment.text
        foldedPreviewLabel.isHidden = !comment.folded

        if comment.folded {
            scopeLabel.isHidden = true
            snippetWell.isHidden = true
            bodyLabel.isHidden = true
        } else {
            if !comment.scope.isEmpty {
                scopeLabel.stringValue = comment.scope.joined(separator: " › ")
                scopeLabel.isHidden = false
            } else {
                scopeLabel.isHidden = true
            }
            if !comment.snippet.isEmpty {
                snippetView.show(code: comment.snippet, size: codeSize, ground: Palette.nsInset)
                snippetWell.isHidden = false
            } else {
                snippetWell.isHidden = true
            }
            bodyLabel.stringValue = comment.text
            bodyLabel.isHidden = false
        }

        syncHoverButtons()
        needsLayout = true
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard let comment else { return 48 }
        let contentWidth = max(40, width - 40) // 10*2 outer + 10*2 inner
        var h: CGFloat = 8 + 20 // 4*2 outer + 10*2 inner
        var visibleCount = 1 // headingRow
        h += wordsLabel.intrinsicContentSize.height

        if !comment.folded {
            if !comment.scope.isEmpty {
                visibleCount += 1
                h += scopeLabel.intrinsicContentSize.height
            }
            if !comment.snippet.isEmpty {
                visibleCount += 1
                let snipH = snippetView.height(width: contentWidth)
                snippetHeightConstraint?.constant = snipH
                h += snipH + 8
            }
            visibleCount += 1
            h += Self.measureWrappedHeight(comment.text, font: Faces.ui(.body), width: contentWidth)
        }
        h += CGFloat(max(0, visibleCount - 1)) * 6
        return ceil(h)
    }

    override func layout() {
        super.layout()
        if let comment, !comment.folded, !comment.snippet.isEmpty {
            let contentWidth = max(40, bounds.width - 40)
            let snipH = snippetView.height(width: contentWidth)
            if snippetHeightConstraint?.constant != snipH {
                snippetHeightConstraint?.constant = snipH
            }
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        hovered = true
        syncHoverButtons()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        hovered = false
        syncHoverButtons()
    }

    override func mouseUp(with event: NSEvent) {
        super.mouseUp(with: event)
        guard comment?.at == .outdated else { return }
        let pt = convert(event.locationInWindow, from: nil)
        let headRect = headingRow.convert(headingRow.bounds, to: self)
        if headRect.contains(pt) {
            toggleAction()
        }
    }

    private func syncHoverButtons() {
        if hovered, let offers {
            editButton.apply(offers.edit, desk: desk, defaultHelp: "Edit")
            deleteButton.apply(offers.delete, desk: desk, defaultHelp: "Delete")
        } else {
            editButton.isHidden = true
            deleteButton.isHidden = true
        }
    }

    private static func words(_ comment: ReviewCommentRow) -> String {
        var parts = [ChatWords.reviewCommentState(comment.state)]
        if let at = ChatWords.reviewCommentAt(comment.at) { parts.append(at) }
        if case .lines(let start, let end) = comment.at, !comment.snippet.isEmpty {
            parts.append(ChatWords.reviewLines(start: start, end: end))
        }
        if comment.changedNear { parts.append(ChatWords.reviewChangedNear) }
        return parts.joined(separator: " · ")
    }

    fileprivate static func measureWrappedHeight(_ text: String, font: NSFont, width: CGFloat) -> CGFloat {
        guard !text.isEmpty, width > 0 else { return ceil(font.ascender - font.descender + font.leading) }
        let rect = (text as NSString).boundingRect(
            with: NSSize(width: width, height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading],
            attributes: [.font: font]
        )
        return max(ceil(rect.height), ceil(font.ascender - font.descender + font.leading))
    }
}

// MARK: - Native AppKit Inline Comment Editor

/// Where a comment is written, as the core has it: what it is on and what
/// became of it meanwhile, a field that grows with it (Return saves,
/// Shift-Return starts a line, Escape cancels), and Delete, Cancel and Save.
/// Its words are the core's, which every device writing the same review
/// shares.
final class ReviewCommentEditorView: MacView, NSTextViewDelegate {
    var onHeightChanged: (@MainActor (CGFloat) -> Void)?

    private var chat: ChatId?
    private var writing: ReviewWritingView?
    private var desk = DeskDoing()
    private weak var registeredKeys: FocusFollower<KeysTarget>?
    private var registeredTarget: KeysTarget?
    private var rev: UInt64?
    private var lastGivenText = ""

    private let cardSurface = MacSurfaceView(fill: Palette.nsCard, border: Palette.nsAccent, borderWidth: 1, cornerRadius: Radius.card)
    private let stack = MacVStackView(spacing: 6, alignment: .width, insets: NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10))
    private let noteLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
    private let snippetWell = MacSurfaceView(fill: Palette.nsInset, cornerRadius: Radius.well, clipsToBounds: true)
    private let snippetView = PaintedRowsView()
    private var snippetHeightConstraint: NSLayoutConstraint?

    private let textScrollView = NSScrollView()
    private let textView = CommentEditorTextView()
    private var textHeightConstraint: NSLayoutConstraint?
    private var lastReportedHeight: CGFloat = 0

    private let failedLabel = MacLabel("", size: .meta, color: Palette.nsFailure, lines: 0, lineBreakMode: .byWordWrapping)
    private let deleteButton = MacPillButton("Delete", style: .quiet, small: true)
    private let cancelButton = MacPillButton("Cancel", style: .quiet, small: true)
    private let saveButton = MacPillButton("Comment", style: .prominent, small: true)

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
    }

    private func setupViews() {
        snippetView.translatesAutoresizingMaskIntoConstraints = false
        snippetWell.addPinnedSubview(snippetView, insets: NSEdgeInsets(top: 4, left: 0, bottom: 4, right: 0))
        let sh = snippetView.heightAnchor.constraint(equalToConstant: 0)
        sh.isActive = true
        snippetHeightConstraint = sh

        textScrollView.translatesAutoresizingMaskIntoConstraints = false
        textScrollView.drawsBackground = false
        textScrollView.hasVerticalScroller = true
        textScrollView.autohidesScrollers = true
        textScrollView.scrollerStyle = .overlay
        textScrollView.contentView.drawsBackground = false

        textView.isEditable = true
        textView.isSelectable = true
        textView.isRichText = false
        textView.drawsBackground = false
        textView.allowsUndo = true
        textView.font = Faces.ui(.body)
        textView.textColor = Palette.nsText
        textView.insertionPointColor = Palette.nsText
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainerInset = .zero
        textView.isAutomaticQuoteSubstitutionEnabled = false
        textView.isAutomaticDashSubstitutionEnabled = false
        textView.isAutomaticSpellingCorrectionEnabled = false
        textView.isAutomaticTextReplacementEnabled = false
        textView.textContainer?.lineFragmentPadding = 0
        textView.textContainer?.widthTracksTextView = true
        textView.delegate = self
        textView.onSave = { [weak self] in
            guard let self, let writing = self.writing else { return }
            self.desk.press(writing.save)
        }
        textView.onCancel = { [weak self] in
            guard let self, let writing = self.writing else { return }
            self.desk.press(writing.cancel)
        }
        textView.onFocusChanged = { [weak self] focused in
            guard let self, let chat = self.chat else { return }
            let keys = self.registeredKeys ?? MacEnvironment.current.keys
            if focused {
                keys?.took(.field(.reviewComment(chat)))
                // Put insertion point at end rather than selecting all.
                let end = self.textView.string.utf16.count
                self.textView.setSelectedRange(NSRange(location: end, length: 0))
            } else {
                keys?.lost(.field(.reviewComment(chat)))
            }
        }
        textScrollView.documentView = textView

        let th = textScrollView.heightAnchor.constraint(equalToConstant: Self.singleLineHeight)
        th.isActive = true
        textHeightConstraint = th

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let buttonsRow = MacHStackView(
            spacing: 6, alignment: .centerY,
            arrangedSubviews: [deleteButton, spacer, cancelButton, saveButton]
        )

        stack.addArrangedSubview(noteLabel)
        stack.addArrangedSubview(snippetWell)
        stack.addArrangedSubview(textScrollView)
        stack.addArrangedSubview(failedLabel)
        stack.addArrangedSubview(buttonsRow)

        cardSurface.addPinnedSubview(stack)
        addPinnedSubview(cardSurface, insets: NSEdgeInsets(top: 4, left: 10, bottom: 4, right: 10))
    }

    func update(
        chat: ChatId,
        writing: ReviewWritingView,
        desk: DeskDoing,
        keys: FocusFollower<KeysTarget>?,
        codeSize: CGFloat
    ) {
        let targetChanged = self.chat != chat || registeredKeys !== keys
        self.chat = chat
        self.writing = writing
        self.desk = desk
        if targetChanged {
            remountKeys(chat: chat, keys: keys)
        }

        if let note = Self.note(writing) {
            noteLabel.stringValue = note
            noteLabel.isHidden = false
        } else {
            noteLabel.isHidden = true
        }

        if writing.at == .changed, !writing.code.isEmpty {
            snippetView.show(code: writing.code, size: codeSize, ground: Palette.nsInset)
            snippetWell.isHidden = false
        } else {
            snippetWell.isHidden = true
        }

        textView.placeholder = ChatWords.reviewCommentOn(start: writing.first ?? 0, end: writing.last ?? 0)
        lastGivenText = writing.field.words.text
        if writing.field.rev != rev {
            rev = writing.field.rev
            if textView.string != writing.field.words.text {
                textView.string = writing.field.words.text
            }
        }

        if let failed = writing.failed {
            failedLabel.stringValue = NoticeWords.notDone(failed)
            failedLabel.isHidden = false
        } else {
            failedLabel.isHidden = true
        }

        applyPillOffer(deleteButton, offer: writing.delete, title: "Delete")
        applyPillOffer(cancelButton, offer: writing.cancel, title: "Cancel")
        applyPillOffer(saveButton, offer: writing.save, title: writing.of == .new ? "Comment" : "Save")

        updateTextHeight()
        needsLayout = true
    }

    private func applyPillOffer(_ button: MacPillButton, offer: Offer, title: String) {
        button.title = title
        button.isHidden = !offer.shown
        button.isEnabled = offer.ready != nil
        button.toolTip = offer.why.map(ChatWords.why)
        button.onClick = { [desk] in desk.press(offer) }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, let chat {
            remountKeys(chat: chat, keys: registeredKeys ?? MacEnvironment.current.keys)
        } else {
            unmountKeys()
        }
    }

    override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        guard active, let chat else { return }
        remountKeys(chat: chat, keys: registeredKeys)
    }

    private func remountKeys(chat: ChatId, keys: FocusFollower<KeysTarget>?) {
        unmountKeys()
        guard window != nil else { return }
        let target = KeysTarget.field(.reviewComment(chat))
        let resolved = keys ?? MacEnvironment.current.keys
        registeredKeys = resolved
        registeredTarget = target
        resolved?.mount(target) { [weak self] in
            guard let self, isSurfaceActive, let window = self.window else { return false }
            let ok = window.makeFirstResponder(self.textView)
            if ok {
                let end = self.textView.string.utf16.count
                self.textView.setSelectedRange(NSRange(location: end, length: 0))
            }
            return ok
        }
    }

    private func unmountKeys() {
        if let target = registeredTarget {
            registeredKeys?.unmount(target)
        }
        registeredKeys = nil
        registeredTarget = nil
    }

    func textDidChange(_ notification: Notification) {
        textView.needsDisplay = true
        updateTextHeight()
        if let chat, let rev {
            let now = textView.string
            if now != lastGivenText {
                lastGivenText = now
                desk.act(
                    fieldTyped(
                        field: .reviewComment(chat),
                        words: AmuxAppCore.Words(text: now, files: []),
                        rev: rev
                    )
                )
            }
        }
        let width = bounds.width > 0 ? bounds.width : 400
        let h = preferredHeight(forWidth: width)
        if abs(h - lastReportedHeight) >= 0.5 {
            lastReportedHeight = h
            onHeightChanged?(h)
        }
    }

    private static var singleLineHeight: CGFloat {
        let font = Faces.ui(.body)
        return ceil(font.ascender - font.descender + font.leading)
    }

    private func measuredTextHeight(forContentWidth contentWidth: CGFloat) -> CGFloat {
        let lineH = Self.singleLineHeight
        let maxH = lineH * 8
        guard contentWidth > 0, let tc = textView.textContainer, let lm = textView.layoutManager else {
            return lineH
        }
        if tc.containerSize.width != contentWidth {
            tc.containerSize = NSSize(width: contentWidth, height: CGFloat.greatestFiniteMagnitude)
        }
        lm.ensureLayout(for: tc)
        let used = ceil(lm.usedRect(for: tc).height)
        return min(maxH, max(lineH, used))
    }

    private func updateTextHeight() {
        let contentWidth = max(40, (bounds.width > 0 ? bounds.width : 400) - 40)
        let h = measuredTextHeight(forContentWidth: contentWidth)
        if textHeightConstraint?.constant != h {
            textHeightConstraint?.constant = h
        }
    }

    override func layout() {
        super.layout()
        let contentWidth = max(40, bounds.width - 40)
        if let writing, writing.at == .changed, !writing.code.isEmpty {
            let snipH = snippetView.height(width: contentWidth)
            if snippetHeightConstraint?.constant != snipH {
                snippetHeightConstraint?.constant = snipH
            }
        }
        updateTextHeight()
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        let contentWidth = max(40, width - 40)
        var h: CGFloat = 8 + 20 // outer 4*2 + inner 10*2
        var visibleCount = 2 // textScrollView + buttonsRow
        let textH = measuredTextHeight(forContentWidth: contentWidth)
        if textHeightConstraint?.constant != textH {
            textHeightConstraint?.constant = textH
        }
        h += textH + 24

        if let writing {
            if let note = Self.note(writing) {
                visibleCount += 1
                h += ReviewCommentCardView.measureWrappedHeight(note, font: Faces.ui(.meta), width: contentWidth)
            }
            if writing.at == .changed, !writing.code.isEmpty {
                visibleCount += 1
                let snipH = snippetView.height(width: contentWidth)
                snippetHeightConstraint?.constant = snipH
                h += snipH + 8
            }
            if let failed = writing.failed {
                visibleCount += 1
                h += ReviewCommentCardView.measureWrappedHeight(NoticeWords.notDone(failed), font: Faces.ui(.meta), width: contentWidth)
            }
        }
        h += CGFloat(max(0, visibleCount - 1)) * 6
        lastReportedHeight = ceil(h)
        return lastReportedHeight
    }

    /// What became of the comment while it was being written, and where its
    /// lines are.
    static func note(_ writing: ReviewWritingView) -> String? {
        var said: [String] = []
        switch writing.of {
        case .new, .draft: break
        case .sent(let round): said.append("Sent in round \(round): the agent has the words as they were.")
        case .sentMeanwhile(let round):
            said.append("Sent in round \(round) while you changed it: these words are saved as a comment of their own.")
        case .deleted: said.append("Deleted while you changed it: saving puts it back.")
        }
        switch writing.at {
        case .lines: break
        case .hidden: said.append("Its lines aren’t shown just now.")
        case .changed: said.append("Its lines have changed since.")
        }
        if writing.lost {
            said.append("The device no longer has the code this was begun on: refreshing finds its lines again.")
        }
        return said.isEmpty ? nil : said.joined(separator: " ")
    }
}

private final class CommentEditorTextView: PreviewlessTextView {
    var placeholder: String = "" { didSet { if oldValue != placeholder { needsDisplay = true } } }
    var onSave: (@MainActor () -> Void)?
    var onCancel: (@MainActor () -> Void)?
    var onFocusChanged: (@MainActor (Bool) -> Void)?

    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { onFocusChanged?(true) }
        return ok
    }

    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok { onFocusChanged?(false) }
        return ok
    }

    override func keyDown(with event: NSEvent) {
        // While an input method is composing, Return commits the candidate
        // and Escape cancels it; neither is meant for the comment.
        if hasMarkedText() { return super.keyDown(with: event) }
        switch event.keyCode {
        case 36, 76:
            if event.modifierFlags.contains(.shift) || event.modifierFlags.contains(.option) {
                insertNewlineIgnoringFieldEditor(nil)
            } else {
                onSave?()
            }
        case 53:
            onCancel?()
        default:
            super.keyDown(with: event)
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        if string.isEmpty, !placeholder.isEmpty {
            let attrs: [NSAttributedString.Key: Any] = [
                .font: Faces.ui(.body),
                .foregroundColor: Palette.nsTextTertiary,
            ]
            (placeholder as NSString).draw(
                at: NSPoint(x: textContainerInset.width, y: textContainerInset.height),
                withAttributes: attrs
            )
        }
    }
}

/// A file of a round that was sent: its head, then its changes with the
/// comments between them.
struct RoundFile: Identifiable {
    enum Part: Equatable {
        case comment(ReviewCommentRow)
        case code([ReviewRow])
    }

    let id: String
    /// None for rows before the first file.
    let head: ReviewFileHead?
    private(set) var parts: [Part] = []

    static func of(_ rows: [ReviewRow]) -> [RoundFile] {
        var files: [RoundFile] = []
        for row in rows {
            if case .file(let head) = row.of {
                files.append(RoundFile(id: row.key, head: head))
                continue
            }
            if files.isEmpty { files.append(RoundFile(id: "", head: nil)) }
            files[files.count - 1].add(row)
        }
        return files
    }

    private mutating func add(_ row: ReviewRow) {
        if case .comment(let comment) = row.of {
            parts.append(.comment(comment))
        } else if case .code(let rows)? = parts.last {
            parts[parts.count - 1] = .code(rows + [row])
        } else {
            parts.append(.code([row]))
        }
    }
}
