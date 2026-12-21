import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// Which agents the screen lists: the fleet, with the closed ones behind
/// one row at its foot, or those closed ones on a page of their own.
public enum HomeScope: Equatable, Sendable {
    case fleet
    case closed
}

/// The screen the app opens onto.
///
/// A row's only job is to be worth opening or worth skipping. Nothing here
/// decides anything about an agent: a decision belongs to the conversation
/// that owns it, not to a button on a list.
///
/// The title, its subtitle and the buttons beside it are the system
/// navigation bar's: a large title that shrinks as the list scrolls, with
/// glass buttons, the way a chat app's list reads.
public final class AgentsHomeController: AmuxViewController {
    private let mirror: PhoneMirror
    private let scope: HomeScope
    private let phone: PhoneDoing

    // MARK: - Views

    private let groundView: GroundView
    private var collectionView: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<ListSection, HomeListItem>!

    private let emptyScrollView = UIScrollView()
    private let emptyContentStack = VStackView(spacing: 0, alignment: .fill)

    // Navigation bar items
    private let largeSubtitleView: LargeSubtitleView
    private var accountButton: AmuxMenuButton?
    private var accountBarItem: UIBarButtonItem?
    private var accountDiscView: InitialsDiscView?
    private var accountIconView: AmuxIconView?
    private let discCache = AccountDiscCache()

    // Search
    private lazy var searchController: UISearchController = {
        let sc = UISearchController(searchResultsController: nil)
        sc.obscuresBackgroundDuringPresentation = false
        sc.automaticallyShowsScopeBar = true
        sc.searchResultsUpdater = self
        sc.delegate = self
        sc.searchBar.delegate = self
        sc.searchBar.placeholder = String(localized: "Search")
        return sc
    }()

    // MARK: - State

    private var dismissed: Set<String> = []
    private var searchRev: UInt64?
    private var syncingSearch = false
    private var currentScopes: [FleetScope] = []
    private var lastScopeTitles: [String] = []
    private var lastSubtitle: String?
    private var lastMenuKey: AccountMenuKey?
    private var lastEmptySignature: EmptySignature?
    private var hasAppliedInitialSnapshot = false

    // Latest snapshot payload read by cell providers & delegates
    private var latestList: AgentListView?
    private var latestOffers: PhoneOffers = PhoneOffers(newAgent: .hidden, settings: .hidden, accounts: .hidden)
    private var latestNotMade: NotMade?
    private var latestWaiting: String?
    private var latestCallouts: [CalloutItem] = []
    private var latestCalloutKey: [CalloutSignature] = []
    private var latestWorkingCount: Int = 0
    private var latestWorkingFold: AmuxAppCore.Offer = .hidden
    private var latestClosedCount: Int = 0
    private var latestNow: Date = Date()
    private var latestAgentRows: [AgentKey: RenderedAgent] = [:]

    // Previous payload for minimal reconfigurations
    private var previousAgentRows: [AgentKey: RenderedAgent] = [:]
    private var previousCalloutKey: [CalloutSignature] = []
    private var previousNotMade: NotMadeBannerState?
    private var previousDraft: DraftState?
    private var previousNoMatchesClearShown: Bool?
    private var previousClosedCount: Int?
    private var previousWorkingState: WorkingHeadingState?

    // Minute refresh timer for relative timestamps
    private var minuteTick: Int = 0
    nonisolated(unsafe) private var minuteTimer: Timer?
    nonisolated(unsafe) private var pictureLoadTask: Task<Void, Never>?

    private static let installURL = URL(string: "https://amux.sh/get")!

    // MARK: - Init

    public init(
        mirror: PhoneMirror,
        scope: HomeScope = .fleet,
        phone: PhoneDoing,
        design: Design = .app
    ) {
        self.mirror = mirror
        self.scope = scope
        self.phone = phone
        self.groundView = GroundView(design: design)
        self.largeSubtitleView = LargeSubtitleView(identifier: "home.subtitle", design: design)
        super.init(design: design)
    }

    deinit {
        minuteTimer?.invalidate()
        pictureLoadTask?.cancel()
    }

    // MARK: - Lifecycle

    public override func viewDidLoad() {
        super.viewDidLoad()
        definesPresentationContext = true

        view.isAccessibilityElement = false
        view.accessibilityIdentifier = scope == .fleet ? "home" : "settled"

        view.addPinnedSubview(groundView)

        configureNavigationChrome()
        configureCollectionView()
        configureEmptyScrollView()
        setContentScrollView(collectionView, for: [.top, .bottom])

        setNeedsUpdateProperties()
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        if scope == .fleet {
            navigationController?.navigationBar.prefersLargeTitles = true
        }
        startMinuteTimer()
        setNeedsUpdateProperties()
    }

    public override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        stopMinuteTimer()
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        if searchController.isActive || !currentScopes.isEmpty {
            tagScopeButtons()
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        lastMenuKey = nil
        lastEmptySignature = nil
        if isViewLoaded {
            setNeedsUpdateProperties()
        }
    }

    // MARK: - Setup

    private func configureNavigationChrome() {
        navigationItem.title = scope == .fleet
            ? String(localized: "Agents")
            : String(localized: "Settled")
        navigationItem.largeTitleDisplayMode = scope == .fleet ? .always : .never
        if scope == .fleet {
            navigationItem.largeSubtitleView = largeSubtitleView
        }

        if scope == .fleet {
            let disc = InitialsDiscView(
                name: "",
                pictureURL: nil,
                signedIn: true,
                filled: true,
                size: AccountDiscCache.size,
                design: design
            )
            let icon = AmuxIconView(.user, size: 22, tint: design.ink.uiColor)

            let face = UIView()
            face.translatesAutoresizingMaskIntoConstraints = false
            face.isUserInteractionEnabled = false
            face.constrainSize(width: AccountDiscCache.size, height: AccountDiscCache.size)
            face.addPinnedSubview(disc)
            face.addSubview(icon)
            icon.center(in: face)

            let button = AmuxMenuButton(
                identifier: "home.accounts",
                label: String(localized: "Switch account"),
                design: design,
                content: face
            )
            button.constrainSize(width: AccountDiscCache.size, height: AccountDiscCache.size)

            let item = UIBarButtonItem(customView: button)
            item.accessibilityIdentifier = "home.accounts"
            item.accessibilityLabel = String(localized: "Switch account")
            navigationItem.leftBarButtonItem = item

            accountDiscView = disc
            accountIconView = icon
            accountButton = button
            accountBarItem = item
        }
    }

    private func configureCollectionView() {
        var config = UICollectionLayoutListConfiguration(appearance: .plain)
        config.showsSeparators = false
        config.backgroundColor = .clear
        config.leadingSwipeActionsConfigurationProvider = { [weak self] indexPath in
            self?.leadingSwipeActions(for: indexPath)
        }
        config.trailingSwipeActionsConfigurationProvider = { [weak self] indexPath in
            self?.trailingSwipeActions(for: indexPath)
        }
        let layout = UICollectionViewCompositionalLayout.list(using: config)

        let cv = UICollectionView(frame: .zero, collectionViewLayout: layout)
        cv.translatesAutoresizingMaskIntoConstraints = false
        cv.backgroundColor = .clear
        cv.showsVerticalScrollIndicator = false
        cv.alwaysBounceVertical = true
        cv.keyboardDismissMode = .onDrag
        cv.delegate = self
        view.addPinnedSubview(cv)
        collectionView = cv

        let calloutsReg = UICollectionView.CellRegistration<CalloutsCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self else { return }
            cell.configure(
                callouts: self.latestCallouts,
                key: self.latestCalloutKey,
                design: self.design
            )
        }

