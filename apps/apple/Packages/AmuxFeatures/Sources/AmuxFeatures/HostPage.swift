import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// One device, opened from its row: how this phone stands with it, and what
/// there is to do about that.
///
/// A paired one says when it was paired and last seen, what it runs, and its
/// coding tools, and can be unpaired: the last row, which asks first. One
/// nobody paired says why to pair it, with Ignore in plain sight.
public final class HostPageController: AmuxViewController {
    private let mirror: PhoneMirror
    public let host: ByteKey
    private let phone: PhoneDoing
    private let close: @MainActor () -> Void

    /// Set by `HostsTabController` right before popping programmatically so
    /// `viewDidDisappear` only emits `close()` on user-initiated pops.
    internal var isProgrammaticPop = false

    private enum BodyMode: Equatable {
        case none, gone, offered, content
    }

    private let contentContainer = UIView()
    private var bodyMode: BodyMode = .none
    private var contentScroll: UIScrollView?
    private var contentMainStack: VStackView?
    private var contentReachLabel: AmuxLabel?
    private var contentFactsGroup: RowGroupView?
    private var offeredReachLabel: AmuxLabel?
    private weak var revokeAnchorView: UIView?

    private var lastRenderedRow: AmuxAppCore.DeviceRow?
    private var lastRenderedWasNil = false
    private var lastRenderedMinute: Int?
    private var lastRenderedContentSize: UIContentSizeCategory?

    private enum PresentedDialog: Equatable {
        case confirm(UnpairQuestion)
        case failed(NotTaken)
    }

    private weak var presentedDialog: UIAlertController?
    private var presentedKind: PresentedDialog?
    private var pendingDialog: (row: AmuxAppCore.DeviceRow?, question: UnpairQuestion?, now: Date)?

    nonisolated(unsafe) private var minuteTimer: Timer?

