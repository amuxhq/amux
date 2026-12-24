import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// The devices agents run on, as the core's list places them: the paired
/// ones, the ones ready to pair, and one row for the ones put out of sight.
///
/// Each row says what the device is and how this phone is reaching it,
/// because that explains latency a person would otherwise blame on the app:
/// a relay hop feels different from a link on the same desk. One that cannot
/// be reached says since when, or why.
public final class HostsTabController: AmuxViewController, UICollectionViewDelegate {
    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private var showsIgnored: Bool

    /// Optional override for presenting/dismissing `HostPageController`. When
    /// `nil` (the default), `HostsTabController` reconciles `HostPageController`
    /// directly on its `navigationController` stack.
    public var onOpenHost: ((ByteKey?) -> Void)?

    private enum Section: Hashable, Sendable {
        case banners
        case paired
        case ready
        case ignored
    }

    private enum Item: Hashable, Sendable {
        case localNetworkRefused
        case awayCallout
        case paired(ByteKey)
        case ready(ByteKey)
        case ignoredHeader
        case ignored(ByteKey)
    }

    private let largeSubtitleView: LargeSubtitleView
    private lazy var collectionView: UICollectionView = {
        let view = UICollectionView(frame: .zero, collectionViewLayout: makeLayout())
        view.translatesAutoresizingMaskIntoConstraints = false
        view.backgroundColor = .clear
        view.showsVerticalScrollIndicator = false
        view.allowsSelection = false
        view.contentInset = UIEdgeInsets(top: 0, left: 0, bottom: 80, right: 0)
        view.delegate = self
        return view
    }()
    private var dataSource: UICollectionViewDiffableDataSource<Section, Item>?

    private let emptyScrollView = UIScrollView()
    private let emptyStack = VStackView(spacing: 18, alignment: .fill)

    // Snapshot / cell state read by cell registrations
    private var currentRows: [ByteKey: AmuxAppCore.DeviceRow] = [:]
    private var currentNow: Date = Date()
    private var currentRefusedOffer: AmuxAppCore.Offer?
    private var currentRefusedHeading: Bool = false
    private var currentAwayDevice: AmuxAppCore.DeviceRow?
    private var currentReadyCount: Int = 0
    private var currentIgnoredCount: Int = 0

    // Diffing bookkeeping
    private var lastRenderedRows: [ByteKey: AmuxAppCore.DeviceRow] = [:]
    private var lastRenderedMinute: Int?
    private var lastRefusedOffer: AmuxAppCore.Offer?
    private var lastRefusedHeading: Bool = false
    private var lastAwayDevice: AmuxAppCore.DeviceRow?
    private var lastReadyCount: Int = 0
    private var lastIgnoredCount: Int = 0
    private var lastShowsIgnored: Bool = false
    private var hasAppliedListSnapshot = false

    private var lastEmptySight: Sight?
    private var hasRenderedEmpty = false
    private var lastSubtitle: String?

    // Open-host navigation reconciliation
    private weak var pushedHostController: HostPageController?
    private var pushedHost: ByteKey?
    private var lastReportedOpen: ByteKey?

    // Problem alert reconciliation
    private weak var presentedProblemAlert: UIAlertController?
    private var presentedProblem: DevicesProblem?

    nonisolated(unsafe) private var minuteTimer: Timer?

    public init(
        mirror: PhoneMirror,
        phone: PhoneDoing,
        design: Design = .app,
        showsIgnored: Bool = false
    ) {
        self.mirror = mirror
        self.phone = phone
        self.showsIgnored = showsIgnored
        self.lastShowsIgnored = showsIgnored
        self.largeSubtitleView = LargeSubtitleView(identifier: "hosts.subtitle", design: design)
        super.init(design: design)
        navigationItem.title = String(localized: "Devices")
        navigationItem.largeTitleDisplayMode = .always
        navigationItem.largeSubtitleView = largeSubtitleView
    }