        let notMadeReg = UICollectionView.CellRegistration<NotMadeBannerCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self, let notMade = self.latestNotMade else { return }
            let openOffer = self.latestOffers.newAgent
            cell.configure(notMade: notMade, openOffer: openOffer, design: self.design) { [weak self] in
                self?.phone.press(openOffer)
            }
        }

        let draftReg = UICollectionView.CellRegistration<DraftRowCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self, let waiting = self.latestWaiting else { return }
            let openOffer = self.latestOffers.newAgent
            cell.configure(begins: waiting, design: self.design) { [weak self] in
                self?.phone.press(openOffer)
            }
        }

        let noMatchesReg = UICollectionView.CellRegistration<NoMatchesCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self else { return }
            let showAll = self.latestList?.showAll
            cell.configure(showClear: showAll?.shown == true, design: self.design) { [weak self] in
                if let showAll { self?.phone.press(showAll) }
            }
        }

        let nothingClosedReg = UICollectionView.CellRegistration<NothingClosedCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self else { return }
            cell.configure(design: self.design)
        }

        let closedLinkReg = UICollectionView.CellRegistration<ClosedLinkCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self else { return }
            cell.configure(count: self.latestClosedCount, design: self.design) { [weak self] in
                self?.phone.send(.open(.settled))
            }
        }

        let agentReg = UICollectionView.CellRegistration<AgentRowCell, HomeListItem> { [weak self] cell, _, item in
            guard let self else { return }
            let key: AgentKey
            switch item {
            case .agent(let k), .closedSearchAgent(let k): key = k
            default: return
            }
            guard let rendered = self.latestAgentRows[key] else { return }
            cell.configure(
                agentRow: rendered.agentRow,
                now: self.latestNow,
                ruled: rendered.ruled,
                design: self.design,
                phone: self.phone
            )
        }

        let workingHeadingReg = UICollectionView.CellRegistration<WorkingHeadingCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self else { return }
            let fold = self.latestWorkingFold
            let onTap: (@MainActor () -> Void)?
            if fold.ready != nil {
                onTap = { [weak self] in self?.phone.press(fold) }
            } else {
                onTap = nil
            }
            cell.configure(count: self.latestWorkingCount, design: self.design, onTap: onTap)
        }

        let workingAgentReg = UICollectionView.CellRegistration<WorkingAgentRowCell, HomeListItem> { [weak self] cell, _, item in
            guard let self, case .workingAgent(let key) = item,
                  let rendered = self.latestAgentRows[key]
            else { return }
            cell.configure(
                agentRow: rendered.agentRow,
                now: self.latestNow,
                design: self.design,
                phone: self.phone
            )
        }

        let closedHeadingReg = UICollectionView.CellRegistration<SectionHeadingCell, HomeListItem> { [weak self] cell, _, _ in
            guard let self else { return }
            cell.configure(title: Self.sectionTitle(.closed), design: self.design)
        }

        let spacerReg = UICollectionView.CellRegistration<SpacerCell, HomeListItem> { _, _, _ in }

        dataSource = UICollectionViewDiffableDataSource<ListSection, HomeListItem>(collectionView: cv) {
            collectionView, indexPath, item in
            switch item {
            case .callouts:
                return collectionView.dequeueConfiguredReusableCell(using: calloutsReg, for: indexPath, item: item)
            case .notMade:
                return collectionView.dequeueConfiguredReusableCell(using: notMadeReg, for: indexPath, item: item)
            case .draft:
                return collectionView.dequeueConfiguredReusableCell(using: draftReg, for: indexPath, item: item)
            case .noMatches:
                return collectionView.dequeueConfiguredReusableCell(using: noMatchesReg, for: indexPath, item: item)
            case .nothingClosed:
                return collectionView.dequeueConfiguredReusableCell(using: nothingClosedReg, for: indexPath, item: item)
            case .closedLink:
                return collectionView.dequeueConfiguredReusableCell(using: closedLinkReg, for: indexPath, item: item)
            case .agent, .closedSearchAgent:
                return collectionView.dequeueConfiguredReusableCell(using: agentReg, for: indexPath, item: item)
            case .workingHeading:
                return collectionView.dequeueConfiguredReusableCell(using: workingHeadingReg, for: indexPath, item: item)
            case .workingAgent:
                return collectionView.dequeueConfiguredReusableCell(using: workingAgentReg, for: indexPath, item: item)
            case .closedHeading:
                return collectionView.dequeueConfiguredReusableCell(using: closedHeadingReg, for: indexPath, item: item)
            case .bottomSpacer:
                return collectionView.dequeueConfiguredReusableCell(using: spacerReg, for: indexPath, item: item)
            }
        }
    }

    private func configureEmptyScrollView() {
        emptyScrollView.translatesAutoresizingMaskIntoConstraints = false
        emptyScrollView.backgroundColor = .clear
        emptyScrollView.showsVerticalScrollIndicator = false
        emptyScrollView.alwaysBounceVertical = true
        emptyScrollView.isHidden = true
        view.addPinnedSubview(emptyScrollView)

        emptyScrollView.addSubview(emptyContentStack)
        NSLayoutConstraint.activate([
            emptyContentStack.topAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.topAnchor),
            emptyContentStack.bottomAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.bottomAnchor),
            emptyContentStack.leadingAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.leadingAnchor),
            emptyContentStack.trailingAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.trailingAnchor),
            emptyContentStack.widthAnchor.constraint(equalTo: emptyScrollView.frameLayoutGuide.widthAnchor),
        ])
    }

    // MARK: - Minute timer

    private func startMinuteTimer() {
        guard minuteTimer == nil, AmuxEnvironment.current.photographedAt == nil else { return }
        minuteTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.minuteTick &+= 1
                self.setNeedsUpdateProperties()
            }
        }
    }

    private func stopMinuteTimer() {
        minuteTimer?.invalidate()
        minuteTimer = nil
    }

    // MARK: - Reactive update (iOS 26 updateProperties)

    public override func updateProperties() {
        super.updateProperties()
        guard isViewLoaded else { return }

        let pages = mirror.shared.pages
        let list = pages.fleet
        let rows = mirror.shared.agents
        let accounts = pages.accounts
        let account = pages.account
        let devices = pages.devices
        let notifications = pages.notifications
        let network = pages.network
        let offers = mirror.frame.offers
        let notMade = mirror.frame.notMade
        let waiting = mirror.frame.waiting

        let env = AmuxEnvironment.current
        let photographed = env.photographed
        let now = env.photographedAt ?? Date()
        let motionDisabled = env.motionDisabled

        let narrowed = list.map {
            !$0.search.words.text.trimmingCharacters(in: .whitespaces).isEmpty || $0.showAll.shown
        } ?? false
        let any = !rows.isEmpty || (list?.sections.contains { $0.count > 0 } ?? false) || narrowed
        let sub = subtitle(list: list, any: any)

        latestList = list
        latestOffers = offers
        latestNotMade = notMade
        latestWaiting = waiting
        latestNow = now

        // Screen container marker & gate value
        let screenId = scope == .fleet ? "home" : "settled"
        let gate = gateValue(account)
        view.accessibilityIdentifier = screenId
        view.accessibilityValue = gate
        view.setAmuxReport(screenId, value: gate)

        // Navigation subtitle
        applySubtitle(sub)

        // Account menu
        if scope == .fleet {
            applyAccountMenu(
                accounts: accounts,
                account: account,
                devices: devices,
                offers: offers,
                any: any
            )
        }

        // Route between fleet list, empty states, and blank loading
        if scope == .closed || any {
            showFleetList(
                list: list,
                rows: rows,
                account: account,
                devices: devices,
                notifications: notifications,
                offers: offers,
                notMade: notMade,
                waiting: waiting,
                narrowed: narrowed,
                now: now,
                motionDisabled: motionDisabled
            )
        } else if let list {
            switch list.nothing {
            case .unknown?, nil:
                showBlank()
            case .none(let paired)? where paired:
                showNoAgentsYet(
                    account: account,
                    devices: devices,
                    notifications: notifications,
                    offers: offers
                )
            case .none?:
                showNothingPairedYet(
                    accounts: accounts,
                    account: account,
                    devices: devices,
                    network: network,
                    now: now,
                    photographed: photographed
                )
            case .noneFound?:
                showFleetList(
                    list: list,
                    rows: rows,
                    account: account,
                    devices: devices,
                    notifications: notifications,
                    offers: offers,
                    notMade: notMade,
                    waiting: waiting,
                    narrowed: narrowed,
                    now: now,
                    motionDisabled: motionDisabled
                )
            }
        } else {
            showBlank()
        }

        // After the rows: UIKit folds a search field away as it is attached to
        // a list with something in it, and leaves it open over an empty one.
        applySearch(list: list, shown: scope == .fleet && any, narrowed: narrowed)
    }

    private func gateValue(_ account: AmuxAppCore.AccountView?) -> String {
        switch account?.account.standing {
        case .pro?, .connecting?, .retrying?, .needsUpdate?: "ready"
        case .free?: "unsubscribed"
        case .noAccount?, .signedOut?, .signInAgain?, nil: "signed-out"
        }
    }

    private func subtitle(list: AgentListView?, any: Bool) -> String {
        guard scope == .fleet, any else { return "" }
        let needYou = list?.needYou ?? 0
        return needYou == 0
            ? String(localized: "Nothing needs you")
            : "\(needYou) need you"
    }

    private func applySubtitle(_ sub: String) {
        guard sub != lastSubtitle else { return }
        lastSubtitle = sub
        navigationItem.subtitle = sub.isEmpty ? nil : sub
        largeSubtitleView.text = sub
        navigationController?.navigationBar.setNeedsLayout()
    }

    // MARK: - Account Menu

    private func applyAccountMenu(
        accounts: AccountsView?,
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        offers: PhoneOffers,
        any: Bool
    ) {
        guard let accountButton, let accountDiscView, let accountIconView else { return }

        let named = accounts?.accounts.filter(\.isNamed) ?? []
        let selected = account?.account.isNamed == true
            ? account?.account
            : named.first(where: \.inFront)
        let paired = devices?.rows.contains(where: { $0.place == .paired }) == true || any
        let showAdd = accounts?.add.shown != false
        let showSettings = offers.settings.shown

        if let selected {
            accountDiscView.isHidden = false
            accountIconView.isHidden = true
            accountDiscView.update(
                name: selected.displayName,
                pictureURL: selected.pictureURL,
                signedIn: selected.isSignedIn,
                filled: true
            )
        } else {
            accountDiscView.isHidden = true
            accountIconView.isHidden = false
        }

        let value = selected?.displayName ?? ""
        accountButton.accessibilityLabel = String(localized: "Switch account")
        accountButton.accessibilityValue = value
        accountButton.setAmuxReport(
            "home.accounts",
            label: String(localized: "Switch account"),
            value: value
        )
        accountBarItem?.accessibilityValue = value

        // Fetch any missing profile pictures for menu row icons
        let pictureURLs = named.compactMap(\.pictureURL)
        let missing = pictureURLs.filter { !discCache.hasAttempted($0) }
        if !missing.isEmpty {
            pictureLoadTask?.cancel()
            pictureLoadTask = Task { [weak self] in
                guard let self else { return }
                let loadedAny = await self.discCache.load(missing)
                if loadedAny, !Task.isCancelled {
                    self.lastMenuKey = nil
                    self.setNeedsUpdateProperties()
                }
            }
        }

        let key = AccountMenuKey(
            accounts: named.map {
                AccountMenuKey.Line(
                    profile: $0.profile,
                    email: $0.email,
                    name: $0.displayName,
                    subtitle: $0.isSignedIn
                        ? $0.subtitleLine
                        : String(localized: "Signed out · tap to sign in"),
                    signedIn: $0.isSignedIn,
                    inFront: $0.inFront,
                    pictureURL: $0.pictureURL,
                    hasLoadedPicture: $0.pictureURL.map { discCache.hasImage(for: $0) } ?? false
                )
            },
            showAdd: showAdd,
            paired: paired,
            showSettings: showSettings,
            style: traitCollection.userInterfaceStyle
        )
        guard key != lastMenuKey else { return }
        lastMenuKey = key

        var sections: [UIMenuElement] = []

        if !named.isEmpty {
            let accountActions: [UIAction] = named.map { line in
                let sub = line.isSignedIn
                    ? line.subtitleLine
                    : String(localized: "Signed out · tap to sign in")
                let icon = discCache.image(
                    for: line,
                    design: design,
                    traits: traitCollection
                )
                let profileKey = line.profile
                let action = UIAction(
                    title: line.displayName,
                    image: icon,
                    identifier: UIAction.Identifier("account.\(line.email)"),
                    state: line.inFront ? .on : .off
                ) { [weak self] _ in
                    guard let self else { return }
                    let live = self.mirror.shared.pages.accounts?.accounts.first { $0.profile == profileKey } ?? line
                    if live.isSignedIn {
                        self.phone.press(live.switch)
                    } else {
                        self.phone.press(live.signIn)
                    }
                }
                action.subtitle = sub
                action.accessibilityIdentifier = "account.\(line.email)"
                action.accessibilityLabel = line.displayName
                return action
            }
            sections.append(UIMenu(options: .displayInline, children: accountActions))
        }

        if showAdd {
            let addAction = UIAction(
                title: String(localized: "Add Account"),
                image: AmuxIcon.plus.uiImage(size: 18),
                identifier: UIAction.Identifier("accounts.add")
            ) { [weak self] _ in
                guard let self else { return }
                let latestAccounts = self.mirror.shared.pages.accounts
                let currentNamed = latestAccounts?.accounts.filter(\.isNamed) ?? []
                if currentNamed.isEmpty,
                   let front = latestAccounts?.accounts.first(where: { $0.inFront && $0.signIn.shown })
                {
                    self.phone.press(front.signIn)
                } else if let add = latestAccounts?.add, add.ready != nil {
                    self.phone.press(add)
                } else {
                    self.phone.act(.accounts(.signIn(nil)))
                }
            }
            addAction.accessibilityIdentifier = "accounts.add"
            addAction.accessibilityLabel = String(localized: "Add Account")
            sections.append(addAction)
        }

        var footerActions: [UIAction] = []
        if paired {
            let usage = UIAction(
                title: String(localized: "Usage"),
                image: AmuxIcon.usage.uiImage(size: 18),
                identifier: UIAction.Identifier("accounts.usage")
            ) { [weak self] _ in
                self?.phone.send(.open(.usage))
            }
            usage.accessibilityIdentifier = "accounts.usage"
            usage.accessibilityLabel = String(localized: "Usage")
            footerActions.append(usage)
        }
        if showSettings {
            let settings = UIAction(
                title: String(localized: "Settings"),
                image: AmuxIcon.settings.uiImage(size: 18),
                identifier: UIAction.Identifier("accounts.settings")
            ) { [weak self] _ in
                guard let self else { return }
                self.phone.press(self.mirror.frame.offers.settings)
            }
            settings.accessibilityIdentifier = "accounts.settings"
            settings.accessibilityLabel = String(localized: "Settings")
            footerActions.append(settings)
        }
        if !footerActions.isEmpty {
            sections.append(UIMenu(options: .displayInline, children: footerActions))
        }

        accountButton.menu = UIMenu(children: sections)
    }

    // MARK: - Search

    private func applySearch(list: AgentListView?, shown: Bool, narrowed: Bool) {
        if shown {
            // Keep the search bar pinned while active or narrowed so swiping
            // back from a chat never collapses it out of view.
            navigationItem.hidesSearchBarWhenScrolling = !searchController.isActive && !narrowed
            if navigationItem.searchController !== searchController {
                navigationItem.searchController = searchController
            }

            if let list {
                let rev = list.search.rev
                if rev != searchRev {
                    searchRev = rev
                    let coreText = list.search.words.text
                    let composing = searchController.searchBar.searchTextField.markedTextRange != nil
                    if !composing, (searchController.searchBar.text ?? "") != coreText {
                        syncingSearch = true
                        searchController.searchBar.text = coreText
                        syncingSearch = false
                    }
                }

                let scopes = buildSearchScopes(list)
                currentScopes = scopes
                let titles = scopes.map(\.title)
                if titles != lastScopeTitles {
                    lastScopeTitles = titles
                    syncingSearch = true
                    searchController.searchBar.scopeButtonTitles = titles.isEmpty ? nil : titles
                    syncingSearch = false
                }
                if let activeIndex = list.scopes.firstIndex(where: \.on),
                   activeIndex < titles.count,
                   searchController.searchBar.selectedScopeButtonIndex != activeIndex
                {
                    syncingSearch = true
                    searchController.searchBar.selectedScopeButtonIndex = activeIndex
                    syncingSearch = false
                }
                tagScopeButtons()
            }
        } else {
            if navigationItem.searchController != nil, !searchController.isActive {
                navigationItem.searchController = nil
            }
            currentScopes = []
            lastScopeTitles = []
        }
    }

    private func buildSearchScopes(_ list: AgentListView) -> [FleetScope] {
        list.scopes.map { scope in
            switch scope.only {
            case nil:
                return FleetScope(id: "all", title: String(localized: "All"), only: nil)
            case .needsYou?:
                return FleetScope(
                    id: "needsYou",
                    title: list.needYou > 0
                        ? String(localized: "Needs you \(list.needYou)")
                        : String(localized: "Needs you"),
                    only: .needsYou
                )
            case .working?:
                return FleetScope(id: "working", title: String(localized: "Working"), only: .working)
            case .host(let host)?:
                let name = scope.device ?? KeyText.host(host)
                return FleetScope(
                    id: "host.\(name)",
                    title: PlaceNames.host(name),
                    only: .host(host: host)
                )
            }
        }
    }

    private func tagScopeButtons() {
        guard !currentScopes.isEmpty else { return }
        guard let segmented = Self.findSegmentedControl(in: searchController.searchBar) else { return }
        let segments = segmented.subviews
            .filter { $0.frame.width > 0 && Self.firstLabelText(in: $0) != nil }
            .sorted { $0.frame.minX < $1.frame.minX }
        for (index, segment) in segments.enumerated() {
            let labelText = Self.firstLabelText(in: segment)
            let scope = currentScopes.first(where: { $0.title == labelText })
                ?? (index < currentScopes.count ? currentScopes[index] : nil)
            if let scope {
                segment.accessibilityIdentifier = "home.scope.\(scope.id)"
                segment.accessibilityLabel = scope.title
            }
        }
    }

    private static func findSegmentedControl(in view: UIView) -> UISegmentedControl? {
        if let control = view as? UISegmentedControl { return control }
        for subview in view.subviews {
            if let found = findSegmentedControl(in: subview) { return found }
        }
        return nil
    }

    private static func firstLabelText(in view: UIView) -> String? {
        if let label = view as? UILabel, let text = label.text, !text.isEmpty { return text }
        for subview in view.subviews {
            if let text = firstLabelText(in: subview) { return text }
        }
        return nil
    }

    // MARK: - Fleet List Mode

    private func showBlank() {
        // Keep the empty collectionView visible as the contentScrollView while
        // loading so UINavigationBar still collapses pull-to-reveal search on
        // the initial viewWillAppear instead of expanding it open.
        collectionView.isHidden = false
        emptyScrollView.isHidden = true
        setContentScrollView(collectionView, for: [.top, .bottom])
    }

    private func showFleetList(
        list: AgentListView?,
        rows: [AgentRow],
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        notifications: NotificationsView?,
        offers: PhoneOffers,
        notMade: NotMade?,
        waiting: String?,
        narrowed: Bool,
        now: Date,
        motionDisabled: Bool
    ) {
        collectionView.isHidden = false
        emptyScrollView.isHidden = true
        setContentScrollView(collectionView, for: [.top, .bottom])
        lastEmptySignature = nil

        let strip = callouts(account: account, devices: devices, notifications: notifications)
        let stripKey = calloutSignatures(account: account, devices: devices, notifications: notifications)
        latestCallouts = strip
        latestCalloutKey = stripKey

        let closedSection = list?.sections.first { $0.kind == .closed }
        let closedRows = rows.filter { $0.section == .closed }
        let workingSection = list?.sections.first { $0.kind == .working }
        latestClosedCount = Int(closedSection?.count ?? 0)
        latestWorkingFold = workingSection?.fold ?? .hidden

        let nowMinute = Int(now.timeIntervalSince1970 / 60)

        var items: [HomeListItem] = []
        var nextRenderedRows: [AgentKey: RenderedAgent] = [:]

        if scope == .fleet, !strip.isEmpty {
            items.append(.callouts)
        }
        if scope == .fleet, notMade != nil {
            items.append(.notMade)
        }
        if scope == .fleet, waiting != nil, offers.newAgent.shown {
            items.append(.draft)
        }
        if scope == .fleet, narrowed, rows.isEmpty {
            items.append(.noMatches)
        }

        switch scope {
        case .closed:
            if closedRows.isEmpty {
                items.append(.nothingClosed)
            } else {
                for (index, row) in closedRows.enumerated() {
                    let key = row.row.id
                    let ruled = index < closedRows.count - 1
                    nextRenderedRows[key] = RenderedAgent(agentRow: row, ruled: ruled, minuteBucket: nowMinute)
                    items.append(.agent(key))
                }
            }

        case .fleet:
            // At the head of the list, as a chat app keeps its archived chats:
            // there whenever it is wanted, and never under the agents that are.
            if !narrowed, let closedSection, closedSection.count > 0 {
                items.append(.closedLink)
            }

            let main = rows.filter { $0.section != .closed && (narrowed || $0.section != .working) }
            let working = narrowed ? [] : rows.filter { $0.section == .working }
            let workingCount = workingSection.map { Int($0.count) } ?? working.count
            latestWorkingCount = workingCount

            for (index, row) in main.enumerated() {
                let key = row.row.id
                let ruled = index < main.count - 1
                nextRenderedRows[key] = RenderedAgent(agentRow: row, ruled: ruled, minuteBucket: nowMinute)
                items.append(.agent(key))
            }

            if !narrowed, workingCount > 0 {
                items.append(.workingHeading)
                for row in working {
                    let key = row.row.id
                    nextRenderedRows[key] = RenderedAgent(agentRow: row, ruled: false, minuteBucket: nowMinute)
                    items.append(.workingAgent(key))
                }
            }

            if narrowed, !closedRows.isEmpty {
                items.append(.closedHeading)
                for (index, row) in closedRows.enumerated() {
                    let key = row.row.id
                    let ruled = index < closedRows.count - 1
                    nextRenderedRows[key] = RenderedAgent(agentRow: row, ruled: ruled, minuteBucket: nowMinute)
                    items.append(.closedSearchAgent(key))
                }
            }
        }

        items.append(.bottomSpacer)

        latestAgentRows = nextRenderedRows

        // Compute minimal set of existing items whose displayed state changed
        let existingIds = Set(dataSource.snapshot().itemIdentifiers)
        var toReconfigure: [HomeListItem] = []

        for item in items where existingIds.contains(item) {
            switch item {
            case .callouts:
                if stripKey != previousCalloutKey { toReconfigure.append(item) }
            case .notMade:
                let current = notMade.map { NotMadeBannerState(notMade: $0, showOpen: $0.onPage && offers.newAgent.shown) }
                if current != previousNotMade { toReconfigure.append(item) }
            case .draft:
                let current = waiting.map { DraftState(begins: $0, offer: offers.newAgent) }
                if current != previousDraft { toReconfigure.append(item) }
            case .noMatches:
                let shown = list?.showAll.shown == true
                if shown != previousNoMatchesClearShown { toReconfigure.append(item) }
            case .closedLink:
                if latestClosedCount != previousClosedCount { toReconfigure.append(item) }
            case .workingHeading:
                let current = WorkingHeadingState(count: latestWorkingCount, fold: latestWorkingFold)
                if current != previousWorkingState { toReconfigure.append(item) }
            case .agent(let key), .workingAgent(let key), .closedSearchAgent(let key):
                if nextRenderedRows[key] != previousAgentRows[key] {
                    toReconfigure.append(item)
                }
            case .nothingClosed, .closedHeading, .bottomSpacer:
                break
            }
        }

        let currentIds = dataSource.snapshot().itemIdentifiers
        if items != currentIds || !toReconfigure.isEmpty {
            var snapshot = NSDiffableDataSourceSnapshot<ListSection, HomeListItem>()
            snapshot.appendSections([.main])
            snapshot.appendItems(items, toSection: .main)
            if !toReconfigure.isEmpty {
                snapshot.reconfigureItems(toReconfigure)
            }
            let animate = hasAppliedInitialSnapshot && !motionDisabled
            dataSource.apply(snapshot, animatingDifferences: animate)
            hasAppliedInitialSnapshot = true
        }

        previousAgentRows = nextRenderedRows
        previousCalloutKey = stripKey
        previousNotMade = notMade.map { NotMadeBannerState(notMade: $0, showOpen: $0.onPage && offers.newAgent.shown) }
        previousDraft = waiting.map { DraftState(begins: $0, offer: offers.newAgent) }
        previousNoMatchesClearShown = list?.showAll.shown == true
        previousClosedCount = latestClosedCount
        previousWorkingState = WorkingHeadingState(count: latestWorkingCount, fold: latestWorkingFold)
    }

    // MARK: - Callouts

    private func callouts(
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        notifications: NotificationsView?
    ) -> [CalloutItem] {
        var result: [CalloutItem] = []
        if let line = account?.account, line.standing == .signInAgain, line.signIn.shown {
            let key = CalloutKey.relayTrouble("Sign in again")
            if !dismissed.contains(key) {
                result.append(CalloutItem(
                    id: key,
                    glyph: .userX,
                    title: String(localized: "Sign in again"),
                    detail: String(localized: "Your sign-in expired"),
                    button: String(localized: "Sign In"),
                    identifier: "home.signIn",
                    working: line.signingIn,
                    dismiss: { [weak self] in self?.dismissCallout(key) },
                    action: { [weak self] in self?.phone.press(line.signIn) }
                ))
            }
        } else if let away = devices?.rows.first(where: { $0.place == .paired && $0.line == .away }) {
            let host = PlaceNames.host(away.name)
            let key = CalloutKey.subscribeOffer(host)
            if !dismissed.contains(key) {
                result.append(CalloutItem(
                    id: key,
                    glyph: .userX,
                    title: String(localized: "\(host) is away"),
                    detail: String(localized: "Relayed connections need Pro"),
                    button: String(localized: "Subscribe"),
                    identifier: "home.subscribe",
                    dismiss: { [weak self] in self?.dismissCallout(key) },
                    action: { [weak self] in
                        guard let self else { return }
                        if away.getPro.ready != nil {
                            self.phone.press(away.getPro)
                        } else {
                            self.phone.send(.open(.pro))
                        }
                    }
                ))
            }
        }
        if let notifications, notifications.offer, notifications.turnOn.shown,
           !dismissed.contains(CalloutKey.notificationsOffer)
        {
            let key = CalloutKey.notificationsOffer
            result.append(CalloutItem(
                id: key,
                glyph: .bell,
                title: String(localized: "Get notified"),
                detail: String(localized: "When an agent needs you"),
                button: String(localized: "Turn On"),
                identifier: "home.callout.notifications",
                dismiss: { [weak self] in self?.dismissCallout(key) },
                action: { [weak self] in self?.phone.press(notifications.turnOn) }
            ))
        }
        return result
    }

    private func calloutSignatures(
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        notifications: NotificationsView?
    ) -> [CalloutSignature] {
        var result: [CalloutSignature] = []
        if let line = account?.account, line.standing == .signInAgain, line.signIn.shown {
            let key = CalloutKey.relayTrouble("Sign in again")
            if !dismissed.contains(key) {
                result.append(CalloutSignature(id: key, title: "signIn", working: line.signingIn))
            }
        } else if let away = devices?.rows.first(where: { $0.place == .paired && $0.line == .away }) {
            let host = PlaceNames.host(away.name)
            let key = CalloutKey.subscribeOffer(host)
            if !dismissed.contains(key) {
                result.append(CalloutSignature(id: key, title: host, working: false))
            }
        }
        if let notifications, notifications.offer, notifications.turnOn.shown,
           !dismissed.contains(CalloutKey.notificationsOffer)
        {
            result.append(CalloutSignature(id: CalloutKey.notificationsOffer, title: "notifications", working: false))
        }
        return result
    }

    private func dismissCallout(_ key: String) {
        dismissed.insert(key)
        setNeedsUpdateProperties()
    }

    // MARK: - Empty States

    private func clearEmptyContent() {
        for view in emptyContentStack.arrangedSubviews {
            emptyContentStack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
    }

    /// Paired, and nothing running yet.
    private func showNoAgentsYet(
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        notifications: NotificationsView?,
        offers: PhoneOffers
    ) {
        collectionView.isHidden = true
        emptyScrollView.isHidden = false
        setContentScrollView(emptyScrollView, for: [.top, .bottom])

        let stripKey = calloutSignatures(account: account, devices: devices, notifications: notifications)
        let signature = EmptySignature.noAgents(
            callouts: stripKey,
            showNewAgent: offers.newAgent.shown,
            newAgentReady: offers.newAgent.intent != nil
        )
        guard signature != lastEmptySignature else { return }
        lastEmptySignature = signature

        clearEmptyContent()

        let strip = callouts(account: account, devices: devices, notifications: notifications)
        if !strip.isEmpty {
            let stripWrapper = UIView()
            stripWrapper.translatesAutoresizingMaskIntoConstraints = false
            let stripView = CalloutStripView(design: design)
            stripView.update(callouts: strip)
            stripWrapper.addPinnedSubview(stripView, insets: UIEdgeInsets(top: Space.l, left: 0, bottom: 0, right: 0))
            emptyContentStack.addArrangedSubview(stripWrapper)
        }

        let titleLabel = AmuxLabel(
            String(localized: "No agents yet"),
            role: .screenTitle,
            ink: design.ink,
            design: design
        )
        let explain = ExplainLabel(
            String(localized: "Start an agent on a device and it appears here."),
            design: design
        )
        explain.isAccessibilityElement = true
        explain.accessibilityIdentifier = "home.empty.noAgents"

        let header = VStackView(spacing: 8, alignment: .leading, arrangedSubviews: [titleLabel, explain])
        var bodyViews: [UIView] = [header]

        if offers.newAgent.shown {
            let offer = offers.newAgent
            let btn = ActionButton(
                String(localized: "New Agent"),
                kind: .primary,
                fill: true,
                identifier: "home.empty.newAgent",
                accessibilityLabel: String(localized: "New Agent"),
                design: design
            ) { [weak self] in
                self?.phone.press(offer)
            }
            bodyViews.append(btn)
        }

        let body = VStackView(
            spacing: 18,
            alignment: .fill,
            insets: UIEdgeInsets(
                top: 30,
                left: design.metrics.gutter,
                bottom: 120,
                right: design.metrics.gutter
            ),
            arrangedSubviews: bodyViews
        )
        emptyContentStack.addArrangedSubview(body)
    }

    /// Not a splash: the real home screen, empty.
    private func showNothingPairedYet(
        accounts: AccountsView?,
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        network: NetworkView?,
        now: Date,
        photographed: Bool
    ) {
        collectionView.isHidden = true
        emptyScrollView.isHidden = false
        setContentScrollView(emptyScrollView, for: [.top, .bottom])

        let ready = devices?.rows.filter { $0.place == .ready } ?? []
        let signedIn = account?.account.isSignedIn == true
        let signingIn = account?.signingIn != nil
        let nowMinute = Int(now.timeIntervalSince1970 / 60)

        let signature = EmptySignature.firstRun(
            ready: ready,
            network: network,
            signedIn: signedIn,
            signingIn: signingIn,
            photographed: photographed,
            minuteBucket: ready.isEmpty ? 0 : nowMinute
        )
        guard signature != lastEmptySignature else { return }
        lastEmptySignature = signature

        clearEmptyContent()

        let titleLabel = AmuxLabel(
            String(localized: "Pair your first device"),
            role: .screenTitle,
            ink: design.ink,
            design: design
        )
        titleLabel.isAccessibilityElement = true
        titleLabel.accessibilityIdentifier = "home.empty.firstRun"
        titleLabel.accessibilityValue = String(localized: "Pair your first device")

        let explain = ExplainLabel(
            String(localized: "amux runs agents on your devices. Pair one and its agents appear here."),
            design: design
        )
        explain.isAccessibilityElement = true
        explain.accessibilityIdentifier = "home.empty.explain"

        let header = VStackView(spacing: 8, alignment: .leading, arrangedSubviews: [titleLabel, explain])
        var sections: [UIView] = [header]

        if ready.isEmpty {
            sections.append(makeNothingFoundView(network: network, photographed: photographed))
        } else {
            let surface = SurfaceView(design: design)
            let rowsStack = VStackView(spacing: 0, alignment: .fill)
            for (index, row) in ready.enumerated() {
                let rowView = ReadyDeviceRowView(
                    row: row,
                    now: now,
                    design: design,
                    phone: phone
                )
                rowsStack.addArrangedSubview(rowView)
                if index < ready.count - 1 {
                    let dividerWrapper = UIView()
                    dividerWrapper.translatesAutoresizingMaskIntoConstraints = false
                    let hairline = HairlineView(axis: .horizontal, design: design)
                    let inset: CGFloat = design.surfaces.separation == .rule ? 0 : 46
                    dividerWrapper.addSubview(hairline)
                    NSLayoutConstraint.activate([
                        hairline.leadingAnchor.constraint(equalTo: dividerWrapper.leadingAnchor, constant: inset),
                        hairline.trailingAnchor.constraint(equalTo: dividerWrapper.trailingAnchor),
                        hairline.topAnchor.constraint(equalTo: dividerWrapper.topAnchor),
                        hairline.bottomAnchor.constraint(equalTo: dividerWrapper.bottomAnchor),
                    ])
                    rowsStack.addArrangedSubview(dividerWrapper)
                }
            }
            surface.contentView.addPinnedSubview(rowsStack)

            var readySectionViews: [UIView] = [surface]
            if network?.sight == .looking {
                readySectionViews.append(makeLookingView(String(localized: "Looking for more")))
            }
            sections.append(VStackView(spacing: Space.l, alignment: .fill, arrangedSubviews: readySectionViews))
        }

        if !signedIn {
            sections.append(makeHaveAnAccountView(accounts: accounts, account: account))
        }

        let body = VStackView(
            spacing: Space.xl,
            alignment: .fill,
            insets: UIEdgeInsets(
                top: 30,
                left: design.metrics.gutter,
                bottom: 120,
                right: design.metrics.gutter
            ),
            arrangedSubviews: sections
        )
        emptyContentStack.addArrangedSubview(body)
    }

    private func makeNothingFoundView(network: NetworkView?, photographed: Bool) -> UIView {
        switch network?.sight {
        case .unexplained(let look)?:
            return LocalNetworkPrimerView(identifier: "home.localNetwork", design: design) { [weak self] in
                self?.phone.press(look)
            }
        case .refused(let openSettings)?:
            return LocalNetworkRefusedView(
                heading: false,
                identifier: "home.localNetwork",
                design: design
            ) { [weak self] in
                self?.phone.press(openSettings)
            }
        case .noNetwork(let openSettings)?:
            let title = AmuxLabel(
                String(localized: "No Wi-Fi connection"),
                role: .bodyEmphasis,
                ink: design.ink,
                design: design
            )
            let explain = ExplainLabel(
                String(localized: "Connect to Wi-Fi so amux can find devices on your local network."),
                design: design
            )
            var views: [UIView] = [title, explain]
            if openSettings.shown {
                views.append(ActionButton(
                    String(localized: "Open Settings"),
                    kind: .outline,
                    fill: false,
                    identifier: "home.localNetwork.settings",
                    accessibilityLabel: String(localized: "Open Settings"),
                    design: design
                ) { [weak self] in
                    self?.phone.press(openSettings)
                })
            }
            return VStackView(spacing: 10, alignment: .leading, arrangedSubviews: views)
        case .failed(let lookAgain)?:
            let title = AmuxLabel(
                String(localized: "amux can’t see this network"),
                role: .bodyEmphasis,
                ink: design.ink,
                design: design
            )
            let explain = ExplainLabel(
                String(localized: "Searching the local network failed. Try again."),
                design: design
            )
            var views: [UIView] = [title, explain]
            if lookAgain.shown {
                views.append(ActionButton(
                    String(localized: "Try Again"),
                    kind: .outline,
                    fill: false,
                    identifier: "home.localNetwork.retry",
                    accessibilityLabel: String(localized: "Try Again"),
                    design: design
                ) { [weak self] in
                    self?.phone.press(lookAgain)
                })
            }
            return VStackView(spacing: 10, alignment: .leading, arrangedSubviews: views)
        case .looking?, nil:
            var views: [UIView] = [makeLookingView(String(localized: "Looking on this network"))]
            if network?.foundNothing == true || photographed {
                views.append(makeOtherWaysView(sendLink: network?.sendLink))
            }
            return VStackView(spacing: Space.l, alignment: .fill, arrangedSubviews: views)
        }
    }

    private func makeLookingView(_ words: String) -> UIView {
        let mark = StateMarkView(state: .working, design: design)
        let label = AmuxLabel(words, role: .detail, ink: design.inkMuted, design: design)
        label.isAccessibilityElement = true
        label.accessibilityIdentifier = "home.empty.looking"
        label.accessibilityValue = words
        return HStackView(spacing: 10, alignment: .center, arrangedSubviews: [mark, label, UIView()])
    }

    private func makeOtherWaysView(sendLink: AmuxAppCore.Offer?) -> UIView {
        let surface = SurfaceView(design: design)
        surface.isAccessibilityElement = false
        surface.accessibilityIdentifier = "home.empty.howToPair"

        let title = AmuxLabel(
            String(localized: "Nothing found yet"),
            role: .bodyEmphasis,
            ink: design.ink,
            design: design
        )
        let explain = ExplainLabel(
            String(localized: "On your computer, open amux and choose Show QR Code, then scan it with this phone’s camera. That works on networks that keep devices apart."),
            design: design
        )
        let prompt = ExplainLabel(String(localized: "No amux there yet?"), design: design)
        prompt.setContentHuggingPriority(.required, for: .horizontal)

        let linkLabel = AmuxLabel(
            String(localized: "Send yourself the link"),
            role: .detail,
            ink: design.accent,
            weight: .semibold,
            design: design
        )
        let linkBtn = AmuxButton(
            identifier: "home.empty.sendLink",
            label: String(localized: "Send yourself the link"),
            style: .control,
            design: design,
            content: linkLabel
        )
        linkBtn.setContentHuggingPriority(.required, for: .horizontal)
        linkBtn.onTap = { [weak self, weak linkBtn] in
            guard let self else { return }
            if let sendLink, sendLink.ready != nil {
                self.phone.press(sendLink)
            } else {
                let activity = UIActivityViewController(
                    activityItems: [Self.installURL],
                    applicationActivities: nil
                )
                activity.popoverPresentationController?.sourceView = linkBtn ?? self.view
                self.present(activity, animated: !AmuxEnvironment.current.motionDisabled)
            }
        }

        let footerRow = HStackView(
            spacing: Space.s,
            alignment: .center,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: Space.xs,
            arrangedSubviews: [prompt, linkBtn, UIView()]
        )

        let stack = VStackView(
            spacing: Space.m,
            alignment: .fill,
            insets: UIEdgeInsets(top: 14, left: 14, bottom: 14, right: 14),
            arrangedSubviews: [title, explain, footerRow]
        )
        surface.contentView.addPinnedSubview(stack)
        return surface
    }

    private func makeHaveAnAccountView(
        accounts: AccountsView?,
        account: AmuxAppCore.AccountView?
    ) -> UIView {
        let signingIn = account?.signingIn != nil
        let signInOffer = account?.account.signIn

        let prompt = AmuxLabel(
            String(localized: "Have an amux account?"),
            role: .detail,
            ink: design.inkMuted,
            design: design
        )
        prompt.setContentHuggingPriority(.required, for: .horizontal)

        let trailing: UIView
        if signingIn {
            let waiting = WaitingLineView(title: SigningIn.title, role: .detail, design: design)
            waiting.accessibilityIdentifier = "home.empty.signIn"
            waiting.accessibilityLabel = SigningIn.title
            waiting.accessibilityValue = "signing in"
            waiting.accessibilityTraits = [.notEnabled]
            trailing = waiting
        } else {
            let label = AmuxLabel(
                String(localized: "Sign In"),
                role: .detail,
                ink: design.accent,
                weight: .semibold,
                design: design
            )
            let btn = AmuxButton(
                identifier: "home.empty.signIn",
                label: String(localized: "Sign In"),
                style: .control,
                design: design,
                content: label
            )
            btn.setContentHuggingPriority(.required, for: .horizontal)
            btn.onTap = { [weak self] in
                guard let self else { return }
                if let signInOffer, signInOffer.ready != nil {
                    self.phone.press(signInOffer)
                } else if let add = accounts?.add, add.ready != nil {
                    self.phone.press(add)
                } else {
                    self.phone.act(.accounts(.signIn(nil)))
                }
            }
            trailing = btn
        }

        let row = HStackView(
            spacing: 4,
            alignment: .center,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: Space.xs,
            arrangedSubviews: [prompt, trailing]
        )
        // Sign In follows the question; the row keeps to its words' width.
        let holder = UIView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(row)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: holder.topAnchor),
            row.bottomAnchor.constraint(equalTo: holder.bottomAnchor),
            row.leadingAnchor.constraint(equalTo: holder.leadingAnchor),
            row.trailingAnchor.constraint(lessThanOrEqualTo: holder.trailingAnchor),
        ])
        return holder
    }

    // MARK: - Swipe Actions & Context Menu

    private func agentRow(at indexPath: IndexPath) -> AgentRow? {
        guard let item = dataSource.itemIdentifier(for: indexPath) else { return nil }
        switch item {
        case .agent(let key), .workingAgent(let key), .closedSearchAgent(let key):
            return latestAgentRows[key]?.agentRow
        default:
            return nil
        }
    }

    private func trailingSwipeActions(for indexPath: IndexPath) -> UISwipeActionsConfiguration? {
        guard let agentRow = agentRow(at: indexPath) else { return nil }
        let menu = agentRow.menu
        var actions: [UIContextualAction] = []

        if menu.putBack.shown {
            let action = makeSwipeAction(
                title: String(localized: "Un-settle"),
                icon: .archiveRestore,
                style: .normal,
                background: menu.putBack.ready != nil ? design.accent.uiColor : design.inkFaint.uiColor,
                offer: menu.putBack
            )
            actions.append(action)
        }
        if menu.delete.shown {
            let action = makeSwipeAction(
                title: String(localized: "Delete"),
                icon: .trash,
                style: .destructive,
                background: menu.delete.ready != nil ? design.removed.uiColor : design.inkFaint.uiColor,
                offer: menu.delete
            )
            actions.append(action)
        }
        if menu.cancelSettle.shown {
            let action = makeSwipeAction(
                title: String(localized: "Cancel Settle"),
                icon: .undo2,
                style: .normal,
                background: menu.cancelSettle.ready != nil ? design.inkMuted.uiColor : design.inkFaint.uiColor,
                offer: menu.cancelSettle
            )
            actions.append(action)
        }
        if menu.settle.shown {
            let action = makeSwipeAction(
                title: String(localized: "Settle"),
                icon: .settled,
                style: .normal,
                background: menu.settle.ready != nil ? design.accent.uiColor : design.inkFaint.uiColor,
                offer: menu.settle
            )
            actions.append(action)
        }

        guard !actions.isEmpty else { return nil }
        let config = UISwipeActionsConfiguration(actions: actions)
        config.performsFirstActionWithFullSwipe = true
        return config
    }

    private func leadingSwipeActions(for indexPath: IndexPath) -> UISwipeActionsConfiguration? {
        guard let agentRow = agentRow(at: indexPath) else { return nil }
        let menu = agentRow.menu
        var actions: [UIContextualAction] = []

        if menu.unpin.shown {
            let action = makeSwipeAction(
                title: String(localized: "Unpin"),
                icon: .pinOff,
                style: .normal,
                background: menu.unpin.ready != nil ? .systemGray : design.inkFaint.uiColor,
                offer: menu.unpin
            )
            actions.append(action)
        } else if menu.pin.shown {
            let action = makeSwipeAction(
                title: String(localized: "Pin"),
                icon: .pin,
                style: .normal,
                background: menu.pin.ready != nil ? .systemGray : design.inkFaint.uiColor,
                offer: menu.pin
            )
            actions.append(action)
        }

        guard !actions.isEmpty else { return nil }
        let config = UISwipeActionsConfiguration(actions: actions)
        config.performsFirstActionWithFullSwipe = true
        return config
    }

    private func makeSwipeAction(
        title: String,
        icon: AmuxIcon,
        style: UIContextualAction.Style,
        background: UIColor,
        offer: AmuxAppCore.Offer
    ) -> UIContextualAction {
        let action = UIContextualAction(style: style, title: nil) { [weak self] _, _, completion in
            guard let self, offer.ready != nil else {
                completion(false)
                return
            }
            self.phone.press(offer)
            completion(true)
        }
        action.image = icon.uiImage(size: 20)
        action.backgroundColor = background
        action.accessibilityLabel = title
        return action
    }

    private func contextMenu(for menu: AmuxAppCore.AgentMenu) -> UIMenu? {
        var children: [UIAction] = []

        func add(
            _ title: String,
            icon: AmuxIcon,
            offer: AmuxAppCore.Offer,
            destructive: Bool = false
        ) {
            guard offer.shown else { return }
            var attrs: UIMenuElement.Attributes = []
            if destructive { attrs.insert(.destructive) }
            if offer.ready == nil { attrs.insert(.disabled) }
            children.append(UIAction(
                title: title,
                image: icon.uiImage(size: 18),
                attributes: attrs
            ) { [weak self] _ in
                self?.phone.press(offer)
            })
        }

        add(String(localized: "Unpin"), icon: .pinOff, offer: menu.unpin)
        add(String(localized: "Pin"), icon: .pin, offer: menu.pin)
        add(String(localized: "Rename"), icon: .pencil, offer: menu.rename)
        add(String(localized: "Un-settle"), icon: .archiveRestore, offer: menu.putBack)
        add(String(localized: "Delete Agent"), icon: .trash, offer: menu.delete, destructive: true)
        add(String(localized: "Cancel Settle"), icon: .undo2, offer: menu.cancelSettle)
        add(String(localized: "Settle"), icon: .settled, offer: menu.settle)

        guard !children.isEmpty else { return nil }
        return UIMenu(children: children)
    }

    // MARK: - Section Titles

    /// A section's heading, as every client words it.
    static func sectionTitle(_ kind: SectionKind) -> String {
        switch kind {
        case .pinned: String(localized: "Pinned")
        case .needsYou: String(localized: "Needs you")
        case .live: String(localized: "Idle")
        case .working: String(localized: "Working")
        case .closed: String(localized: "Settled")
        }
    }
}

