import AmuxValues
import AmuxWords
import SwiftUI

/// What the Usage page can ask for.
public struct UsageActions {
    public var range: @MainActor (ActivityRange) -> Void
    /// The page came on screen, or left it: what was used is asked for only
    /// while it shows.
    public var shown: @MainActor (Bool) -> Void
    public var openAccount: @MainActor ([UInt8]) -> Void
    /// Whether an agent is still there to open.
    public var opens: @MainActor (AgentKey) -> Bool
    public var openAgent: @MainActor (AgentKey) -> Void
    /// Redeems a reset, which cannot be undone, and says what came of it.
    public var redeem: @MainActor (ResetView, UsageAccount) async -> String

    public init(
        range: @escaping @MainActor (ActivityRange) -> Void = { _ in },
        shown: @escaping @MainActor (Bool) -> Void = { _ in },
        openAccount: @escaping @MainActor ([UInt8]) -> Void = { _ in },
        opens: @escaping @MainActor (AgentKey) -> Bool = { _ in true },
        openAgent: @escaping @MainActor (AgentKey) -> Void = { _ in },
        redeem: @escaping @MainActor (ResetView, UsageAccount) async -> String = { _, _ in "" }
    ) {
        self.range = range
        self.shown = shown
        self.openAccount = openAccount
        self.opens = opens
        self.openAgent = openAgent
        self.redeem = redeem
    }
}

/// The Usage page: what is left of every account and what every agent used,
/// or the same of the one account open.
public struct UsagePane: View {
    let page: UsagePage
    let account: [UInt8]?
    let actions: UsageActions

    public init(page: UsagePage, account: [UInt8]? = nil, actions: UsageActions = UsageActions()) {
        self.page = page
        self.account = account
        self.actions = actions
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                if let account = page.account(account) {
                    AccountLimits(account: account, now: page.now, redeem: actions.redeem)
                } else if !page.current.isEmpty {
                    UsageGroup("Limits") {
                        ForEach(page.current) { account in
                            AccountLine(account: account, now: page.now) { actions.openAccount(account.key) }
                        }
                    }
                }
                Activity(page: page, account: page.account(account)?.key, actions: actions)
            }
            .font(.ui(.body))
            .frame(maxWidth: 760, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
        .onAppear { actions.shown(true) }
        .onDisappear { actions.shown(false) }
    }
}

/// A titled group of lines on one surface, as the device page has them.
private struct UsageGroup<Content: View>: View {
    let title: String
    var note: String?
    let content: Content

    init(_ title: String, note: String? = nil, @ViewBuilder content: () -> Content) {
        self.title = title
        self.note = note
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(title).font(.ui(.meta, weight: .medium))
                Spacer()
                if let note { Text(note).font(.ui(.meta)) }
            }
            .foregroundStyle(Palette.textSecondary)
            .padding(.horizontal, 2)
            Separated { content }
                .frame(maxWidth: .infinity, alignment: .leading)
                .usageCard()
        }
    }
}

extension View {
    fileprivate func usageCard() -> some View {
        background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
            .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
    }
}

// MARK: - Limits

