import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// The Usage page: what is left of every account and what every agent used,
/// or the same of the one account open.
public final class UsagePaneView: MacView {
    private let desk: DeskDoing

    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let contentStack = MacVStackView(spacing: 26, alignment: .leading)

    // Top limits area (either overview list or open account limits)
    private let overviewGroup = MacTitledView("Limits")
    private let accountLimitsView: AccountLimitsView

    // Activity area
    private let activitySection: ActivitySectionView

    // Redeem confirmation alert tracking
    private var currentPage: AmuxAppCore.UsagePage
    private var currentNow: Date
    private var lastAppliedPage: AmuxAppCore.UsagePage?
    private var lastAppliedMinute: Int = -1
    private var accountRowCache: [ByteKey: (account: UsageAccount, minute: Int, view: AccountRowView)] = [:]
    private let redeemAlert = AlertSlot()
    private var lastActivitySnapshot: (
        ranges: [RangeLine], activity: ActivityPage?, hasOpen: Bool
    )?

    public init(page: AmuxAppCore.UsagePage, now: Date, desk: DeskDoing) {
        self.desk = desk
        self.currentPage = page
        self.currentNow = now
        self.accountLimitsView = AccountLimitsView(desk: desk)
        self.activitySection = ActivitySectionView(desk: desk)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        update(page: page, now: now)
    }

    isolated deinit {
        dismissRedeemAlert()
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil && isSurfaceActive {
            reconcileRedeemAlert(currentPage.question)
        } else {
            dismissRedeemAlert()
        }
    }

    public override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        if active && window != nil {
            reconcileRedeemAlert(currentPage.question)
        } else {
            dismissRedeemAlert()
        }
    }

    private func setupViews() {
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay

        documentView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.documentView = documentView
        addPinnedSubview(scrollView)

        let clip = scrollView.contentView
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: clip.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
            documentView.widthAnchor.constraint(equalTo: clip.widthAnchor),
        ])

        let column = NSView()
        column.translatesAutoresizingMaskIntoConstraints = false
        column.addPinnedSubview(contentStack)
        documentView.addSubview(column)

        let maxW = column.widthAnchor.constraint(lessThanOrEqualToConstant: 760)
        let prefW = column.widthAnchor.constraint(equalTo: documentView.widthAnchor, constant: -(Metrics.gutter * 2))
        prefW.priority = .defaultHigh
        NSLayoutConstraint.activate([
            maxW,
            prefW,
            column.centerXAnchor.constraint(equalTo: documentView.centerXAnchor),
            column.leadingAnchor.constraint(greaterThanOrEqualTo: documentView.leadingAnchor, constant: Metrics.gutter),
            column.trailingAnchor.constraint(lessThanOrEqualTo: documentView.trailingAnchor, constant: -Metrics.gutter),
            column.topAnchor.constraint(equalTo: documentView.topAnchor, constant: 24),
            column.bottomAnchor.constraint(equalTo: documentView.bottomAnchor, constant: -24),
        ])

        for section in [accountLimitsView, overviewGroup, activitySection] {
            contentStack.addArrangedSubview(section)
            section.widthAnchor.constraint(equalTo: contentStack.widthAnchor).isActive = true
        }
    }

    public func update(page: AmuxAppCore.UsagePage, now: Date) {
        currentPage = page
        currentNow = now
        let minute = Int(now.timeIntervalSince1970 / 60)
        if lastAppliedPage == page && lastAppliedMinute == minute {
            return
        }
        lastAppliedPage = page
        lastAppliedMinute = minute

        if let open = page.open {
            overviewGroup.isHidden = true
            accountLimitsView.isHidden = false
            accountLimitsView.update(open: open, now: now)
        } else {
            accountLimitsView.isHidden = true
            let current = page.accounts.filter(\.account.signedIn)
            if current.isEmpty {
                overviewGroup.isHidden = true
                accountRowCache.removeAll()
            } else {
                overviewGroup.isHidden = false
                let liveKeys = Set(current.map(\.account.key))
                for key in Array(accountRowCache.keys) where !liveKeys.contains(key) {
                    accountRowCache.removeValue(forKey: key)
                }
                let rows: [AccountRowView] = current.map { line in
                    let key = line.account.key
                    if let cached = accountRowCache[key],
                       cached.account == line.account,
                       cached.minute == minute
                    {
                        cached.view.onOpen = { [desk] in desk.press(line.open) }
                        return cached.view
                    }
                    let created = AccountRowView(account: line.account, now: now) { [desk] in
                        desk.press(line.open)
                    }
                    accountRowCache[key] = (line.account, minute, created)
                    return created
                }
                overviewGroup.update(title: "Limits", rows: rows)
            }
        }

        let activitySnapshot = (ranges: page.ranges, activity: page.shownActivity, hasOpen: page.open != nil)
        let activityChanged = lastActivitySnapshot.map {
            $0.ranges != activitySnapshot.ranges
                || $0.activity != activitySnapshot.activity
                || $0.hasOpen != activitySnapshot.hasOpen
        } ?? true
        if activityChanged {
            lastActivitySnapshot = activitySnapshot
            activitySection.update(page: page)
        }
        reconcileRedeemAlert(page.question)
    }

    private func reconcileRedeemAlert(_ question: RedeemQuestion?) {
        guard let question else {
            redeemAlert.dismiss()
            return
        }
        let desk = desk
        let key = "\(question.account.key)|\(UsageWords.redeemWarning(question.account))"
        redeemAlert.show(
            key, on: window,
            title: "Redeem this reset?",
            message: UsageWords.redeemWarning(question.account),
            buttons: [
                .init(
                    title: "Redeem",
                    isEnabled: question.yes.ready != nil,
                    toolTip: question.yes.why.map(ChatWords.why)
                ) { desk.press(question.yes) },
                .init(title: "Cancel", role: .cancel) { desk.press(question.no) },
            ]
        )
    }

    private func dismissRedeemAlert() {
        redeemAlert.dismiss()
    }
}

