import AmuxAppCore
import AmuxDesign
import AmuxFeed
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// A notice above the oldest row, as the list draws it.
struct FeedNotice: Hashable, Sendable {
    let id: String
    let text: String
    let value: String
}

/// A prompt of this client's on its way, drawn at the feed's end as it
/// will stand once the agent has it, with what keeps it under it.
struct FeedLanding: Hashable, Sendable {
    let id: String
    let text: [ProsePart]
    let state: String?
}

/// One agent's chat.
///
/// The rows run full height under the navigation bar that names the agent
/// and where it runs. Exactly one thing stands at the bottom: the head
/// ask docked where the composer was, a card saying why the agent cannot take
/// a message, or the composer with the dock above it. Settings opens as a native sheet over the chat. The draft
/// outlives all of them.
public final class ChatScreenController: AmuxViewController, UIGestureRecognizerDelegate {
    /// How much of the chat a docked ask card always leaves showing above
    /// it, so a long one at a large text size still reads as part of the
    /// conversation rather than a page of its own.
    static let feedGlimpse: CGFloat = 48

    private let chat: ChatMirror
    private let id: ChatId
    /// Which of the pages a chat stands on this is.
    private let page: PhonePage
    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private let back: @MainActor () -> Void
    private let onPickPhotos: @MainActor () -> Void
    private let onPickFiles: @MainActor () -> Void
    private let onOpenReviewRound: @MainActor (SentReviewRef, String) -> Void

    // Local UI state
    private var reveal = OverviewReveal()
    private var tabSpeaks = false
    private var speakingTask: Task<Void, Never>?
    private var taken: CGFloat = 0
    private var heldWork: AmuxWords.LiveWork?
    private var lastLiveWork: AmuxWords.LiveWork?
    private var lastCardOpen: Bool?
    private var lastFeedInsets: UIEdgeInsets = .zero
    private var hasAppeared = false

    // Navigation bar items
    private let titleButton: ChatTitleButton
    private let changesButton: ChatChangesButton
    private var changesBarItem: UIBarButtonItem!
    private var moreBarItem: UIBarButtonItem!
    private var showingChangesItem = false
    private var lastOverflowKey: OverflowMenuKey?

    private struct OverflowMenuKey: Equatable {
        let hasCard: Bool
        let openTerm: AmuxAppCore.Offer?
        let menu: AgentMenu?
    }

    private struct HeldCloseKey: Equatable {
        let held: Bool
        let host: String
        let cancel: AmuxAppCore.Offer?
    }

    private struct InlineNoticeKey: Equatable {
        let text: String
        let dismiss: AmuxAppCore.Offer?
    }

    private struct StartBlockKey: Equatable {
        let host: String
        let tryAgain: AmuxAppCore.Offer
        let takeBack: AmuxAppCore.Offer
    }

    private var lastHeldCloseKey: HeldCloseKey?
    private var lastInlineNoticesKey: [InlineNoticeKey] = []
    private var lastStartBlockKey: StartBlockKey?
    private var lastAgentList: [OpenedAgent] = []
    private var cachedOpenedAgents: [[UInt8]: OpenedAgent] = [:]
    private var lastGroupList: [GroupView] = []
    private var cachedGroupStates: [String: GroupState] = [:]

    // Primary subviews
    private var groundView: GroundView!
    /// The rows, where they are this package's to draw.
    private var feedCoordinator: FeedCoordinator?
    /// The page, where the core's toolkit draws it.
    private var drawn: DrawnPage?
    /// What is written in on that page. The message's field leaves its box
    /// here for its place there.
    private lazy var pageFields = PageFields { [unowned self] field in
        if case .message = field.field { composerBoxView.field }
        else { PlainPageField(field, phone: phone, design: design) }
    }
    private let footFade: FootFadeView
    private let newActivityButton: AmuxButton
    private let toNewestButton: AmuxButton
    private let parentHeaderHolder = UIView()
    private var parentHeaderView: FamilyLineView?

    // Bottom standing dock
    private let standingContainer = UIView()
    private let standingStack = VStackView(spacing: 8)
    private let heldCloseHolder = UIView()
    private let noticesStack = VStackView(spacing: 8)
    private let askCardHolder = UIView()
    private var askCardView: AskCardUIView?
    private let composerSectionStack = VStackView(spacing: 8)
    private let signInFootHolder = UIView()
    private var signInFootCard: FootCardView?
    private let startBlockStack = VStackView(spacing: 10)
    private let dockView: ChatDockView
    private let slashRowsView: SlashRowsView
    private let nativeComposerView: NativeComposerView
    private let endedWrapper = UIView()
    private let endedLabel: AmuxLabel
    private let composerBoxView: ComposerBoxView

    // Overview drawer & card
    private let overviewDrawer: OverviewDrawerView
    private var overviewCardView: OverviewCardView?
    private var edgePan: UIScreenEdgePanGestureRecognizer!

    // Native presented sheet / alert tracking
    private weak var settingsController: SettingsCardController?
    private weak var discardAlert: UIAlertController?
    private weak var stopAlert: UIAlertController?
    private var lastDiscardShown = false

    private var agentView: AgentView { chat.parts.agent }
    private var agentCard: FleetCard? { agentView.card }
    private var agentName: String {
        if let card = agentCard, !card.name.isEmpty { return card.name }
        return agentView.name
    }
    private var host: String { chat.hostName ?? agentCard?.host ?? "" }
    private var reach: Reach { agentCard?.hostReach ?? .online(.local) }
    private var reachable: Bool { reach.online }
    private var detached: Bool { chat.composerStatic.mode == .waiting(.detached) }
    private var pickingSettings: Bool { chat.parts.card?.picking != nil }