/// An account on the overview: the window it is nearest running out of.
private struct AccountLine: View {
    let account: UsageAccount
    let now: Date
    let open: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: open) {
            HStack(spacing: 12) {
                ProviderTile(provider: account.provider, name: account.providerName)
                VStack(alignment: .leading, spacing: 2) {
                    Text(account.providerName).fontWeight(.medium)
                    Text(UsageWords.detail(account)).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                        .lineLimit(1).truncationMode(.middle)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if let tightest = account.tightestLimit {
                    LimitLine(limit: tightest, now: now).frame(minWidth: 250, maxWidth: 340)
                } else {
                    Text(UsageWords.noLimits(account)).foregroundStyle(Palette.textTertiary)
                }
                Icon(.chevronRight, size: 14, optical: false).foregroundStyle(Palette.textQuaternary)
            }
            .padding(.leading, 14)
            .padding(.trailing, 10)
            .padding(.vertical, 12)
            .background(hovering ? Palette.hover : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

/// The open account: who it is, every window, and the resets it can redeem.
private struct AccountLimits: View {
    let account: UsageAccount
    let now: Date
    let redeem: @MainActor (ResetView, UsageAccount) async -> String
    @State private var confirming: ResetView?
    @State private var redeeming = false
    @State private var outcome: String?

    var body: some View {
        HStack(spacing: 8) {
            if let mark = ProviderMark.glyph(account.provider) { Icon(mark, size: 14, brand: true) }
            Text(UsageWords.detail(account)).textSelection(.enabled)
            Spacer(minLength: 12)
            if account.signedIn, let updated = UsageWords.updated(account, now: now) {
                Text(updated).font(.ui(.meta)).foregroundStyle(Palette.textTertiary)
            }
        }
        .foregroundStyle(Palette.textSecondary)
        if account.signedIn {
            UsageGroup("Limits") {
                if account.limits.isEmpty {
                    Text(UsageWords.noLimits(account)).foregroundStyle(Palette.textSecondary)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 40)
                }
                ForEach(Array(account.limits.enumerated()), id: \.offset) { _, limit in
                    LimitLine(limit: limit, now: now).padding(.horizontal, 14).padding(.vertical, 12)
                }
            }
        }
        if !account.resets.isEmpty || outcome != nil {
            VStack(alignment: .leading, spacing: 8) {
                if !account.resets.isEmpty {
                    UsageGroup("Resets to redeem") {
                        ForEach(account.resets, id: \.id) { line($0) }
                    }
                }
                if let outcome { Text(outcome).foregroundStyle(Palette.textSecondary).padding(.horizontal, 2) }
            }
            .confirmationDialog(
                "Redeem this reset?", isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
                presenting: confirming
            ) { reset in
                Button("Redeem") {
                    redeeming = true
                    outcome = nil
                    Task {
                        outcome = await redeem(reset, account)
                        redeeming = false
                    }
                }
            } message: { _ in
                Text(UsageWords.redeemWarning(account))
            }
        }
    }

    private func line(_ reset: ResetView) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(UsageWords.reset(reset))
                if let expires = UsageWords.expires(reset, now: now) {
                    Text(expires).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
            }
            Spacer(minLength: 12)
            Button("Redeem…") { confirming = reset }
                .buttonStyle(PillButtonStyle(small: true))
                .disabled(redeeming || account.redeemOn == nil)
                .help(account.redeemOn == nil ? "No device signed in to this account is in reach" : nil)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }
}

// MARK: - Activity

private struct Activity: View {
    let page: UsagePage
    let account: [UInt8]?
    let actions: UsageActions

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Text("Activity").font(.ui(.title, weight: .semibold))
                if let missing = page.activity.flatMap(UsageWords.missing) {
                    Text(missing).font(.ui(.meta)).foregroundStyle(Palette.textSecondary).lineLimit(1)
                        .help(page.activity.map { $0.missing.map(PlaceNames.host).joined(separator: ", ") })
                }
                Spacer()
                Picker("Range", selection: Binding(get: { page.range }, set: { actions.range($0) })) {
                    ForEach([ActivityRange.today, .week, .month], id: \.self) { Text(UsageWords.range($0)).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
            }
            if let activity = page.activity, let summary = page.summary(account) {
                if summary.used.tokens > 0 {
                    tiles(summary)
                    ChartCard(chart: UsageChart(summary, range: page.range))
                    lists(summary).padding(.top, 14)
                } else {
                    Text(UsageWords.nothingUsed(activity))
                        .foregroundStyle(Palette.textSecondary)
                        .frame(maxWidth: .infinity, minHeight: 120)
                        .usageCard()
                }
            } else {
                // The devices answer in a moment, and one out of reach only
                // at the end of it.
                Text("Asking your devices…")
                    .foregroundStyle(Palette.textSecondary)
                    .frame(maxWidth: .infinity, minHeight: 240)
            }
        }
    }

    private func tiles(_ summary: ActivitySummary) -> some View {
        HStack(spacing: 10) {
            Tile(name: "Tokens", figure: UsageWords.tokens(summary.used.tokens), note: UsageWords.cached(summary.used))
            Tile(
                name: "Time working", figure: UsageWords.working(ms: summary.used.workMs),
                note: summary.agents.isEmpty ? nil : UsageWords.across(agents: summary.agents.count))
            Tile(
                name: "Value at API prices", figure: UsageWords.cost(summary.used), note: UsageWords.costNote(summary.used))
        }
    }

    @ViewBuilder private func lists(_ summary: ActivitySummary) -> some View {
        UsedList(
            title: "By model",
            lines: summary.models.map { model in
                .init(id: "\(model.provider)/\(model.name)", name: model.name, used: model.used) {
                    ProviderMark.glyph(model.provider).map { AnyView(Icon($0, size: 14, brand: true)) }
                }
            })
        UsedList(
            title: "By repository",
            lines: summary.repositories.map { of in
                .init(
                    id: of.repository.key, name: of.repository.name, note: UsageWords.agents(Int(of.agents)),
                    used: of.used
                ) { AnyView(RepositoryTile(repository: of.repository, size: 16)) }
            })
        if account != nil {
            UsedList(
                title: "Agents",
                lines: summary.agents.map { agent in
                    let opens = !agent.deleted && actions.opens(agent.agent)
                    return .init(
                        id: "\(agent.agent.host)/\(agent.agent.agent)", name: agent.name, note: UsageWords.place(agent),
                        used: agent.used, quiet: agent.deleted,
                        open: opens ? { actions.openAgent(agent.agent) } : nil
                    ) { AnyView(RepositoryTile(repository: agent.repository, size: 16, quiet: agent.deleted)) }
                })
        }
    }
}