extension AmuxAppCore.UsagePage {
    /// What was used on the account open, or on every one.
    fileprivate var shownActivity: ActivityPage? {
        if let open { open.activity } else { activity }
    }
}

// MARK: - Limits

/// An account on the overview: the window it is nearest running out of.
private final class AccountRowView: MacView {
    var onOpen: @MainActor () -> Void
    private var isHovered = false
    private var isPressed = false
    private var trackingArea: NSTrackingArea?

    init(account: UsageAccount, now: Date, open: @escaping @MainActor () -> Void) {
        self.onOpen = open
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let tile = ProviderTileView(provider: account.provider, name: account.providerName)
        let nameLabel = MacLabel(account.providerName, size: .body, weight: .medium, color: Palette.nsText, lines: 1)
        let detailLabel = MacLabel(
            UsageWords.detail(account),
            size: .meta,
            color: Palette.nsTextSecondary,
            lines: 1,
            lineBreakMode: .byTruncatingMiddle
        )
        detailLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let infoStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [nameLabel, detailLabel])
        // The words take the room left over, so what follows ends every row.
        infoStack.setHuggingPriority(.init(1), for: .horizontal)

        let middleView: NSView
        var meterShare: NSLayoutConstraint?
        if let tightest = account.tightestLimit {
            let line = LimitLineView(limit: tightest, now: now)
            line.widthAnchor.constraint(greaterThanOrEqualToConstant: 250).isActive = true
            line.widthAnchor.constraint(lessThanOrEqualToConstant: 340).isActive = true
            // By the row's width alone, so the meters line up whatever the
            // account's address and forecast take.
            let share = line.widthAnchor.constraint(equalTo: widthAnchor, multiplier: 0.5)
            share.priority = .init(500)
            meterShare = share
            middleView = line
        } else {
            middleView = MacLabel(UsageWords.noLimits(account), size: .body, color: Palette.nsTextTertiary, lines: 1)
        }

        let chevron = MacIconView(.chevronRight, size: 14, tint: Palette.nsTextQuaternary, optical: false)

        let row = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 12, left: 14, bottom: 12, right: 10),
            arrangedSubviews: [tile, infoStack, middleView, chevron]
        )
        addPinnedSubview(row)
        meterShare?.isActive = true

        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel("\(account.providerName), \(UsageWords.detail(account))")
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
        isHovered = true
        applyAppearance()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        isHovered = false
        isPressed = false
        applyAppearance()
    }

    override func mouseDown(with event: NSEvent) {
        isPressed = true
        applyAppearance()
    }

    override func mouseUp(with event: NSEvent) {
        let wasPressed = isPressed
        isPressed = false
        applyAppearance()
        if wasPressed && bounds.contains(convert(event.locationInWindow, from: nil)) {
            onOpen()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        onOpen()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        let fill: NSColor? = isPressed ? Palette.nsPressed : (isHovered ? Palette.nsHover : nil)
        layer?.backgroundColor = fill.map { resolvedCGColor($0) }
    }
}

/// The open account: who it is, every window, and the resets it can redeem.
private final class AccountLimitsView: MacView {
    private let desk: DeskDoing

