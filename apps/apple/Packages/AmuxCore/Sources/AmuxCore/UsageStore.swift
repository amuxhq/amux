import AmuxValues
import Foundation
import Observation

/// What answers the Usage page: the profile, or one a test hands in.
public protocol UsageSource: Sendable {
    func usage() -> UsageView?
    func activity(_ range: ActivityRange, zone: String) async -> Result<ActivityView, RuntimeFailure>
    func refreshLimits() async -> Result<Nothing, RuntimeFailure>
    func redeemReset(account: [UInt8], credit: String) async -> Result<ResetRedeemed, RuntimeFailure>
}

extension Profile: UsageSource {}

/// How much of each provider account is left, and what the agents used
/// while the Usage page is open.
///
/// The limits come with the fleet, so reading them asks nothing of anyone. The
/// activity is asked of every device, so nothing asks while no page shows
/// it.
@MainActor
@Observable
public final class UsageStore {
    public private(set) var usage: UsageView?
    public var range: ActivityRange = .week {
        didSet { if range != oldValue { ask() } }
    }
    /// The last answer for the range, kept while a newer one is on its way.
    public var activity: ActivityView? { answers[range] }
    /// The answer drawn is being asked for again, or there is none yet.
    public private(set) var asking = false
    /// A reset is being redeemed.
    public private(set) var redeeming = false

    private var answers: [ActivityRange: ActivityView] = [:]
    @ObservationIgnored private var source: (any UsageSource)?
    /// The pages showing it: one pushed over another is open before the one
    /// beneath says it has gone.
    @ObservationIgnored private var pages = 0
    private var open: Bool { pages > 0 }
    @ObservationIgnored private var asked: Task<Void, Never>?
    @ObservationIgnored private let zone: @MainActor () -> String

    public init(zone: @escaping @MainActor () -> String = { TimeZone.current.identifier }) {
        self.zone = zone
    }

    public func attach(_ source: (any UsageSource)?) {
        self.source = source
        answers = [:]
        read()
        if open { refresh() }
    }

    /// Reads the limits as they stand: when the hosts move, and as the
    /// clock ticks, since a window resets with the clock alone.
    public func read() {
        let before = usage?.activityMark
        let now = source?.usage()
        if now != usage { usage = now }
        if open, let before, before != now?.activityMark { ask() }
    }

    /// The page came on screen: it has every device read its limits again,
    /// and asks them what was used.
    public func opened() {
        pages += 1
        if pages == 1 { refresh() }
    }

    private func refresh() {
        guard let source else { return }
        Task { _ = await source.refreshLimits() }
        ask()
    }

    public func closed() {
        pages -= 1
        guard !open else { return }
        asked?.cancel()
        asked = nil
        asking = false
    }

    private func ask() {
        guard open, let source else { return }
        asked?.cancel()
        asking = true
        asked = Task { [weak self, range, zone = zone()] in
            let answer = await source.activity(range, zone: zone)
            guard !Task.isCancelled, let self else { return }
            if case .success(let activity) = answer, self.answers[range] != activity {
                self.answers[range] = activity
            }
            self.asking = false
        }
    }

    /// Redeems a reset, which cannot be undone. Says what came of it.
    public func redeem(_ reset: ResetView, of account: UsageAccount) async -> Result<ResetRedeemed, RuntimeFailure> {
        guard let source, !redeeming else { return .failure(RuntimeFailure(Bridge.stoppedReason)) }
        redeeming = true
        defer { redeeming = false }
        return await source.redeemReset(account: account.key, credit: reset.id)
    }
}