private struct Tile: View {
    let name: String
    let figure: String
    let note: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(name).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            Text(figure).font(.ui(.heading, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.7)
            Text(note ?? " ").font(.ui(.meta)).foregroundStyle(Palette.textTertiary).lineLimit(1)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .usageCard()
        .accessibilityElement(children: .combine)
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
        var quiet = false
        var open: (() -> Void)?
        let mark: () -> AnyView?
    }

    let title: String
    let lines: [Line]
    @State private var whole = false
    private static let few = 6

    var body: some View {
        if !lines.isEmpty {
            UsageGroup(title) {
                ForEach(whole ? lines : Array(lines.prefix(Self.few))) { UsedLine(line: $0) }
                if lines.count > Self.few, !whole {
                    Button { whole = true } label: {
                        Text("Show all \(lines.count)").foregroundStyle(Palette.textSecondary)
                            .padding(.horizontal, 14)
                            .frame(maxWidth: .infinity, minHeight: 34, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }
}

private struct UsedLine: View {
    let line: UsedList.Line
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 10) {
            Group { if let mark = line.mark() { mark } else { Color.clear } }.frame(width: 16, height: 16)
            Text(line.name).lineLimit(1).truncationMode(.middle)
                .foregroundStyle(line.quiet ? Palette.textSecondary : Palette.text)
            if let note = line.note, !note.isEmpty {
                Text(note).font(.ui(.meta)).foregroundStyle(Palette.textTertiary).lineLimit(1)
            }
            Spacer(minLength: 12)
            Text(UsageWords.tokens(line.used.tokens)).monospacedDigit()
            Text(UsageWords.cost(line.used)).monospacedDigit()
                .foregroundStyle(line.used.costMicros == nil ? Palette.textTertiary : Palette.textSecondary)
                .frame(width: 76, alignment: .trailing)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
        .background(hovering && line.open != nil ? Palette.hover : .clear)
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture { line.open?() }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(line.open == nil ? [] : .isButton)
    }
}

/// Tokens by day, or by hour for today, stacked by provider; a bar under
/// the pointer says what it holds.
private struct ChartCard: View {
    let chart: UsageChart
    @State private var hovered: Int?
    private static let height: CGFloat = 170
    private static let axis: CGFloat = 40

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 14) {
                Text("Tokens").font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                Spacer()
                if chart.legend.count > 1 {
                    ForEach(chart.legend) { key($0.name, $0.colour) }
                }
            }
            HStack(alignment: .top, spacing: 8) {
                plot
                labels
            }
        }
        .padding(14)
        .usageCard()
    }

    private var plot: some View {
        VStack(spacing: 6) {
            GeometryReader { room in
                let slot = room.size.width / CGFloat(max(chart.bars.count, 1))
                let width = min(28, max(3, slot * 0.62))
                ZStack(alignment: .bottomLeading) {
                    ForEach(chart.ticks) { tick in
                        Rectangle().fill(tick.share == 0 ? Palette.text.opacity(0.18) : Palette.line)
                            .frame(height: 1)
                            .offset(y: -room.size.height * tick.share)
                    }
                    if let hovered, chart.bars.indices.contains(hovered) {
                        Rectangle().fill(Palette.hover)
                            .frame(width: slot)
                            .offset(x: slot * CGFloat(hovered))
                    }
                    HStack(alignment: .bottom, spacing: 0) {
                        ForEach(chart.bars) { bar in
                            BarStack(parts: bar.parts, height: room.size.height)
                                .frame(width: width)
                                .frame(width: slot)
                                .accessibilityElement()
                                .accessibilityLabel(UsageWords.bar(bar))
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let at): hovered = min(chart.bars.count - 1, max(0, Int(at.x / slot)))
                    case .ended: hovered = nil
                    }
                }
                .overlay(alignment: .topLeading) {
                    if let hovered, chart.bars.indices.contains(hovered), !chart.bars[hovered].parts.isEmpty {
                        let middle = slot * (CGFloat(hovered) + 0.5)
                        let left = middle > room.size.width / 2
                        BarCard(bar: chart.bars[hovered])
                            .offset(x: left ? middle - slot / 2 - BarCard.width - 6 : middle + slot / 2 + 6)
                            .allowsHitTesting(false)
                    }
                }
            }
            .frame(height: Self.height)
            GeometryReader { room in
                let slot = room.size.width / CGFloat(max(chart.bars.count, 1))
                ForEach(Array(chart.bars.enumerated()), id: \.offset) { index, bar in
                    if let label = bar.label {
                        Text(label).fixedSize()
                            .position(x: slot * (CGFloat(index) + 0.5), y: 7)
                    }
                }
            }
            .frame(height: 14)
            .font(.ui(.caption))
            .foregroundStyle(Palette.textTertiary)
            .accessibilityHidden(true)
        }
    }

    private var labels: some View {
        ZStack(alignment: .bottomLeading) {
            ForEach(chart.ticks) { tick in
                Text(tick.label).font(.ui(.caption)).foregroundStyle(Palette.textTertiary).monospacedDigit()
                    .frame(height: 14)
                    .offset(y: 7 - Self.height * tick.share)
            }
        }
        .frame(width: Self.axis, height: Self.height, alignment: .bottomLeading)
        .accessibilityHidden(true)
    }

    private func key(_ name: String, _ colour: UInt32) -> some View {
        HStack(spacing: 5) {
            RoundedRectangle(cornerRadius: 2.5, style: .continuous).fill(Palette.chart(colour)).frame(width: 9, height: 9)
            Text(name).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
        }
    }
}

/// One bar, a gap of the card's ground between its parts, its top rounded.
private struct BarStack: View {
    let parts: [UsageChart.Part]
    let height: CGFloat