    private let stack = MacVStackView(spacing: 26, alignment: .leading)
    private let providerIcon = MacIconView(.provider(""), size: 14, tint: Palette.nsTextSecondary, brand: true)
    private let detailLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 1, selectable: true)
    private let updatedLabel = MacLabel("", size: .meta, color: Palette.nsTextTertiary, lines: 1)
    private let limitsGroup = MacTitledView("Limits")
    private let resetsSection = MacVStackView(spacing: 8, alignment: .leading)
    private let resetsGroup = MacTitledView("Resets to redeem")
    private let standingHost = NSView()

    init(desk: DeskDoing) {
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true

        let header = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [providerIcon, detailLabel, spacer, updatedLabel]
        )

        standingHost.translatesAutoresizingMaskIntoConstraints = false
        resetsSection.addArrangedSubview(resetsGroup)
        resetsSection.addArrangedSubview(standingHost)
        resetsGroup.widthAnchor.constraint(equalTo: resetsSection.widthAnchor).isActive = true
        standingHost.widthAnchor.constraint(equalTo: resetsSection.widthAnchor).isActive = true

        for view in [header, limitsGroup, resetsSection] {
            stack.addArrangedSubview(view)
            view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
        addPinnedSubview(stack)
    }

    func update(open: AccountPage, now: Date) {
        let account = open.account
        if let mark = ProviderMark.glyph(account.provider) {
            providerIcon.glyph = mark
            providerIcon.isHidden = false
        } else {
            providerIcon.isHidden = true
        }
        detailLabel.stringValue = UsageWords.detail(account)
        if account.signedIn, let updated = UsageWords.updated(account, now: now) {
            updatedLabel.stringValue = updated
            updatedLabel.isHidden = false
        } else {
            updatedLabel.isHidden = true
        }

        if account.signedIn {
            limitsGroup.isHidden = false
            var rows: [NSView] = []
            if account.limits.isEmpty {
                let empty = MacLabel(UsageWords.noLimits(account), size: .body, color: Palette.nsTextSecondary, lines: 0)
                let wrap = NSView()
                wrap.translatesAutoresizingMaskIntoConstraints = false
                wrap.constrainMinSize(height: 40)
                wrap.addSubview(empty)
                NSLayoutConstraint.activate([
                    empty.leadingAnchor.constraint(equalTo: wrap.leadingAnchor, constant: 14),
                    empty.trailingAnchor.constraint(lessThanOrEqualTo: wrap.trailingAnchor, constant: -14),
                    empty.centerYAnchor.constraint(equalTo: wrap.centerYAnchor),
                ])
                rows.append(wrap)
            } else {
                for limit in account.limits {
                    let line = LimitLineView(limit: limit, now: now)
                    let wrap = NSView()
                    wrap.translatesAutoresizingMaskIntoConstraints = false
                    wrap.addPinnedSubview(line, insets: NSEdgeInsets(top: 12, left: 14, bottom: 12, right: 14))
                    rows.append(wrap)
                }
            }
            limitsGroup.update(title: "Limits", rows: rows)
        } else {
            limitsGroup.isHidden = true
        }

        if !open.resets.isEmpty || open.redeem != nil {
            resetsSection.isHidden = false
            if !open.resets.isEmpty {
                resetsGroup.isHidden = false
                let rows = open.resets.map { makeResetRow($0, now: now) }
                resetsGroup.update(title: "Resets to redeem", rows: rows)
            } else {
                resetsGroup.isHidden = true
            }
            for sub in standingHost.subviews { sub.removeFromSuperview() }
            if let standing = open.redeem {
                standingHost.isHidden = false
                let view = makeStandingView(standing)
                standingHost.addPinnedSubview(view, insets: NSEdgeInsets(top: 0, left: 2, bottom: 0, right: 2))
            } else {
                standingHost.isHidden = true
            }
        } else {
            resetsSection.isHidden = true
        }
    }

    private func makeResetRow(_ line: ResetLine, now: Date) -> NSView {
        let title = MacLabel(UsageWords.reset(line.reset), size: .body, color: Palette.nsText, lines: 1)
        var leftViews: [NSView] = [title]
        if let expires = UsageWords.expires(line.reset, now: now) {
            leftViews.append(MacLabel(expires, size: .meta, color: Palette.nsTextSecondary, lines: 1))
        }
        let leftStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: leftViews)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true

        let redeemButton = MacPillButton("Redeem…", style: .quiet, small: true)
        redeemButton.apply(
            line.redeem,
            desk: desk,
            defaultHelp: line.redeem == .disabled(.noDeviceSignedIn)
                ? "No device signed in to this account is in reach" : nil
        )
        if line.redeem == .disabled(.noDeviceSignedIn) {
            redeemButton.toolTip = "No device signed in to this account is in reach"
        }

        return MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 10, left: 14, bottom: 10, right: 14),
            arrangedSubviews: [leftStack, spacer, redeemButton]
        )
    }

    private func makeStandingView(_ standing: RedeemStanding) -> NSView {
        switch standing {
        case .underWay:
            let spinner = NSProgressIndicator()
            spinner.translatesAutoresizingMaskIntoConstraints = false
            spinner.style = .spinning
            spinner.controlSize = .small
            spinner.startAnimation(nil)
            let label = MacLabel("Redeeming…", size: .body, color: Palette.nsTextSecondary, lines: 1)
            return MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [spinner, label])
        case .came(let outcome):
            return MacLabel(UsageWords.redeemed(outcome), size: .body, color: Palette.nsTextSecondary, lines: 0)
        case .mayHave:
            return MacLabel(
                "Its device didn’t answer, so it may have been redeemed. You can redeem again once what’s left has been read.",
                size: .body, color: Palette.nsTextSecondary, lines: 0
            )
        case .failed(let words):
            return MacLabel(words, size: .body, color: Palette.nsFailure, lines: 0, selectable: true)
        }
    }
}

// MARK: - Activity

private final class ActivitySectionView: MacView {
    private let desk: DeskDoing

