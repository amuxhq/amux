import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// The Usage page: what is left of every account and what every agent used,
/// or the same of the one account open.
struct UsagePane: View {
    let page: AmuxAppCore.UsagePage
    let now: Date
    @Environment(\.desk) private var desk

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                if let open = page.open {
                    AccountLimits(open: open, now: now)
                } else {
                    let current = page.accounts.filter(\.account.signedIn)
                    if !current.isEmpty {
                        UsageGroup("Limits") {
                            ForEach(current, id: \.account.key) { line in
                                AccountRow(account: line.account, now: now) { desk.press(line.open) }
                            }
                        }
                    }
                }
                ActivitySection(page: page)
            }
            .font(.ui(.body))
            .frame(maxWidth: 760, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
        .confirmationDialog(
            "Redeem this reset?",
            isPresented: Binding(
                get: { page.question != nil },
                set: { if !$0, let question = page.question { desk.press(question.no) } }),
            presenting: page.question
        ) { question in
            Button("Redeem") { desk.press(question.yes) }.disabled(question.yes.ready == nil).whyNot(question.yes.why)
            Button("Cancel", role: .cancel) { desk.press(question.no) }
        } message: { question in
            Text(UsageWords.redeemWarning(question.account))
        }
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
private struct AccountRow: View {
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
    let open: AccountPage
    let now: Date

    var body: some View {
        let account = open.account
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
        if !open.resets.isEmpty || open.redeem != nil {
            VStack(alignment: .leading, spacing: 8) {
                if !open.resets.isEmpty {
                    UsageGroup("Resets to redeem") {
                        ForEach(open.resets, id: \.reset.id) { line($0) }
                    }
                }
                if let standing = open.redeem { standingLine(standing).padding(.horizontal, 2) }
            }
        }
    }

    private func line(_ line: ResetLine) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(UsageWords.reset(line.reset))
                if let expires = UsageWords.expires(line.reset, now: now) {
                    Text(expires).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
            }
            Spacer(minLength: 12)
            ActButton("Redeem…", line.redeem)
                .buttonStyle(PillButtonStyle(small: true))
                .help(line.redeem == .disabled(.noDeviceSignedIn) ? "No device signed in to this account is in reach" : "")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }

    @ViewBuilder private func standingLine(_ standing: RedeemStanding) -> some View {
        switch standing {
        case .underWay:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Redeeming…").foregroundStyle(Palette.textSecondary)
            }
        case .came(let outcome):
            Text(UsageWords.redeemed(outcome)).foregroundStyle(Palette.textSecondary)
        case .mayHave:
            Text("Its device didn’t answer, so it may have been redeemed. You can redeem again once what’s left has been read.")
                .foregroundStyle(Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
        case .failed(let words):
            Text(words).foregroundStyle(Palette.failure).textSelection(.enabled)
        }
    }
}

// MARK: - Activity

private struct ActivitySection: View {
    let page: AmuxAppCore.UsagePage
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Text("Activity").font(.ui(.title, weight: .semibold))
                if let activity = page.activity, let missing = UsageWords.missing(Self.view(activity)) {
                    Text(missing).font(.ui(.meta)).foregroundStyle(Palette.textSecondary).lineLimit(1)
                        .help(activity.missing.map(PlaceNames.host).joined(separator: ", "))
                }
                Spacer()
                Picker("Range", selection: range) {
                    ForEach(page.ranges, id: \.range) { Text(UsageWords.range($0.range)).tag($0.range) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
            }
            if let activity = page.activity {
                let summary = Self.summary(activity)
                if activity.summed == .some {
                    tiles(summary)
                    ChartCard(chart: UsageChart(summary, range: activity.range))
                    lists(activity).padding(.top, 14)
                } else {
                    Text(UsageWords.nothingUsed(Self.view(activity)))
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

    /// The range picked, as the core has it; picking one presses its offer.
    private var range: Binding<ActivityRange> {
        Binding(
            get: { page.ranges.first(where: \.picked)?.range ?? .week },
            set: { range in
                if let line = page.ranges.first(where: { $0.range == range }) { desk.press(line.pick) }
            })
    }

    /// The page's activity in the shape the chart and the words take.
    private static func summary(_ activity: ActivityPage) -> ActivitySummary {
        ActivitySummary(
            used: activity.used, bars: activity.bars, providers: activity.providers, models: activity.models,
            repositories: activity.repositories, agents: activity.agents.map(\.used))
    }

    private static func view(_ activity: ActivityPage) -> ActivityView {
        ActivityView(
            range: activity.range, all: summary(activity), accounts: [], devices: activity.devices,
            missing: activity.missing)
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

    @ViewBuilder private func lists(_ activity: ActivityPage) -> some View {
        UsedList(
            title: "By model",
            lines: activity.models.map { model in
                .init(id: "\(model.provider)/\(model.name)", name: model.name, used: model.used) {
                    ProviderMark.glyph(model.provider).map { AnyView(Icon($0, size: 14, brand: true)) }
                }
            })
        UsedList(
            title: "By repository",
            lines: activity.repositories.map { of in
                .init(
                    id: of.repository.key, name: of.repository.name, note: UsageWords.agents(Int(of.agents)),
                    used: of.used
                ) { AnyView(RepositoryTile(repository: of.repository, size: 16)) }
            })
        if page.open != nil {
            UsedList(
                title: "Agents",
                lines: activity.agents.map { line in
                    let agent = line.used
                    return .init(
                        id: "\(agent.agent.host)/\(agent.agent.agent)", name: agent.name, note: UsageWords.place(agent),
                        used: agent.used, quiet: agent.deleted,
                        open: line.open.ready == nil ? nil : { desk.press(line.open) }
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