    deinit {
        minuteTimer?.invalidate()
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        // A screen is a container of the things on it, not a name for all of
        // them. Keeping isAccessibilityElement = false lets VoiceOver and
        // VisibleTree reach both the screen identifier and every child control.
        view.isAccessibilityElement = false
        view.accessibilityIdentifier = "hosts"

        configureDataSource()
        view.addPinnedSubview(collectionView)
        setContentScrollView(collectionView, for: [.top, .bottom])

        emptyScrollView.translatesAutoresizingMaskIntoConstraints = false
        emptyScrollView.showsVerticalScrollIndicator = false
        emptyScrollView.alwaysBounceVertical = true
        emptyScrollView.backgroundColor = .clear
        emptyScrollView.isHidden = true
        view.addPinnedSubview(emptyScrollView)

        emptyStack.isLayoutMarginsRelativeArrangement = true
        emptyStack.directionalLayoutMargins = NSDirectionalEdgeInsets(
            top: 30,
            leading: design.metrics.gutter,
            bottom: 120,
            trailing: design.metrics.gutter
        )
        emptyScrollView.addSubview(emptyStack)
        NSLayoutConstraint.activate([
            emptyStack.topAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.topAnchor),
            emptyStack.bottomAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.bottomAnchor),
            emptyStack.leadingAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.leadingAnchor),
            emptyStack.trailingAnchor.constraint(equalTo: emptyScrollView.contentLayoutGuide.trailingAnchor),
            emptyStack.widthAnchor.constraint(equalTo: emptyScrollView.frameLayoutGuide.widthAnchor),
        ])

        setNeedsUpdateProperties()
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        navigationController?.navigationBar.prefersLargeTitles = true
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        startMinuteTimerIfNeeded()
        if pushedHostController?.navigationController == nil {
            pushedHost = nil
            pushedHostController = nil
        }
        reconcileOpenHost(mirror.shared.pages.devices?.open)
        reconcileProblemAlert(mirror.shared.pages.devices?.problem)
    }

    public override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        minuteTimer?.invalidate()
        minuteTimer = nil
    }

    public override func updateProperties() {
        super.updateProperties()
        let devices = mirror.shared.pages.devices
        let network = mirror.shared.pages.network
        _ = mirror.shared.pages.devicesAround
        let now = AmuxEnvironment.current.photographedAt ?? Date()
        _ = AmuxEnvironment.current.motionDisabled

        let rows = devices?.rows ?? []
        let paired = rows.filter { $0.place == .paired }
        let ready = rows.filter { $0.place == .ready }
        let ignored = rows.filter { $0.place == .ignored }
        let sub = subtitle(paired)

        updateSubtitle(sub)
        view.accessibilityValue = sub

        if let devices, !devices.loading, paired.isEmpty, ready.isEmpty, ignored.isEmpty {
            collectionView.isHidden = true
            emptyScrollView.isHidden = false
            setContentScrollView(emptyScrollView, for: [.top, .bottom])
            updateEmpty(network: network)
        } else if devices != nil {
            emptyScrollView.isHidden = true
            collectionView.isHidden = false
            setContentScrollView(collectionView, for: [.top, .bottom])
            updateList(paired: paired, ready: ready, ignored: ignored, network: network, now: now)
        } else {
            emptyScrollView.isHidden = true
            collectionView.isHidden = true
        }

        reconcileProblemAlert(devices?.problem)
        reconcileOpenHost(devices?.open)
    }

    private func startMinuteTimerIfNeeded() {
        minuteTimer?.invalidate()
        minuteTimer = nil
        guard !AmuxEnvironment.current.photographed else { return }
        minuteTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.setNeedsUpdateProperties()
            }
        }
    }

    private func updateSubtitle(_ sub: String) {
        guard sub != lastSubtitle else { return }
        lastSubtitle = sub
        navigationItem.subtitle = sub.isEmpty ? nil : sub
        largeSubtitleView.text = sub
        navigationController?.navigationBar.setNeedsLayout()
    }

    /// "2 reachable · 1 needs Pro · 2 offline", and only the parts that are
    /// true.
    ///
    /// Reachable counts the devices something can actually be started on. One
    /// that needs Pro is counted apart rather than folded into either: it is
    /// not reachable, and calling it offline would claim it is not there.
    private func subtitle(_ paired: [AmuxAppCore.DeviceRow]) -> String {
        guard !paired.isEmpty else { return "" }
        // One still being dialled as the app comes forward counts as
        // reachable, as it was when the app was put away, rather than
        // dropping to offline for the moment the dial takes.
        let reachable = paired.count { $0.reach.online || $0.line == .connecting }
        let away = paired.count { $0.line == .away }
        let lost = paired.count - reachable - away
        var parts: [String] = []
        if reachable > 0 { parts.append(String(localized: "\(reachable) reachable")) }
        if away > 0 { parts.append(away == 1 ? String(localized: "1 needs Pro") : String(localized: "\(away) need Pro")) }
        if lost > 0 { parts.append(String(localized: "\(lost) offline")) }
        return parts.joined(separator: " · ")
    }

    // MARK: - Collection view layout & data source

    private func makeLayout() -> UICollectionViewLayout {
        UICollectionViewCompositionalLayout { [weak self] sectionIndex, layoutEnvironment in
            guard let self,
                  let sectionKind = self.dataSource?.sectionIdentifier(for: sectionIndex)
            else {
                let config = UICollectionLayoutListConfiguration(appearance: .insetGrouped)
                return NSCollectionLayoutSection.list(using: config, layoutEnvironment: layoutEnvironment)
            }
            switch sectionKind {
            case .banners:
                var config = UICollectionLayoutListConfiguration(appearance: .plain)
                config.backgroundColor = .clear
                config.showsSeparators = false
                let section = NSCollectionLayoutSection.list(using: config, layoutEnvironment: layoutEnvironment)
                section.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 0, bottom: 12, trailing: 0)
                section.interGroupSpacing = 12
                return section

            case .paired, .ready, .ignored:
                var config = UICollectionLayoutListConfiguration(appearance: .insetGrouped)
                config.backgroundColor = .clear
                config.showsSeparators = true
                config.separatorConfiguration.color = self.design.hairline.uiColor
                config.separatorConfiguration.bottomSeparatorInsets = NSDirectionalEdgeInsets(
                    top: 0, leading: 47, bottom: 0, trailing: 0
                )
                if sectionKind == .ready {
                    config.headerMode = .supplementary
                    config.trailingSwipeActionsConfigurationProvider = { [weak self] indexPath in
                        self?.trailingSwipeActions(at: indexPath)
                    }
                }
                let section = NSCollectionLayoutSection.list(using: config, layoutEnvironment: layoutEnvironment)
                section.contentInsets = NSDirectionalEdgeInsets(
                    top: sectionKind == .paired ? 6 : 10,
                    leading: self.design.metrics.gutter,
                    bottom: 10,
                    trailing: self.design.metrics.gutter
                )
                return section
            }
        }
    }

    private func configureDataSource() {
        let deviceCellRegistration = UICollectionView.CellRegistration<DeviceRowCell, Item> { [weak self] cell, _, item in
            guard let self else { return }
            cell.backgroundConfiguration = self.groupedCellBackground()
            switch item {
            case .paired(let host):
                guard let device = self.currentRows[host] else { return }
                cell.configure(
                    row: device,
                    now: self.currentNow,
                    onHome: false,
                    end: .opens(new: device.new),
                    design: self.design
                ) { [weak self] in
                    self?.phone.press(device.open)
                }
            case .ready(let host):
                guard let device = self.currentRows[host] else { return }
                let customActions: [UIAccessibilityCustomAction]
                if device.ignore.shown {
                    customActions = [
                        UIAccessibilityCustomAction(name: String(localized: "Ignore")) { [weak self] _ in
                            self?.phone.press(device.ignore)
                            return true
                        }
                    ]
                } else {
                    customActions = []
                }
                cell.configure(
                    row: device,
                    now: self.currentNow,
                    onHome: false,
                    end: DeviceRowView.offer(device, onHome: false, phone: self.phone),
                    customActions: customActions,
                    design: self.design
                ) { [weak self] in
                    self?.phone.press(device.open)
                }
            case .ignored(let host):
                guard let device = self.currentRows[host] else { return }
                cell.configure(
                    row: device,
                    now: self.currentNow,
                    onHome: false,
                    end: .button(
                        String(localized: "Restore"),
                        identifier: "hosts.restore.\(KeyText.host(device.host))",
                        enabled: device.restore.ready != nil
                    ) { [weak self] in
                        self?.phone.press(device.restore)
                    },
                    design: self.design
                ) { [weak self] in
                    self?.phone.press(device.open)
                }
            default:
                break
            }
        }

        let ignoredHeaderRegistration = UICollectionView.CellRegistration<IgnoredHeaderCell, Item> { [weak self] cell, _, _ in
            guard let self else { return }
            cell.backgroundConfiguration = self.groupedCellBackground()
            cell.configure(
                count: self.currentIgnoredCount,
                expanded: self.showsIgnored,
                design: self.design
            ) { [weak self] in
                self?.toggleIgnored()
            }
        }

        let bannerCellRegistration = UICollectionView.CellRegistration<BannerHostCell, Item> { [weak self] cell, _, item in
            guard let self else { return }
            cell.backgroundConfiguration = .clear()
            switch item {
            case .localNetworkRefused:
                guard let openSettings = self.currentRefusedOffer else { return }
                let refused = LocalNetworkRefusedView(
                    heading: self.currentRefusedHeading,
                    identifier: "hosts.localNetwork",
                    design: self.design
                ) { [weak self] in
                    self?.phone.press(openSettings)
                }
                cell.setHostedView(
                    refused,
                    insets: UIEdgeInsets(top: 0, left: self.design.metrics.gutter, bottom: 0, right: self.design.metrics.gutter)
                )
            case .awayCallout:
                guard let away = self.currentAwayDevice else { return }
                let strip = CalloutStripView(design: self.design)
                strip.update(callouts: [self.awayCalloutItem(for: away)])
                cell.setHostedView(strip, insets: .zero)
            default:
                break
            }
        }

        let readyHeaderRegistration = UICollectionView.SupplementaryRegistration<ReadyHeaderView>(
            elementKind: UICollectionView.elementKindSectionHeader
        ) { [weak self] header, _, _ in
            guard let self else { return }
            header.configure(count: self.currentReadyCount, design: self.design)
        }

        let source = UICollectionViewDiffableDataSource<Section, Item>(collectionView: collectionView) {
            collectionView, indexPath, item in
            switch item {
            case .localNetworkRefused, .awayCallout:
                collectionView.dequeueConfiguredReusableCell(using: bannerCellRegistration, for: indexPath, item: item)
            case .ignoredHeader:
                collectionView.dequeueConfiguredReusableCell(using: ignoredHeaderRegistration, for: indexPath, item: item)
            case .paired, .ready, .ignored:
                collectionView.dequeueConfiguredReusableCell(using: deviceCellRegistration, for: indexPath, item: item)
            }
        }

        source.supplementaryViewProvider = { collectionView, _, indexPath in
            collectionView.dequeueConfiguredReusableSupplementary(using: readyHeaderRegistration, for: indexPath)
        }
        dataSource = source
    }

    private func groupedCellBackground() -> UIBackgroundConfiguration {
        var bg = UIBackgroundConfiguration.listCell()
        bg.backgroundColor = design.raised.uiColor
        return bg
    }

    private func trailingSwipeActions(at indexPath: IndexPath) -> UISwipeActionsConfiguration? {
        guard case .ready(let host)? = dataSource?.itemIdentifier(for: indexPath),
              let device = currentRows[host],
              device.ignore.shown
        else { return nil }
        let ignore = UIContextualAction(style: .normal, title: String(localized: "Ignore")) { [weak self] _, _, completion in
            self?.phone.press(device.ignore)
            completion(true)
        }
        ignore.image = AmuxIcon.ban.uiImage(size: 18)
        ignore.backgroundColor = .systemGray
        let config = UISwipeActionsConfiguration(actions: [ignore])
        config.performsFirstActionWithFullSwipe = true
        return config
    }

    public func collectionView(
        _ collectionView: UICollectionView,
        contextMenuConfigurationForItemsAt indexPaths: [IndexPath],
        point: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let indexPath = indexPaths.first,
              case .ready(let host)? = dataSource?.itemIdentifier(for: indexPath),
              let device = currentRows[host],
              device.ignore.shown
        else { return nil }
        let key = KeyText.host(host)
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            let ignoreAction = UIAction(
                title: String(localized: "Ignore"),
                image: AmuxIcon.ban.uiImage(size: 18)
            ) { [weak self] _ in
                self?.phone.press(device.ignore)
            }
            ignoreAction.accessibilityIdentifier = "hosts.ignore.\(key)"
            return UIMenu(children: [ignoreAction])
        }
    }

    private func toggleIgnored() {
        showsIgnored.toggle()
        setNeedsUpdateProperties()
    }

    private func updateList(
        paired: [AmuxAppCore.DeviceRow],
        ready: [AmuxAppCore.DeviceRow],
        ignored: [AmuxAppCore.DeviceRow],
        network: NetworkView?,
        now: Date
    ) {
        let previousRows = lastRenderedRows
        let previousMinute = lastRenderedMinute
        let previousRefusedOffer = lastRefusedOffer
        let previousRefusedHeading = lastRefusedHeading
        let previousAway = lastAwayDevice
        let previousReadyCount = lastReadyCount
        let previousIgnoredCount = lastIgnoredCount
        let previousShowsIgnored = lastShowsIgnored

        let minute = Int(now.timeIntervalSince1970 / 60)
        var rowMap: [ByteKey: AmuxAppCore.DeviceRow] = [:]
        for row in paired { rowMap[row.host] = row }
        for row in ready { rowMap[row.host] = row }
        for row in ignored { rowMap[row.host] = row }

        let refusedOffer: AmuxAppCore.Offer? =
            if case .refused(let openSettings)? = network?.sight { openSettings } else { nil }
        let refusedHeading = paired.isEmpty
        let awayDevice = paired.first(where: { $0.line == .away })

        currentRows = rowMap
        currentNow = now
        currentRefusedOffer = refusedOffer
        currentRefusedHeading = refusedHeading
        currentAwayDevice = awayDevice
        currentReadyCount = ready.count
        currentIgnoredCount = ignored.count

        var snapshot = NSDiffableDataSourceSnapshot<Section, Item>()

        // Banners first, because refusal explains a short list and away
        // explains why a paired device needs Pro.
        var bannerItems: [Item] = []
        if refusedOffer != nil { bannerItems.append(.localNetworkRefused) }
        if awayDevice != nil { bannerItems.append(.awayCallout) }
        if !bannerItems.isEmpty {
            snapshot.appendSections([.banners])
            snapshot.appendItems(bannerItems, toSection: .banners)
        }

        if !paired.isEmpty {
            snapshot.appendSections([.paired])
            snapshot.appendItems(paired.map { .paired($0.host) }, toSection: .paired)
        }
        if !ready.isEmpty {
            snapshot.appendSections([.ready])
            snapshot.appendItems(ready.map { .ready($0.host) }, toSection: .ready)
        }
        if !ignored.isEmpty {
            snapshot.appendSections([.ignored])
            var items: [Item] = [.ignoredHeader]
            if showsIgnored {
                items.append(contentsOf: ignored.map { .ignored($0.host) })
            }
            snapshot.appendItems(items, toSection: .ignored)
        }

        guard let dataSource else { return }
        let oldSnapshot = dataSource.snapshot()
        let oldItems = Set(oldSnapshot.itemIdentifiers)
        var toReconfigure: [Item] = []

        if oldItems.contains(.localNetworkRefused), snapshot.itemIdentifiers.contains(.localNetworkRefused),
           refusedOffer != previousRefusedOffer || refusedHeading != previousRefusedHeading {
            toReconfigure.append(.localNetworkRefused)
        }
        if oldItems.contains(.awayCallout), snapshot.itemIdentifiers.contains(.awayCallout),
           awayDevice != previousAway {
            toReconfigure.append(.awayCallout)
        }
        if oldItems.contains(.ignoredHeader), snapshot.itemIdentifiers.contains(.ignoredHeader),
           ignored.count != previousIgnoredCount || showsIgnored != previousShowsIgnored {
            toReconfigure.append(.ignoredHeader)
        }

        let minuteChanged = previousMinute != minute
        for item in snapshot.itemIdentifiers where oldItems.contains(item) {
            let host: ByteKey? = switch item {
            case .paired(let h), .ready(let h), .ignored(let h): h
            default: nil
            }
            if let host, minuteChanged || previousRows[host] != rowMap[host] {
                toReconfigure.append(item)
            }
        }
        let structuralChanged = oldSnapshot.sectionIdentifiers != snapshot.sectionIdentifiers
            || oldSnapshot.itemIdentifiers != snapshot.itemIdentifiers
        guard !hasAppliedListSnapshot || structuralChanged || !toReconfigure.isEmpty else { return }
        if !toReconfigure.isEmpty {
            snapshot.reconfigureItems(toReconfigure)
        }

        let animate = hasAppliedListSnapshot && !AmuxEnvironment.current.motionDisabled
        hasAppliedListSnapshot = true
        lastRenderedRows = rowMap
        lastRenderedMinute = minute
        lastRefusedOffer = refusedOffer
        lastRefusedHeading = refusedHeading
        lastAwayDevice = awayDevice
        lastReadyCount = ready.count
        lastIgnoredCount = ignored.count
        lastShowsIgnored = showsIgnored

        dataSource.apply(snapshot, animatingDifferences: animate)

        if ready.count != previousReadyCount,
           let sectionIdx = snapshot.indexOfSection(.ready),
           let header = collectionView.supplementaryView(
               forElementKind: UICollectionView.elementKindSectionHeader,
               at: IndexPath(item: 0, section: sectionIdx)
           ) as? ReadyHeaderView {
            header.configure(count: ready.count, design: design)
        }
    }

    /// A paired device only a paid plan reaches, with the subscription that
    /// reaches it, as the Agents list offers it.
    private func awayCalloutItem(for away: AmuxAppCore.DeviceRow) -> CalloutItem {
        CalloutItem(
            id: "subscribe",
            glyph: .userX,
            title: String(localized: "\(PlaceNames.host(away.name)) is away"),
            detail: String(localized: "Relayed connections need Pro"),
            button: String(localized: "Subscribe"),
            identifier: "hosts.subscribe"
        ) { [weak self] in
            guard let self else { return }
            if away.getPro.ready != nil {
                self.phone.press(away.getPro)
            } else {
                self.phone.send(.open(.pro))
            }
        }
    }

    // MARK: - Empty state

    /// Nothing paired and nothing found, drawn as the agent list's first run
    /// is. It is not an error and it is not a failure of this phone: amux is
    /// free on the network it is on, and what has not happened yet is a host
    /// running there.
    private func updateEmpty(network: NetworkView?) {
        let sight = network?.sight
        if hasRenderedEmpty && sight == lastEmptySight { return }
        hasRenderedEmpty = true
        lastEmptySight = sight

        for subview in emptyStack.arrangedSubviews {
            emptyStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }

        switch sight {
        case .refused(let openSettings)?:
            let refused = LocalNetworkRefusedView(
                heading: true,
                identifier: "hosts.localNetwork",
                design: design
            ) { [weak self] in
                self?.phone.press(openSettings)
            }
            emptyStack.addArrangedSubview(refused)

        case .noNetwork(let openSettings)?:
            var items: [UIView] = [
                AmuxLabel(String(localized: "No Wi-Fi connection"), role: .screenTitle, ink: design.ink, design: design),
                ExplainLabel(
                    String(localized: "Connect to Wi-Fi so amux can find devices on your local network."),
                    design: design
                ),
            ]
            if openSettings.shown {
                items.append(
                    ActionButton(
                        String(localized: "Open Settings"),
                        kind: .outline,
                        fill: false,
                        identifier: "hosts.localNetwork.settings",
                        accessibilityLabel: String(localized: "Open Settings"),
                        design: design
                    ) { [weak self] in
                        self?.phone.press(openSettings)
                    }
                )
            }
            emptyStack.addArrangedSubview(VStackView(spacing: 10, alignment: .leading, arrangedSubviews: items))

        case .failed(let lookAgain)?:
            var items: [UIView] = [
                AmuxLabel(String(localized: "amux can’t see this network"), role: .screenTitle, ink: design.ink, design: design),
                ExplainLabel(
                    String(localized: "Searching the local network failed. Try again."),
                    design: design
                ),
            ]
            if lookAgain.shown {
                items.append(
                    ActionButton(
                        String(localized: "Try Again"),
                        kind: .outline,
                        fill: false,
                        identifier: "hosts.localNetwork.retry",
                        accessibilityLabel: String(localized: "Try Again"),
                        design: design
                    ) { [weak self] in
                        self?.phone.press(lookAgain)
                    }
                )
            }
            emptyStack.addArrangedSubview(VStackView(spacing: 10, alignment: .leading, arrangedSubviews: items))

        case .unexplained(let look)?:
            emptyStack.addArrangedSubview(makeNoDevicesHeader())
            emptyStack.addArrangedSubview(
                LocalNetworkPrimerView(identifier: "hosts.localNetwork", design: design) { [weak self] in
                    self?.phone.press(look)
                }
            )

        case .looking?, nil:
            emptyStack.addArrangedSubview(makeNoDevicesHeader())
        }

        let hint = PairingHintView(design: design)
        hint.accessibilityIdentifier = "hosts.empty.howToPair"
        emptyStack.addArrangedSubview(hint)
    }

    private func makeNoDevicesHeader() -> UIView {
        let title = AmuxLabel(String(localized: "No devices yet"), role: .screenTitle, ink: design.ink, design: design)
        title.accessibilityIdentifier = "hosts.empty"
        title.accessibilityValue = "No devices yet"
        let explain = ExplainLabel(
            String(localized: "A device running amux on this network appears here, ready to pair."),
            design: design
        )
        return VStackView(spacing: 8, alignment: .leading, arrangedSubviews: [title, explain])
    }

    // MARK: - Problem alert & HostPage navigation reconciliation

    private func reconcileProblemAlert(_ problem: DevicesProblem?) {
        if problem == presentedProblem {
            if problem != nil && presentedProblemAlert?.presentingViewController == nil {
                presentedProblemAlert = nil
                presentedProblem = nil
            } else {
                return
            }
        }
        let animated = !AmuxEnvironment.current.motionDisabled
        if let existing = presentedProblemAlert {
            presentedProblemAlert = nil
            presentedProblem = nil
            existing.dismiss(animated: animated) { [weak self] in
                guard let self else { return }
                self.reconcileProblemAlert(self.mirror.shared.pages.devices?.problem)
            }
            return
        }
        guard let problem, viewIfLoaded?.window != nil else { return }
        let alert = UIAlertController(
            title: problem.name,
            message: PhoneNoticeWords.notTaken(problem.why),
            preferredStyle: .alert
        )
        let ok = UIAlertAction(title: String(localized: "OK"), style: .cancel) { [weak self] _ in
            self?.presentedProblemAlert = nil
            self?.presentedProblem = nil
            self?.phone.press(problem.putAway)
        }
        alert.addAction(ok)
        presentedProblemAlert = alert
        presentedProblem = problem
        present(alert, animated: animated)
    }

    private func reconcileOpenHost(_ open: ByteKey?) {
        if let onOpenHost {
            guard open != lastReportedOpen else { return }
            lastReportedOpen = open
            onOpenHost(open)
            return
        }

        if let screen = parent as? DrawnPageScreen {
            if open != lastReportedOpen { screen.setNeedsUpdateProperties() }
            lastReportedOpen = open
            return
        }

        guard let nav = navigationController else { return }
        let animated = !AmuxEnvironment.current.motionDisabled

        if let open {
            if pushedHost == open,
               let existing = pushedHostController,
               existing.navigationController === nav {
                return
            }
            pushedHostController?.isProgrammaticPop = true
            let page = HostPageController(
                mirror: mirror,
                host: open,
                phone: phone,
                close: { [weak self] in
                    guard let self, let devices = self.mirror.shared.pages.devices else { return }
                    self.phone.press(devices.addDevice)
                },
                design: design
            )
            pushedHost = open
            pushedHostController = page
            if nav.topViewController === self {
                nav.pushViewController(page, animated: animated)
            } else if let idx = nav.viewControllers.firstIndex(of: self) {
                var vcs = Array(nav.viewControllers[...idx])
                vcs.append(page)
                nav.setViewControllers(vcs, animated: animated)
            }
        } else {
            if let existing = pushedHostController, nav.viewControllers.contains(existing) {
                existing.isProgrammaticPop = true
                nav.popToViewController(self, animated: animated)
            }
            pushedHost = nil
            pushedHostController = nil
        }
    }
}

