import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// What the Usage screen asks of whoever pushed it.
public enum UsageAction: Equatable, Sendable {
    case range(ActivityRange)
    case openAccount([UInt8])
    case openAgent(AgentKey)
}

/// What is left of every provider account and what every agent used, or the
/// same of one account, pushed from its row here.
public struct UsageScreen: View {
    @Environment(\.design) private var design
    private let page: UsagePage
    private let account: [UInt8]?
    /// Whether an agent is still there to open.
    private let opens: @MainActor (AgentKey) -> Bool
    /// Redeems a reset, which cannot be undone, and says what came of it.
    private let redeem: @MainActor (ResetView, UsageAccount) async -> String
    private let actions: @MainActor (UsageAction) -> Void
    @State private var confirming: ResetView?
    @State private var redeeming = false
    @State private var outcome: String?

    public init(
        page: UsagePage, account: [UInt8]? = nil, opens: @escaping @MainActor (AgentKey) -> Bool = { _ in true },
        redeem: @escaping @MainActor (ResetView, UsageAccount) async -> String = { _, _ in "" },
        actions: @escaping @MainActor (UsageAction) -> Void
    ) {
        self.page = page
        self.account = account
        self.opens = opens
        self.redeem = redeem
        self.actions = actions
    }

    public var body: some View {
        ZStack(alignment: .topLeading) {
            Ground()
            ScrollView {
                VStack(alignment: .leading, spacing: Space.xxl) {
                    if let account = page.account(account) {
                        head(account.providerName, UsageWords.detail(account))
                        if account.signedIn { limits(account) }
                        if !account.resets.isEmpty || outcome != nil { resets(account) }
                    } else {
                        head(String(localized: "Usage"), nil)
                        if !page.current.isEmpty { accounts }
                    }
                    UsageActivity(page: page, account: page.account(account)?.key, opens: opens, actions: actions)
                }
                .padding(.horizontal, design.metrics.gutter)
                .padding(.top, Space.s)
                .padding(.bottom, 40)
            }
            .scrollIndicators(.hidden)
        }
        .backBar()
        .accessibilityElement(children: .contain)
        .identified("usage", value: page.account(account)?.providerName ?? "")
    }

    private func head(_ title: String, _ detail: String?) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).designFont(.screenTitle, design).foregroundStyle(design.ink.color)
            if let detail {
                Text(detail).designFont(.detail, design).foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    // MARK: - Limits

    /// Each account by the window it is nearest running out of.
    private var accounts: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            SectionHead(title: String(localized: "Limits"))
            UsageRows(page.current) { account in
                Button { actions(.openAccount(account.key)) } label: {
                    VStack(alignment: .leading, spacing: Space.m) {
                        HStack(spacing: 10) {
                            ProviderMarkView(
                                provider: account.provider, name: account.providerName, size: 18, ink: design.ink.color)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(account.providerName).designFont(.bodyEmphasis, design)
                                    .foregroundStyle(design.ink.color)
                                Text(UsageWords.detail(account)).designFont(.caption, design)
                                    .foregroundStyle(design.inkMuted.color).lineLimit(1).truncationMode(.middle)
                            }
                            Spacer(minLength: 8)
                            Icon(.chevronRight, size: 14).foregroundStyle(design.inkFaint.color)
                        }
                        if let tightest = account.tightestLimit {
                            LimitLine(limit: tightest, now: page.now)
                        } else {
                            Text(UsageWords.noLimits(account)).designFont(.detail, design)
                                .foregroundStyle(design.inkMuted.color)
                        }
                    }
                    .padding(.vertical, Space.m)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.amuxRow)
                .identified("usage.account.\(account.provider)", label: account.providerName)
            }
        }
    }

    private func limits(_ account: UsageAccount) -> some View {
        VStack(alignment: .leading, spacing: Space.s) {
            SectionHead(
                title: String(localized: "Limits"), trailing: UsageWords.updated(account, now: page.now))
            if account.limits.isEmpty {
                Text(UsageWords.noLimits(account)).designFont(.detail, design).foregroundStyle(design.inkMuted.color)
            }
            VStack(alignment: .leading, spacing: Space.l) {
                ForEach(Array(account.limits.enumerated()), id: \.offset) { _, limit in
                    LimitLine(limit: limit, now: page.now)
                }
            }
        }
    }

    private func resets(_ account: UsageAccount) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            SectionHead(title: String(localized: "Resets to redeem"))
            UsageRows(account.resets) { reset in
                HStack(spacing: Space.m) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(UsageWords.reset(reset)).designFont(.body, design).foregroundStyle(design.ink.color)
                        if let expires = UsageWords.expires(reset, now: page.now) {
                            Text(expires).designFont(.caption, design).foregroundStyle(design.inkMuted.color)
                        }
                    }
                    Spacer(minLength: 8)
                    Button { confirming = reset } label: { ActionLabel(String(localized: "Redeem…"), kind: .quiet) }
                        .buttonStyle(.amuxControl)
                        .disabled(redeeming || account.redeemOn == nil)
                        .opacity(account.redeemOn == nil ? 0.5 : 1)
                        .identified("usage.redeem", label: String(localized: "Redeem…"))
                }
                .padding(.vertical, Space.s)
            }
            if account.redeemOn == nil {
                Explain(String(localized: "No device signed in to this account is in reach."))
            }
            if let outcome { Explain(outcome).identified("usage.redeemed", value: outcome) }
        }
        .confirmationDialog(
            String(localized: "Redeem this reset?"),
            isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
            titleVisibility: .visible, presenting: confirming
        ) { reset in
            Button(String(localized: "Redeem")) {
                redeeming = true
                outcome = nil
                Task {
                    outcome = await redeem(reset, account)
                    redeeming = false
                }
            }
            .identified("usage.redeem.confirm", label: String(localized: "Redeem"))
            Button(String(localized: "Cancel"), role: .cancel) {}
        } message: { _ in
            Text(UsageWords.redeemWarning(account))
        }
    }
}