// MARK: - UICollectionViewDelegate

extension AgentsHomeController: UICollectionViewDelegate {
    public func collectionView(_ collectionView: UICollectionView, shouldHighlightItemAt indexPath: IndexPath) -> Bool {
        guard let item = dataSource.itemIdentifier(for: indexPath) else { return false }
        switch item {
        case .draft, .closedLink:
            return true
        case .workingHeading:
            return latestWorkingFold.ready != nil
        case .agent(let key), .workingAgent(let key), .closedSearchAgent(let key):
            return latestAgentRows[key]?.agentRow.menu.open.ready != nil
        case .callouts, .notMade, .noMatches, .nothingClosed, .closedHeading, .bottomSpacer:
            return false
        }
    }

    public func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
        collectionView.deselectItem(at: indexPath, animated: true)
        guard let item = dataSource.itemIdentifier(for: indexPath) else { return }
        switch item {
        case .draft:
            phone.press(latestOffers.newAgent)
        case .closedLink:
            phone.send(.open(.settled))
        case .workingHeading:
            if latestWorkingFold.ready != nil {
                phone.press(latestWorkingFold)
            }
        case .agent(let key), .workingAgent(let key), .closedSearchAgent(let key):
            if let open = latestAgentRows[key]?.agentRow.menu.open, open.ready != nil {
                phone.press(open)
            }
        default:
            break
        }
    }

    public func collectionView(
        _ collectionView: UICollectionView,
        contextMenuConfigurationForItemsAt indexPaths: [IndexPath],
        point: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let indexPath = indexPaths.first,
              let agentRow = agentRow(at: indexPath),
              let menu = contextMenu(for: agentRow.menu)
        else { return nil }
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in menu }
    }
}