extension HostsTabController: DrawnPageOwner {
    /// The drawn page of the tab shows an open device itself.
    var back: (() -> Void)? {
        guard let devices = mirror.shared.pages.devices, devices.open != nil else { return nil }
        return { [phone] in phone.press(devices.addDevice) }
    }
}

// MARK: - DeviceRowView & Cells

/// One device on a list, driven by `AmuxAppCore.DeviceRow`: what it is, its
/// name, and how it stands with this phone, with the one thing there is to do
/// about it at the end of the row.
///
/// The Devices tab and the empty home screen draw the same row, so a device
/// found before anything is paired looks as it will once something is.
final class DeviceRowView: AmuxView {
    enum End {
        case opens(new: Bool)
        case button(String, identifier: String, enabled: Bool = true, act: @MainActor () -> Void)
    }

    private let outerStack = HStackView(spacing: 10, alignment: .center)
    private var trailingConstraint: NSLayoutConstraint?

    private let rowButton: AmuxButton
    private let rowStack: HStackView
    private let iconView: AmuxIconView
    private let nameLabel: AmuxLabel
    private let lineLabel: AmuxLabel
    private let newDot: NeedsYouDotView
    private let chevronView: AmuxIconView

    private var trailingButton: AmuxButton?
    private var trailingPillLabel: AmuxLabel?

