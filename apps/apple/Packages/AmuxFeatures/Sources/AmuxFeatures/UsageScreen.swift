import AmuxCore
import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit

/// What the Usage screen asks of whoever pushed it.
public enum UsageAction: Equatable, Sendable {
    case range(ActivityRange)
    case openAccount([UInt8])
    case openAgent(AgentKey)
}

/// What is left of every provider account and what every agent used, or the
/// same of one account, pushed from its row here.
public final class UsageScreenController: AmuxViewController {
    private static let ranges: [ActivityRange] = [.today, .week, .month]
    private static let fewRows = 5

    private var page: AmuxWords.UsagePage
    private var account: [UInt8]?
    private var opens: @MainActor (AgentKey) -> Bool
    private let redeem: @MainActor (ResetView, UsageAccount) async -> String
    private let action: @MainActor (UsageAction) -> Void

    private var redeeming = false
    private var outcome: String?
    private var expandedSections: Set<String> = []
    private var touchedChartBar: Int?

    private let scrollView = UIScrollView()
    private let contentStack = VStackView(spacing: Space.xxl)
    private let rangeControl: UISegmentedControl

    public init(
        page: AmuxWords.UsagePage,
        account: [UInt8]? = nil,
        opens: @escaping @MainActor (AgentKey) -> Bool = { _ in true },
        redeem: @escaping @MainActor (ResetView, UsageAccount) async -> String = { _, _ in "" },
        action: @escaping @MainActor (UsageAction) -> Void,
        design: Design = .app
    ) {
        self.page = page
        self.account = account
        self.opens = opens
        self.redeem = redeem
        self.action = action
        self.rangeControl = UISegmentedControl(items: Self.ranges.map { UsageWords.range($0) })
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.alwaysBounceVertical = true
        view.addPinnedSubview(scrollView)
        setContentScrollView(scrollView, for: [.top, .bottom])

        scrollView.addSubview(contentStack)
        NSLayoutConstraint.activate([
            contentStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor, constant: Space.s),
            contentStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor, constant: -40),
            contentStack.leadingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.leadingAnchor, constant: design.metrics.gutter),
            contentStack.trailingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.trailingAnchor, constant: -design.metrics.gutter),
            contentStack.widthAnchor.constraint(
                equalTo: scrollView.frameLayoutGuide.widthAnchor, constant: -(design.metrics.gutter * 2)),
        ])

        rangeControl.translatesAutoresizingMaskIntoConstraints = false
        rangeControl.accessibilityIdentifier = "usage.range"
        rangeControl.accessibilityLabel = String(localized: "Range")
        rangeControl.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            let index = self.rangeControl.selectedSegmentIndex
            guard Self.ranges.indices.contains(index) else { return }
            self.touchedChartBar = nil
            self.action(.range(Self.ranges[index]))
        }, for: .valueChanged)

        view.isAccessibilityElement = false
        rebuild()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        if isViewLoaded {
            rebuild()
        }
    }

    public func update(
        page: AmuxWords.UsagePage,
        account: [UInt8]? = nil,
        opens: @escaping @MainActor (AgentKey) -> Bool
    ) {
        let rangeChanged = self.page.range != page.range || self.account != account
        self.page = page
        self.account = account
        self.opens = opens
        if rangeChanged {
            touchedChartBar = nil
        }
        if isViewLoaded {
            rebuild()
        }
    }

    // MARK: - Building sections

    private func rebuild() {
        let selected = page.account(account)
        let reportValue = selected?.providerName ?? ""
        view.accessibilityIdentifier = "usage"
        view.accessibilityValue = reportValue
        view.setAmuxReport("usage", value: reportValue)

        // Detach persistent segmented control before clearing the stack so it stays intact.
        rangeControl.removeFromSuperview()
        for subview in contentStack.arrangedSubviews {
            contentStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }

        if let selected {
            contentStack.addArrangedSubview(makeHeader(title: selected.providerName, detail: UsageWords.detail(selected)))
            if selected.signedIn {
                contentStack.addArrangedSubview(makeLimitsSection(selected))
            }
            if !selected.resets.isEmpty || outcome != nil {
                contentStack.addArrangedSubview(makeResetsSection(selected))
            }
        } else {
            contentStack.addArrangedSubview(makeHeader(title: String(localized: "Usage"), detail: nil))
            if !page.current.isEmpty {
                contentStack.addArrangedSubview(makeAccountsSection())
            }
        }
        contentStack.addArrangedSubview(makeActivitySection(accountKey: selected?.key))
    }

    private func makeHeader(title: String, detail: String?) -> UIView {
        let titleLabel = AmuxLabel(title, role: .screenTitle, ink: design.ink, design: design)
        var views: [UIView] = [titleLabel]
        if let detail {
            views.append(AmuxLabel(detail, role: .detail, ink: design.inkMuted, design: design))
        }
        return VStackView(spacing: 4, arrangedSubviews: views)
    }

    // MARK: - Limits & Accounts

    private func makeAccountsSection() -> UIView {
        let head = SectionHeadView(title: String(localized: "Limits"), design: design)
        let rowsStack = makeRuleSeparatedStack(page.current.map { makeAccountRow($0) })
        return VStackView(spacing: Space.xs, arrangedSubviews: [head, rowsStack])
    }

    private func makeAccountRow(_ account: UsageAccount) -> UIView {
        let mark = ProviderMarkUIView(
            provider: account.provider,
            name: account.providerName,
            size: 18,
            ink: design.ink.uiColor,
            design: design
        )
        mark.isAccessibilityElement = false

        let nameLabel = AmuxLabel(account.providerName, role: .bodyEmphasis, ink: design.ink, design: design)
        let detailLabel = AmuxLabel(UsageWords.detail(account), role: .caption, ink: design.inkMuted, lines: 1, design: design)
        detailLabel.lineBreakMode = .byTruncatingMiddle
        let names = VStackView(spacing: 1, arrangedSubviews: [nameLabel, detailLabel])

        let chevron = AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor)
        let spacer = UIView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let topRow = HStackView(spacing: 10, alignment: .center, arrangedSubviews: [mark, names, spacer, chevron])

        let bottomView: UIView
        if let tightest = account.tightestLimit {
            bottomView = LimitLineView(limit: tightest, now: page.now, design: design)
        } else {
            bottomView = AmuxLabel(UsageWords.noLimits(account), role: .detail, ink: design.inkMuted, design: design)
        }

        let inner = VStackView(
            spacing: Space.m,
            insets: UIEdgeInsets(top: Space.m, left: 0, bottom: Space.m, right: 0),
            arrangedSubviews: [topRow, bottomView]
        )
        let button = AmuxButton(
            identifier: "usage.account.\(account.provider)",
            label: account.providerName,
            style: .row(),
            design: design,
            content: inner
        )
        button.onTap(owner: self) { vc in
            vc.action(.openAccount(account.key))
        }
        return button
    }

    private func makeLimitsSection(_ account: UsageAccount) -> UIView {
        let head = SectionHeadView(
            title: String(localized: "Limits"),
            trailing: UsageWords.updated(account, now: page.now),
            design: design
        )
        var views: [UIView] = [head]
        if account.limits.isEmpty {
            views.append(AmuxLabel(UsageWords.noLimits(account), role: .detail, ink: design.inkMuted, design: design))
        } else {
            let list = VStackView(
                spacing: Space.l,
                arrangedSubviews: account.limits.map { LimitLineView(limit: $0, now: page.now, design: design) }
            )
            views.append(list)
        }
        return VStackView(spacing: Space.s, arrangedSubviews: views)
    }

    private func makeResetsSection(_ account: UsageAccount) -> UIView {
        let head = SectionHeadView(title: String(localized: "Resets to redeem"), design: design)
        let rows = account.resets.map { reset -> UIView in
            let titleLabel = AmuxLabel(UsageWords.reset(reset), role: .body, ink: design.ink, design: design)
            var leftViews: [UIView] = [titleLabel]
            if let expires = UsageWords.expires(reset, now: page.now) {
                leftViews.append(AmuxLabel(expires, role: .caption, ink: design.inkMuted, design: design))
            }
            let leftStack = VStackView(spacing: 2, arrangedSubviews: leftViews)
            let redeemButton = ActionButton(
                String(localized: "Redeem…"),
                kind: .quiet,
                fill: false,
                identifier: "usage.redeem",
                accessibilityLabel: String(localized: "Redeem…"),
                design: design
            )
            let canRedeem = !redeeming && account.redeemOn != nil
            redeemButton.setEnabled(canRedeem)
            redeemButton.alpha = account.redeemOn == nil ? 0.5 : 1
            redeemButton.button.onTap(owner: self) { [weak redeemButton] vc in
                vc.confirmRedeem(reset: reset, account: account, sourceView: redeemButton)
            }

            let spacer = UIView()
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
            return HStackView(
                spacing: Space.m,
                alignment: .center,
                insets: UIEdgeInsets(top: Space.s, left: 0, bottom: Space.s, right: 0),
                flipsAtAccessibilitySizes: true,
                accessibilityAlignment: .leading,
                accessibilitySpacing: Space.s,
                arrangedSubviews: [leftStack, spacer, redeemButton]
            )
        }
        var views: [UIView] = [head, makeRuleSeparatedStack(rows)]
        if account.redeemOn == nil {
            views.append(ExplainLabel(String(localized: "No device signed in to this account is in reach."), design: design))
        }
        if let outcome {
            let outcomeLabel = ExplainLabel(outcome, design: design)
            outcomeLabel.isAccessibilityElement = true
            outcomeLabel.accessibilityIdentifier = "usage.redeemed"
            outcomeLabel.accessibilityValue = outcome
            views.append(outcomeLabel)
        }
        return VStackView(spacing: Space.xs, arrangedSubviews: views)
    }

    private func confirmRedeem(reset: ResetView, account: UsageAccount, sourceView: UIView?) {
        let alert = UIAlertController(
            title: String(localized: "Redeem this reset?"),
            message: UsageWords.redeemWarning(account),
            preferredStyle: .actionSheet
        )
        let confirm = UIAlertAction(title: String(localized: "Redeem"), style: .default) { [weak self] _ in
            guard let self else { return }
            self.redeeming = true
            self.outcome = nil
            self.rebuild()
            Task { @MainActor [weak self] in
                guard let self else { return }
                let result = await self.redeem(reset, account)
                self.outcome = result
                self.redeeming = false
                self.rebuild()
            }
        }
        confirm.accessibilityIdentifier = "usage.redeem.confirm"
        confirm.accessibilityLabel = String(localized: "Redeem")
        alert.addAction(confirm)
        alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel))
        if let popover = alert.popoverPresentationController {
            popover.sourceView = sourceView ?? view
            popover.sourceRect = sourceView?.bounds ?? CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1)
        }
        present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }

    // MARK: - Activity

    private func makeActivitySection(accountKey: [UInt8]?) -> UIView {
        let head = SectionHeadView(
            title: String(localized: "Activity"),
            trailing: page.activity.flatMap(UsageWords.missing),
            design: design
        )
        let selectedIndex = Self.ranges.firstIndex(of: page.range) ?? 1
        if rangeControl.selectedSegmentIndex != selectedIndex {
            rangeControl.selectedSegmentIndex = selectedIndex
        }
        rangeControl.accessibilityValue = UsageWords.range(page.range)
        let headerGroup = VStackView(spacing: Space.s, arrangedSubviews: [head, rangeControl])

        var views: [UIView] = [headerGroup]
        if let activity = page.activity, let summary = page.summary(accountKey) {
            if summary.used.tokens > 0 {
                views.append(makeFiguresGrid(summary))
                let chartView = TokenChartView(
                    chart: UsageChart(summary, range: page.range),
                    selectedBar: touchedChartBar,
                    design: design
                ) { [weak self] next in
                    self?.touchedChartBar = next
                }
                views.append(chartView)
                let lists = makeUsedLists(summary, showAgents: accountKey != nil)
                let listsWrap = VStackView(
                    spacing: 0,
                    insets: UIEdgeInsets(top: Space.l, left: 0, bottom: 0, right: 0),
                    arrangedSubviews: [lists]
                )
                views.append(listsWrap)
            } else {
                let empty = ExplainLabel(UsageWords.nothingUsed(activity), design: design)
                views.append(VStackView(
                    spacing: 0,
                    insets: UIEdgeInsets(top: Space.xl, left: 0, bottom: Space.xl, right: 0),
                    arrangedSubviews: [empty]
                ))
            }
        } else {
            let asking = ExplainLabel(String(localized: "Asking your devices…"), design: design)
            views.append(VStackView(
                spacing: 0,
                insets: UIEdgeInsets(top: Space.xl, left: 0, bottom: Space.xl, right: 0),
                arrangedSubviews: [asking]
            ))
        }
        return VStackView(spacing: Space.l, arrangedSubviews: views)
    }

    private func makeFiguresGrid(_ summary: ActivitySummary) -> UIView {
        let tiles: [UIView] = [
            makeFigureTile(
                name: String(localized: "Tokens"),
                figure: UsageWords.tokens(summary.used.tokens),
                note: UsageWords.cached(summary.used)
            ),
            makeFigureTile(
                name: String(localized: "Time working"),
                figure: UsageWords.working(ms: summary.used.workMs),
                note: summary.agents.isEmpty ? nil : UsageWords.across(agents: summary.agents.count)
            ),
            makeFigureTile(
                name: String(localized: "Value at API prices"),
                figure: UsageWords.cost(summary.used),
                note: UsageWords.costNote(summary.used)
            ),
        ]
        if traitCollection.preferredContentSizeCategory.isAccessibilityCategory {
            return VStackView(spacing: Space.l, arrangedSubviews: tiles)
        }
        let firstRow = HStackView(
            spacing: Space.l,
            alignment: .top,
            distribution: .fillEqually,
            arrangedSubviews: [tiles[0], tiles[1]]
        )
        let secondRow = HStackView(
            spacing: Space.l,
            alignment: .top,
            distribution: .fillEqually,
            arrangedSubviews: [tiles[2], UIView()]
        )
        return VStackView(spacing: Space.l, arrangedSubviews: [firstRow, secondRow])
    }

    private func makeFigureTile(name: String, figure: String, note: String?) -> UIView {
        let nameLabel = AmuxLabel(name, role: .caption, ink: design.inkMuted, design: design)
        let valueLabel = AmuxLabel(figure, role: .screenTitle, ink: design.ink, lines: 1, design: design)
        valueLabel.adjustsFontSizeToFitWidth = true
        valueLabel.minimumScaleFactor = 0.6
        var views: [UIView] = [nameLabel, valueLabel]
        if let note {
            views.append(AmuxLabel(note, role: .caption, ink: design.inkFaint, design: design))
        }
        let stack = VStackView(spacing: 2, arrangedSubviews: views)
        stack.isAccessibilityElement = true
        stack.accessibilityLabel = [name, figure, note].compactMap { $0 }.joined(separator: ", ")
        return stack
    }

    private struct UsedLine {
        let id: String
        let name: String
        var note: String?
        let used: UsedView
        let mark: UIView
        var quiet = false
        var open: (@MainActor () -> Void)?
    }

    private func makeUsedLists(_ summary: ActivitySummary, showAgents: Bool) -> UIView {
        var sections: [UIView] = []
        let modelLines = summary.models.map { model in
            UsedLine(
                id: "\(model.provider)/\(model.name)",
                name: model.name,
                used: model.used,
                mark: ProviderMarkUIView(
                    provider: model.provider,
                    name: "",
                    size: 16,
                    ink: design.inkMuted.uiColor,
                    design: design
                )
            )
        }
        if let section = makeUsedListSection(key: "models", title: String(localized: "By model"), lines: modelLines) {
            sections.append(section)
        }
        let repoLines = summary.repositories.map { of in
            UsedLine(
                id: of.repository.key,
                name: of.repository.name,
                note: UsageWords.agents(Int(of.agents)),
                used: of.used,
                mark: RepositoryTileUIView(repository: of.repository, size: 18, design: design)
            )
        }
        if let section = makeUsedListSection(key: "repos", title: String(localized: "By repository"), lines: repoLines) {
            sections.append(section)
        }
        if showAgents {
            var agentLines: [UsedLine] = []
            for agent in summary.agents {
                let canOpen = !agent.deleted && opens(agent.agent)
                let openAction: (@MainActor () -> Void)?
                if canOpen {
                    let target = agent.agent
                    openAction = { [weak self] in self?.action(.openAgent(target)) }
                } else {
                    openAction = nil
                }
                agentLines.append(UsedLine(
                    id: "\(agent.agent.host)/\(agent.agent.agent)",
                    name: agent.name,
                    note: UsageWords.place(agent),
                    used: agent.used,
                    mark: RepositoryTileUIView(repository: agent.repository, size: 18, design: design),
                    quiet: agent.deleted,
                    open: openAction
                ))
            }
            if let section = makeUsedListSection(key: "agents", title: String(localized: "Agents"), lines: agentLines) {
                sections.append(section)
            }
        }
        return VStackView(spacing: Space.xl, arrangedSubviews: sections)
    }

    private func makeUsedListSection(key: String, title: String, lines: [UsedLine]) -> UIView? {
        guard !lines.isEmpty else { return nil }
        let head = SectionHeadView(title: title, design: design)
        let expanded = expandedSections.contains(key)
        let shown = expanded ? lines : Array(lines.prefix(Self.fewRows))
        let rows = shown.map { makeUsedRow($0) }
        var views: [UIView] = [head, makeRuleSeparatedStack(rows)]
        if lines.count > Self.fewRows, !expanded {
            let showAllTitle = String(localized: "Show all \(lines.count)")
            let label = AmuxLabel(showAllTitle, role: .detail, ink: design.inkMuted, design: design)
            let showAllButton = AmuxButton(
                identifier: "usage.show-all.\(key)",
                label: showAllTitle,
                style: .control,
                design: design,
                content: label
            )
            showAllButton.constrainMinSize(height: 44)
            showAllButton.onTap(owner: self) { vc in
                vc.expandedSections.insert(key)
                vc.rebuild()
            }
            views.append(HStackView(spacing: 0, alignment: .leading, arrangedSubviews: [showAllButton, UIView()]))
        }
        return VStackView(spacing: 0, arrangedSubviews: views)
    }

    private func makeUsedRow(_ line: UsedLine) -> UIView {
        let markSlot = UIView()
        markSlot.translatesAutoresizingMaskIntoConstraints = false
        markSlot.constrainSize(width: 18)
        line.mark.isAccessibilityElement = false
        markSlot.addSubview(line.mark)
        line.mark.center(in: markSlot)

        let nameLabel = AmuxLabel(
            line.name,
            role: .body,
            ink: line.quiet ? design.inkMuted : design.ink,
            lines: 1,
            design: design
        )
        nameLabel.lineBreakMode = .byTruncatingMiddle
        var nameViews: [UIView] = [nameLabel]
        if let note = line.note, !note.isEmpty {
            let noteLabel = AmuxLabel(note, role: .caption, ink: design.inkFaint, lines: 1, design: design)
            nameViews.append(noteLabel)
        }
        let nameStack = VStackView(spacing: 1, arrangedSubviews: nameViews)

        let tokensText = UsageWords.tokens(line.used.tokens)
        let costText = UsageWords.cost(line.used)
        let tokensLabel = AmuxLabel(tokensText, role: .body, ink: design.ink, monospacedDigits: true, lines: 1, design: design)
        let costLabel = AmuxLabel(costText, role: .caption, ink: design.inkMuted, monospacedDigits: true, lines: 1, design: design)
        let numbersStack = VStackView(spacing: 1, alignment: .trailing, arrangedSubviews: [tokensLabel, costLabel])
        numbersStack.setContentCompressionResistancePriority(.required, for: .horizontal)
        numbersStack.setContentHuggingPriority(.required, for: .horizontal)

        let spacer = UIView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let rowContent = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 9, left: 0, bottom: 9, right: 0),
            arrangedSubviews: [markSlot, nameStack, spacer, numbersStack]
        )
        rowContent.constrainMinSize(height: 44)

        let spoken = [line.name, line.note, tokensText, costText].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")
        if let open = line.open {
            let button = AmuxButton(
                identifier: "usage.agent.\(line.id)",
                label: spoken,
                style: .row(),
                design: design,
                content: rowContent
            )
            button.onTap = open
            return button
        } else {
            rowContent.isAccessibilityElement = true
            rowContent.accessibilityLabel = spoken
            return rowContent
        }
    }

    private func makeRuleSeparatedStack(_ rows: [UIView]) -> UIView {
        let stack = VStackView(spacing: 0)
        for (index, row) in rows.enumerated() {
            if index > 0 {
                stack.addArrangedSubview(HairlineView(axis: .horizontal, design: design))
            }
            stack.addArrangedSubview(row)
        }
        return stack
    }
}