// MARK: - UISearchResultsUpdating / UISearchBarDelegate / UISearchControllerDelegate

extension AgentsHomeController: UISearchResultsUpdating, UISearchBarDelegate, UISearchControllerDelegate {
    private func forwardSearchText() {
        guard !syncingSearch, let list = latestList, let searchRev else { return }
        let now = searchController.searchBar.text ?? ""
        guard now != list.search.words.text else { return }
        phone.act(fieldTyped(
            field: .agentSearch(list.profile),
            words: AmuxAppCore.Words(text: now, files: []),
            rev: searchRev
        ))
    }

    public func updateSearchResults(for searchController: UISearchController) {
        forwardSearchText()
    }

    public func searchBar(_ searchBar: UISearchBar, textDidChange searchText: String) {
        forwardSearchText()
    }

    public func searchBar(_ searchBar: UISearchBar, selectedScopeButtonIndexDidChange selectedScope: Int) {
        guard !syncingSearch, selectedScope >= 0, selectedScope < currentScopes.count else { return }
        let wanted = currentScopes[selectedScope].only
        if let match = latestList?.scopes.first(where: { $0.only == wanted }) {
            phone.press(match.pick)
        }
    }

    public func searchBarCancelButtonClicked(_ searchBar: UISearchBar) {
        if let showAll = latestList?.showAll, showAll.shown {
            phone.press(showAll)
        }
    }