    init(design: Design = .app) {
        self.iconView = AmuxIconView(.desktop, size: 20, tint: design.inkMuted.uiColor)
        self.nameLabel = AmuxLabel("", role: .identifier, ink: design.ink, lines: 1, design: design)
        self.lineLabel = AmuxLabel("", role: .detail, ink: design.inkMuted, design: design)
        self.newDot = NeedsYouDotView(design: design)
        self.chevronView = AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor)
        self.rowButton = AmuxButton(identifier: "", label: "", style: .push, design: design)

        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: 22)
        iconSlot.addSubview(iconView)
        iconView.center(in: iconSlot)

        nameLabel.lineBreakMode = .byTruncatingTail
        nameLabel.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        lineLabel.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        let textStack = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: [nameLabel, lineLabel])
        textStack.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)

        let spacer = UIView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.fittingSizeLevel, for: .horizontal)
        spacer.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 6).isActive = true

        self.rowStack = HStackView(
            spacing: 11,
            alignment: .center,
            insets: UIEdgeInsets(top: 12, left: 14, bottom: 12, right: 14),
            arrangedSubviews: [iconSlot, textStack, spacer, newDot, chevronView]
        )

        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 44)

        rowButton.setContentHuggingPriority(.defaultLow, for: .horizontal)
        rowButton.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        rowButton.setContent(rowStack)
        outerStack.addArrangedSubview(rowButton)
        addSubview(outerStack)
        let trailing = outerStack.trailingAnchor.constraint(equalTo: trailingAnchor)
        trailingConstraint = trailing
        NSLayoutConstraint.activate([
            outerStack.topAnchor.constraint(equalTo: topAnchor),
            outerStack.bottomAnchor.constraint(equalTo: bottomAnchor),
            outerStack.leadingAnchor.constraint(equalTo: leadingAnchor),
            trailing,
        ])
    }

    func configure(
        row: AmuxAppCore.DeviceRow,
        now: Date,
        onHome: Bool = false,
        end: End,
        customActions: [UIAccessibilityCustomAction] = [],
        open: @escaping @MainActor () -> Void
    ) {
        let present: Bool = switch row.place {
        case .thisDevice, .ready: true
        case .paired: row.reach.online || row.line == .connecting
        case .ignored: false
        }
        let name = PlaceNames.host(row.name)
        let line = Self.line(row, now: now)
        let spoken = "\(name), \(line)"
        let opens: Bool = if case .opens = end { true } else { false }

        iconView.icon = Self.glyph(row.platform)
        iconView.tintColor = present ? design.inkMuted.uiColor : design.inkFaint.uiColor
        nameLabel.text = name
        nameLabel.ink = present ? design.ink : design.inkMuted
        lineLabel.text = line

        rowStack.directionalLayoutMargins = NSDirectionalEdgeInsets(
            top: 12, leading: 14, bottom: 12, trailing: opens ? 14 : 0
        )
        trailingConstraint?.constant = opens ? 0 : -14

        rowButton.accessibilityIdentifier = "\(onHome ? "home.device" : "hosts.row").\(KeyText.host(row.host))"
        rowButton.accessibilityLabel = spoken
        rowButton.accessibilityValue = row.line.name
        rowButton.accessibilityCustomActions = customActions.isEmpty ? nil : customActions
        rowButton.onTap = open

        switch end {
        case .opens(let isNew):
            newDot.isHidden = !isNew
            chevronView.isHidden = false
            trailingButton?.isHidden = true

        case .button(let title, let identifier, let enabled, let act):
            newDot.isHidden = true
            chevronView.isHidden = true
            let btn: AmuxButton
            let pillLabel: AmuxLabel
            if let existing = trailingButton, let existingLabel = trailingPillLabel {
                btn = existing
                pillLabel = existingLabel
                btn.isHidden = false
            } else {
                let pill = CapsulePillView(design: design)
                pill.backgroundColor = design.sunken.uiColor
                pill.constrainMinSize(height: 32)
                let label = AmuxLabel(title, role: .detail, ink: design.ink, weight: .semibold, lines: 1, design: design)
                pill.addPinnedSubview(label, insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14))
                let created = AmuxButton(
                    identifier: identifier,
                    label: "\(title) \(name)",
                    style: .control,
                    design: design,
                    content: pill
                )
                created.setContentHuggingPriority(.required, for: .horizontal)
                created.setContentCompressionResistancePriority(.required, for: .horizontal)
                outerStack.addArrangedSubview(created)
                trailingButton = created
                trailingPillLabel = label
                btn = created
                pillLabel = label
            }
            pillLabel.text = title
            btn.accessibilityIdentifier = identifier
            btn.accessibilityLabel = "\(title) \(name)"
            btn.isEnabled = enabled
            btn.onTap = act
        }
    }

    /// A row's second line: platform + status for paired devices, else the
    /// status alone.
    static func line(_ row: AmuxAppCore.DeviceRow, now: Date) -> String {
        DeviceWords.line(row, now: now)
    }

    static func glyph(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .linux: .server
        case .ios, .android: .phone
        case .windows, .macos, .unspecified, nil: .desktop
        }
    }

    /// What can be done with a device nobody paired: pair it, or, when only
    /// the relay reaches it and the plan does not carry that, subscribe.
    @MainActor
    static func offer(_ row: AmuxAppCore.DeviceRow, onHome: Bool = false, phone: PhoneDoing) -> End {
        let key = KeyText.host(row.host)
        if row.line == .needsPro {
            return .button(
                String(localized: "Get Pro"),
                identifier: "\(onHome ? "home" : "hosts").subscribe.\(key)"
            ) {
                if row.getPro.ready != nil {
                    phone.press(row.getPro)
                } else {
                    phone.send(.open(.pro))
                }
            }
        }
        return .button(
            String(localized: "Pair"),
            identifier: "\(onHome ? "home" : "hosts").pair.\(key)",
            enabled: row.pair.ready != nil
        ) {
            phone.press(row.pair)
        }
    }
}

