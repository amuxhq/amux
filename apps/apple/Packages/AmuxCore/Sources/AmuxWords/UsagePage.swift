import AmuxAppCore
import AmuxValues
import Foundation

/// What the Usage page draws: the accounts as they stand, and
/// the activity last answered for the range chosen.
public struct UsagePage: Equatable, Sendable {
    public var usage: UsageView?
    public var range: ActivityRange
    /// None until the first answer.
    public var activity: ActivityView?
    /// The activity is being asked for again, or for the first time.
    public var asking: Bool
    public var now: Date

    public init(
        usage: UsageView? = nil, range: ActivityRange = .week, activity: ActivityView? = nil,
        asking: Bool = false, now: Date = Date()
    ) {
        self.usage = usage
        self.range = range
        self.activity = activity
        self.asking = asking
        self.now = now
    }

    public var accounts: [UsageAccount] { usage?.accounts ?? [] }

    /// The accounts some device is signed in to, whose limits stand now.
    public var current: [UsageAccount] { accounts.filter(\.signedIn) }

    public func account(_ key: [UInt8]?) -> UsageAccount? {
        key.flatMap { key in accounts.first { $0.key == key } }
    }

    /// What was used on one account, or by every agent for none; nil until
    /// the first answer.
    public func summary(_ key: [UInt8]? = nil) -> ActivitySummary? {
        guard let activity else { return nil }
        guard let key else { return activity.all }
        // An account nothing was used on is left out of the answer. Its
        // chart keeps the range's bars, empty.
        return activity.accounts.first { $0.key == key }?.activity
            ?? ActivitySummary(
                used: UsedView(tokens: 0, outputTokens: 0, unpriced: false, workMs: 0),
                bars: activity.all.bars.map { ActivityBar(startsAtMs: $0.startsAtMs, parts: []) },
                providers: [], models: [], repositories: [], agents: [])
    }
}

extension ResetView: Identifiable {}

extension UsageAccount: Identifiable {
    public var id: [UInt8] { key }

    /// The window with least left.
    public var tightestLimit: LimitView? { tightest.map { limits[Int($0)] } }
}