    private let stack = MacVStackView(spacing: 12, alignment: .leading)
    private let titleLabel = MacLabel("Activity", size: .title, weight: .semibold, color: Palette.nsText, lines: 1)
    private let missingLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let rangeControl = NSSegmentedControl()

    private let tilesRow = MacHStackView(spacing: 10, alignment: .height)
    private let tokensTile = UsageTileView(name: "Tokens")
    private let workTile = UsageTileView(name: "Time working")
    private let costTile = UsageTileView(name: "Value at API prices")

    private let chartCard = UsageChartCardView()

    private let listsStack = MacVStackView(spacing: 26, alignment: .leading)
    private let modelsList = UsedListView(title: "By model")
    private let reposList = UsedListView(title: "By repository")
    private let agentsList = UsedListView(title: "Agents")

    private let nothingCard = MacSurfaceView(
        fill: Palette.nsCard, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.card
    )
    private let nothingLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, alignment: .center)

    private let askingLabel = MacLabel(
        "Asking your devices…", size: .body, color: Palette.nsTextSecondary, lines: 1, alignment: .center
    )
    private let askingWrap = NSView()

    private var currentRanges: [RangeLine] = []

    init(desk: DeskDoing) {
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        missingLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        rangeControl.translatesAutoresizingMaskIntoConstraints = false
        rangeControl.segmentStyle = .rounded
        rangeControl.trackingMode = .selectOne
        rangeControl.segmentDistribution = .fillEqually
        rangeControl.constrainSize(width: 216)
        rangeControl.target = self
        rangeControl.action = #selector(rangePicked(_:))
        rangeControl.setAccessibilityLabel("Range")

        let header = MacHStackView(
            spacing: 10,
            alignment: .centerY,
            arrangedSubviews: [titleLabel, missingLabel, spacer, rangeControl]
        )

        tilesRow.distribution = .fillEqually
        tilesRow.addArrangedSubview(tokensTile)
        tilesRow.addArrangedSubview(workTile)
        tilesRow.addArrangedSubview(costTile)

        listsStack.edgeInsets = NSEdgeInsets(top: 14, left: 0, bottom: 0, right: 0)
        for list in [modelsList, reposList, agentsList] {
            listsStack.addArrangedSubview(list)
            list.widthAnchor.constraint(equalTo: listsStack.widthAnchor).isActive = true
        }

        nothingCard.constrainMinSize(height: 120)
        nothingCard.addSubview(nothingLabel)
        nothingLabel.center(in: nothingCard)
        nothingLabel.leadingAnchor.constraint(greaterThanOrEqualTo: nothingCard.leadingAnchor, constant: 16).isActive = true
        nothingLabel.trailingAnchor.constraint(lessThanOrEqualTo: nothingCard.trailingAnchor, constant: -16).isActive = true

        askingWrap.translatesAutoresizingMaskIntoConstraints = false
        askingWrap.constrainMinSize(height: 240)
        askingWrap.addSubview(askingLabel)
        askingLabel.center(in: askingWrap)

        for view in [header, tilesRow, chartCard, listsStack, nothingCard, askingWrap] {
            stack.addArrangedSubview(view)
            view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
        addPinnedSubview(stack)
    }

    @objc private func rangePicked(_ sender: NSSegmentedControl) {
        let index = sender.selectedSegment
        guard currentRanges.indices.contains(index) else { return }
        desk.press(currentRanges[index].pick)
    }

    func update(page: AmuxAppCore.UsagePage) {
        currentRanges = page.ranges
        if rangeControl.segmentCount != page.ranges.count {
            rangeControl.segmentCount = page.ranges.count
        }
        var selectedIndex = -1
        for (index, line) in page.ranges.enumerated() {
            rangeControl.setLabel(UsageWords.range(line.range), forSegment: index)
            if line.picked { selectedIndex = index }
        }
        if selectedIndex >= 0, rangeControl.selectedSegment != selectedIndex {
            rangeControl.selectedSegment = selectedIndex
        }

        guard let activity = page.shownActivity else {
            missingLabel.isHidden = true
            tilesRow.isHidden = true
            chartCard.isHidden = true
            listsStack.isHidden = true
            nothingCard.isHidden = true
            askingWrap.isHidden = false
            return
        }

        askingWrap.isHidden = true
        let view = Self.view(activity)
        if let missing = UsageWords.missing(view) {
            missingLabel.stringValue = missing
            missingLabel.toolTip = activity.missing.map(PlaceNames.host).joined(separator: ", ")
            missingLabel.isHidden = false
        } else {
            missingLabel.isHidden = true
        }

        let summary = Self.summary(activity)
        if activity.summed == .some {
            nothingCard.isHidden = true
            tilesRow.isHidden = false
            chartCard.isHidden = false
            listsStack.isHidden = false

            tokensTile.update(figure: UsageWords.tokens(summary.used.tokens), note: UsageWords.cached(summary.used))
            workTile.update(
                figure: UsageWords.working(ms: summary.used.workMs),
                note: summary.agents.isEmpty ? nil : UsageWords.across(agents: summary.agents.count)
            )
            costTile.update(figure: UsageWords.cost(summary.used), note: UsageWords.costNote(summary.used))

            chartCard.update(chart: UsageChart(summary, range: activity.range))

            modelsList.update(
                lines: activity.models.map { model in
                    UsedListView.Line(
                        id: "\(model.provider)/\(model.name)",
                        name: model.name,
                        used: model.used,
                        makeMark: {
                            ProviderMark.glyph(model.provider).map {
                                MacIconView($0, size: 14, tint: Palette.nsText, brand: true)
                            }
                        }
                    )
                })

            reposList.update(
                lines: activity.repositories.map { of in
                    UsedListView.Line(
                        id: of.repository.key,
                        name: of.repository.name,
                        note: UsageWords.agents(Int(of.agents)),
                        used: of.used,
                        makeMark: { RepositoryTileView(repository: of.repository, size: 16) }
                    )
                })

            if page.open != nil {
                let desk = desk
                let lines: [UsedListView.Line] = activity.agents.map { line in
                    let agent = line.used
                    let offer = line.open
                    var open: (@MainActor () -> Void)?
                    if offer.ready != nil { open = { desk.press(offer) } }
                    let repository = agent.repository
                    let deleted = agent.deleted
                    return UsedListView.Line(
                        id: "\(agent.agent.host)/\(agent.agent.agent)",
                        name: agent.name,
                        note: UsageWords.place(agent),
                        used: agent.used,
                        quiet: deleted,
                        open: open,
                        makeMark: { RepositoryTileView(repository: repository, size: 16, quiet: deleted) }
                    )
                }
                agentsList.update(lines: lines)
            } else {
                agentsList.update(lines: [])
            }
        } else {
            tilesRow.isHidden = true
            chartCard.isHidden = true
            listsStack.isHidden = true
            nothingCard.isHidden = false
            nothingLabel.stringValue = UsageWords.nothingUsed(view)
        }
    }

    private static func summary(_ activity: ActivityPage) -> ActivitySummary {
        ActivitySummary(
            used: activity.used, bars: activity.bars, providers: activity.providers, models: activity.models,
            repositories: activity.repositories, agents: activity.agents.map(\.used)
        )
    }

    private static func view(_ activity: ActivityPage) -> ActivityView {
        ActivityView(
            range: activity.range, all: summary(activity), accounts: [], devices: activity.devices,
            missing: activity.missing
        )
    }
}