/// Rows with a hairline between each.
private struct UsageRows<Item: Identifiable, Row: View>: View {
    @Environment(\.design) private var design
    let items: [Item]
    let row: (Item) -> Row

    init(_ items: [Item], @ViewBuilder row: @escaping (Item) -> Row) {
        self.items = items
        self.row = row
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                if index > 0 {
                    Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
                }
                row(item)
            }
        }
    }
}

// MARK: - Activity

private struct UsageActivity: View {
    @Environment(\.design) private var design
    let page: UsagePage
    let account: [UInt8]?
    let opens: @MainActor (AgentKey) -> Bool
    let actions: @MainActor (UsageAction) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.l) {
            VStack(alignment: .leading, spacing: Space.s) {
                SectionHead(
                    title: String(localized: "Activity"), trailing: page.activity.flatMap(UsageWords.missing))
                Picker(
                    String(localized: "Range"),
                    selection: Binding(get: { page.range }, set: { actions(.range($0)) })
                ) {
                    ForEach([ActivityRange.today, .week, .month], id: \.self) { Text(UsageWords.range($0)).tag($0) }
                }
                .pickerStyle(.segmented)
                .identified("usage.range", value: UsageWords.range(page.range))
            }
            if let activity = page.activity, let summary = page.summary(account) {
                if summary.used.tokens > 0 {
                    figures(summary)
                    TokenChart(chart: UsageChart(summary, range: page.range))
                    lists(summary).padding(.top, Space.l)
                } else {
                    Explain(UsageWords.nothingUsed(activity)).padding(.vertical, Space.xl)
                }
            } else {
                // The devices answer in a moment, and one out of reach only
                // at the end of it.
                Explain(String(localized: "Asking your devices…")).padding(.vertical, Space.xl)
            }
        }
    }

    /// Two to a line, and one under another at the largest text sizes.
    private func figures(_ summary: ActivitySummary) -> some View {
        LazyVGrid(
            columns: [GridItem(.adaptive(minimum: 150), spacing: Space.l, alignment: .topLeading)],
            alignment: .leading, spacing: Space.l
        ) {
            figure(
                String(localized: "Tokens"), UsageWords.tokens(summary.used.tokens), UsageWords.cached(summary.used))
            figure(
                String(localized: "Time working"), UsageWords.working(ms: summary.used.workMs),
                summary.agents.isEmpty ? nil : UsageWords.across(agents: summary.agents.count))
            figure(
                String(localized: "Value at API prices"), UsageWords.cost(summary.used),
                UsageWords.costNote(summary.used))
        }
    }

    private func figure(_ name: String, _ figure: String, _ note: String?) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(name).designFont(.caption, design).foregroundStyle(design.inkMuted.color)
            Text(figure).designFont(.screenTitle, design).foregroundStyle(design.ink.color)
                .lineLimit(1).minimumScaleFactor(0.6)
            if let note { Text(note).designFont(.caption, design).foregroundStyle(design.inkFaint.color) }
        }
        .accessibilityElement(children: .combine)
    }

    private func lists(_ summary: ActivitySummary) -> some View {
        VStack(alignment: .leading, spacing: Space.xl) {
            UsedList(
                title: String(localized: "By model"),
                lines: summary.models.map { model in
                    .init(
                        id: "\(model.provider)/\(model.name)", name: model.name, used: model.used,
                        mark: AnyView(ProviderMarkView(
                            provider: model.provider, name: "", size: 16, ink: design.inkMuted.color)))
                })
            UsedList(
                title: String(localized: "By repository"),
                lines: summary.repositories.map { of in
                    .init(
                        id: of.repository.key, name: of.repository.name, note: UsageWords.agents(Int(of.agents)),
                        used: of.used, mark: AnyView(RepositoryTileView(repository: of.repository, size: 18)))
                })
            if account != nil {
                UsedList(
                    title: String(localized: "Agents"),
                    lines: summary.agents.map { agent in
                        .init(
                            id: "\(agent.agent.host)/\(agent.agent.agent)", name: agent.name,
                            note: UsageWords.place(agent), used: agent.used,
                            mark: AnyView(RepositoryTileView(repository: agent.repository, size: 18)),
                            quiet: agent.deleted,
                            open: !agent.deleted && opens(agent.agent) ? { actions(.openAgent(agent.agent)) } : nil)
                    })
            }
        }
    }
}