    public init(
        chat: ChatMirror,
        id: ChatId,
        page: PhonePage? = nil,
        mirror: PhoneMirror,
        phone: PhoneDoing,
        back: @escaping @MainActor () -> Void,
        onPickPhotos: @escaping @MainActor () -> Void = {},
        onPickFiles: @escaping @MainActor () -> Void = {},
        onOpenReviewRound: @escaping @MainActor (SentReviewRef, String) -> Void = { _, _ in },
        design: Design = .app
    ) {
        self.chat = chat
        self.id = id
        self.page = page ?? .chat(id)
        self.mirror = mirror
        self.phone = phone
        self.back = back
        self.onPickPhotos = onPickPhotos
        self.onPickFiles = onPickFiles
        self.onOpenReviewRound = onOpenReviewRound

        self.titleButton = ChatTitleButton(design: design)
        self.changesButton = ChatChangesButton(design: design)

        let newActIcon = AmuxIconView(.arrowDown, size: 16, tint: design.ink.uiColor)
        let newActLbl = AmuxLabel(String(localized: "New activity"), role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
        let newActRow = HStackView(
            spacing: 6, alignment: .center,
            insets: UIEdgeInsets(top: 8, left: 14, bottom: 8, right: 14),
            arrangedSubviews: [newActIcon, newActLbl]
        )
        let newActGlass = FrostedView(finish: .glass, capsule: true, interactive: true, design: design)
        newActGlass.contentView.addPinnedSubview(newActRow)
        self.newActivityButton = AmuxButton(
            identifier: "chat.newActivity",
            label: String(localized: "New activity"),
            style: .control,
            design: design,
            content: newActGlass
        )

        let toNewIcon = AmuxIconView(.arrowDown, size: 18, tint: design.ink.uiColor)
        let toNewGlass = FrostedView(finish: .glass, capsule: true, interactive: true, design: design)
        toNewGlass.constrainSize(width: 44, height: 44)
        toNewGlass.contentView.addSubview(toNewIcon)
        toNewIcon.center(in: toNewGlass.contentView)
        self.toNewestButton = AmuxButton(
            identifier: "chat.toNewest",
            label: String(localized: "Go to newest"),
            style: .control,
            design: design,
            content: toNewGlass
        )

        self.footFade = FootFadeView(fade: 40, design: design)
        self.dockView = ChatDockView(phone: phone, design: design)
        self.slashRowsView = SlashRowsView(design: design)
        self.nativeComposerView = NativeComposerView(phone: phone, design: design)
        self.endedLabel = AmuxLabel("", role: .detail, ink: design.inkMuted, lines: 0, design: design)
        self.composerBoxView = ComposerBoxView(chat: chat, id: id, phone: phone, design: design)
        self.overviewDrawer = OverviewDrawerView(design: design)

        super.init(design: design)
    }

    deinit {
        speakingTask?.cancel()
    }

    // MARK: - Lifecycle

    public override func viewDidLoad() {
        super.viewDidLoad()

        navigationItem.largeTitleDisplayMode = .never
        navigationItem.titleView = titleButton
        titleButton.onTap = { [weak self] in
            guard let self else { return }
            if self.reveal.open { self.closeOverview() } else { self.openOverview() }
        }

        changesButton.onTap = { [weak self] in
            guard let self else { return }
            self.dismissKeyboard()
            if let open = self.chat.parts.card?.worksIn.review, open.ready != nil {
                self.phone.press(open)
            } else {
                self.phone.act(.review(self.id, .open(nil)))
            }
        }
        changesBarItem = UIBarButtonItem(customView: changesButton)

        moreBarItem = UIBarButtonItem(
            image: AmuxIcon.ellipsis.uiImage(size: 22),
            menu: buildOverflowMenu()
        )
        moreBarItem.accessibilityIdentifier = "chat.more"
        moreBarItem.accessibilityLabel = String(localized: "More")
        moreBarItem.tintColor = design.ink.uiColor
        navigationItem.rightBarButtonItems = [moreBarItem]
        // Before the push, or the title comes in empty and grows, its words
        // cut short, while the page slides.
        updateHeaderBar()

        // 1. Ground
        groundView = GroundView(design: design)
        view.addPinnedSubview(groundView)

        // 2. The page, or the rows of one built here
        drawn = phone.drawnPage(.page(page), self)
        if let drawn {
            view.addPinnedSubview(drawn.view)
            drawn.view.topEdgeEffect.style = .soft
            setContentScrollView(drawn.view, for: .top)
            pageFields.page = drawn
        } else {
            view.addPinnedSubview(makeFeed())
            view.addSubview(footFade)
        }

        // 3. Floating scroll-to-newest buttons (mounted directly on `view` so
        // each button's own bounds govern hit-testing without an intervening
        // zero-width wrapper).
        newActivityButton.accessibilityValue = "shown"
        newActivityButton.onTap = { [weak self] in
            guard let self else { return }
            self.phone.act(.feed(self.id, .toNewest))
        }
        newActivityButton.isHidden = true
        toNewestButton.accessibilityValue = "shown"
        toNewestButton.onTap = { [weak self] in
            guard let self else { return }
            self.phone.act(.feed(self.id, .toNewest))
        }
        toNewestButton.isHidden = true
        if drawn == nil {
            view.addSubview(newActivityButton)
            view.addSubview(toNewestButton)
        }

        // 4. Parent header strip under top bar
        parentHeaderHolder.translatesAutoresizingMaskIntoConstraints = false
        parentHeaderHolder.backgroundColor = .clear
        parentHeaderHolder.isHidden = true
        view.addSubview(parentHeaderHolder)
        NSLayoutConstraint.activate([
            parentHeaderHolder.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            parentHeaderHolder.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: Space.margin),
            parentHeaderHolder.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -Space.margin),
        ])