    public func willPresentSearchController(_ searchController: UISearchController) {
        navigationItem.hidesSearchBarWhenScrolling = false
    }

    public func didPresentSearchController(_ searchController: UISearchController) {
        tagScopeButtons()
    }

    public func didDismissSearchController(_ searchController: UISearchController) {
        let narrowed = latestList.map {
            !$0.search.words.text.trimmingCharacters(in: .whitespaces).isEmpty || $0.showAll.shown
        } ?? false
        navigationItem.hidesSearchBarWhenScrolling = !narrowed
    }
}

// MARK: - AgentQuestionCoordinator

/// Presents, updates in place, and dismisses the core's `AgentsView.question`
/// (rename, settle, or delete confirmation) over whichever view controller
/// carries it.
@MainActor
public final class AgentQuestionCoordinator {
    private weak var presentedSheet: AgentQuestionSheetController?

    public init() {}

    public func reconcile(
        agents: AgentsView?,
        presenter: UIViewController?,
        phone: PhoneDoing,
        design: Design = .app
    ) {
        if let sheet = presentedSheet, sheet.presentingViewController == nil {
            presentedSheet = nil
        }

        guard let agents, let question = agents.question else {
            if let sheet = presentedSheet {
                presentedSheet = nil
                // The rename field lets go first: taken off screen while it
                // holds the keyboard, it leaves the keyboard up with nothing
                // to type into.
                sheet.view.endEditing(true)
                sheet.dismiss(animated: false)
            }
            return
        }

        if let sheet = presentedSheet {
            sheet.update(profile: agents.profile, question: question, phone: phone)
            return
        }

        guard let presenter else { return }
        var top = presenter
        while let next = top.presentedViewController, !next.isBeingDismissed {
            top = next
        }
        guard top.viewIfLoaded?.window != nil else { return }

        let sheet = AgentQuestionSheetController(
            profile: agents.profile,
            question: question,
            phone: phone,
            design: design
        )
        sheet.modalPresentationStyle = .overFullScreen
        sheet.modalTransitionStyle = .crossDissolve
        presentedSheet = sheet
        top.present(sheet, animated: false)
    }
}

/// Transparent full-screen modal presenting the frosted Rename, Settle, or
/// Delete confirmation card above a dimmed scrim.
private final class AgentQuestionSheetController: AmuxViewController, UITextFieldDelegate {
    private var profile: ByteKey
    private var question: AgentQuestion
    private var phone: PhoneDoing

    private let scrim = UIControl()
    private let card: FrostedView
    private let contentStack = VStackView(spacing: 12, alignment: .fill)

    // Rename persistent controls (kept alive across live validation updates so
    // keyboard focus, caret, and IME composition stay intact)
    private var activeKind: QuestionKind?
    private var renameRev: UInt64?
    private var renameTitleLabel: AmuxLabel?
    private var renameField: UITextField?
    private var renameProblemLabel: AmuxLabel?
    private var renameCancelButton: ActionButton?
    private var renameConfirmButton: ActionButton?
    private var didFocusRename = false

    private enum QuestionKind: Equatable {
        case rename(AgentKey)
        case settle(AgentKey)
        case delete(AgentKey)
    }

    init(
        profile: ByteKey,
        question: AgentQuestion,
        phone: PhoneDoing,
        design: Design = .app
    ) {
        self.profile = profile
        self.question = question
        self.phone = phone
        self.card = FrostedView(
            finish: .panel,
            cornerRadius: design.metrics.floatRadius,
            design: design
        )
        super.init(design: design)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear

        scrim.translatesAutoresizingMaskIntoConstraints = false
        scrim.backgroundColor = UIColor.black.withAlphaComponent(0.28)
        scrim.isAccessibilityElement = false
        scrim.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            self.cancelActive()
        }, for: .touchUpInside)
        view.addPinnedSubview(scrim)

        card.contentView.addPinnedSubview(contentStack, inset: 16)
        view.addSubview(card)
        NSLayoutConstraint.activate([
            card.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 12),
            card.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -12),
            card.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -12),
        ])

        render()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if case .rename = question, !didFocusRename {
            didFocusRename = true
            renameField?.becomeFirstResponder()
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        renameField?.font = design.uiFont(.mono, traits: traitCollection)
    }

    func update(profile: ByteKey, question: AgentQuestion, phone: PhoneDoing) {
        self.profile = profile
        self.question = question
        self.phone = phone
        if isViewLoaded {
            render()
        }
    }

    private func render() {
        let nextKind: QuestionKind
        switch question {
        case .rename(let card, _, _, _, _): nextKind = .rename(card.agent)
        case .settle(let card, _, _, _): nextKind = .settle(card.agent)
        case .delete(let card, _, _, _): nextKind = .delete(card.agent)
        }

        if case .rename(let fleetCard, let name, let refused, let rename, let cancelOffer) = question {
            if activeKind != nextKind {
                activeKind = nextKind
                didFocusRename = false
                renameRev = nil
                buildRenameCard(
                    fleetCard: fleetCard,
                    name: name,
                    refused: refused,
                    rename: rename,
                    cancelOffer: cancelOffer
                )
                if view.window != nil, !didFocusRename {
                    didFocusRename = true
                    renameField?.becomeFirstResponder()
                }
            } else {
                updateRenameCard(
                    fleetCard: fleetCard,
                    name: name,
                    refused: refused,
                    rename: rename,
                    cancelOffer: cancelOffer
                )
            }
            return
        }

        activeKind = nextKind
        renameField?.resignFirstResponder()
        renameField = nil
        renameTitleLabel = nil
        renameProblemLabel = nil
        renameCancelButton = nil
        renameConfirmButton = nil
        renameRev = nil
        didFocusRename = false

        clearContentStack()

        switch question {
        case .rename:
            break

        case .settle(let fleetCard, let warning, let settle, let cancelOffer):
            let name = cardName(fleetCard)
            let cuts = ChatWords.closeCuts(name: name, warning)
            let endsForGood = ChatWords.settleEndsForGood(provider: fleetCard.providerName, warning)
            let said = [cuts, endsForGood].compactMap { $0 }.joined(separator: " ")

            card.isAccessibilityElement = false
            card.accessibilityIdentifier = "chat.settle.card"
            card.accessibilityLabel = said
            card.setAmuxReport("chat.settle.card", label: said)

            let title = AmuxLabel(
                String(localized: "Settle \(name)?"),
                role: .screenTitle,
                ink: design.ink,
                design: design
            )
            contentStack.addArrangedSubview(title)

            if let cuts {
                let cutsLabel = AmuxLabel(cuts, role: .detail, ink: design.ink, design: design)
                cutsLabel.isAccessibilityElement = true
                cutsLabel.accessibilityIdentifier = "chat.settle.cuts"
                cutsLabel.accessibilityLabel = cuts
                contentStack.addArrangedSubview(cutsLabel)
            }

            contentStack.addArrangedSubview(
                makeConsequenceRow(.x, kept: false, String(localized: "Settling stops it now."))
            )
            if let endsForGood {
                contentStack.addArrangedSubview(makeConsequenceRow(.x, kept: false, endsForGood))
                contentStack.addArrangedSubview(
                    makeConsequenceRow(.check, kept: true, String(localized: "Its chat and edits stay."))
                )
            } else {
                contentStack.addArrangedSubview(
                    makeConsequenceRow(
                        .check,
                        kept: true,
                        String(localized: "Its chat and edits stay. A message resumes it.")
                    )
                )
            }

            let cancelBtn = ActionButton(
                String(localized: "Cancel"),
                kind: .outline,
                fill: true,
                identifier: "chat.settle.cancel",
                accessibilityLabel: String(localized: "Cancel"),
                design: design
            ) { [weak self] in
                self?.phone.press(cancelOffer)
            }
            let confirmBtn = ActionButton(
                String(localized: "Settle"),
                kind: .destructive,
                fill: true,
                identifier: "chat.settle.confirm",
                accessibilityLabel: String(localized: "Settle"),
                design: design
            ) { [weak self] in
                self?.phone.press(settle)
            }
            confirmBtn.setEnabled(settle.ready != nil)
            contentStack.addArrangedSubview(ButtonPairView([cancelBtn, confirmBtn]))

        case .delete(let fleetCard, let warning, let delete, let cancelOffer):
            let name = cardName(fleetCard)
            let message = DeleteWords.message(descendants: fleetCard.descendants, warning: warning)

            card.isAccessibilityElement = false
            card.accessibilityIdentifier = "chat.delete.card"
            card.accessibilityLabel = message
            card.setAmuxReport("chat.delete.card", label: message)

            let title = AmuxLabel(
                String(localized: "Delete \(name)?"),
                role: .screenTitle,
                ink: design.ink,
                design: design
            )
            let body = AmuxLabel(message, role: .detail, ink: design.inkMuted, design: design)

            let cancelBtn = ActionButton(
                String(localized: "Cancel"),
                kind: .outline,
                fill: true,
                identifier: "chat.delete.cancel",
                accessibilityLabel: String(localized: "Cancel"),
                design: design
            ) { [weak self] in
                self?.phone.press(cancelOffer)
            }
            let confirmBtn = ActionButton(
                String(localized: "Delete"),
                kind: .destructive,
                fill: true,
                identifier: "chat.delete.confirm",
                accessibilityLabel: String(localized: "Delete"),
                design: design
            ) { [weak self] in
                self?.phone.press(delete)
            }
            confirmBtn.setEnabled(delete.ready != nil)

            contentStack.addArrangedSubview(title)
            contentStack.addArrangedSubview(body)
            contentStack.addArrangedSubview(ButtonPairView([cancelBtn, confirmBtn]))
        }
    }

    private func buildRenameCard(
        fleetCard: FleetCard,
        name: Given,
        refused: NotDone?,
        rename: AmuxAppCore.Offer,
        cancelOffer: AmuxAppCore.Offer
    ) {
        clearContentStack()
        card.isAccessibilityElement = false
        card.accessibilityIdentifier = nil
        card.accessibilityLabel = nil
        card.amuxReport = nil

        let current = cardName(fleetCard)
        let title = AmuxLabel(
            String(localized: "Rename \(current)"),
            role: .bodyEmphasis,
            ink: design.ink,
            design: design
        )

        let field = UITextField()
        field.translatesAutoresizingMaskIntoConstraints = false
        field.placeholder = String(localized: "Name")
        field.font = design.uiFont(.mono, traits: traitCollection)
        field.textColor = design.ink.uiColor
        field.autocorrectionType = .no
        field.autocapitalizationType = .none
        field.returnKeyType = .done
        field.delegate = self
        field.accessibilityIdentifier = "chat.rename.field"
        field.accessibilityLabel = String(localized: "Name")
        field.addAction(UIAction { [weak self] _ in
            self?.renameTextChanged()
        }, for: .editingChanged)

        let fieldBox = UIView()
        fieldBox.translatesAutoresizingMaskIntoConstraints = false
        fieldBox.backgroundColor = design.sunken.uiColor
        fieldBox.layer.cornerRadius = design.metrics.controlRadius
        fieldBox.layer.cornerCurve = .continuous
        fieldBox.constrainMinSize(height: 44)
        fieldBox.addPinnedSubview(field, inset: 10)

        let problemLabel = AmuxLabel("", role: .detail, ink: design.accent, design: design)
        problemLabel.isHidden = true

        let cancelBtn = ActionButton(
            String(localized: "Cancel"),
            kind: .outline,
            fill: true,
            identifier: "chat.rename.cancel",
            accessibilityLabel: String(localized: "Cancel"),
            design: design
        )
        let confirmBtn = ActionButton(
            String(localized: "Rename"),
            kind: .primary,
            fill: true,
            identifier: "chat.rename.confirm",
            accessibilityLabel: String(localized: "Rename"),
            design: design
        )

        renameTitleLabel = title
        renameField = field
        renameProblemLabel = problemLabel
        renameCancelButton = cancelBtn
        renameConfirmButton = confirmBtn

        contentStack.addArrangedSubview(title)
        contentStack.addArrangedSubview(fieldBox)
        contentStack.addArrangedSubview(problemLabel)
        contentStack.addArrangedSubview(ButtonPairView([cancelBtn, confirmBtn]))

        updateRenameCard(
            fleetCard: fleetCard,
            name: name,
            refused: refused,
            rename: rename,
            cancelOffer: cancelOffer
        )
    }

    private func updateRenameCard(
        fleetCard: FleetCard,
        name: Given,
        refused: NotDone?,
        rename: AmuxAppCore.Offer,
        cancelOffer: AmuxAppCore.Offer
    ) {
        let current = cardName(fleetCard)
        renameTitleLabel?.text = String(localized: "Rename \(current)")

        if name.rev != renameRev {
            renameRev = name.rev
            if renameField?.markedTextRange == nil {
                renameField?.text = name.words.text
            }
        }
        let textNow = renameField?.text ?? ""
        renameField?.accessibilityValue = textNow

        let trimmed = textNow.trimmingCharacters(in: .whitespacesAndNewlines)
        let problem: AgentNameProblem? = if case .disabled(.notAName(let p)) = rename { p } else { nil }

        if let problem, !trimmed.isEmpty {
            renameProblemLabel?.isHidden = false
            renameProblemLabel?.text = ChatWords.nameProblem(problem)
            renameProblemLabel?.isAccessibilityElement = true
            renameProblemLabel?.accessibilityIdentifier = "chat.rename.problem"
            renameProblemLabel?.accessibilityValue = "\(problem)"
        } else if let refused {
            renameProblemLabel?.isHidden = false
            renameProblemLabel?.text = PhoneNoticeWords.notDone(refused)
            renameProblemLabel?.accessibilityIdentifier = nil
            renameProblemLabel?.accessibilityValue = nil
        } else {
            renameProblemLabel?.isHidden = true
            renameProblemLabel?.text = nil
            renameProblemLabel?.accessibilityIdentifier = nil
            renameProblemLabel?.accessibilityValue = nil
        }

        renameCancelButton?.button.onTap = { [weak self] in
            self?.phone.press(cancelOffer)
        }
        renameConfirmButton?.setEnabled(rename.ready != nil)
        renameConfirmButton?.button.onTap = { [weak self] in
            self?.phone.press(rename)
        }
    }

    private func renameTextChanged() {
        guard case .rename(let card, let name, _, _, _) = question,
              let rev = renameRev
        else { return }
        let now = renameField?.text ?? ""
        renameField?.accessibilityValue = now
        guard now != name.words.text else { return }
        let chat = ChatId(profile: profile, agent: card.agent)
        phone.act(fieldTyped(
            field: .agentName(chat),
            words: AmuxAppCore.Words(text: now, files: []),
            rev: rev
        ))
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        if case .rename(_, _, _, let rename, _) = question, rename.ready != nil {
            phone.press(rename)
        }
        return true
    }

    private func makeConsequenceRow(_ glyph: AmuxIcon, kept: Bool, _ text: String) -> UIView {
        let icon = AmuxIconView(
            glyph,
            size: 15,
            tint: kept ? design.inkMuted.uiColor : design.accent.uiColor
        )
        let label = AmuxLabel(text, role: .detail, ink: design.ink, design: design)
        return HStackView(spacing: 8, alignment: .firstBaseline, arrangedSubviews: [icon, label])
    }

    private func clearContentStack() {
        for view in contentStack.arrangedSubviews {
            contentStack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
    }

    private func cancelActive() {
        switch question {
        case .settle(_, _, _, let cancel),
             .rename(_, _, _, _, let cancel),
             .delete(_, _, _, let cancel):
            phone.press(cancel)
        }
    }

    private func cardName(_ card: FleetCard) -> String {
        card.name.isEmpty ? String(localized: "New agent") : card.name
    }
}