    var body: some View {
        VStack(spacing: 2) {
            ForEach(parts.reversed()) { part in
                let top = part.id == parts.last?.id
                UnevenRoundedRectangle(topLeadingRadius: top ? 3 : 0, topTrailingRadius: top ? 3 : 0, style: .continuous)
                    .fill(Palette.chart(part.colour))
                    .frame(height: max(1.5, height * part.share - (top ? 0 : 2)))
            }
        }
        .frame(maxHeight: .infinity, alignment: .bottom)
    }
}

/// What the bar under the pointer holds.
private struct BarCard: View {
    static let width: CGFloat = 168
    let bar: UsageChart.Bar

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text(bar.title).fontWeight(.medium)
                Spacer(minLength: 8)
                Text(bar.tokens).monospacedDigit()
            }
            if bar.parts.count > 1 {
                ForEach(bar.parts.reversed()) { part in
                    HStack(spacing: 6) {
                        RoundedRectangle(cornerRadius: 2.5, style: .continuous).fill(Palette.chart(part.colour))
                            .frame(width: 8, height: 8)
                        Text(part.name)
                        Spacer(minLength: 8)
                        Text(part.tokens).monospacedDigit()
                    }
                    .foregroundStyle(Palette.textSecondary)
                }
            } else if let only = bar.parts.first {
                Text(only.name).foregroundStyle(Palette.textSecondary)
            }
        }
        .font(.ui(.meta))
        .padding(10)
        .frame(width: Self.width)
        .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Palette.card))
        .overlay(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).strokeBorder(Palette.line))
        .elevation(.raised)
    }
}