        // 5. Standing bottom container (keyboard-aware via keyboardLayoutGuide)
        standingContainer.translatesAutoresizingMaskIntoConstraints = false
        standingContainer.backgroundColor = .clear
        if drawn == nil {
            view.addSubview(standingContainer)
            NSLayoutConstraint.activate([
                standingContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 12),
                standingContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -12),
                standingContainer.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -10),
                newActivityButton.centerXAnchor.constraint(equalTo: view.centerXAnchor),
                newActivityButton.bottomAnchor.constraint(equalTo: standingContainer.topAnchor, constant: -10),
                toNewestButton.centerXAnchor.constraint(equalTo: view.centerXAnchor),
                toNewestButton.bottomAnchor.constraint(equalTo: standingContainer.topAnchor, constant: -10),
            ])
        }

        heldCloseHolder.translatesAutoresizingMaskIntoConstraints = false
        heldCloseHolder.isHidden = true
        noticesStack.isHidden = true

        askCardHolder.translatesAutoresizingMaskIntoConstraints = false
        askCardHolder.isHidden = true

        signInFootHolder.translatesAutoresizingMaskIntoConstraints = false
        signInFootHolder.isHidden = true

        startBlockStack.isHidden = true

        slashRowsView.onPick = { [weak self] offer in
            guard let self else { return }
            self.composerBoxView.field.handle.finish()
            self.phone.press(offer.pick)
        }

        nativeComposerView.isHidden = true

        endedWrapper.translatesAutoresizingMaskIntoConstraints = false
        endedWrapper.addPinnedSubview(
            endedLabel, insets: UIEdgeInsets(top: 14, left: 16, bottom: 14, right: 16))
        endedWrapper.isHidden = true
        endedLabel.isAccessibilityElement = true
        endedLabel.accessibilityIdentifier = "chat.ended"

        composerBoxView.onPickPhotos = { [weak self] in
            guard let self else { return }
            self.dismissKeyboard()
            self.onPickPhotos()
        }
        composerBoxView.onPickFiles = { [weak self] in
            guard let self else { return }
            self.dismissKeyboard()
            self.onPickFiles()
        }
        composerBoxView.onOpenSettings = { [weak self] in
            guard let self else { return }
            self.dismissKeyboard()
            if let settings = self.chat.parts.card?.runsOn.settings {
                self.phone.press(settings)
            }
        }
        composerBoxView.onOpenReview = { [weak self] in
            guard let self else { return }
            self.dismissKeyboard()
            if let review = self.chat.parts.card?.worksIn.review, review.ready != nil {
                self.phone.press(review)
            } else {
                self.phone.act(.review(self.id, .open(nil)))
            }
        }
        composerBoxView.onDiscardReview = { [weak self] in
            guard let self else { return }
            if let discard = self.chat.parts.review?.discard, discard.ready != nil {
                self.phone.press(discard)
            } else {
                self.phone.act(.review(self.id, .askDiscard))
            }
        }

        composerSectionStack.addArrangedSubview(signInFootHolder)
        composerSectionStack.addArrangedSubview(startBlockStack)
        composerSectionStack.addArrangedSubview(dockView)
        composerSectionStack.addArrangedSubview(slashRowsView)
        composerSectionStack.addArrangedSubview(nativeComposerView)
        composerSectionStack.addArrangedSubview(endedWrapper)
        composerSectionStack.addArrangedSubview(composerBoxView)

        standingStack.addArrangedSubview(heldCloseHolder)
        standingStack.addArrangedSubview(noticesStack)
        standingStack.addArrangedSubview(askCardHolder)
        standingStack.addArrangedSubview(composerSectionStack)
        standingContainer.addPinnedSubview(standingStack)

        // 6. Overview drawer overlay
        view.addPinnedSubview(overviewDrawer)
        overviewDrawer.onClose = { [weak self] in self?.closeOverview() }
        overviewDrawer.tabView.onTap = { [weak self] in self?.openOverview() }
        overviewDrawer.tabView.onPanChanged = { [weak self] delta in self?.dragOverview(by: delta) }
        overviewDrawer.tabView.onPanEnded = { [weak self] delta, vel in
            self?.settleOverview(after: delta, velocity: vel)
        }
        overviewDrawer.onDismissPanChanged = { [weak self] delta in self?.dragOverview(by: delta) }
        overviewDrawer.onDismissPanEnded = { [weak self] delta, vel in
            self?.settleOverview(after: delta, velocity: vel)
        }

        // Right-edge screen swipe to reveal overview
        edgePan = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(handleEdgePan(_:)))
        edgePan.edges = .right
        edgePan.delegate = self
        view.addGestureRecognizer(edgePan)

        setNeedsUpdateProperties()
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        syncNavigationPopGesture()
        syncSettingsSheet()
        syncDiscardDialog()
        syncStopDialog()
        hasAppeared = true
    }

    public override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        navigationController?.interactivePopGestureRecognizer?.isEnabled = true
        let composer = chat.composerStatic
        if composer.dictation == .starting || composer.dictation == .listening {
            phone.press(composer.dictate)
        }
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        if drawn == nil {
            let insets = computeFeedInsets()
            if insets != lastFeedInsets {
                lastFeedInsets = insets
                updateFeed()
            }
            placeFootFade()
            updateAskMaxHeight()
        }
        syncOverviewDrawer(animated: false)
    }

    public override func applyAppearance() {
        super.applyAppearance()
        moreBarItem?.tintColor = design.ink.uiColor
        setNeedsUpdateProperties()
    }

    // MARK: - Reactive UIKit State (`updateProperties`)

    public override func updateProperties() {
        super.updateProperties()

        view.setAmuxReport("chat", value: agentName)

        // Sync overview open state from core
        if let cardOpen = chat.parts.card?.open, cardOpen != lastCardOpen {
            lastCardOpen = cardOpen
            if reveal.dragged == nil, reveal.open != cardOpen {
                slideOverview(open: cardOpen, tellCore: false)
            }
        }

        if pickingSettings {
            dismissKeyboard()
        }

        updateHeaderBar()
        if drawn != nil {
            composerBoxView.field.update(chat: chat, placeholder: placeholder)
        } else {
            updateParentHeader()
            updateScrollButtons()
            updateStandingDock()
            updateFeed()
        }
        updateOverviewState()
        syncSettingsSheet()
        syncDiscardDialog()
        syncStopDialog()
    }

    // MARK: - Header & Navigation Bar

    private var located: String {
        if let card = agentCard, !card.placeAndDevice.isEmpty { return card.placeAndDevice }
        return PlaceNames.host(host)
    }

    private var placeLine: String {
        if detached, reachable { return String(localized: "\(host) · out of reach") }
        switch reach {
        case .online: return located
        case .offline(.revoked): return String(localized: "\(host) · unpaired this phone")
        case .offline(.signedOut): return String(localized: "\(host) · this phone is signed out")
        case .away: return String(localized: "\(host) · away on the free plan")
        case .offline(.plain): return String(localized: "\(host) · away")
        }
    }

    private func updateHeaderBar() {
        titleButton.update(
            agentName: agentName,
            placeLine: placeLine,
            dashed: detached || !reachable,
            headerValue: detached ? "detached" : (reachable ? "live" : "away"),
            overviewOpen: reveal.open
        )

        let changes = chat.parts.card?.worksIn.changes
        if let changes {
            changesButton.update(changes: changes)
        }
        let shouldShowChanges = changes != nil
        if shouldShowChanges != showingChangesItem {
            showingChangesItem = shouldShowChanges
            navigationItem.rightBarButtonItems = shouldShowChanges
                ? [moreBarItem, changesBarItem]
                : [moreBarItem]
            barChanged()
        }
        let overflowKey = OverflowMenuKey(
            hasCard: chat.parts.card != nil,
            openTerm: chat.parts.terminals?.open,
            menu: agentView.menu
        )
        if overflowKey != lastOverflowKey {
            lastOverflowKey = overflowKey
            moreBarItem.menu = buildOverflowMenu()
        }
    }

    private func buildOverflowMenu() -> UIMenu {
        var actions: [UIAction] = []
        if chat.parts.card != nil {
            actions.append(UIAction(
                title: String(localized: "Overview"),
                image: AmuxIcon.info.uiImage(size: 18)
            ) { [weak self] _ in
                self?.choose { self?.openOverview() }
            })
        }
        if let openTerm = chat.parts.terminals?.open, openTerm.shown {
            actions.append(UIAction(
                title: String(localized: "Terminal"),
                image: AmuxIcon.terminal.uiImage(size: 18),
                attributes: openTerm.ready == nil ? [.disabled] : []
            ) { [weak self] _ in
                self?.choose { self?.phone.press(openTerm) }
            })
        }
        if let menu = agentView.menu {
            if menu.rename.shown {
                let offer = menu.rename
                actions.append(UIAction(
                    title: String(localized: "Rename"),
                    image: AmuxIcon.pencil.uiImage(size: 18),
                    attributes: offer.ready == nil ? [.disabled] : []
                ) { [weak self] _ in
                    self?.choose { self?.phone.press(offer) }
                })
            }
            if menu.unpin.shown {
                let offer = menu.unpin
                actions.append(UIAction(
                    title: String(localized: "Unpin"),
                    image: AmuxIcon.pinOff.uiImage(size: 18),
                    attributes: offer.ready == nil ? [.disabled] : []
                ) { [weak self] _ in
                    self?.choose { self?.phone.press(offer) }
                })
            } else if menu.pin.shown {
                let offer = menu.pin
                actions.append(UIAction(
                    title: String(localized: "Pin"),
                    image: AmuxIcon.pin.uiImage(size: 18),
                    attributes: offer.ready == nil ? [.disabled] : []
                ) { [weak self] _ in
                    self?.choose { self?.phone.press(offer) }
                })
            }
            if menu.cancelSettle.shown {
                let offer = menu.cancelSettle
                actions.append(UIAction(
                    title: String(localized: "Cancel Settle"),
                    image: AmuxIcon.undo2.uiImage(size: 18),
                    attributes: offer.ready == nil ? [.disabled] : []
                ) { [weak self] _ in
                    self?.choose { self?.phone.press(offer) }
                })
            } else if menu.putBack.shown {
                let offer = menu.putBack
                actions.append(UIAction(
                    title: String(localized: "Un-settle"),
                    image: AmuxIcon.archiveRestore.uiImage(size: 18),
                    attributes: offer.ready == nil ? [.disabled] : []
                ) { [weak self] _ in
                    self?.choose { self?.phone.press(offer) }
                })
            } else if menu.settle.shown {
                let offer = menu.settle
                actions.append(UIAction(
                    title: String(localized: "Settle"),
                    image: AmuxIcon.settled.uiImage(size: 18),
                    attributes: offer.ready == nil ? [.disabled] : []
                ) { [weak self] _ in
                    self?.choose { self?.phone.press(offer) }
                })
            }
            if menu.delete.shown {
                let offer = menu.delete
                var attrs: UIMenuElement.Attributes = [.destructive]
                if offer.ready == nil { attrs.insert(.disabled) }
                actions.append(UIAction(
                    title: String(localized: "Delete Agent"),
                    image: AmuxIcon.trash.uiImage(size: 18),
                    attributes: attrs
                ) { [weak self] _ in
                    self?.choose { self?.phone.press(offer) }
                })
            }
        }
        return UIMenu(children: actions)
    }

    private func choose(_ action: () -> Void) {
        dismissKeyboard()
        action()
    }

    private func dismissKeyboard() {
        composerBoxView.resignFieldFocus()
        view.endEditing(true)
    }

    // MARK: - Parent Header & Scroll Buttons

    private func updateParentHeader() {
        if let parent = chat.parts.card?.parent {
            parentHeaderHolder.isHidden = false
            if let existing = parentHeaderView {
                existing.update(parent: parent.card) { [weak self] in self?.phone.press(parent.go) }
            } else {
                let v = FamilyLineView(parent: parent.card, design: design) { [weak self] in
                    self?.phone.press(parent.go)
                }
                parentHeaderView = v
                parentHeaderHolder.addPinnedSubview(v, insets: UIEdgeInsets(top: 0, left: 0, bottom: Space.s, right: 0))
            }
        } else {
            parentHeaderHolder.isHidden = true
            parentHeaderView?.removeFromSuperview()
            parentHeaderView = nil
        }
    }

    private func updateScrollButtons() {
        let feed = chat.feedStanding
        newActivityButton.isHidden = !feed.newActivity
        toNewestButton.isHidden = feed.newActivity || feed.following
    }

    // MARK: - Feed

    private func makeAttachmentAccess() -> AttachmentAccess {
        AttachmentAccess(
            bytes: { [weak self] blob in self?.phone.blob(blob.hash) },
            failed: { [weak self] blob in
                guard let self else { return false }
                return self.chat.parts.bytes.contains { entry in
                    guard entry.key == blob.hash, case .failed = entry.status else { return false }
                    return true
                }
            },
            open: { [weak self] blob in
                guard let self else { return }
                self.phone.act(.feed(self.id, .open(blob)))
            },
            openRound: { [weak self] sent, text in
                guard let self else { return }
                self.phone.act(.review(self.id, .openRound(sent: sent, text: text)))
                self.onOpenReviewRound(sent, text)
            }
        )
    }

    private func makeWebLinks() -> WebLinks {
        WebLinks(
            open: { [weak self] url in
                guard let self else { return }
                self.phone.act(.feed(self.id, .link(url.absoluteString)))
            },
            previewDevice: chat.parts.previews?.device,
            openAsPreview: { [weak self] url in
                guard let self else { return }
                self.phone.act(.previews(self.id, .asPreview(url: url.absoluteString)))
            }
        )
    }

    private func makeFeed() -> UIView {
        let feed = FeedCoordinator(
            chat: chat,
            phone: phone,
            environment: makeCellEnvironment(),
            attachments: makeAttachmentAccess()
        )
        feed.openAgent = { [weak self] agent in
            guard let self else { return }
            if let go = self.chat.parts.feed.goTo.first(where: { $0.agent == agent })?.go {
                self.phone.press(go)
            } else {
                self.phone.act(.card(self.id, .goTo(agent)))
            }
        }
        feed.view.openFile = { [weak self] link in
            guard let self else { return }
            self.phone.act(.files(.agent(self.id), .open(link: link, aside: false)))
        }
        feed.view.links = makeWebLinks()
        setContentScrollView(feed.view, for: [.top, .bottom])
        feedCoordinator = feed
        return feed.view
    }

    private func makeCellEnvironment() -> CellEnvironment {
        let env = AmuxEnvironment.current
        return CellEnvironment(
            design: design,
            photographed: env.photographed,
            reducesMotion: env.reducesMotion,
            reducesTransparency: env.reducesTransparency,
            contentSizeCategory: traitCollection.preferredContentSizeCategory,
            codeHighlighting: CodeHighlighting.shared,
            chatHost: host,
            photographedAt: env.photographedAt
        )
    }

    private func computeFeedInsets() -> UIEdgeInsets {
        let topHeader = parentHeaderHolder.isHidden ? 0 : parentHeaderHolder.bounds.height
        let top = view.safeAreaInsets.top + topHeader
        let standingTop = standingContainer.frame.minY
        let bottom: CGFloat = standingTop > 0
            ? max(view.safeAreaInsets.bottom, view.bounds.height - standingTop)
            : view.safeAreaInsets.bottom
        return UIEdgeInsets(top: top, left: 0, bottom: bottom, right: 0)
    }

    /// Solid by the reply box's lower corners.
    private func placeFootFade() {
        let size = view.bounds.size
        let top = max(standingContainer.frame.minY, standingContainer.frame.maxY - 56)
        footFade.frame = CGRect(x: 0, y: top, width: size.width, height: max(0, size.height - top))
    }

    private func updateFeed() {
        guard let feedCoordinator else { return }
        let feed = chat.parts.feed
        let activity = feed.activity.map(Activity.init)
        let live = feed.live
        let agents = feed.agents
        if agents.agents != lastAgentList {
            lastAgentList = agents.agents
            cachedOpenedAgents = agents.agents.isEmpty
                ? [:] : Dictionary(uniqueKeysWithValues: agents.agents.map { ($0.agent.agent, $0) })
        }
        if agents.groups != lastGroupList {
            lastGroupList = agents.groups
            cachedGroupStates = agents.groups.isEmpty
                ? [:] : Dictionary(uniqueKeysWithValues: agents.groups.map { ($0.first, $0.state) })
        }
        let attachmentRevision = chat.parts.bytes.count { $0.status == .ready }
        // Why it failed, unless its last turn closes with that already.
        let endedText: String? = switch feed.problem {
        case .exited(.failed(let detail?)), .exitedAway(.failed(let detail?), _, _): ChatWords.exited(.failed(detail))
        default: nil
        }
        let standing = (activity != nil && live == nil) || endedText != nil
        let landings = buildLandings()

        feedCoordinator.view.links = makeWebLinks()
        feedCoordinator.update(
            chat: chat,
            phone: phone,
            attachments: makeAttachmentAccess(),
            notices: buildNotices(landings: landings),
            landings: landings,
            standing: standing,
            environment: makeCellEnvironment(),
            revision: chat.revision,
            orderRevision: chat.orderRevision,
            attachmentRevision: attachmentRevision,
            toNewest: Int(feed.toNewest),
            openedAgents: cachedOpenedAgents,
            groupStates: cachedGroupStates,
            activity: activity,
            live: live,
            ended: endedText,
            subagents: agents.live,
            insets: computeFeedInsets()
        )
    }

    private func buildLandings() -> [FeedLanding] {
        let underway = chat.composerStatic.underway
        guard !underway.isEmpty else { return [] }
        return underway
            .filter { $0.prompt.lands == .feed && !$0.discard.shown }
            .enumerated()
            .map { index, item in
                FeedLanding(
                    id: "chat.landing.\(index)",
                    text: item.prompt.text,
                    state: ChatWords.underway(item.prompt.underway, host: host))
            }
    }

    private func buildNotices(landings: [FeedLanding]) -> [FeedNotice] {
        let feed = chat.feedStanding
        var notices: [FeedNotice] = []
        switch feed.older {
        case .loading:
            notices.append(FeedNotice(
                id: "chat.paging", text: String(localized: "Loading older messages…"), value: "fetching"))
        case .unreachable:
            notices.append(FeedNotice(
                id: "chat.paging", text: String(localized: "Can’t reach \(host) for older messages"),
                value: "unreachable"))
        case .failed:
            notices.append(FeedNotice(
                id: "chat.paging", text: String(localized: "Couldn’t load older messages"), value: "failed"))
        case .idle:
            break
        }
        if chat.isEmpty {
            if !reachable {
                notices.append(FeedNotice(id: "chat.away", text: awayNotice, value: awayCause))
            } else if feed.loading {
                notices.append(FeedNotice(
                    id: "chat.loading", text: String(localized: "Loading this chat from \(host)…"),
                    value: "shown"))
            } else if feed.nothingYet, chat.composerStatic.mode == .send, !feed.hasActivity, landings.isEmpty {
                notices.append(FeedNotice(
                    id: "chat.blank",
                    text: String(localized: "Nothing here yet. Write to the agent below to start."),
                    value: "shown"))
            }
        }
        return notices
    }

    private var awayNotice: String {
        switch reach {
        case .offline(.revoked):
            String(localized: "\(host) unpaired this phone. Pair again to see this chat.")
        case .offline(.signedOut):
            String(localized: "This phone is signed out, so \(host) is out of reach. This chat fills in when you sign in again.")
        case .away:
            String(localized: "\(host) is away because reaching it from another network needs Pro. This chat fills in once it can be reached.")
        case .online, .offline(.plain):
            String(localized: "\(host) is away. This chat fills in when it is back.")
        }
    }

    private var awayCause: String {
        switch reach {
        case .offline(.revoked): "revoked"
        case .offline(.signedOut): "signedOut"
        case .online, .away, .offline(.plain): "plain"
        }
    }

    // MARK: - Standing Bottom Dock

    private var isNative: Bool {
        if case .native = chat.composerStatic.mode { true } else { false }
    }

    private var placeholder: String {
        let composer = chat.composerStatic
        let working = if case .send = composer.button { false } else { true }
        let limit = composer.limit.map { ChatWords.limitReached($0, now: Date()) }
        return ChatWords.placeholder(
            composer.mode, wait: composer.wait, host: host, working: working, limit: limit, device: .phone)
    }

    private func updateStandingDock() {
        let composer = chat.composerStatic

        // Held close banner
        let heldKey = HeldCloseKey(
            held: agentCard?.closeHeld == true,
            host: host,
            cancel: chat.parts.agent.menu?.cancelSettle
        )
        if heldKey != lastHeldCloseKey {
            lastHeldCloseKey = heldKey
            for subview in heldCloseHolder.subviews { subview.removeFromSuperview() }
            if heldKey.held {
                heldCloseHolder.isHidden = false
                heldCloseHolder.addPinnedSubview(makeHeldCloseView())
            } else {
                heldCloseHolder.isHidden = true
            }
        }

        // Inline error notices
        var inlineNotices: [InlineNoticeKey] = []
        if let notice = composer.notice {
            inlineNotices.append(InlineNoticeKey(
                text: ChatWords.notice(notice, agent: agentCard?.providerName),
                dismiss: composer.putAwayNotice))
        }
        if let opening = chat.feedStanding.opening, let failed = opening.failed {
            inlineNotices.append(InlineNoticeKey(
                text: String(localized: "It couldn’t be opened: \(failed)"),
                dismiss: opening.putAway))
        }
        if let notRead = chat.feedStanding.notRead {
            inlineNotices.append(InlineNoticeKey(text: Self.notReadWords(notRead), dismiss: nil))
        }
        if let notDone = chat.parts.card?.notDone, !isNative {
            inlineNotices.append(InlineNoticeKey(
                text: ChatWords.notDone(notDone),
                dismiss: notDone.putAway))
        }
        if inlineNotices != lastInlineNoticesKey {
            lastInlineNoticesKey = inlineNotices
            for subview in noticesStack.arrangedSubviews {
                noticesStack.removeArrangedSubview(subview)
                subview.removeFromSuperview()
            }
            for item in inlineNotices {
                noticesStack.addArrangedSubview(makeNoticeLine(item.text, dismiss: item.dismiss))
            }
            noticesStack.isHidden = inlineNotices.isEmpty
        }

        // Ask card vs composer
        let asks = chat.parts.asks
        let activeAsk = asks != nil && asks?.card.state != .dismissed
        let dismissedAsk = asks != nil && asks?.card.state == .dismissed

        if let asks, activeAsk || dismissedAsk {
            askCardHolder.isHidden = false
            let maxH = activeAsk ? computeAskMaxHeight() : nil
            if let existing = askCardView {
                existing.update(chat: id, asks: asks, stop: composer.stop, maxHeight: maxH)
            } else {
                let card = AskCardUIView(
                    chat: id, asks: asks, stop: composer.stop, phone: phone, maxHeight: maxH, design: design)
                askCardView = card
                askCardHolder.addPinnedSubview(card)
            }
        } else {
            askCardHolder.isHidden = true
            askCardView?.removeFromSuperview()
            askCardView = nil
        }

        let showComposerSection = !activeAsk
        if !showComposerSection, !composerSectionStack.isHidden {
            // A hidden field keeps the keyboard, and what is typed would go
            // into a draft nobody can see under the ask.
            composerBoxView.resignFieldFocus()
        }
        composerSectionStack.isHidden = !showComposerSection
        if showComposerSection {
            updateComposerSection(composer: composer)
        }
    }

    private func updateComposerSection(composer: AmuxAppCore.ComposerView) {
        // Sign-in foot card
        if let signIn = composer.signIn, !isNative, composer.mode != .ended {
            signInFootHolder.isHidden = false
            let title = ChatWords.needsSignIn(signIn.providerName)
            let detail = ChatWords.signInDetail(signIn, host: host)
            if let existing = signInFootCard {
                existing.update(kind: "sign-in", title: title, detail: detail)
            } else {
                let card = FootCardView(kind: "sign-in", title: title, detail: detail, design: design)
                signInFootCard = card
                signInFootHolder.addPinnedSubview(card)
            }
        } else {
            signInFootHolder.isHidden = true
            signInFootCard?.removeFromSuperview()
            signInFootCard = nil
        }

        // Start unknown block
        let startKey = chat.parts.start.map {
            StartBlockKey(host: host, tryAgain: $0.tryAgain, takeBack: $0.takeBack)
        }
        if startKey != lastStartBlockKey {
            lastStartBlockKey = startKey
            for subview in startBlockStack.arrangedSubviews {
                startBlockStack.removeArrangedSubview(subview)
                subview.removeFromSuperview()
            }
            if let start = chat.parts.start {
                startBlockStack.isHidden = false
                startBlockStack.addArrangedSubview(FootCardView(
                    kind: "start-unknown",
                    title: ChatWords.startUnknown,
                    detail: ChatWords.startUnknownDetail(host: host),
                    design: design))
                if start.tryAgain.shown || start.takeBack.shown {
                    var buttons: [UIView] = []
                    if start.tryAgain.shown {
                        let offer = start.tryAgain
                        let btn = ActionButton(
                            String(localized: "Try again"), kind: .primary, fill: true,
                            identifier: "chat.start.retry", design: design
                        ) { [weak self] in self?.phone.press(offer) }
                        btn.setEnabled(offer.ready != nil)
                        buttons.append(btn)
                    }
                    if start.takeBack.shown {
                        let offer = start.takeBack
                        let btn = ActionButton(
                            String(localized: "Cancel"), kind: .outline, fill: true,
                            identifier: "chat.start.cancel", design: design
                        ) { [weak self] in self?.phone.press(offer) }
                        btn.setEnabled(offer.ready != nil)
                        buttons.append(btn)
                    }
                    startBlockStack.addArrangedSubview(ButtonPairView(buttons))
                }
            } else {
                startBlockStack.isHidden = true
            }
        }

        // Dock & slash rows
        dockView.update(composer: composer, host: host)
        slashRowsView.update(commands: composer.commands)

        // Native vs ended vs regular composer
        if isNative {
            nativeComposerView.isHidden = false
            nativeComposerView.update(chat: chat)
            endedWrapper.isHidden = true
            composerBoxView.isHidden = true
        } else if composer.mode == .ended {
            nativeComposerView.isHidden = true
            endedWrapper.isHidden = false
            let endedText = ChatWords.endedForGood(provider: agentCard?.providerName ?? "")
            endedLabel.text = endedText
            endedLabel.accessibilityLabel = endedText
            composerBoxView.isHidden = true
        } else {
            nativeComposerView.isHidden = true
            endedWrapper.isHidden = true
            composerBoxView.isHidden = false
            composerBoxView.update(chat: chat, placeholder: placeholder)
        }
    }

    private func computeAskMaxHeight() -> CGFloat? {
        guard view.bounds.height > 0 else { return nil }
        let topHeader = parentHeaderHolder.isHidden ? 0 : parentHeaderHolder.bounds.height
        let topEdge = view.safeAreaInsets.top + topHeader
        let bottomEdge = standingContainer.frame.maxY > 0
            ? standingContainer.frame.maxY
            : (view.bounds.height - view.safeAreaInsets.bottom - 10)
        return max(0, bottomEdge - topEdge - Self.feedGlimpse)
    }

    private func updateAskMaxHeight() {
        guard let askCardView, let asks = chat.parts.asks, asks.card.state != .dismissed else { return }
        askCardView.update(chat: id, asks: asks, stop: chat.composerStatic.stop, maxHeight: computeAskMaxHeight())
    }

    private func makeHeldCloseView() -> UIView {
        let text = String(localized: "Settle held · sends when \(host) is back")
        let frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        let icon = AmuxIconView(.clock, size: 18, tint: design.inkMuted.uiColor)
        let label = AmuxLabel(text, role: .detail, ink: design.ink, lines: 0, design: design)
        label.setContentHuggingPriority(.defaultLow, for: .horizontal)
        var items: [UIView] = [icon, label]
        if let cancel = chat.parts.agent.menu?.cancelSettle, cancel.shown {
            let btn = ActionButton(
                String(localized: "Cancel"), kind: .outline, fill: false,
                identifier: "chat.settleHeld.cancel", design: design
            ) { [weak self] in self?.phone.press(cancel) }
            btn.setEnabled(cancel.ready != nil)
            items.append(btn)
        }
        let row = HStackView(
            spacing: 10, alignment: .center,
            insets: UIEdgeInsets(top: 8, left: 14, bottom: 8, right: 14),
            arrangedSubviews: items
        )
        frosted.contentView.addPinnedSubview(row)
        frosted.setAmuxReport("chat.settleHeld", label: text)
        return frosted
    }

    private func makeNoticeLine(_ text: String, dismiss: AmuxAppCore.Offer?) -> UIView {
        let label = AmuxLabel(text, role: .detail, ink: design.removed, lines: 0, design: design)
        label.isAccessibilityElement = true
        label.accessibilityIdentifier = "chat.notice"
        label.accessibilityLabel = text
        label.setContentHuggingPriority(.defaultLow, for: .horizontal)
        var items: [UIView] = [label]
        if let dismiss, dismiss.ready != nil {
            let xIcon = AmuxIconView(.x, size: 12, tint: design.inkMuted.uiColor)
            let btn = AmuxButton(
                identifier: "chat.notice.dismiss",
                label: String(localized: "Dismiss"),
                style: .control,
                design: design,
                content: xIcon
            )
            btn.constrainSize(width: 24, height: 24)
            btn.onTap = { [weak self] in self?.phone.press(dismiss) }
            items.append(btn)
        }
        return HStackView(
            spacing: 8, alignment: .firstBaseline,
            insets: UIEdgeInsets(top: 0, left: 6, bottom: 0, right: 6),
            arrangedSubviews: items
        )
    }

    private static func notReadWords(_ notRead: NotRead) -> String {
        switch notRead {
        case .unreachable(let host):
            String(localized: "Only \(PlaceNames.host(host)) has that message, and it can’t be reached.")
        case .failed:
            String(localized: "That message couldn’t be read.")
        }
    }

    // MARK: - Overview Drawer, Tab & Lean-in Lesson

    private static func liveWork(_ live: AmuxAppCore.LiveWork?) -> AmuxWords.LiveWork? {
        guard let live else { return nil }
        return switch live {
        case .waiting(let name, let count): .waiting(name: name, count: Int(count))
        case .tasks(let done, let total): .tasks(done: Int(done), total: Int(total))
        case .subagents(let count): .subagents(Int(count))
        case .background(let count): .background(Int(count))
        }
    }

    private var cardWidth: CGFloat {
        let wideText = traitCollection.preferredContentSizeCategory >= .extraExtraLarge
        let screenW = view.bounds.width > 0 ? view.bounds.width : 390
        return min(wideText ? 380 : 346, screenW - 2 * OverviewDrawerView.inset)
    }

    private var travel: CGFloat { cardWidth + OverviewDrawerView.inset }

    private var isOverviewVisible: Bool {
        reveal.open || reveal.dragged != nil || reveal.leaning > 0
    }

    private func ensureOverviewCard() {
        guard let card = chat.parts.card else { return }
        let room = view.bounds.height > 0 ? view.bounds.height - view.safeAreaInsets.top - view.safeAreaInsets.bottom - 18 : nil
        if let existing = overviewCardView {
            existing.update(chat: chat, card: card, room: room)
            existing.setActive(true)
        } else {
            let made = OverviewCardView(
                chat: chat, card: card, phone: phone, room: room,
                close: { [weak self] in self?.closeOverview() },
                design: design
            )
            overviewCardView = made
            overviewDrawer.setCard(made)
        }
    }

    private func updateOverviewState() {
        guard let card = chat.parts.card else {
            overviewDrawer.isHidden = true
            overviewDrawer.setCard(nil)
            overviewCardView = nil
            return
        }
        overviewDrawer.isHidden = false
        if isOverviewVisible {
            ensureOverviewCard()
        } else {
            overviewCardView?.setActive(false)
        }

        let live = Self.liveWork(card.live)
        if live != lastLiveWork {
            let before = lastLiveWork
            lastLiveWork = live
            announceLiveWork(live, after: before)
        }
        syncOverviewDrawer(animated: false)
    }

    private func syncOverviewDrawer(animated: Bool, duration: TimeInterval = 0.3, damping: CGFloat = 0.92) {
        guard let card = chat.parts.card else { return }
        let live = Self.liveWork(card.live) ?? heldWork
        let shown = reveal.shown(of: travel)
        let standingH = standingContainer.bounds.height > 0 ? standingContainer.bounds.height + 10 : 70
        let tabVisible = !pickingSettings && (!reveal.open || reveal.dragged != nil)
        overviewDrawer.update(
            shown: shown,
            whole: travel,
            open: reveal.open,
            cardWidth: cardWidth,
            tabHeight: standingH + 8,
            live: live,
            tabVisible: tabVisible,
            tabSlim: !tabSpeaks || reveal.dragged != nil,
            animated: animated,
            duration: duration,
            damping: damping
        )
        syncNavigationPopGesture()
    }

    private func syncNavigationPopGesture() {
        navigationController?.interactivePopGestureRecognizer?.isEnabled = !reveal.open
    }

    private func announceLiveWork(_ live: AmuxWords.LiveWork?, after before: AmuxWords.LiveWork?) {
        guard let live else { return }
        guard before == nil || (live.needsYou && before?.needsYou == false) else { return }
        speakingTask?.cancel()
        speakingTask = Task { @MainActor [weak self] in
            guard let self else { return }
            self.tabSpeaks = true
            self.syncOverviewDrawer(animated: true)
            let env = AmuxEnvironment.current
            if !env.photographed, !env.reducesMotion, !UIAccessibility.isVoiceOverRunning,
               !self.reveal.open, self.reveal.dragged == nil,
               !self.pickingSettings,
               OverviewLesson(defaults: .standard).begins(in: self.id.agent)
            {
                try? await Task.sleep(for: .milliseconds(600))
                await self.leanIn()
            }
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled, !AmuxEnvironment.current.photographed else { return }
            self.tabSpeaks = false
            self.syncOverviewDrawer(animated: true)
        }
    }

    private func leanIn() async {
        for (far, hold) in [(CGFloat(92), 620), (CGFloat(40), 320)] {
            guard !Task.isCancelled, !reveal.open, reveal.dragged == nil else { return }
            reveal.leaning = far
            ensureOverviewCard()
            syncOverviewDrawer(animated: true, duration: 0.42, damping: 1.0)
            try? await Task.sleep(for: .milliseconds(hold))
            guard !Task.isCancelled, !reveal.open, reveal.dragged == nil else { return }
            reveal.leaning = 0
            overviewCardView?.setActive(false)
            syncOverviewDrawer(animated: true, duration: 0.5, damping: 0.78)
            try? await Task.sleep(for: .milliseconds(700))
        }
    }

    private func openOverview() {
        dismissKeyboard()
        hushTab()
        slideOverview(open: true, tellCore: true)
    }

    private func closeOverview() {
        slideOverview(open: false, tellCore: true)
    }

    private func slideOverview(open: Bool, tellCore: Bool) {
        if open { OverviewLesson(defaults: .standard).learned() }
        reveal = OverviewReveal(open: open)
        if open {
            ensureOverviewCard()
        } else {
            overviewCardView?.setActive(false)
        }
        updateHeaderBar()
        syncOverviewDrawer(animated: true, duration: 0.3, damping: 0.92)
        if tellCore, chat.parts.card?.open != open {
            phone.act(.card(id, open ? .open : .close))
        }
    }

    private func hushTab() {
        speakingTask?.cancel()
        tabSpeaks = false
    }

    private func dragOverview(by moved: CGFloat) {
        if reveal.dragged == nil {
            dismissKeyboard()
            hushTab()
            taken = overviewDrawer.liveShown
            heldWork = Self.liveWork(chat.parts.card?.live)
            ensureOverviewCard()
        }
        reveal.dragged = taken + moved
        reveal.leaning = 0
        syncOverviewDrawer(animated: false)
    }

    private func settleOverview(after moved: CGFloat, velocity: CGFloat) {
        heldWork = nil
        slideOverview(
            open: OverviewReveal.settles(
                open: taken + moved, of: travel, wasOpen: reveal.open, velocity: velocity),
            tellCore: true)
    }

    @objc private func handleEdgePan(_ recognizer: UIScreenEdgePanGestureRecognizer) {
        let moved = -recognizer.translation(in: view).x
        let velocity = -recognizer.velocity(in: view).x
        switch recognizer.state {
        case .began, .changed:
            dragOverview(by: moved)
        case .ended, .cancelled:
            settleOverview(after: moved, velocity: velocity)
        default:
            break
        }
    }

    public func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        if gestureRecognizer === edgePan {
            return !reveal.open && chat.parts.card != nil
        }
        return true
    }

    // MARK: - Native Sheets & Dialogs

    private func syncSettingsSheet() {
        if pickingSettings {
            guard settingsController == nil, presentedViewController == nil, view.window != nil else { return }
            let sheet = SettingsCardController(chat: chat, id: id, phone: phone, design: design)
            settingsController = sheet
            present(sheet, animated: hasAppeared && !AmuxEnvironment.current.motionDisabled)
        } else if let sheet = settingsController, !sheet.isBeingDismissed {
            settingsController = nil
            sheet.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
        }
    }

    private func syncDiscardDialog() {
        let review = chat.parts.review
        let discardQuestion: (comments: UInt32, confirm: AmuxAppCore.Offer, cancel: AmuxAppCore.Offer)? =
            if review?.page == nil, case .discard(let comments, let confirm, let cancel)? = review?.question {
                (comments, confirm, cancel)
            } else {
                nil
            }
        let shouldShow = discardQuestion != nil
        if shouldShow, !lastDiscardShown, let question = discardQuestion,
           presentedViewController == nil, view.window != nil
        {
            lastDiscardShown = true
            let alert = UIAlertController(
                title: ChatWords.discardDrafts(question.comments),
                message: ChatWords.discardDraftsDetail,
                preferredStyle: .actionSheet
            )
            let confirmAction = UIAlertAction(
                title: String(localized: "Discard Drafts"),
                style: .destructive
            ) { [weak self] _ in
                self?.lastDiscardShown = false
                self?.phone.press(question.confirm)
            }
            confirmAction.accessibilityIdentifier = "chat.review.discard.confirm"
            alert.addAction(confirmAction)
            alert.addAction(UIAlertAction(
                title: String(localized: "Cancel"),
                style: .cancel
            ) { [weak self] _ in
                self?.lastDiscardShown = false
                self?.phone.press(question.cancel)
            })
            discardAlert = alert
            present(alert, animated: !AmuxEnvironment.current.motionDisabled)
        } else if !shouldShow {
            lastDiscardShown = false
            if let alert = discardAlert, !alert.isBeingDismissed {
                discardAlert = nil
                alert.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
            }
        }
    }

    /// Whether to stop the subagent this chat is of. A job of the agent's is
    /// asked about on the card, under its row.
    private func syncStopDialog() {
        guard let question = chat.parts.card?.stopping, question.job == nil else {
            stopAlert?.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
            stopAlert = nil
            return
        }
        guard stopAlert == nil, presentedViewController == nil, view.window != nil else { return }
        let alert = UIAlertController(
            title: String(localized: "Stop \(chat.parts.agent.name)?"),
            message: ChatWords.stopSubagentLeaves,
            preferredStyle: .actionSheet
        )
        let stop = UIAlertAction(title: String(localized: "Stop"), style: .destructive) { [weak self] _ in
            self?.stopAlert = nil
            self?.phone.press(question.stop)
        }
        stop.accessibilityIdentifier = "chat.native.stop.confirm"
        alert.addAction(stop)
        alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel) { [weak self] _ in
            self?.stopAlert = nil
            self?.phone.press(question.keep)
        })
        stopAlert = alert
        present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }
}

