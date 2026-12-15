import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Drives `UsageScreen` directly from `AmuxAppCore.UsagePage`.
struct CoreUsagePage: View {
    @Environment(\.phone) private var phone
    let usagePage: AmuxAppCore.UsagePage

    var body: some View {
        let range = usagePage.ranges.first(where: \.picked)?.range ?? .week
        let activity: ActivityView? = usagePage.activity.map { act in
            let summary = ActivitySummary(
                used: act.used,
                bars: act.bars,
                providers: act.providers,
                models: act.models,
                repositories: act.repositories,
                agents: act.agents.map(\.used)
            )
            let accounts: [AccountActivity] = usagePage.open.map {
                [AccountActivity(key: $0.account.key, activity: summary)]
            } ?? []
            return ActivityView(
                range: act.range,
                all: summary,
                accounts: accounts,
                devices: act.devices,
                missing: act.missing
            )
        }
        let wordsPage = AmuxWords.UsagePage(
            usage: UsageView(nearest: usagePage.nearest, accounts: usagePage.accounts.map(\.account), activityMark: 0),
            range: range,
            activity: activity,
            asking: usagePage.loading,
            now: Date()
        )
        let openable = Set(usagePage.activity?.agents.compactMap { $0.open.ready != nil ? $0.used.agent : nil } ?? [])

        UsageScreen(
            page: wordsPage,
            account: usagePage.open?.account.key,
            opens: { key in openable.contains(key) },
            redeem: { reset, _ in
                if let line = usagePage.open?.resets.first(where: { $0.reset.id == reset.id }) {
                    phone.press(line.redeem)
                }
                if let standing = usagePage.open?.redeem {
                    switch standing {
                    case .underWay: return String(localized: "Redeeming…")
                    case .came(let outcome): return UsageWords.redeemed(outcome)
                    case .mayHave: return String(localized: "The device didn’t answer in time.")
                    case .failed(let why): return why
                    }
                }
                return ""
            }
        ) { action in
            switch action {
            case .range(let wanted):
                if let line = usagePage.ranges.first(where: { $0.range == wanted }) {
                    phone.press(line.pick)
                }
            case .openAccount(let key):
                if let line = usagePage.accounts.first(where: { $0.account.key == key }) {
                    phone.press(line.open)
                }
            case .openAgent(let agent):
                if let line = usagePage.activity?.agents.first(where: { $0.used.agent == agent }) {
                    phone.press(line.open)
                }
            }
        }
        .alert(
            String(localized: "Use a reset?"),
            isPresented: Binding(
                get: { usagePage.question != nil },
                set: { if !$0, let q = usagePage.question { phone.press(q.no) } }
            ),
            presenting: usagePage.question
        ) { question in
            Button("Cancel", role: .cancel) { phone.press(question.no) }
            Button("Use Reset") { phone.press(question.yes) }
        } message: { _ in
            Text("This spends one reset from your provider account and cannot be undone.")
        }
    }
}