final class DeviceRowCell: UICollectionViewListCell {
    private var rowView: DeviceRowView?

    func configure(
        row: AmuxAppCore.DeviceRow,
        now: Date,
        onHome: Bool = false,
        end: DeviceRowView.End,
        customActions: [UIAccessibilityCustomAction] = [],
        design: Design = .app,
        open: @escaping @MainActor () -> Void
    ) {
        let view: DeviceRowView
        if let existing = rowView {
            view = existing
        } else {
            view = DeviceRowView(design: design)
            contentView.addPinnedSubview(view)
            rowView = view
        }
        view.configure(
            row: row,
            now: now,
            onHome: onHome,
            end: end,
            customActions: customActions,
            open: open
        )
    }
}

private final class CapsulePillView: AmuxView {
    override func layoutSubviews() {
        super.layoutSubviews()
        layer.cornerRadius = bounds.height / 2
    }
}

private final class IgnoredHeaderCell: UICollectionViewListCell {
    private var button: AmuxButton?
    private var countLabel: AmuxLabel?
    private var chevronView: AmuxIconView?

    func configure(
        count: Int,
        expanded: Bool,
        design: Design,
        toggle: @escaping @MainActor () -> Void
    ) {
        if button == nil {
            let banIcon = AmuxIconView(.ban, size: 18, tint: design.inkFaint.uiColor)
            let iconSlot = UIView()
            iconSlot.translatesAutoresizingMaskIntoConstraints = false
            iconSlot.constrainSize(width: 22)
            iconSlot.addSubview(banIcon)
            banIcon.center(in: iconSlot)

            let title = AmuxLabel(String(localized: "Ignored"), role: .body, ink: design.inkMuted, design: design)
            title.setContentHuggingPriority(.defaultHigh, for: .horizontal)
            let spacer = UIView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.fittingSizeLevel, for: .horizontal)
            spacer.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 6).isActive = true