private final class UsageTileView: MacView {
    private let card = MacSurfaceView(
        fill: Palette.nsCard, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.card
    )
    private let nameLabel: MacLabel
    private let figureLabel = MacLabel("", size: .heading, weight: .semibold, color: Palette.nsText, lines: 1)
    private let noteLabel = MacLabel(" ", size: .meta, color: Palette.nsTextTertiary, lines: 1)

    init(name: String) {
        self.nameLabel = MacLabel(name, size: .meta, color: Palette.nsTextSecondary, lines: 0)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        figureLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        noteLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let stack = MacVStackView(
            spacing: 4,
            alignment: .width,
            insets: NSEdgeInsets(top: 14, left: 14, bottom: 14, right: 14),
            arrangedSubviews: [nameLabel, figureLabel, noteLabel]
        )
        card.addPinnedSubview(stack)
        addPinnedSubview(card)

        setAccessibilityElement(true)
        setAccessibilityRole(.group)
    }

    func update(figure: String, note: String?) {
        figureLabel.stringValue = figure
        noteLabel.stringValue = note ?? " "
        let parts = [nameLabel.stringValue, figure, note].compactMap { $0 }.filter { !$0.isEmpty }
        setAccessibilityLabel(parts.joined(separator: ", "))
    }
}

/// What was used, told apart by one thing: most first, the first few until
/// the rest are asked for.
private final class UsedListView: MacView {
    struct Line {
        let id: String
        let name: String
        var note: String? = nil
        let used: UsedView
        var quiet: Bool = false
        var open: (@MainActor () -> Void)? = nil
        let makeMark: @MainActor () -> NSView?
    }

    private static let few = 6
    private let title: String
    private let group: MacTitledView
    private var lines: [Line] = []
    private var whole = false

    init(title: String) {
        self.title = title
        self.group = MacTitledView(title)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(group)
    }

    func update(lines: [Line]) {
        self.lines = lines
        rebuild()
    }

    private func rebuild() {
        guard !lines.isEmpty else {
            isHidden = true
            return
        }
        isHidden = false
        let shown = whole ? lines : Array(lines.prefix(Self.few))
        var rows: [NSView] = shown.map { UsedLineView(line: $0) }
        if lines.count > Self.few && !whole {
            let label = MacLabel("Show all \(lines.count)", size: .body, color: Palette.nsTextSecondary, lines: 1)
            let holder = NSView()
            holder.translatesAutoresizingMaskIntoConstraints = false
            holder.constrainMinSize(height: 34)
            holder.addSubview(label)
            NSLayoutConstraint.activate([
                label.leadingAnchor.constraint(equalTo: holder.leadingAnchor, constant: 14),
                label.trailingAnchor.constraint(lessThanOrEqualTo: holder.trailingAnchor, constant: -14),
                label.centerYAnchor.constraint(equalTo: holder.centerYAnchor),
            ])
            let showAll = MacButton(label: "Show all \(lines.count)", cornerRadius: 0, content: holder)
            showAll.onClick(owner: self) { view in
                view.whole = true
                view.rebuild()
            }
            rows.append(showAll)
        }
        group.update(title: title, rows: rows)
    }
}