// MARK: - Collection View Models & Helpers

private enum ListSection: Int, Hashable, Sendable {
    case main
}

private enum HomeListItem: Hashable, Sendable {
    case callouts
    case notMade
    case draft
    case noMatches
    case nothingClosed
    case closedLink
    case agent(AgentKey)
    case workingHeading
    case workingAgent(AgentKey)
    case closedHeading
    case closedSearchAgent(AgentKey)
    case bottomSpacer
}

private struct RenderedAgent: Equatable {
    let agentRow: AgentRow
    let ruled: Bool
    let minuteBucket: Int
}

private struct CalloutSignature: Equatable {
    let id: String
    let title: String
    let working: Bool
}

private struct NotMadeBannerState: Equatable {
    let notMade: NotMade
    let showOpen: Bool
}

private struct DraftState: Equatable {
    let begins: String
    let offer: PhoneOfferView
}

private struct WorkingHeadingState: Equatable {
    let count: Int
    let fold: AmuxAppCore.Offer
}

private struct AccountMenuKey: Equatable {
    struct Line: Equatable {
        let profile: ByteKey
        let email: String
        let name: String
        let subtitle: String
        let signedIn: Bool
        let inFront: Bool
        let pictureURL: URL?
        let hasLoadedPicture: Bool
    }

    let accounts: [Line]
    let showAdd: Bool
    let paired: Bool
    let showSettings: Bool
    let style: UIUserInterfaceStyle
}

private enum EmptySignature: Equatable {
    case noAgents(callouts: [CalloutSignature], showNewAgent: Bool, newAgentReady: Bool)
    case firstRun(
        ready: [AmuxAppCore.DeviceRow],
        network: NetworkView?,
        signedIn: Bool,
        signingIn: Bool,
        photographed: Bool,
        minuteBucket: Int
    )
}

/// One way the search narrows the list.
private struct FleetScope: Equatable {
    let id: String
    let title: String
    let only: FleetOnly?
}

// MARK: - VoiceOver Helpers

@MainActor
private func spokenAgentRow(_ row: FleetRow, _ state: RowState, now: Date) -> String {
    var parts = [row.name]
    if row.pinned { parts.append(String(localized: "pinned")) }
    if row.card.unseen { parts.append(String(localized: "new")) }
    if let said = state.spoken(machine: PlaceNames.host(row.hostName)) { parts.append(said) }
    if row.memberAsks { parts.append(String(localized: "a subagent needs you")) }
    if let second = FleetWords.secondLine(
        row.secondLine, provider: row.card.providerName, now: now
    ) {
        parts.append(second)
    }
    parts.append(row.card.placeAndDevice)
    return parts.joined(separator: ", ")
}

@MainActor
private func customAccessibilityActions(
    for menu: AmuxAppCore.AgentMenu,
    phone: PhoneDoing
) -> [UIAccessibilityCustomAction] {
    var actions: [UIAccessibilityCustomAction] = []
    if menu.unpin.ready != nil {
        actions.append(UIAccessibilityCustomAction(name: String(localized: "Unpin")) { _ in
            phone.press(menu.unpin)
            return true
        })
    }
    if menu.pin.ready != nil {
        actions.append(UIAccessibilityCustomAction(name: String(localized: "Pin")) { _ in
            phone.press(menu.pin)
            return true
        })
    }
    if menu.rename.ready != nil {
        actions.append(UIAccessibilityCustomAction(name: String(localized: "Rename")) { _ in
            phone.press(menu.rename)
            return true
        })
    }
    if menu.putBack.ready != nil {
        actions.append(UIAccessibilityCustomAction(name: String(localized: "Un-settle")) { _ in
            phone.press(menu.putBack)
            return true
        })
    }
    if menu.cancelSettle.ready != nil {
        actions.append(UIAccessibilityCustomAction(name: String(localized: "Cancel Settle")) { _ in
            phone.press(menu.cancelSettle)
            return true
        })
    }
    if menu.settle.ready != nil {
        actions.append(UIAccessibilityCustomAction(name: String(localized: "Settle")) { _ in
            phone.press(menu.settle)
            return true
        })
    }
    if menu.delete.ready != nil {
        actions.append(UIAccessibilityCustomAction(name: String(localized: "Delete Agent")) { _ in
            phone.press(menu.delete)
            return true
        })
    }
    return actions
}

// MARK: - Cells

/// Base list cell maintaining an opaque `design.ground` background so moving
/// rows never reveal underlying rows through themselves.
private class GroundListCell: UICollectionViewListCell {
    var cellDesign: Design = .app

    override func updateConfiguration(using state: UICellConfigurationState) {
        var bg = UIBackgroundConfiguration.clear()
        bg.backgroundColor = (state.isHighlighted || state.isSelected)
            ? cellDesign.sunken.uiColor
            : cellDesign.ground.uiColor
        backgroundConfiguration = bg
    }
}

/// Three-line agent card cell (`FleetCardFace`):
/// 1. Repository tile + place/device + optional pin + trailing status mark (`StateMarkView` / status glyph)
/// 2. Agent name (full ink when needing attention or unseen, dimmed otherwise)
/// 3. Agent's own words (with inline mono code span) + trailing provider mark
private final class AgentRowCell: GroundListCell {
    private let repoTile = RepositoryTileUIView(repository: nil, native: false, size: 16, design: .app)
    private let placeLabel = AmuxLabel("", role: .caption, ink: Design.app.inkMuted, lines: 1, design: .app)
    private let pinIcon = AmuxIconView(.pin, size: 12, tint: Design.app.inkFaint.uiColor)
    private let statusSlot = UIView()
    private var statusSlotWidthConstraint: NSLayoutConstraint!
    private let statusCircle = UIView()
    private let statusIcon = AmuxIconView(.needsYou, size: 14, tint: Design.app.accent.uiColor)
    private let stateMark = StateMarkView(state: .idle, design: .app)
    private let nameLabel = AmuxLabel("", role: .identifier, ink: Design.app.ink, lines: 1, design: .app)
    private let thirdRow: HStackView
    private let wordsLabel = UILabel()
    private let thirdSpacer = UIView()
    private let providerMark = ProviderMarkUIView(provider: "", name: "", size: 13, design: .app)
    private let hairline = HairlineView(axis: .horizontal, design: .app)

    private var onOpen: (@MainActor () -> Void)?
    private var lastRow: FleetRow?
    private var lastNow: Date = Date()

    override init(frame: CGRect) {
        self.thirdRow = HStackView(spacing: Space.s, alignment: .firstBaseline)
        super.init(frame: frame)

        placeLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        placeLabel.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        pinIcon.isHidden = true

        statusSlot.translatesAutoresizingMaskIntoConstraints = false
        statusSlot.isAccessibilityElement = false
        statusSlotWidthConstraint = statusSlot.widthAnchor.constraint(equalToConstant: 14)
        NSLayoutConstraint.activate([
            statusSlotWidthConstraint,
            statusSlot.heightAnchor.constraint(equalToConstant: 22),
        ])

        statusCircle.translatesAutoresizingMaskIntoConstraints = false
        statusCircle.layer.cornerRadius = 11
        statusCircle.isHidden = true
        statusSlot.addPinnedSubview(statusCircle)

        statusSlot.addSubview(statusIcon)
        statusIcon.center(in: statusSlot)

        statusSlot.addSubview(stateMark)
        stateMark.center(in: statusSlot)

        let topSpacer = UIView()
        topSpacer.translatesAutoresizingMaskIntoConstraints = false
        topSpacer.setContentHuggingPriority(.fittingSizeLevel, for: .horizontal)
        topSpacer.setContentCompressionResistancePriority(.fittingSizeLevel, for: .horizontal)

        let topRow = HStackView(
            spacing: 6,
            alignment: .center,
            arrangedSubviews: [repoTile, placeLabel, pinIcon, topSpacer, statusSlot]
        )

        wordsLabel.translatesAutoresizingMaskIntoConstraints = false
        wordsLabel.lineBreakMode = .byTruncatingTail
        wordsLabel.setContentHuggingPriority(.defaultLow, for: .horizontal)
        wordsLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        thirdSpacer.translatesAutoresizingMaskIntoConstraints = false
        thirdSpacer.setContentHuggingPriority(.fittingSizeLevel, for: .horizontal)
        thirdSpacer.setContentCompressionResistancePriority(.fittingSizeLevel, for: .horizontal)
        thirdSpacer.isHidden = true

        providerMark.setContentHuggingPriority(.required, for: .horizontal)
        providerMark.setContentCompressionResistancePriority(.required, for: .horizontal)

        thirdRow.addArrangedSubview(wordsLabel)
        thirdRow.addArrangedSubview(thirdSpacer)
        thirdRow.addArrangedSubview(providerMark)

        let stack = VStackView(
            spacing: 3,
            alignment: .fill,
            arrangedSubviews: [topRow, nameLabel, thirdRow]
        )
        contentView.addPinnedSubview(
            stack,
            insets: UIEdgeInsets(top: Space.m, left: Space.margin, bottom: Space.m, right: Space.margin)
        )

        let minHeight = contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 64)
        minHeight.priority = UILayoutPriority(999)
        minHeight.isActive = true