// MARK: - Navigation Bar Title & Changes Controls

private final class ChatTitleButton: AmuxView {
    var onTap: (@MainActor () -> Void)?

    private let button: AmuxButton
    private let nameLabel: AmuxLabel
    private let dashedIcon: AmuxIconView
    private let placeLabel: AmuxLabel

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.nameLabel = AmuxLabel("", role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
        self.dashedIcon = AmuxIconView(.circleDashed, size: 12, fixed: true, tint: design.inkFaint.uiColor)
        self.placeLabel = AmuxLabel("", role: .caption, ink: design.inkMuted, lines: 1, design: design)
        self.button = AmuxButton(identifier: "chat.title", label: "", style: .control, design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        maximumContentSizeCategory = .extraLarge

        nameLabel.lineBreakMode = .byTruncatingTail
        placeLabel.lineBreakMode = .byTruncatingTail
        dashedIcon.isHidden = true

        let chev = AmuxIconView(.chevronRight, size: 13, fixed: true, tint: design.inkFaint.uiColor)
        let topRow = HStackView(spacing: 3, alignment: .center, arrangedSubviews: [nameLabel, chev])
        let bottomRow = HStackView(spacing: Space.xs, alignment: .center, arrangedSubviews: [dashedIcon, placeLabel])
        let stack = VStackView(spacing: 0, alignment: .leading, arrangedSubviews: [topRow, bottomRow])
        stack.maximumContentSizeCategory = .extraLarge

        button.setContent(stack, insets: UIEdgeInsets(top: 0, left: Space.s, bottom: 0, right: Space.s))
        button.onTap = { [weak self] in self?.onTap?() }
        addPinnedSubview(button)
        widthAnchor.constraint(lessThanOrEqualToConstant: 220).isActive = true
    }

    func update(
        agentName: String,
        placeLine: String,
        dashed: Bool,
        headerValue: String,
        overviewOpen: Bool
    ) {
        nameLabel.text = agentName
        dashedIcon.isHidden = !dashed
        placeLabel.text = placeLine
        button.accessibilityLabel = "\(agentName), \(placeLine)"
        button.accessibilityValue = agentName
        button.accessibilityHint = overviewOpen
            ? String(localized: "Back to the chat")
            : String(localized: "Opens the overview")
        button.setAmuxReport("chat.title", label: agentName, value: agentName)
        placeLabel.setAmuxReport("chat.header", label: placeLine, value: headerValue)
    }
}

private final class ChatChangesButton: AmuxView {
    var onTap: (@MainActor () -> Void)?