private final class UsedLineView: MacView {
    private let onOpen: (@MainActor () -> Void)?
    private var isHovered = false
    private var isPressed = false
    private var trackingArea: NSTrackingArea?

    init(line: UsedListView.Line) {
        self.onOpen = line.open
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 36)

        let markBox = NSView()
        markBox.translatesAutoresizingMaskIntoConstraints = false
        markBox.constrainSize(width: 16, height: 16)
        if let mark = line.makeMark() {
            markBox.addSubview(mark)
            mark.center(in: markBox)
        }

        let nameLabel = MacLabel(
            line.name,
            size: .body,
            color: line.quiet ? Palette.nsTextSecondary : Palette.nsText,
            lines: 1,
            lineBreakMode: .byTruncatingMiddle
        )
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        var views: [NSView] = [markBox, nameLabel]
        if let note = line.note, !note.isEmpty {
            let noteLabel = MacLabel(note, size: .meta, color: Palette.nsTextTertiary, lines: 1)
            noteLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            views.append(noteLabel)
        }

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true
        views.append(spacer)

        let tokensLabel = MacLabel(UsageWords.tokens(line.used.tokens), size: .body, digits: true, color: Palette.nsText, lines: 1)
        tokensLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        views.append(tokensLabel)

        let costLabel = MacLabel(
            UsageWords.cost(line.used),
            size: .body,
            digits: true,
            color: line.used.costMicros == nil ? Palette.nsTextTertiary : Palette.nsTextSecondary,
            lines: 1,
            alignment: .right
        )
        costLabel.constrainSize(width: 76)
        views.append(costLabel)

        let row = MacHStackView(
            spacing: 10,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: views
        )
        addPinnedSubview(row)

        setAccessibilityElement(true)
        setAccessibilityRole(line.open == nil ? .group : .button)
        let parts = [line.name, line.note, UsageWords.tokens(line.used.tokens), UsageWords.cost(line.used)]
            .compactMap { $0 }.filter { !$0.isEmpty }
        setAccessibilityLabel(parts.joined(separator: ", "))
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        guard onOpen != nil else { return }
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
        isHovered = true
        applyAppearance()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        isHovered = false
        isPressed = false
        applyAppearance()
    }

    override func mouseDown(with event: NSEvent) {
        guard onOpen != nil else { return }
        isPressed = true
        applyAppearance()
    }

    override func mouseUp(with event: NSEvent) {
        guard let onOpen else { return }
        let wasPressed = isPressed
        isPressed = false
        applyAppearance()
        if wasPressed && bounds.contains(convert(event.locationInWindow, from: nil)) {
            onOpen()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard let onOpen else { return false }
        onOpen()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        let fill: NSColor? =
            if onOpen != nil && isPressed {
                Palette.nsPressed
            } else if onOpen != nil && isHovered {
                Palette.nsHover
            } else {
                nil
            }
        layer?.backgroundColor = fill.map { resolvedCGColor($0) }
    }
}

// MARK: - Chart

/// Tokens by day, or by hour for today, stacked by provider; a bar under
/// the pointer says what it holds.
private final class UsageChartCardView: MacView {
    private static let plotHeight: CGFloat = 170
    private static let axisWidth: CGFloat = 40

    private let card = MacSurfaceView(
        fill: Palette.nsCard, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.card
    )
    private let legendStack = MacHStackView(spacing: 14, alignment: .centerY)
    private let plotView = ChartPlotView()
    private let xAxisView = ChartXAxisView()
    private let yAxisView = ChartYAxisView()

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let headerTitle = MacLabel("Tokens", size: .meta, color: Palette.nsTextSecondary, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let header = MacHStackView(spacing: 14, alignment: .centerY, arrangedSubviews: [headerTitle, spacer, legendStack])

        plotView.constrainSize(height: Self.plotHeight)
        xAxisView.constrainSize(height: 14)
        let leftColumn = MacVStackView(spacing: 6, alignment: .leading, arrangedSubviews: [plotView, xAxisView])
        leftColumn.setContentHuggingPriority(.defaultLow, for: .horizontal)
        leftColumn.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        plotView.widthAnchor.constraint(equalTo: leftColumn.widthAnchor).isActive = true
        xAxisView.widthAnchor.constraint(equalTo: leftColumn.widthAnchor).isActive = true

        yAxisView.constrainSize(width: Self.axisWidth, height: Self.plotHeight)
        let bodyRow = MacHStackView(spacing: 8, alignment: .top, arrangedSubviews: [leftColumn, yAxisView])

        let root = MacVStackView(
            spacing: 12,
            alignment: .leading,
            insets: NSEdgeInsets(top: 14, left: 14, bottom: 14, right: 14),
            arrangedSubviews: [header, bodyRow]
        )
        header.widthAnchor.constraint(equalTo: root.widthAnchor, constant: -28).isActive = true
        bodyRow.widthAnchor.constraint(equalTo: root.widthAnchor, constant: -28).isActive = true

        card.addPinnedSubview(root)
        addPinnedSubview(card)
    }