        hairline.alpha = 0.6
        hairline.isAccessibilityElement = false
        contentView.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: Space.margin),
            hairline.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -Space.margin),
            hairline.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
        ])

        registerForTraitChanges([
            UITraitPreferredContentSizeCategory.self,
            UITraitUserInterfaceStyle.self,
        ]) { (self: Self, _) in
            self.refreshDynamicText()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(
        agentRow: AgentRow,
        now: Date,
        ruled: Bool,
        design: Design,
        phone: PhoneDoing
    ) {
        cellDesign = design
        let row = agentRow.row
        let state = row.state
        lastRow = row
        lastNow = now

        let face = FleetCardFace(row: row, now: now)
        let key = KeyText.agent(row.id)

        repoTile.update(repository: row.card.repository, native: row.native)
        placeLabel.ink = design.inkMuted
        placeLabel.text = face.place
        pinIcon.tintColor = design.inkFaint.uiColor
        pinIcon.isHidden = !face.pinned

        if let status = face.status {
            statusSlot.isHidden = false
            let needsBadge = status.mark == .needsYou
            statusSlotWidthConstraint.constant = needsBadge ? 22 : 14
            let color = Self.toneColor(status.tone, design: design)
            if status.mark == .working {
                statusCircle.isHidden = true
                statusIcon.isHidden = true
                stateMark.isHidden = false
                stateMark.state = state
            } else {
                stateMark.isHidden = true
                statusIcon.isHidden = false
                statusIcon.icon = Self.statusIcon(status.mark)
                statusIcon.tintColor = color
                statusCircle.isHidden = !needsBadge
                if needsBadge {
                    statusCircle.backgroundColor = color.withAlphaComponent(0.14)
                }
            }
        } else {
            statusSlot.isHidden = true
        }

        nameLabel.ink = design.ink
        nameLabel.text = face.name
        nameLabel.alpha = face.dimmed ? 0.75 : 1

        if let provider = face.provider {
            providerMark.isHidden = false
            providerMark.provider = provider.id
            providerMark.name = provider.name
        } else {
            providerMark.isHidden = true
        }

        applyWords(face: face, row: row, key: key, design: design)
        thirdRow.isHidden = face.words == nil && face.provider == nil

        hairline.backgroundColor = design.hairline.uiColor
        hairline.isHidden = !ruled

        let canOpen = agentRow.menu.open.ready != nil
        if canOpen {
            onOpen = { [phone] in phone.press(agentRow.menu.open) }
        } else {
            onOpen = nil
        }

        let label = spokenAgentRow(row, state, now: now)
        isAccessibilityElement = true
        accessibilityTraits = canOpen ? [.button] : []
        accessibilityIdentifier = "home.row.\(key)"
        accessibilityLabel = label
        accessibilityValue = state.name
        accessibilityCustomActions = customAccessibilityActions(for: agentRow.menu, phone: phone)
    }

    override func accessibilityActivate() -> Bool {
        guard let onOpen else { return false }
        onOpen()
        return true
    }

    private func refreshDynamicText() {
        guard let row = lastRow else { return }
        let face = FleetCardFace(row: row, now: lastNow)
        applyWords(face: face, row: row, key: KeyText.agent(row.id), design: cellDesign)
    }

    private func applyWords(face: FleetCardFace, row: FleetRow, key: String, design: Design) {
        guard let words = face.words else {
            wordsLabel.isHidden = true
            thirdSpacer.isHidden = false
            wordsLabel.attributedText = nil
            wordsLabel.amuxReport = nil
            return
        }
        wordsLabel.isHidden = false
        thirdSpacer.isHidden = true
        wordsLabel.numberOfLines = (row.state.needsYou || traitCollection.preferredContentSizeCategory.isAccessibilityCategory) ? 2 : 1

        let baseFont = design.uiFont(.detail, traits: traitCollection)
        let color = Self.toneColor(words.tone, design: design)
        let attr = NSMutableAttributedString(
            string: words.text,
            attributes: [.font: baseFont, .foregroundColor: color]
        )
        if let code = Self.codeSubstring(for: row), !code.isEmpty,
           let range = words.text.range(of: code)
        {
            attr.addAttribute(
                .font,
                value: design.uiFont(.mono, traits: traitCollection),
                range: NSRange(range, in: words.text)
            )
        }
        wordsLabel.attributedText = attr
        wordsLabel.setAmuxReport("home.row.\(key).second", label: words.text)
    }

    private static func statusIcon(_ mark: FleetCardFace.Mark) -> AmuxIcon {
        switch mark {
        case .needsYou: .needsYou
        case .working: .working
        case .done: .done
        case .failed: .failed
        case .offline: .offline
        }
    }

    private static func toneColor(_ tone: FleetCardFace.Tone, design: Design) -> UIColor {
        switch tone {
        case .you: design.accent.uiColor
        case .working: design.inkFaint.uiColor
        case .done: design.ink.uiColor
        case .failure: design.removed.uiColor
        case .caution: design.accent.uiColor
        case .quiet: design.inkMuted.uiColor
        case .faint: design.inkFaint.uiColor
        }
    }

    private static func codeSubstring(for row: FleetRow) -> String? {
        switch row.secondLine {
        case .said(.ask(_, let wants, _, _)):
            switch wants {
            case .run(let command): ChatWords.firstLine(command)
            case .change(let path, let files, _) where files <= 1: path
            default: nil
            }
        case .step(let step) where step.code:
            ChatWords.firstLine(step.words)
        default:
            nil
        }
    }
}

/// Compact row for an agent currently working under the "Working" section.
private final class WorkingAgentRowCell: GroundListCell {
    private let repoTile = RepositoryTileUIView(repository: nil, native: false, size: 16, design: .app)
    private let nameLabel = AmuxLabel("", role: .body, ink: Design.app.inkMuted, lines: 1, design: .app)
    private var onOpen: (@MainActor () -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        repoTile.alpha = 0.5
        let row = HStackView(spacing: Space.s, alignment: .center, arrangedSubviews: [repoTile, nameLabel])
        contentView.addPinnedSubview(
            row,
            insets: UIEdgeInsets(top: Space.s, left: Space.margin, bottom: Space.s, right: Space.margin)
        )
        let minHeight = contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 44)
        minHeight.priority = UILayoutPriority(999)
        minHeight.isActive = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(
        agentRow: AgentRow,
        now: Date,
        design: Design,
        phone: PhoneDoing
    ) {
        cellDesign = design
        let row = agentRow.row
        let key = KeyText.agent(row.id)

        repoTile.update(repository: row.card.repository, native: row.native)
        nameLabel.text = row.name

        let canOpen = agentRow.menu.open.ready != nil
        if canOpen {
            onOpen = { [phone] in phone.press(agentRow.menu.open) }
        } else {
            onOpen = nil
        }

        let label = spokenAgentRow(row, row.state, now: now)
        isAccessibilityElement = true
        accessibilityTraits = canOpen ? [.button] : []
        accessibilityIdentifier = "home.row.\(key)"
        accessibilityLabel = label
        accessibilityValue = row.state.name
        accessibilityCustomActions = customAccessibilityActions(for: agentRow.menu, phone: phone)
    }

    override func accessibilityActivate() -> Bool {
        guard let onOpen else { return false }
        onOpen()
        return true
    }
}

/// Horizontal callout strip cell above the list.
private final class CalloutsCell: UICollectionViewCell {
    private let stripView = CalloutStripView(design: .app)
    private var lastKey: [CalloutSignature]?

    override init(frame: CGRect) {
        super.init(frame: frame)
        contentView.addPinnedSubview(
            stripView,
            insets: UIEdgeInsets(top: Space.xs, left: 0, bottom: Space.s, right: 0)
        )
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(callouts: [CalloutItem], key: [CalloutSignature], design: Design) {
        var bg = UIBackgroundConfiguration.clear()
        bg.backgroundColor = design.ground.uiColor
        backgroundConfiguration = bg
        guard key != lastKey else { return }
        lastKey = key
        stripView.update(callouts: callouts)
    }
}

/// Inline banner when starting a new agent failed (`home.notMade`).
private final class NotMadeBannerCell: UICollectionViewCell {
    private let box = UIView()
    private let icon = AmuxIconView(.triangleAlert, size: 18, tint: Design.app.removed.uiColor)
    private let titleLabel = AmuxLabel("", role: .bodyEmphasis, ink: Design.app.ink, lines: 1, design: .app)
    private let detailLabel = AmuxLabel("", role: .caption, ink: Design.app.inkMuted, design: .app)
    private let openPill = UIView()
    private let openLabel = AmuxLabel(
        String(localized: "Open"),
        role: .caption,
        ink: Design.app.onAccent,
        weight: .semibold,
        lines: 1,
        design: .app
    )
    private let openButton: AmuxButton

    override init(frame: CGRect) {
        self.openButton = AmuxButton(
            identifier: "home.notMade.open",
            label: String(localized: "Open"),
            style: .control,
            design: .app
        )
        super.init(frame: frame)

        box.translatesAutoresizingMaskIntoConstraints = false
        box.backgroundColor = Design.app.sunken.uiColor
        box.layer.cornerRadius = Design.app.metrics.controlRadius
        box.layer.cornerCurve = .continuous
        box.isAccessibilityElement = false

        openPill.translatesAutoresizingMaskIntoConstraints = false
        openPill.backgroundColor = Design.app.accent.uiColor
        openPill.layer.cornerRadius = 15
        openPill.constrainSize(height: 30)
        openPill.addPinnedSubview(openLabel, insets: UIEdgeInsets(top: 0, left: Space.m, bottom: 0, right: Space.m))
        openButton.setContent(openPill)
        openButton.setContentHuggingPriority(.required, for: .horizontal)
        openButton.setContentCompressionResistancePriority(.required, for: .horizontal)

        let textStack = VStackView(spacing: Space.xxs, alignment: .leading, arrangedSubviews: [titleLabel, detailLabel])
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = HStackView(
            spacing: Space.m,
            alignment: .center,
            insets: UIEdgeInsets(top: Space.s, left: Space.m, bottom: Space.s, right: Space.m),
            arrangedSubviews: [icon, textStack, openButton]
        )
        box.addPinnedSubview(row)
        contentView.addPinnedSubview(
            box,
            insets: UIEdgeInsets(top: Space.xs, left: Space.margin, bottom: Space.xs, right: Space.margin)
        )
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(
        notMade: NotMade,
        openOffer: PhoneOfferView,
        design: Design,
        onOpen: @escaping @MainActor () -> Void
    ) {
        var bg = UIBackgroundConfiguration.clear()
        bg.backgroundColor = design.ground.uiColor
        backgroundConfiguration = bg

        box.backgroundColor = design.sunken.uiColor
        box.accessibilityIdentifier = "home.notMade"
        box.accessibilityValue = notMade.begins

        titleLabel.text = String(localized: "“\(notMade.begins)…” wasn’t started")
        detailLabel.text = PhoneNoticeWords.notStarted(notMade.why)

        let showOpen = notMade.onPage && openOffer.shown
        openButton.isHidden = !showOpen
        openButton.onTap = onOpen
    }
}

/// Draft in New Agent row (`home.draft`).
private final class DraftRowCell: GroundListCell {
    private let icon = AmuxIconView(.plus, size: 18, tint: Design.app.accent.uiColor)
    private let titleLabel = AmuxLabel(
        String(localized: "Draft in New Agent"),
        role: .caption,
        ink: Design.app.accent,
        design: .app
    )
    private let beginsLabel = AmuxLabel("", role: .body, ink: Design.app.inkMuted, lines: 1, design: .app)
    private let chevron = AmuxIconView(.chevronRight, size: 14, tint: Design.app.inkFaint.uiColor)
    private let hairline = HairlineView(axis: .horizontal, design: .app)
    private var onOpen: (@MainActor () -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)

        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: Space.m)
        iconSlot.addSubview(icon)
        icon.center(in: iconSlot)

        let words = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: [titleLabel, beginsLabel])
        words.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = HStackView(
            spacing: Space.m,
            alignment: .center,
            arrangedSubviews: [iconSlot, words, chevron]
        )
        contentView.addPinnedSubview(
            row,
            insets: UIEdgeInsets(top: Space.s, left: Space.margin, bottom: Space.s, right: Space.margin)
        )

        let minHeight = contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 52)
        minHeight.priority = UILayoutPriority(999)
        minHeight.isActive = true

        hairline.alpha = 0.6
        hairline.isAccessibilityElement = false
        contentView.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: Space.margin),
            hairline.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -Space.margin),
            hairline.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(begins: String, design: Design, onOpen: @escaping @MainActor () -> Void) {
        cellDesign = design
        self.onOpen = onOpen
        beginsLabel.text = begins
        isAccessibilityElement = true
        accessibilityTraits = [.button]
        accessibilityIdentifier = "home.draft"
        accessibilityLabel = String(localized: "Draft in New Agent")
        accessibilityValue = begins
    }

    override func accessibilityActivate() -> Bool {
        guard let onOpen else { return false }
        onOpen()
        return true
    }
}

/// Narrowed-to-nothing state with optional Clear button (`home.noMatches`, `home.noMatches.clear`).
private final class NoMatchesCell: UICollectionViewCell {
    private let titleLabel = AmuxLabel(
        String(localized: "No agents match"),
        role: .screenTitle,
        ink: Design.app.ink,
        design: .app
    )
    private let explain = ExplainLabel(
        String(localized: "Try other words, or another scope."),
        design: .app
    )
    private let clearButton: ActionButton