    private let button: AmuxButton
    private let addedLabel: AmuxLabel
    private let removedLabel: AmuxLabel

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.addedLabel = AmuxLabel("", role: .caption, ink: design.added, monospacedDigits: true, lines: 1, design: design)
        self.removedLabel = AmuxLabel("", role: .caption, ink: design.removed, monospacedDigits: true, lines: 1, design: design)
        self.button = AmuxButton(identifier: "chat.changes", label: "", style: .control, design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        maximumContentSizeCategory = .extraLarge

        addedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        removedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        let row = HStackView(
            spacing: Space.xs,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: Space.s, bottom: 0, right: Space.xs),
            arrangedSubviews: [addedLabel, removedLabel]
        )
        button.setContent(row)
        button.accessibilityHint = String(localized: "Opens the review")
        button.onTap = { [weak self] in self?.onTap?() }
        addPinnedSubview(button)
        heightAnchor.constraint(equalToConstant: 36).isActive = true
    }

    func update(changes: ChangeTotals) {
        let added = "+\(changes.added)"
        let removed = "\u{2212}\(changes.removed)"
        addedLabel.text = added
        removedLabel.text = removed
        button.accessibilityLabel = ChatWords.changes(
            files: Int(changes.files), added: changes.added, removed: changes.removed)
        button.setAmuxReport("chat.changes", label: "\(added) \(removed)")
    }
}