    func update(chart: UsageChart) {
        for sub in legendStack.arrangedSubviews {
            legendStack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }
        if chart.legend.count > 1 {
            for item in chart.legend {
                let swatch = MacSurfaceView(fill: Palette.nsChart(item.colour), cornerRadius: 2.5)
                swatch.constrainSize(width: 9, height: 9)
                let label = MacLabel(item.name, size: .meta, color: Palette.nsTextSecondary, lines: 1)
                let key = MacHStackView(spacing: 5, alignment: .centerY, arrangedSubviews: [swatch, label])
                legendStack.addArrangedSubview(key)
            }
        }
        plotView.update(chart: chart)
        xAxisView.update(chart: chart)
        yAxisView.update(chart: chart)
    }
}

private final class ChartPlotView: MacView {
    private var chart: UsageChart?
    private var hoveredIndex: Int?
    private var trackingArea: NSTrackingArea?
    private let hoverCard = BarCardView()

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        hoverCard.isHidden = true
        addSubview(hoverCard)
    }

    func update(chart: UsageChart) {
        self.chart = chart
        if let hovered = hoveredIndex, !chart.bars.indices.contains(hovered) {
            hoveredIndex = nil
        }
        updateHoverCard()
        needsDisplay = true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseMoved(with event: NSEvent) {
        guard let chart, !chart.bars.isEmpty, bounds.width > 0 else { return }
        let point = convert(event.locationInWindow, from: nil)
        let slot = bounds.width / CGFloat(chart.bars.count)
        let index = min(chart.bars.count - 1, max(0, Int(point.x / slot)))
        if hoveredIndex != index {
            hoveredIndex = index
            updateHoverCard()
            needsDisplay = true
        }
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        if hoveredIndex != nil {
            hoveredIndex = nil
            updateHoverCard()
            needsDisplay = true
        }
    }

    override func layout() {
        super.layout()
        updateHoverCard()
    }

    override func applyAppearance() {
        super.applyAppearance()
        needsDisplay = true
    }

    private func updateHoverCard() {
        guard let chart, let hovered = hoveredIndex,
              chart.bars.indices.contains(hovered),
              !chart.bars[hovered].parts.isEmpty,
              bounds.width > 0
        else {
            hoverCard.isHidden = true
            return
        }
        let bar = chart.bars[hovered]
        hoverCard.update(bar: bar)
        hoverCard.layoutSubtreeIfNeeded()
        let size = hoverCard.fittingSize
        let slot = bounds.width / CGFloat(chart.bars.count)
        let middle = slot * (CGFloat(hovered) + 0.5)
        let placeLeft = middle > bounds.width / 2
        let x = placeLeft ? middle - slot / 2 - BarCardView.width - 6 : middle + slot / 2 + 6
        hoverCard.frame = NSRect(x: x, y: 0, width: BarCardView.width, height: size.height)
        hoverCard.isHidden = false
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let chart, bounds.width > 0, bounds.height > 0 else { return }
        let slot = bounds.width / CGFloat(max(chart.bars.count, 1))
        let barWidth = min(28, max(3, slot * 0.62))

        // Horizontal grid ticks
        for tick in chart.ticks {
            let y = bounds.height - bounds.height * tick.share - 1
            let color = tick.share == 0 ? Palette.nsText.withAlphaComponent(0.18) : Palette.nsLine
            color.setFill()
            NSRect(x: 0, y: max(0, y), width: bounds.width, height: 1).fill()
        }

        // Hovered column highlight
        if let hovered = hoveredIndex, chart.bars.indices.contains(hovered) {
            Palette.nsHover.setFill()
            NSRect(x: slot * CGFloat(hovered), y: 0, width: slot, height: bounds.height).fill()
        }

        // Stacked bars (parts are bottom-to-top)
        for (index, bar) in chart.bars.enumerated() where !bar.parts.isEmpty {
            let x = slot * CGFloat(index) + (slot - barWidth) / 2
            var currentBottom = bounds.height
            for (partIndex, part) in bar.parts.enumerated() {
                let isTop = partIndex == bar.parts.count - 1
                let h = max(1.5, bounds.height * part.share - (isTop ? 0 : 2))
                let y = currentBottom - h
                let rect = NSRect(x: x, y: y, width: barWidth, height: h)
                Palette.nsChart(part.colour).setFill()
                if isTop {
                    let path = topRoundedPath(rect: rect, radius: min(3, h / 2, barWidth / 2))
                    path.fill()
                } else {
                    rect.fill()
                }
                currentBottom = y - 2
            }
        }
    }

    /// Each bar speaks for itself, as it does under the pointer.
    override func accessibilityChildren() -> [Any]? {
        guard let chart, let window, !chart.bars.isEmpty else { return nil }
        let slot = bounds.width / CGFloat(chart.bars.count)
        return chart.bars.enumerated().map { index, bar in
            let column = NSRect(x: slot * CGFloat(index), y: 0, width: slot, height: bounds.height)
            return NSAccessibilityElement.element(
                withRole: .staticText, frame: window.convertToScreen(convert(column, to: nil)),
                label: UsageWords.bar(bar), parent: self)
        }
    }

    private func topRoundedPath(rect: NSRect, radius: CGFloat) -> NSBezierPath {
        // View is flipped: top edge is minY, bottom edge is maxY.
        let path = NSBezierPath()
        path.move(to: NSPoint(x: rect.minX, y: rect.maxY))
        path.line(to: NSPoint(x: rect.minX, y: rect.minY + radius))
        path.appendArc(
            withCenter: NSPoint(x: rect.minX + radius, y: rect.minY + radius),
            radius: radius, startAngle: 180, endAngle: 270, clockwise: false
        )
        path.line(to: NSPoint(x: rect.maxX - radius, y: rect.minY))
        path.appendArc(
            withCenter: NSPoint(x: rect.maxX - radius, y: rect.minY + radius),
            radius: radius, startAngle: 270, endAngle: 360, clockwise: false
        )
        path.line(to: NSPoint(x: rect.maxX, y: rect.maxY))
        path.close()
        return path
    }
}