            let countLbl = AmuxLabel("\(count)", role: .body, ink: design.inkMuted, design: design)
            countLbl.setContentHuggingPriority(.required, for: .horizontal)
            countLbl.setContentCompressionResistancePriority(.required, for: .horizontal)
            let chevron = AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor)

            let rowStack = HStackView(
                spacing: 11,
                alignment: .center,
                insets: UIEdgeInsets(top: 12, left: 14, bottom: 12, right: 14),
                arrangedSubviews: [iconSlot, title, spacer, countLbl, chevron]
            )
            rowStack.constrainMinSize(height: 44)

            let btn = AmuxButton(
                identifier: "hosts.ignored",
                label: String(localized: "Ignored, \(count)"),
                style: .row(),
                design: design,
                content: rowStack
            )
            contentView.addPinnedSubview(btn)
            self.button = btn
            self.countLabel = countLbl
            self.chevronView = chevron
        }

        countLabel?.text = "\(count)"
        button?.accessibilityLabel = String(localized: "Ignored, \(count)")
        button?.accessibilityValue = "\(count)"
        button?.accessibilityHint = expanded ? String(localized: "Shown") : String(localized: "Hidden")
        button?.onTap = toggle

        let targetTransform = expanded ? CGAffineTransform(rotationAngle: .pi / 2) : .identity
        if let chevron = chevronView, chevron.transform != targetTransform {
            Motion.animateStandard {
                chevron.transform = targetTransform
            }
        }
    }
}

private final class ReadyHeaderView: UICollectionReusableView {
    private var label: AmuxLabel?

    func configure(count: Int, design: Design) {
        if label == nil {
            let lbl = AmuxLabel(
                String(localized: "Ready to pair"),
                role: .detail,
                ink: design.inkMuted,
                weight: .semibold,
                design: design
            )
            addPinnedSubview(lbl, insets: UIEdgeInsets(top: 8, left: 4, bottom: 6, right: 4))
            label = lbl
        }
        isAccessibilityElement = true
        accessibilityTraits = [.header]
        accessibilityIdentifier = "hosts.ready"
        accessibilityLabel = String(localized: "Ready to pair")
        accessibilityValue = "\(count)"
    }
}

private final class BannerHostCell: UICollectionViewListCell {
    private var hosted: UIView?

    func setHostedView(_ view: UIView, insets: UIEdgeInsets) {
        hosted?.removeFromSuperview()
        hosted = view
        contentView.addPinnedSubview(view, insets: insets)
    }
}