/// What was used, told apart by one thing: most first, the first few until
/// the rest are asked for.
private struct UsedList: View {
    struct Line: Identifiable {
        let id: String
        let name: String
        var note: String?
        let used: UsedView
        let mark: AnyView
        var quiet = false
        var open: (() -> Void)?
    }

    @Environment(\.design) private var design
    let title: String
    let lines: [Line]
    @State private var whole = false
    private static let few = 5

    var body: some View {
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                SectionHead(title: title)
                UsageRows(whole ? lines : Array(lines.prefix(Self.few))) { line in
                    if let open = line.open {
                        Button(action: open) { row(line) }.buttonStyle(.amuxRow)
                    } else {
                        row(line)
                    }
                }
                if lines.count > Self.few, !whole {
                    Button { whole = true } label: {
                        Text("Show all \(lines.count)").designFont(.detail, design)
                            .foregroundStyle(design.inkMuted.color)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxControl)
                }
            }
        }
    }

    private func row(_ line: Line) -> some View {
        HStack(spacing: 10) {
            line.mark.frame(width: 18)
            VStack(alignment: .leading, spacing: 1) {
                Text(line.name).designFont(.body, design)
                    .foregroundStyle(line.quiet ? design.inkMuted.color : design.ink.color)
                    .lineLimit(1).truncationMode(.middle)
                if let note = line.note, !note.isEmpty {
                    Text(note).designFont(.caption, design).foregroundStyle(design.inkFaint.color).lineLimit(1)
                }
            }
            Spacer(minLength: 8)
            VStack(alignment: .trailing, spacing: 1) {
                Text(UsageWords.tokens(line.used.tokens)).designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                Text(UsageWords.cost(line.used)).designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
            }
            .monospacedDigit()
            .fixedSize()
        }
        .padding(.vertical, 9)
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// Tokens by day, or by hour for today, stacked by provider. Touching a bar
/// says what it holds where the legend was.
private struct TokenChart: View {
    @Environment(\.design) private var design
    let chart: UsageChart
    @State private var touched: Int?
    private static let height: CGFloat = 170

    private var bar: UsageChart.Bar? {
        touched.flatMap { chart.bars.indices.contains($0) ? chart.bars[$0] : nil }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Space.m) { words }
                VStack(alignment: .leading, spacing: Space.xs) { words }
            }
            .frame(minHeight: 18, alignment: .leading)
            HStack(alignment: .top, spacing: Space.s) {
                VStack(spacing: Space.xs) {
                    plot.frame(height: Self.height)
                    days.frame(height: 16)
                }
                ticks
            }
        }
    }

    /// The providers, and while a bar is touched, its day and their tokens.
    @ViewBuilder private var words: some View {
        if let bar {
            Text("\(bar.title): \(bar.tokens)").designFont(.caption, design).foregroundStyle(design.ink.color)
        }
        ForEach(bar.map(\.parts) ?? chart.legend) { part in
            HStack(spacing: 5) {
                RoundedRectangle(cornerRadius: 3, style: .continuous).fill(ProviderMarkView.color(part.colour))
                    .frame(width: 10, height: 10)
                Text(bar == nil ? part.name : "\(part.name) \(part.tokens)")
                    .designFont(.caption, design).foregroundStyle(design.inkMuted.color)
            }
        }
    }

    private var plot: some View {
        GeometryReader { room in
            let slot = room.size.width / CGFloat(max(chart.bars.count, 1))
            let width = min(26, max(3, slot * 0.62))
            ZStack(alignment: .bottomLeading) {
                ForEach(chart.ticks) { tick in
                    Rectangle().fill(tick.share == 0 ? design.inkFaint.color : design.hairline.color)
                        .frame(height: design.metrics.hairline)
                        .offset(y: -room.size.height * tick.share)
                }
                HStack(alignment: .bottom, spacing: 0) {
                    ForEach(Array(chart.bars.enumerated()), id: \.offset) { index, bar in
                        stack(bar, height: room.size.height)
                            .frame(width: width)
                            .opacity(touched == nil || touched == index ? 1 : 0.4)
                            .frame(width: slot)
                            .accessibilityElement()
                            .accessibilityLabel(UsageWords.bar(bar))
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
            .contentShape(Rectangle())
            .onTapGesture(coordinateSpace: .local) { at in
                let index = min(chart.bars.count - 1, max(0, Int(at.x / slot)))
                touched = touched == index ? nil : index
            }
        }
    }

    /// A gap of the ground between its parts, its top rounded.
    private func stack(_ bar: UsageChart.Bar, height: CGFloat) -> some View {
        VStack(spacing: 2) {
            ForEach(bar.parts.reversed()) { part in
                let top = part.id == bar.parts.last?.id
                UnevenRoundedRectangle(topLeadingRadius: top ? 3 : 0, topTrailingRadius: top ? 3 : 0, style: .continuous)
                    .fill(ProviderMarkView.color(part.colour))
                    .frame(height: max(1.5, height * part.share - (top ? 0 : 2)))
            }
        }
        .frame(maxHeight: .infinity, alignment: .bottom)
    }

    private var days: some View {
        GeometryReader { room in
            let slot = room.size.width / CGFloat(max(chart.bars.count, 1))
            ForEach(Array(chart.bars.enumerated()), id: \.offset) { index, bar in
                if let label = bar.label {
                    Text(label).font(.system(size: 11)).foregroundStyle(design.inkFaint.color).fixedSize()
                        .position(x: slot * (CGFloat(index) + 0.5), y: 8)
                }
            }
        }
        .accessibilityHidden(true)
    }

    private var ticks: some View {
        ZStack(alignment: .bottomLeading) {
            ForEach(chart.ticks) { tick in
                Text(tick.label).font(.system(size: 11)).foregroundStyle(design.inkFaint.color).monospacedDigit()
                    .frame(height: 14)
                    .offset(y: 7 - Self.height * tick.share)
            }
        }
        .frame(width: 36, height: Self.height, alignment: .bottomLeading)
        .accessibilityHidden(true)
    }
}