private final class ChartXAxisView: MacView {
    private var chart: UsageChart?

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(false)
    }

    func update(chart: UsageChart) {
        self.chart = chart
        needsDisplay = true
    }

    override func applyAppearance() {
        super.applyAppearance()
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let chart, !chart.bars.isEmpty, bounds.width > 0 else { return }
        let slot = bounds.width / CGFloat(chart.bars.count)
        let attrs: [NSAttributedString.Key: Any] = [
            .font: Faces.ui(.caption),
            .foregroundColor: Palette.nsTextTertiary,
        ]
        for (index, bar) in chart.bars.enumerated() {
            guard let label = bar.label else { continue }
            let size = (label as NSString).size(withAttributes: attrs)
            let x = slot * (CGFloat(index) + 0.5) - size.width / 2
            let y = (bounds.height - size.height) / 2
            (label as NSString).draw(at: NSPoint(x: x, y: y), withAttributes: attrs)
        }
    }
}

private final class ChartYAxisView: MacView {
    private var chart: UsageChart?

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(false)
    }

    func update(chart: UsageChart) {
        self.chart = chart
        needsDisplay = true
    }

    override func applyAppearance() {
        super.applyAppearance()
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let chart, bounds.height > 0 else { return }
        let attrs: [NSAttributedString.Key: Any] = [
            .font: Faces.ui(.caption, digits: true),
            .foregroundColor: Palette.nsTextTertiary,
        ]
        for tick in chart.ticks {
            let size = (tick.label as NSString).size(withAttributes: attrs)
            let y = bounds.height - bounds.height * tick.share - size.height / 2
            (tick.label as NSString).draw(at: NSPoint(x: 0, y: y), withAttributes: attrs)
        }
    }
}

/// What the bar under the pointer holds.
private final class BarCardView: MacView {
    static let width: CGFloat = 168

    private let card = MacSurfaceView(
        fill: Palette.nsCard, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.well
    )
    private let stack = MacVStackView(spacing: 5, alignment: .leading, insets: NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10))

    init() {
        super.init(frame: .zero)
        elevation = .raised
        card.addPinnedSubview(stack)
        addPinnedSubview(card)
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func update(bar: UsageChart.Bar) {
        for sub in stack.arrangedSubviews {
            stack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }

        let title = MacLabel(bar.title, size: .meta, weight: .medium, color: Palette.nsText, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 8).isActive = true
        let tokens = MacLabel(bar.tokens, size: .meta, digits: true, color: Palette.nsText, lines: 1)
        let header = MacHStackView(spacing: 0, alignment: .centerY, arrangedSubviews: [title, spacer, tokens])
        stack.addArrangedSubview(header)
        header.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -20).isActive = true

        if bar.parts.count > 1 {
            for part in bar.parts.reversed() {
                let swatch = MacSurfaceView(fill: Palette.nsChart(part.colour), cornerRadius: 2.5)
                swatch.constrainSize(width: 8, height: 8)
                let name = MacLabel(part.name, size: .meta, color: Palette.nsTextSecondary, lines: 1)
                let pSpacer = NSView()
                pSpacer.translatesAutoresizingMaskIntoConstraints = false
                pSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
                pSpacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 8).isActive = true
                let pTokens = MacLabel(part.tokens, size: .meta, digits: true, color: Palette.nsTextSecondary, lines: 1)
                let row = MacHStackView(spacing: 6, alignment: .centerY, arrangedSubviews: [swatch, name, pSpacer, pTokens])
                stack.addArrangedSubview(row)
                row.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -20).isActive = true
            }
        } else if let only = bar.parts.first {
            let onlyLabel = MacLabel(only.name, size: .meta, color: Palette.nsTextSecondary, lines: 1)
            stack.addArrangedSubview(onlyLabel)
        }
    }
}