// MARK: - CoreGraphics TokenChartView

/// Tokens by day, or by hour for today, stacked by provider. Touching a bar
/// says what it holds where the legend was.
final class TokenChartView: AmuxView {
    private static let plotHeight: CGFloat = 170
    private static let daysHeight: CGFloat = 16
    private static let tickColumnWidth: CGFloat = 36

    private let chart: UsageChart
    private var touched: Int?
    private let onSelectBar: (Int?) -> Void

    private let legendContainer = VStackView(spacing: Space.xs, alignment: .leading)
    private let plotCanvas: PlotCanvasView
    private let ticksView: TicksColumnView

    init(
        chart: UsageChart,
        selectedBar: Int?,
        design: Design = .app,
        onSelectBar: @escaping (Int?) -> Void = { _ in }
    ) {
        self.chart = chart
        self.touched = selectedBar
        self.onSelectBar = onSelectBar
        self.plotCanvas = PlotCanvasView(chart: chart, touched: selectedBar, design: design)
        self.ticksView = TicksColumnView(ticks: chart.ticks, plotHeight: Self.plotHeight, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        plotCanvas.onToggleIndex = { [weak self] index in
            guard let self else { return }
            self.touched = self.touched == index ? nil : index
            self.plotCanvas.touched = self.touched
            self.rebuildLegend()
            self.onSelectBar(self.touched)
        }
        plotCanvas.constrainSize(height: Self.plotHeight + Space.xs + Self.daysHeight)
        ticksView.constrainSize(width: Self.tickColumnWidth, height: Self.plotHeight)

        let bodyRow = HStackView(
            spacing: Space.s,
            alignment: .top,
            arrangedSubviews: [plotCanvas, ticksView]
        )
        let stack = VStackView(spacing: Space.m, arrangedSubviews: [legendContainer, bodyRow])
        legendContainer.constrainMinSize(height: 18)
        addPinnedSubview(stack)
        rebuildLegend()
    }

    override func applyAppearance() {
        super.applyAppearance()
        rebuildLegend()
        plotCanvas.setNeedsDisplay()
        ticksView.setNeedsDisplay()
    }

    private func rebuildLegend() {
        for subview in legendContainer.arrangedSubviews {
            legendContainer.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        let selectedBar = touched.flatMap { chart.bars.indices.contains($0) ? chart.bars[$0] : nil }
        var items: [UIView] = []
        if let bar = selectedBar {
            items.append(AmuxLabel("\(bar.title): \(bar.tokens)", role: .caption, ink: design.ink, design: design))
        }
        let parts = selectedBar?.parts ?? chart.legend
        for part in parts {
            let swatch = UIView()
            swatch.translatesAutoresizingMaskIntoConstraints = false
            swatch.backgroundColor = ProviderMarkUIView.uiColor(part.colour)
            swatch.layer.cornerRadius = 3
            swatch.layer.cornerCurve = .continuous
            swatch.constrainSize(width: 10, height: 10)

            let text = selectedBar == nil ? part.name : "\(part.name) \(part.tokens)"
            let label = AmuxLabel(text, role: .caption, ink: design.inkMuted, design: design)
            let item = HStackView(spacing: 5, alignment: .center, arrangedSubviews: [swatch, label])
            item.isAccessibilityElement = true
            item.accessibilityLabel = text
            items.append(item)
        }
        if traitCollection.preferredContentSizeCategory.isAccessibilityCategory || items.count > 3 {
            for item in items {
                legendContainer.addArrangedSubview(item)
            }
        } else {
            let row = HStackView(spacing: Space.m, alignment: .center, arrangedSubviews: items + [UIView()])
            legendContainer.addArrangedSubview(row)
        }
    }

    private final class PlotCanvasView: AmuxView {
        let chart: UsageChart
        var touched: Int? {
            didSet {
                if touched != oldValue {
                    setNeedsDisplay()
                }
            }
        }
        var onToggleIndex: ((Int) -> Void)?
        private var cachedAccessibilityElements: [UIAccessibilityElement] = []

        init(chart: UsageChart, touched: Int?, design: Design) {
            self.chart = chart
            self.touched = touched
            super.init(design: design)
            translatesAutoresizingMaskIntoConstraints = false
            backgroundColor = .clear
            isOpaque = false
            isAccessibilityElement = false
            let tap = UITapGestureRecognizer(target: self, action: #selector(handleTap(_:)))
            addGestureRecognizer(tap)
        }

        override func applyAppearance() {
            super.applyAppearance()
            setNeedsDisplay()
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            setNeedsDisplay()
            rebuildAccessibilityElements()
        }

        @objc private func handleTap(_ gesture: UITapGestureRecognizer) {
            guard !chart.bars.isEmpty, bounds.width > 0 else { return }
            let location = gesture.location(in: self)
            let slot = bounds.width / CGFloat(chart.bars.count)
            let index = min(chart.bars.count - 1, max(0, Int(location.x / slot)))
            onToggleIndex?(index)
        }

        override func draw(_ rect: CGRect) {
            guard let ctx = UIGraphicsGetCurrentContext(), bounds.width > 0 else { return }
            let plotHeight = TokenChartView.plotHeight
            let hairline = design.metrics.hairline
            let faintColor = design.inkFaint.uiColor.resolvedColor(with: traitCollection)
            let lineColor = design.hairline.uiColor.resolvedColor(with: traitCollection)

            // Horizontal tick grid lines
            for tick in chart.ticks {
                let y = plotHeight - plotHeight * CGFloat(tick.share) - hairline / 2
                ctx.setFillColor((tick.share == 0 ? faintColor : lineColor).cgColor)
                ctx.fill(CGRect(x: 0, y: max(0, y), width: bounds.width, height: hairline))
            }

            guard !chart.bars.isEmpty else { return }
            let slot = bounds.width / CGFloat(chart.bars.count)
            let barWidth = min(26, max(3, slot * 0.62))
            let dayFont = UIFont.systemFont(ofSize: 11)
            let dayAttrs: [NSAttributedString.Key: Any] = [
                .font: dayFont,
                .foregroundColor: faintColor,
            ]

            for (index, bar) in chart.bars.enumerated() {
                let centerX = slot * (CGFloat(index) + 0.5)
                let alpha: CGFloat = (touched == nil || touched == index) ? 1.0 : 0.4
                var currentBottom = plotHeight
                for (partIndex, part) in bar.parts.enumerated() {
                    let isTop = partIndex == bar.parts.count - 1
                    let rawHeight = plotHeight * CGFloat(part.share)
                    let partHeight = max(1.5, rawHeight - (isTop ? 0 : 2))
                    let partRect = CGRect(
                        x: centerX - barWidth / 2,
                        y: currentBottom - partHeight,
                        width: barWidth,
                        height: partHeight
                    )
                    let path: UIBezierPath
                    if isTop {
                        path = UIBezierPath(
                            roundedRect: partRect,
                            byRoundingCorners: [.topLeft, .topRight],
                            cornerRadii: CGSize(width: 3, height: 3)
                        )
                    } else {
                        path = UIBezierPath(rect: partRect)
                    }
                    ctx.setFillColor(ProviderMarkUIView.uiColor(part.colour).withAlphaComponent(alpha).cgColor)
                    ctx.addPath(path.cgPath)
                    ctx.fillPath()
                    currentBottom -= partHeight + 2
                }

                if let label = bar.label {
                    let text = NSString(string: label)
                    let size = text.size(withAttributes: dayAttrs)
                    let x = max(0, min(bounds.width - size.width, centerX - size.width / 2))
                    let y = plotHeight + Space.xs + (TokenChartView.daysHeight - size.height) / 2
                    text.draw(at: CGPoint(x: x, y: y), withAttributes: dayAttrs)
                }
            }
        }

        private func rebuildAccessibilityElements() {
            guard !chart.bars.isEmpty, bounds.width > 0 else {
                cachedAccessibilityElements = []
                accessibilityElements = []
                return
            }
            let slot = bounds.width / CGFloat(chart.bars.count)
            let elements = chart.bars.enumerated().map { index, bar -> UIAccessibilityElement in
                let element = UIAccessibilityElement(accessibilityContainer: self)
                element.accessibilityLabel = UsageWords.bar(bar)
                element.accessibilityFrameInContainerSpace = CGRect(
                    x: CGFloat(index) * slot,
                    y: 0,
                    width: slot,
                    height: TokenChartView.plotHeight
                )
                return element
            }
            cachedAccessibilityElements = elements
            accessibilityElements = elements
        }
    }

    private final class TicksColumnView: AmuxView {
        let ticks: [UsageChart.Tick]
        let plotHeight: CGFloat

        init(ticks: [UsageChart.Tick], plotHeight: CGFloat, design: Design) {
            self.ticks = ticks
            self.plotHeight = plotHeight
            super.init(design: design)
            translatesAutoresizingMaskIntoConstraints = false
            backgroundColor = .clear
            isOpaque = false
            isAccessibilityElement = false
            accessibilityElementsHidden = true
        }

        override func applyAppearance() {
            super.applyAppearance()
            setNeedsDisplay()
        }

        override func draw(_ rect: CGRect) {
            let faintColor = design.inkFaint.uiColor.resolvedColor(with: traitCollection)
            let font = UIFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular)
            let attrs: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: faintColor,
            ]
            for tick in ticks {
                let text = NSString(string: tick.label)
                let size = text.size(withAttributes: attrs)
                let y = plotHeight - plotHeight * CGFloat(tick.share) - size.height / 2
                text.draw(at: CGPoint(x: 0, y: max(0, min(plotHeight - size.height, y))), withAttributes: attrs)
            }
        }
    }
}