/// Who started this agent, one tap from its own chat, with a mark when it
/// needs the person.
private final class FamilyLineView: AmuxView {
    private var openAction: @MainActor () -> Void
    private let button: AmuxButton
    private let dotView: NeedsYouDotView
    private let arrowIcon: AmuxIconView
    private let label: AmuxLabel

    init(parent: FleetCard, design: Design = .app, open: @escaping @MainActor () -> Void) {
        self.openAction = open
        self.dotView = NeedsYouDotView(design: design)
        self.arrowIcon = AmuxIconView(.arrowUpLeft, size: 13, tint: design.inkFaint.uiColor)
        self.label = AmuxLabel("", role: .caption, ink: design.ink, lines: 1, design: design)
        let glass = FrostedView(finish: .glass, capsule: true, interactive: true, design: design)
        let inner = HStackView(
            spacing: 5,
            alignment: .center,
            insets: UIEdgeInsets(top: 6, left: 10, bottom: 6, right: 10),
            arrangedSubviews: [dotView, arrowIcon, label]
        )
        glass.contentView.addPinnedSubview(inner)
        self.button = AmuxButton(
            identifier: "chat.family.\(parent.name)",
            label: String(localized: "From \(parent.name)"),
            style: .control,
            design: design,
            content: glass
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        button.onTap = { [weak self] in self?.openAction() }
        let row = HStackView(spacing: 0, alignment: .center, arrangedSubviews: [button, UIView()])
        addPinnedSubview(row)
        setAmuxReport("chat.family", value: "parent")
        update(parent: parent, open: open)
    }

    func update(parent: FleetCard, open: @escaping @MainActor () -> Void) {
        openAction = open
        let needsYou = parent.familyAttention == .needsYou || parent.attention == .needsYou
        dotView.isHidden = !needsYou
        arrowIcon.isHidden = needsYou
        let text = String(localized: "From \(parent.name)")
        label.text = text
        button.accessibilityIdentifier = "chat.family.\(parent.name)"
        button.accessibilityLabel = text
        button.accessibilityValue = parent.attention == .needsYou ? "needs-you" : nil
    }
}

extension ChatScreenController: DrawnPageHost {
    public func writes(in fields: [DrawnPageField]) { pageFields.show(fields) }

    public func pick(photos: Bool) {
        dismissKeyboard()
        if photos { onPickPhotos() } else { onPickFiles() }
    }

    public func clear(_ field: FieldId) { pageFields.clear(field) }
    public func endSearch() {}

    public func beginReport() { phone.beginReport() }

    public func finishWriting() { pageFields.finish() }

    public func leaveField() { dismissKeyboard() }
}