    override init(frame: CGRect) {
        self.clearButton = ActionButton(
            String(localized: "Clear"),
            kind: .outline,
            fill: false,
            identifier: "home.noMatches.clear",
            accessibilityLabel: String(localized: "Clear"),
            design: .app
        )
        super.init(frame: frame)

        titleLabel.isAccessibilityElement = true
        titleLabel.accessibilityIdentifier = "home.noMatches"
        titleLabel.accessibilityLabel = String(localized: "No agents match")

        let header = VStackView(spacing: 8, alignment: .leading, arrangedSubviews: [titleLabel, explain])
        let outer = VStackView(
            spacing: 18,
            alignment: .leading,
            insets: UIEdgeInsets(
                top: Space.xl,
                left: Design.app.metrics.gutter,
                bottom: Space.m,
                right: Design.app.metrics.gutter
            ),
            arrangedSubviews: [header, clearButton]
        )
        contentView.addPinnedSubview(outer)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(showClear: Bool, design: Design, onClear: @escaping @MainActor () -> Void) {
        var bg = UIBackgroundConfiguration.clear()
        bg.backgroundColor = design.ground.uiColor
        backgroundConfiguration = bg
        clearButton.isHidden = !showClear
        clearButton.button.onTap = onClear
    }
}

/// Empty Settled page state (`settled.empty`).
private final class NothingClosedCell: UICollectionViewCell {
    private let titleLabel = AmuxLabel(
        String(localized: "Nothing settled"),
        role: .screenTitle,
        ink: Design.app.ink,
        design: .app
    )
    private let explain = ExplainLabel(
        String(localized: "Swipe an agent left to settle it once you are done with it."),
        design: .app
    )

    override init(frame: CGRect) {
        super.init(frame: frame)
        let stack = VStackView(
            spacing: 8,
            alignment: .leading,
            insets: UIEdgeInsets(
                top: Space.xl,
                left: Design.app.metrics.gutter,
                bottom: Space.m,
                right: Design.app.metrics.gutter
            ),
            arrangedSubviews: [titleLabel, explain]
        )
        contentView.addPinnedSubview(stack)
        isAccessibilityElement = true
        accessibilityIdentifier = "settled.empty"
        accessibilityLabel = String(localized: "Nothing settled")
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(design: Design) {
        var bg = UIBackgroundConfiguration.clear()
        bg.backgroundColor = design.ground.uiColor
        backgroundConfiguration = bg
    }
}

/// How many agents stand behind Settled or under Working, the one way both
/// rows draw it.
@MainActor
private func fleetCountLabel() -> AmuxLabel {
    AmuxLabel("", role: .caption, ink: Design.app.inkMuted, monospacedDigits: true, design: .app)
}

/// Link to the Settled page at the head of the fleet (`home.settled`).
private final class ClosedLinkCell: GroundListCell {
    private let icon = AmuxIconView(.archive, size: 20, tint: Design.app.inkMuted.uiColor)
    private let titleLabel = AmuxLabel(
        AgentsHomeController.sectionTitle(.closed),
        role: .body,
        ink: Design.app.inkMuted,
        design: .app
    )
    private let countLabel = fleetCountLabel()
    private let hairline = HairlineView(axis: .horizontal, design: .app)
    private var onOpen: (@MainActor () -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)

        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: Space.m)
        iconSlot.addSubview(icon)
        icon.center(in: iconSlot)

        let spacer = UIView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.fittingSizeLevel, for: .horizontal)

        let row = HStackView(
            spacing: Space.m,
            alignment: .center,
            arrangedSubviews: [iconSlot, titleLabel, spacer, countLabel]
        )
        contentView.addPinnedSubview(
            row,
            insets: UIEdgeInsets(top: Space.m, left: Space.margin, bottom: Space.m, right: Space.margin)
        )

        let minHeight = contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 56)
        minHeight.priority = UILayoutPriority(999)
        minHeight.isActive = true

        hairline.alpha = 0.6
        hairline.isAccessibilityElement = false
        contentView.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: Space.margin),
            hairline.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -Space.margin),
            hairline.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(count: Int, design: Design, onOpen: @escaping @MainActor () -> Void) {
        cellDesign = design
        self.onOpen = onOpen
        let title = "\(AgentsHomeController.sectionTitle(.closed)) · \(count)"
        countLabel.text = "\(count)"
        isAccessibilityElement = true
        accessibilityTraits = [.button]
        accessibilityIdentifier = "home.settled"
        accessibilityLabel = title
        accessibilityValue = "\(count)"
    }

    override func accessibilityActivate() -> Bool {
        guard let onOpen else { return false }
        onOpen()
        return true
    }
}

/// Heading over the agents at work (`home.working`).
private final class WorkingHeadingCell: GroundListCell {
    private let icon = AmuxIconView(.working, size: 20, tint: Design.app.inkMuted.uiColor)
    private let titleLabel = AmuxLabel(
        String(localized: "Working"),
        role: .body,
        ink: Design.app.inkMuted,
        design: .app
    )
    private let countLabel = fleetCountLabel()
    private var onTap: (@MainActor () -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)

        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: Space.m)
        iconSlot.addSubview(icon)
        icon.center(in: iconSlot)

        let spacer = UIView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.fittingSizeLevel, for: .horizontal)

        let row = HStackView(
            spacing: Space.m,
            alignment: .center,
            arrangedSubviews: [iconSlot, titleLabel, spacer, countLabel]
        )
        contentView.addPinnedSubview(
            row,
            insets: UIEdgeInsets(top: Space.s, left: Space.margin, bottom: 0, right: Space.margin)
        )

        let minHeight = contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 48)
        minHeight.priority = UILayoutPriority(999)
        minHeight.isActive = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(count: Int, design: Design, onTap: (@MainActor () -> Void)?) {
        cellDesign = design
        self.onTap = onTap
        let words = String(localized: "Working") + " · \(count)"
        countLabel.text = "\(count)"
        isAccessibilityElement = true
        accessibilityTraits = onTap != nil ? [.header, .button] : [.header]
        accessibilityIdentifier = "home.working"
        accessibilityLabel = words
        accessibilityValue = "\(count)"
    }

    override func accessibilityActivate() -> Bool {
        guard let onTap else { return false }
        onTap()
        return true
    }
}

/// Quiet heading over closed search results.
private final class SectionHeadingCell: UICollectionViewCell {
    private let titleLabel = AmuxLabel("", role: .sectionTitle, ink: Design.app.inkMuted, design: .app)

    override init(frame: CGRect) {
        super.init(frame: frame)
        contentView.addPinnedSubview(
            titleLabel,
            insets: UIEdgeInsets(top: Space.l, left: Space.margin, bottom: Space.xs, right: Space.margin)
        )
        isAccessibilityElement = true
        accessibilityTraits = [.header]
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func configure(title: String, design: Design) {
        var bg = UIBackgroundConfiguration.clear()
        bg.backgroundColor = design.ground.uiColor
        backgroundConfiguration = bg
        titleLabel.text = title
        accessibilityLabel = title
    }
}

/// Bottom scroll clearance so the floating New Agent button never covers the last row.
private final class SpacerCell: UICollectionViewCell {
    override init(frame: CGRect) {
        super.init(frame: frame)
        isAccessibilityElement = false
        var bg = UIBackgroundConfiguration.clear()
        bg.backgroundColor = .clear
        backgroundConfiguration = bg
        let height = contentView.heightAnchor.constraint(equalToConstant: 120)
        height.priority = UILayoutPriority(999)
        height.isActive = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }
}

// MARK: - Inline Ready-to-Pair Device Row (Empty Home)

private final class ReadyDeviceRowView: AmuxView {
    init(
        row: AmuxAppCore.DeviceRow,
        now: Date,
        design: Design = .app,
        phone: PhoneDoing
    ) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        let name = PlaceNames.host(row.name)
        let line = DeviceWords.line(row, now: now)
        let spoken = "\(name), \(line)"
        let key = KeyText.host(row.host)

        let icon = AmuxIconView(Self.glyph(row.platform), size: 20, tint: design.inkMuted.uiColor)
        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: 22)
        iconSlot.addSubview(icon)
        icon.center(in: iconSlot)

        let nameLabel = AmuxLabel(name, role: .identifier, ink: design.ink, lines: 1, design: design)
        let detailLabel = AmuxLabel(line, role: .detail, ink: design.inkMuted, design: design)
        let textStack = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: [nameLabel, detailLabel])

        let leadingContent = HStackView(
            spacing: 11,
            alignment: .center,
            insets: UIEdgeInsets(top: 12, left: 14, bottom: 12, right: 0),
            arrangedSubviews: [iconSlot, textStack]
        )
        let rowButton = AmuxButton(
            identifier: "home.device.\(key)",
            label: spoken,
            style: .push,
            design: design,
            content: leadingContent
        )
        rowButton.constrainMinSize(height: 44)
        rowButton.accessibilityValue = row.line.name
        rowButton.setContentHuggingPriority(.defaultLow, for: .horizontal)
        rowButton.onTap = {
            if row.line == .needsPro {
                if row.getPro.ready != nil {
                    phone.press(row.getPro)
                } else {
                    phone.send(.open(.pro))
                }
            } else {
                phone.press(row.pair)
            }
        }

        let buttonTitle: String
        let buttonId: String
        let buttonEnabled: Bool
        let buttonAction: @MainActor () -> Void
        if row.line == .needsPro {
            buttonTitle = String(localized: "Get Pro")
            buttonId = "home.subscribe.\(key)"
            buttonEnabled = true
            buttonAction = {
                if row.getPro.ready != nil {
                    phone.press(row.getPro)
                } else {
                    phone.send(.open(.pro))
                }
            }
        } else {
            buttonTitle = String(localized: "Pair")
            buttonId = "home.pair.\(key)"
            buttonEnabled = row.pair.ready != nil
            buttonAction = { phone.press(row.pair) }
        }

        let pillLabel = AmuxLabel(
            buttonTitle,
            role: .detail,
            ink: design.ink,
            weight: .semibold,
            lines: 1,
            design: design
        )
        let pill = UIView()
        pill.translatesAutoresizingMaskIntoConstraints = false
        pill.backgroundColor = design.sunken.uiColor
        pill.layer.cornerRadius = 16
        pill.constrainMinSize(height: 32)
        pill.addPinnedSubview(pillLabel, insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14))

        let actionButton = AmuxButton(
            identifier: buttonId,
            label: "\(buttonTitle) \(name)",
            style: .control,
            design: design,
            content: pill
        )
        actionButton.isEnabled = buttonEnabled
        actionButton.setContentHuggingPriority(.required, for: .horizontal)
        actionButton.setContentCompressionResistancePriority(.required, for: .horizontal)
        actionButton.onTap = buttonAction

        let outer = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 14),
            arrangedSubviews: [rowButton, actionButton]
        )
        addPinnedSubview(outer)
    }

    private static func glyph(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .linux: .server
        case .ios, .android: .phone
        case .windows, .macos, .unspecified, nil: .desktop
        }
    }
}

// MARK: - Account Disc Image Renderer (UIMenu icons)

/// Renders circular 32×32 account icons for the native `UIMenu` using UIKit's
/// `UIGraphicsImageRenderer`, caching downloaded profile pictures.
@MainActor
private final class AccountDiscCache {
    /// The widest image the bar still sets in its 44-point circle; past this
    /// the glass widens into a capsule.
    static let size: CGFloat = 32

    private struct DrawnKey: Equatable {
        let initials: String
        let picture: URL?
        let signedIn: Bool
        let style: UIUserInterfaceStyle
    }

    private var drawn: [ByteKey: (key: DrawnKey, image: UIImage)] = [:]

    func hasAttempted(_ url: URL) -> Bool {
        AccountPictureCache.shared.hasAttempted(url)
    }

    func hasImage(for url: URL) -> Bool {
        AccountPictureCache.shared.image(for: url) != nil
    }

    func load(_ urls: [URL]) async -> Bool {
        var loadedAny = false
        for url in urls where !AccountPictureCache.shared.hasAttempted(url) {
            if await AccountPictureCache.shared.load(url) != nil {
                loadedAny = true
            }
        }
        return loadedAny
    }

    func image(for line: ProfileLine, design: Design, traits: UITraitCollection) -> UIImage {
        let url = line.pictureURL
        let picture = url.flatMap { AccountPictureCache.shared.image(for: $0) }
        let key = DrawnKey(
            initials: InitialsDiscView.initials(of: line.displayName),
            picture: picture == nil ? nil : url,
            signedIn: line.isSignedIn,
            style: traits.userInterfaceStyle
        )
        if let cached = drawn[line.profile], cached.key == key {
            return cached.image
        }

        let side = Self.size
        let rect = CGRect(origin: .zero, size: CGSize(width: side, height: side))
        let format = UIGraphicsImageRendererFormat()
        format.opaque = false
        let renderer = UIGraphicsImageRenderer(size: rect.size, format: format)
        let rendered = renderer.image { context in
            let cg = context.cgContext
            cg.saveGState()
            if !key.signedIn {
                cg.setAlpha(0.5)
            }
            UIBezierPath(ovalIn: rect).addClip()
            if let picture {
                let scale = max(side / max(picture.size.width, 1), side / max(picture.size.height, 1))
                let drawSize = CGSize(width: picture.size.width * scale, height: picture.size.height * scale)
                let drawRect = CGRect(
                    x: (side - drawSize.width) / 2,
                    y: (side - drawSize.height) / 2,
                    width: drawSize.width,
                    height: drawSize.height
                )
                picture.draw(in: drawRect)
            } else {
                design.accent.uiColor.resolvedColor(with: traits).setFill()
                cg.fill(rect)
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: UIFont.systemFont(ofSize: 13, weight: .semibold),
                    .foregroundColor: design.onAccent.uiColor.resolvedColor(with: traits),
                ]
                let text = NSAttributedString(string: key.initials, attributes: attrs)
                let textSize = text.size()
                text.draw(at: CGPoint(
                    x: (side - textSize.width) / 2,
                    y: (side - textSize.height) / 2
                ))
            }
            cg.restoreGState()
        }.withRenderingMode(.alwaysOriginal)

        drawn[line.profile] = (key, rendered)
        return rendered
    }
}