    public init(
        mirror: PhoneMirror,
        host: ByteKey,
        phone: PhoneDoing,
        close: @escaping @MainActor () -> Void = {},
        design: Design = .app
    ) {
        self.mirror = mirror
        self.host = host
        self.phone = phone
        self.close = close
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    deinit {
        minuteTimer?.invalidate()
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        contentContainer.translatesAutoresizingMaskIntoConstraints = false
        view.addPinnedSubview(contentContainer)

        view.isAccessibilityElement = false
        view.accessibilityIdentifier = "host"

        setNeedsUpdateProperties()
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        startMinuteTimerIfNeeded()
        if let pending = pendingDialog {
            reconcileDialog(row: pending.row, question: pending.question, now: pending.now)
        }
    }

    public override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        minuteTimer?.invalidate()
        minuteTimer = nil
        if isMovingFromParent && !isProgrammaticPop {
            close()
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        lastRenderedContentSize = nil
        setNeedsUpdateProperties()
    }

    public override func updateProperties() {
        super.updateProperties()
        let devices = mirror.shared.pages.devices
        // The list beneath is not updated while this page covers it, so the
        // page itself goes once the core has closed it.
        if let devices, devices.open != host {
            isProgrammaticPop = popIfOnTop()
        }
        let row = devices?.rows.first(where: { $0.host == host })
        let unpairQuestion = devices?.unpair.flatMap { $0.host == host ? $0 : nil }
        let now = AmuxEnvironment.current.photographedAt ?? Date()
        _ = AmuxEnvironment.current.motionDisabled

        view.accessibilityValue = row?.name ?? ""

        let minute = Int(now.timeIntervalSince1970 / 60)
        let sizeCategory = traitCollection.preferredContentSizeCategory
        let onlyMinuteTicked = row != nil
            && !lastRenderedWasNil
            && lastRenderedRow == row
            && lastRenderedContentSize == sizeCategory
            && lastRenderedMinute != minute
        let needsRebuild: Bool
        if let row {
            needsRebuild =
                lastRenderedWasNil
                || lastRenderedRow != row
                || lastRenderedContentSize != sizeCategory
        } else {
            needsRebuild = !lastRenderedWasNil || contentContainer.subviews.isEmpty
        }

        if onlyMinuteTicked, let row {
            lastRenderedMinute = minute
            refreshTimeSensitiveLabels(row: row, now: now)
        } else if needsRebuild {
            lastRenderedRow = row
            lastRenderedWasNil = (row == nil)
            lastRenderedMinute = minute
            lastRenderedContentSize = sizeCategory
            rebuildBody(row: row, now: now)
        }

        pendingDialog = (row: row, question: unpairQuestion, now: now)
        reconcileDialog(row: row, question: unpairQuestion, now: now)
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

    // MARK: - Body rendering

    private func refreshTimeSensitiveLabels(row: AmuxAppCore.DeviceRow, now: Date) {
        switch bodyMode {
        case .offered:
            let reachText = [row.platform.name, DeviceWords.status(row, now: now)]
                .compactMap { $0 }
                .joined(separator: " · ")
            offeredReachLabel?.text = reachText
        case .content:
            contentReachLabel?.text = DeviceWords.status(row, now: now)
            if let factsGroup = contentFactsGroup {
                let facts = self.facts(row, now: now)
                factsGroup.setRows(facts.map { makeFactRow($0) })
            }
        case .none, .gone:
            break
        }
    }

    private func clearBodyContainer() {
        for subview in contentContainer.subviews {
            subview.removeFromSuperview()
        }
        contentScroll = nil
        contentMainStack = nil
        contentReachLabel = nil
        contentFactsGroup = nil
        offeredReachLabel = nil
        revokeAnchorView = nil
        bodyMode = .none
    }

    private func rebuildBody(row: AmuxAppCore.DeviceRow?, now: Date) {
        if let row, row.place == .ready || row.place == .ignored {
            clearBodyContainer()
            bodyMode = .offered
            buildOfferedView(row, now: now)
        } else if let row {
            if bodyMode != .content {
                clearBodyContainer()
                bodyMode = .content
                let scroll = makeScrollView()
                let mainStack = VStackView(
                    spacing: 18,
                    alignment: .fill,
                    insets: UIEdgeInsets(
                        top: 8, left: design.metrics.gutter, bottom: 40, right: design.metrics.gutter)
                )
                scroll.addSubview(mainStack)
                NSLayoutConstraint.activate([
                    mainStack.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
                    mainStack.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
                    mainStack.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
                    mainStack.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor),
                    mainStack.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor),
                ])
                contentContainer.addPinnedSubview(scroll)
                contentScroll = scroll
                contentMainStack = mainStack
            }
            populateContentView(row, now: now)
        } else {
            clearBodyContainer()
            bodyMode = .gone
            buildGoneView()
        }
    }

    private func buildGoneView() {
        let scroll = makeScrollView()
        contentContainer.addPinnedSubview(scroll)

        // Unpaired here or elsewhere, or gone from the network: it has left
        // the list this page was opened from.
        let explain = ExplainLabel(String(localized: "This device is no longer on your list."), design: design)
        explain.isAccessibilityElement = true
        explain.accessibilityIdentifier = "host.gone"

        scroll.addSubview(explain)
        NSLayoutConstraint.activate([
            explain.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor, constant: 8),
            explain.leadingAnchor.constraint(equalTo: scroll.frameLayoutGuide.leadingAnchor, constant: design.metrics.gutter),
            explain.trailingAnchor.constraint(equalTo: scroll.frameLayoutGuide.trailingAnchor, constant: -design.metrics.gutter),
            explain.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor, constant: -40),
        ])
    }

    /// A device nobody paired: what it is, what pairing gives, and the two
    /// things to do with it.
    private func buildOfferedView(_ row: AmuxAppCore.DeviceRow, now: Date) {
        let name = PlaceNames.host(row.name)

        let tile = UIView()
        tile.translatesAutoresizingMaskIntoConstraints = false
        tile.backgroundColor = design.sunken.uiColor
        tile.layer.cornerRadius = 20
        tile.layer.cornerCurve = .continuous
        tile.isAccessibilityElement = false
        tile.constrainSize(width: 68, height: 68)
        let icon = AmuxIconView(DeviceRowView.glyph(row.platform), size: 30, tint: design.ink.uiColor)
        tile.addSubview(icon)
        icon.center(in: tile)

        let nameLabel = AmuxLabel(name, role: .screenTitle, ink: design.ink, alignment: .center, design: design)
        nameLabel.accessibilityIdentifier = "host.name"
        nameLabel.accessibilityValue = name

        let reachText = [row.platform.name, DeviceWords.status(row, now: now)]
            .compactMap { $0 }
            .joined(separator: " · ")
        let reachLabel = AmuxLabel(reachText, role: .detail, ink: design.inkMuted, alignment: .center, design: design)
        reachLabel.accessibilityIdentifier = "host.reach"
        reachLabel.accessibilityValue = row.line.name
        offeredReachLabel = reachLabel

        let meaningText = row.line == .needsPro
            ? String(localized: "Only a relayed connection reaches it, and relayed connections need Pro.")
            : String(localized: "Pair to see its agents here and start new ones on it.")
        let meaningLabel = AmuxLabel(meaningText, role: .body, ink: design.inkMuted, alignment: .center, design: design)
        meaningLabel.accessibilityIdentifier = "host.meaning"

        let middleStack = VStackView(
            spacing: 12,
            alignment: .center,
            arrangedSubviews: [tile, nameLabel, reachLabel, meaningLabel]
        )

        var buttons: [UIView] = []
        if row.restore.shown {
            let restoreBtn = ActionButton(
                String(localized: "Restore"),
                kind: .primary,
                fill: true,
                identifier: "host.restore",
                accessibilityLabel: String(localized: "Restore"),
                design: design
            ) { [weak self] in
                self?.phone.press(row.restore)
            }
            restoreBtn.setEnabled(row.restore.ready != nil)
            buttons.append(restoreBtn)
        } else {
            if row.line == .needsPro {
                let proBtn = ActionButton(
                    String(localized: "Get Pro"),
                    kind: .primary,
                    fill: true,
                    identifier: "host.subscribe",
                    accessibilityLabel: String(localized: "Get Pro"),
                    design: design
                ) { [weak self] in
                    guard let self else { return }
                    if row.getPro.ready != nil {
                        self.phone.press(row.getPro)
                    } else {
                        self.phone.send(.open(.pro))
                    }
                }
                buttons.append(proBtn)
            } else if row.pair.shown {
                let pairBtn = ActionButton(
                    String(localized: "Pair"),
                    kind: .primary,
                    fill: true,
                    identifier: "host.pair",
                    accessibilityLabel: String(localized: "Pair"),
                    design: design
                ) { [weak self] in
                    self?.phone.press(row.pair)
                }
                pairBtn.setEnabled(row.pair.ready != nil)
                buttons.append(pairBtn)
            }
            if row.ignore.shown {
                let ignoreBtn = ActionButton(
                    String(localized: "Ignore"),
                    kind: .outline,
                    fill: true,
                    identifier: "host.ignore",
                    accessibilityLabel: String(localized: "Ignore"),
                    design: design
                ) { [weak self] in
                    self?.phone.press(row.ignore)
                }
                ignoreBtn.setEnabled(row.ignore.ready != nil)
                buttons.append(ignoreBtn)
            }
        }
        let footStack = VStackView(spacing: 10, alignment: .fill, arrangedSubviews: buttons)

        let scroll = makeScrollView()
        let scrollContent = UIView()
        scrollContent.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(scrollContent)

        let topSpacer = UILayoutGuide()
        let bottomSpacer = UILayoutGuide()
        scrollContent.addLayoutGuide(topSpacer)
        scrollContent.addLayoutGuide(bottomSpacer)
        scrollContent.addSubview(middleStack)

        let idealContentHeight = scrollContent.heightAnchor.constraint(
            equalTo: scroll.frameLayoutGuide.heightAnchor
        )
        idealContentHeight.priority = .defaultLow

        let spacerRatio = bottomSpacer.heightAnchor.constraint(
            equalTo: topSpacer.heightAnchor,
            multiplier: 2.0
        )
        spacerRatio.priority = .defaultHigh

        contentContainer.addSubview(scroll)
        contentContainer.addSubview(footStack)

        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: contentContainer.safeAreaLayoutGuide.topAnchor),
            scroll.leadingAnchor.constraint(equalTo: contentContainer.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: contentContainer.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: footStack.topAnchor, constant: -12),

            scrollContent.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            scrollContent.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
            scrollContent.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            scrollContent.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor),
            scrollContent.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor),
            scrollContent.heightAnchor.constraint(greaterThanOrEqualTo: scroll.frameLayoutGuide.heightAnchor),
            idealContentHeight,

            topSpacer.topAnchor.constraint(equalTo: scrollContent.topAnchor),
            topSpacer.leadingAnchor.constraint(equalTo: scrollContent.leadingAnchor),
            topSpacer.trailingAnchor.constraint(equalTo: scrollContent.trailingAnchor),
            topSpacer.heightAnchor.constraint(greaterThanOrEqualToConstant: 16),

            middleStack.topAnchor.constraint(equalTo: topSpacer.bottomAnchor),
            middleStack.leadingAnchor.constraint(equalTo: scrollContent.leadingAnchor, constant: design.metrics.gutter),
            middleStack.trailingAnchor.constraint(equalTo: scrollContent.trailingAnchor, constant: -design.metrics.gutter),
            nameLabel.widthAnchor.constraint(lessThanOrEqualTo: middleStack.widthAnchor),
            reachLabel.widthAnchor.constraint(lessThanOrEqualTo: middleStack.widthAnchor),
            meaningLabel.widthAnchor.constraint(lessThanOrEqualTo: middleStack.widthAnchor),

            bottomSpacer.topAnchor.constraint(equalTo: middleStack.bottomAnchor),
            bottomSpacer.bottomAnchor.constraint(equalTo: scrollContent.bottomAnchor),
            bottomSpacer.leadingAnchor.constraint(equalTo: scrollContent.leadingAnchor),
            bottomSpacer.trailingAnchor.constraint(equalTo: scrollContent.trailingAnchor),
            bottomSpacer.heightAnchor.constraint(greaterThanOrEqualToConstant: 16),
            spacerRatio,

            footStack.leadingAnchor.constraint(equalTo: contentContainer.leadingAnchor, constant: design.metrics.gutter),
            footStack.trailingAnchor.constraint(equalTo: contentContainer.trailingAnchor, constant: -design.metrics.gutter),
            footStack.bottomAnchor.constraint(equalTo: contentContainer.safeAreaLayoutGuide.bottomAnchor, constant: -16),
        ])
    }

    private func populateContentView(_ row: AmuxAppCore.DeviceRow, now: Date) {
        guard let mainStack = contentMainStack else { return }
        for subview in mainStack.arrangedSubviews {
            mainStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        revokeAnchorView = nil
        contentFactsGroup = nil

        let name = PlaceNames.host(row.name)
        let facts = self.facts(row, now: now)

        var sections: [UIView] = []

        // Header
        let nameLabel = AmuxLabel(name, role: .screenTitle, ink: design.ink, design: design)
        nameLabel.accessibilityIdentifier = "host.name"
        nameLabel.accessibilityValue = name

        let reachLabel = AmuxLabel(DeviceWords.status(row, now: now), role: .detail, ink: design.inkMuted, design: design)
        reachLabel.accessibilityIdentifier = "host.reach"
        reachLabel.accessibilityValue = row.line.name
        contentReachLabel = reachLabel

        var headerViews: [UIView] = [nameLabel, reachLabel]
        if let meaning = DeviceWords.meaning(row) {
            let meaningLabel = ExplainLabel(meaning, design: design)
            meaningLabel.isAccessibilityElement = true
            meaningLabel.accessibilityIdentifier = "host.meaning"
            meaningLabel.accessibilityValue = meaning
            headerViews.append(meaningLabel)
        }
        let headerStack = VStackView(spacing: 4, alignment: .fill, arrangedSubviews: headerViews)
        if headerViews.count > 2 {
            headerStack.setCustomSpacing(8, after: reachLabel)
        }
        sections.append(headerStack)

        // A device that dropped this phone is still on its list; pairing
        // again is the way back, and the first thing to offer.
        if row.line == .unpaired, row.pair.shown {
            let pairAgain = ActionButton(
                String(localized: "Pair Again"),
                kind: .primary,
                fill: true,
                identifier: "host.pairAgain",
                accessibilityLabel: String(localized: "Pair Again with \(name)"),
                design: design
            ) { [weak self] in
                self?.phone.press(row.pair)
            }
            pairAgain.setEnabled(row.pair.ready != nil)
            sections.append(pairAgain)
        }

        // Away is the one a subscription reaches: offered here, where
        // somebody looking at it wants to use it.
        if row.line == .away {
            let subscribeBtn = ActionButton(
                String(localized: "Subscribe"),
                kind: .primary,
                fill: true,
                identifier: "host.subscribe",
                accessibilityLabel: String(localized: "Subscribe to reach \(name)"),
                design: design
            ) { [weak self] in
                guard let self else { return }
                if row.getPro.ready != nil {
                    self.phone.press(row.getPro)
                } else {
                    self.phone.send(.open(.pro))
                }
            }
            sections.append(subscribeBtn)
        }

        // Files and New Agent actions
        if row.files.shown || row.newAgent.shown {
            var actionRows: [UIView] = []
            if row.files.shown {
                let rowView = SettingsFieldRow(label: FilesWords.browse, glyph: .folder, design: design)
                let button = AmuxButton(
                    identifier: "host.files",
                    label: FilesWords.browse,
                    style: .row(),
                    design: design,
                    content: rowView
                )
                button.isEnabled = row.files.ready != nil
                button.onTap(owner: self) { vc in vc.phone.press(row.files) }
                actionRows.append(button)
            }
            if row.newAgent.shown {
                let rowView = SettingsFieldRow(label: FilesWords.newAgentHere, glyph: .plus, design: design)
                let button = AmuxButton(
                    identifier: "host.newAgent",
                    label: FilesWords.newAgentHere,
                    style: .row(),
                    design: design,
                    content: rowView
                )
                button.isEnabled = row.newAgent.ready != nil
                button.onTap(owner: self) { vc in vc.phone.press(row.newAgent) }
                actionRows.append(button)
            }
            let group = RowGroupView(dividerInset: 14, design: design)
            group.setRows(actionRows)
            sections.append(group)
        }

        // Facts
        if !facts.isEmpty {
            let group = RowGroupView(dividerInset: 14, design: design)
            group.setRows(facts.map { makeFactRow($0) })
            contentFactsGroup = group
            sections.append(group)
        }

        // Unpair / Remove row
        if row.unpair.shown || row.remove.shown {
            let gone = row.remove.shown && !row.unpair.shown
            let verb = gone ? String(localized: "Remove From List") : String(localized: "Unpair This Device")
            let offer = gone ? row.remove : row.unpair
            let rowView = SettingsFieldRow(label: verb, chevron: false, tint: design.removed.uiColor, design: design)
            let button = AmuxButton(
                identifier: "host.revoke",
                label: gone ? String(localized: "Remove \(name)") : String(localized: "Unpair \(name)"),
                style: .row(),
                design: design,
                content: rowView
            )
            button.isEnabled = offer.ready != nil
            button.onTap(owner: self) { vc in vc.phone.press(offer) }
            revokeAnchorView = button

            let group = RowGroupView(dividerInset: 14, design: design)
            group.setRows([button])
            sections.append(group)
        }

        for section in sections {
            mainStack.addArrangedSubview(section)
        }
    }

    private func makeScrollView() -> UIScrollView {
        let scroll = UIScrollView()
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.showsVerticalScrollIndicator = false
        scroll.alwaysBounceVertical = true
        setContentScrollView(scroll, for: [.top, .bottom])
        return scroll
    }

    /// A fact on one line beside its label, or under it when it runs to
    /// several, as an address list does.
    private func makeFactRow(_ fact: Fact) -> UIView {
        if fact.stacked {
            let container = UIView()
            container.translatesAutoresizingMaskIntoConstraints = false
            let label = AmuxLabel(fact.label, role: .body, ink: design.ink, design: design)
            let valueView = UITextView()
            valueView.translatesAutoresizingMaskIntoConstraints = false
            valueView.isEditable = false
            valueView.isSelectable = true
            valueView.isScrollEnabled = false
            valueView.backgroundColor = .clear
            valueView.textContainerInset = .zero
            valueView.textContainer.lineFragmentPadding = 0
            valueView.font = design.uiFont(fact.mono ? .monoSmall : .body, traits: traitCollection)
            valueView.textColor = design.inkMuted.uiColor
            valueView.text = fact.value
            valueView.isAccessibilityElement = false

            let stack = VStackView(
                spacing: 4,
                alignment: .fill,
                insets: UIEdgeInsets(top: 12, left: 14, bottom: 12, right: 14),
                arrangedSubviews: [label, valueView]
            )
            container.addPinnedSubview(stack)
            container.isAccessibilityElement = true
            container.accessibilityIdentifier = "host.fact.\(fact.id)"
            container.accessibilityLabel = fact.label
            container.accessibilityValue = fact.value
            return container
        } else {
            let row = SettingsFieldRow(
                label: fact.label,
                value: fact.value,
                mono: fact.mono,
                chevron: false,
                design: design
            )
            row.isAccessibilityElement = true
            row.accessibilityIdentifier = "host.fact.\(fact.id)"
            row.accessibilityLabel = fact.label
            row.accessibilityValue = fact.value
            return row
        }
    }

    // MARK: - Unpair confirmation & failure dialogs

    private func reconcileDialog(row: AmuxAppCore.DeviceRow?, question: UnpairQuestion?, now: Date) {
        let desired: PresentedDialog?
        if let question, let why = question.failed {
            desired = .failed(why)
        } else if let question, row != nil {
            desired = .confirm(question)
        } else {
            desired = nil
        }

        if desired == presentedKind {
            if desired != nil && presentedDialog?.presentingViewController == nil {
                presentedDialog = nil
                presentedKind = nil
            } else {
                return
            }
        }

        let animated = !AmuxEnvironment.current.motionDisabled

        if let existing = presentedDialog {
            presentedDialog = nil
            presentedKind = nil
            existing.dismiss(animated: animated) { [weak self] in
                guard let self, let pending = self.pendingDialog else { return }
                self.reconcileDialog(row: pending.row, question: pending.question, now: pending.now)
            }
            return
        }

        guard let desired, let question, viewIfLoaded?.window != nil else { return }

        let controller: UIAlertController
        switch desired {
        case .confirm(let q):
            guard let row else { return }
            let name = PlaceNames.host(row.name)
            let words = unpairingWords(row, now: now)
            let message = q.others.isEmpty ? words : "\(words)\n\n\(everywhere(q.others))"
            controller = UIAlertController(
                title: String(localized: "Unpair \(name)?"),
                message: message,
                preferredStyle: .actionSheet
            )
            // A system dialog holds no tick, so the choice is in the buttons.
            if q.others.isEmpty {
                let unpairAction = UIAlertAction(title: String(localized: "Unpair"), style: .destructive) { [weak self] _ in
                    self?.presentedDialog = nil
                    self?.presentedKind = nil
                    self?.phone.press(q.unpair)
                }
                unpairAction.accessibilityIdentifier = "host.revoke.confirm"
                controller.addAction(unpairAction)
            } else {
                let everywhereAction = UIAlertAction(
                    title: String(localized: "Unpair Everywhere"),
                    style: .destructive
                ) { [weak self] _ in
                    guard let self else { return }
                    self.presentedDialog = nil
                    self.presentedKind = nil
                    if !q.othersToo { self.phone.press(q.turnOn) }
                    self.phone.press(q.unpair)
                }
                everywhereAction.accessibilityIdentifier = "host.revoke.everywhere"
                controller.addAction(everywhereAction)

                let thisPhoneAction = UIAlertAction(
                    title: String(localized: "Unpair This Phone Only"),
                    style: .destructive
                ) { [weak self] _ in
                    guard let self else { return }
                    self.presentedDialog = nil
                    self.presentedKind = nil
                    if q.othersToo { self.phone.press(q.turnOff) }
                    self.phone.press(q.unpair)
                }
                thisPhoneAction.accessibilityIdentifier = "host.revoke.confirm"
                controller.addAction(thisPhoneAction)
            }
            let cancelAction = UIAlertAction(title: String(localized: "Cancel"), style: .cancel) { [weak self] _ in
                self?.presentedDialog = nil
                self?.presentedKind = nil
                self?.phone.press(q.cancel)
            }
            controller.addAction(cancelAction)
            if let popover = controller.popoverPresentationController {
                let anchor = revokeAnchorView ?? view
                popover.sourceView = anchor
                popover.sourceRect = anchor?.bounds ?? .zero
            }

        case .failed(let why):
            controller = UIAlertController(
                title: String(localized: "Couldn’t unpair it"),
                message: String(localized: "It can still reach this phone. \(PhoneNoticeWords.notTaken(why))"),
                preferredStyle: .alert
            )
            let okAction = UIAlertAction(title: String(localized: "OK"), style: .cancel) { [weak self] _ in
                self?.presentedDialog = nil
                self?.presentedKind = nil
                self?.phone.press(question.cancel)
            }
            controller.addAction(okAction)
        }

        presentedDialog = controller
        presentedKind = desired
        present(controller, animated: animated)
    }

    // MARK: - Facts & copy

    private func unpairingWords(_ row: AmuxAppCore.DeviceRow, now: Date) -> String {
        let name = PlaceNames.host(row.name)
        var parts: [String] = []
        let paired = DeviceWords.paired(row, now: now).map { String(localized: "Paired \($0.lowercased())") }
        let last: String? =
            row.reach.online
            ? String(localized: "connected now")
            : DeviceWords.lastSeen(row, now: now).map { String(localized: "seen \($0.lowercased())") }
        let facts = [paired, last].compactMap { $0 }.joined(separator: ", ")
        if !facts.isEmpty {
            parts.append(facts.prefix(1).uppercased() + facts.dropFirst() + ".")
        }
        let runsAgents = row.platform != .ios && row.platform != .android
        parts.append(
            runsAgents
                ? String(localized: "\(name) can no longer reach \(DeviceWords.here), and its agents leave your list.")
                : String(localized: "\(name) can no longer reach \(DeviceWords.here)."))
        parts.append(String(localized: "To undo this, pair again."))
        return parts.joined(separator: " ")
    }

    private func everywhere(_ others: [String]) -> String {
        String(localized: "If you unpair it everywhere, \(OthersWords.unpair.will(others))")
    }

    private struct Fact {
        let id: String
        let label: String
        let value: String
        var mono = false
        var stacked = false
    }

    private func facts(_ row: AmuxAppCore.DeviceRow, now: Date) -> [Fact] {
        var facts: [Fact] = []
        if let paired = DeviceWords.paired(row, now: now) {
            facts.append(Fact(id: "paired", label: String(localized: "Paired"), value: paired))
        }
        if let seen = DeviceWords.lastSeen(row, now: now) {
            facts.append(Fact(id: "last-seen", label: String(localized: "Last seen"), value: seen))
        }
        if let platform = row.platform.name {
            facts.append(Fact(id: "platform", label: String(localized: "Platform"), value: platform))
        }
        if let version = row.version, !version.isEmpty {
            facts.append(Fact(id: "version", label: String(localized: "Version"), value: version, mono: true))
        }
        if let signedIn = row.signedIn {
            facts.append(Fact(
                id: "account", label: String(localized: "amux account"),
                value: signedIn ? String(localized: "Signed in") : String(localized: "Not signed in")))
        }
        for tool in row.tools where !tool.provider.isEmpty {
            let value: String =
                switch tool.state {
                case .signedIn: String(localized: "Signed in")
                case .signedOut: String(localized: "Not signed in")
                case .notInstalled: String(localized: "Not installed")
                }
            facts.append(Fact(id: "provider.\(tool.provider)", label: tool.name, value: value))
        }
        if !row.reach.online, row.line != .unpaired, let error = row.lastError, !error.isEmpty {
            facts.append(Fact(
                id: "last-error", label: String(localized: "Last try"),
                value: String(localized: "Could not connect")))
        }
        if !row.addresses.isEmpty {
            facts.append(Fact(
                id: "addresses", label: String(localized: "Addresses"),
                value: row.addresses.joined(separator: "\n"), mono: true, stacked: true))
        }
        return facts
    }
}
