import AmuxValues
import AmuxWords
import Foundation

/// Accounts and activity for the screens that draw usage, the same on the
/// phone and the Mac, set around whatever time it is.
public struct UsageFixtures {
    public var now: Date

    public init(now: Date = Date()) { self.now = now }

    private var nowMs: Int64 { Int64(now.timeIntervalSince1970 * 1000) }
    private func after(minutes: Int64) -> Int64 { nowMs + minutes * 60_000 }

    // MARK: - Accounts

    public static let claudeKey: [UInt8] = [1]
    public static let codexKey: [UInt8] = [2]
    public static let antigravityKey: [UInt8] = [3]
    public static let keyKey: [UInt8] = [4]
    public static let bedrockKey: [UInt8] = [5]
    private static let mac: [UInt8] = Array(repeating: 1, count: 16)

    private var claude: UsageAccount {
        account(
            Self.claudeKey, "claude", "Claude", plan: "Max",
            limits: [
                limit(300, left: 71, resets: 96, even: 32),
                limit(10_080, left: 46, resets: 3_240, even: 32),
                limit(10_080, scope: "Opus", left: 58, resets: 3_240, even: 32),
            ], tightest: 1, tokens: 212_000_000)
    }

    private var codex: UsageAccount {
        account(
            Self.codexKey, "codex", "Codex", plan: "Pro",
            limits: [
                limit(300, left: 34, resets: 110, even: 37, empties: 62),
                limit(10_080, left: 9, .nearlyOut, resets: 2_410, even: 24, empties: 780),
            ], tightest: 1, resets: resets, tokens: 96_000_000)
    }

    private var resets: [ResetView] {
        [
            ResetView(id: "first", kind: "Full reset (Weekly + 5 hr)", expiresAtMs: after(minutes: 12 * 1_440)),
            ResetView(id: "second", kind: "Full reset (Weekly + 5 hr)", expiresAtMs: after(minutes: 26 * 1_440)),
        ]
    }

    private var antigravity: UsageAccount {
        account(
            Self.antigravityKey, "antigravity", "Antigravity", plan: "Google AI Pro",
            limits: [limit(300, left: 100), limit(10_080, left: 88, resets: 7_900, even: 78)], tightest: 1,
            tokens: 4_000_000)
    }

    private var key: UsageAccount {
        account(
            Self.keyKey, "claude", "Claude", plan: "API key", on: .device(name: "build-box"), limits: [],
            tokens: 31_000_000)
    }

    private var bedrock: UsageAccount {
        account(
            Self.bedrockKey, "codex", "Codex", plan: "Amazon Bedrock", on: .thisDevice, limits: [], tokens: 9_000_000)
    }

    /// Codex's week nearly out, with two resets to redeem.
    public var nearlyOut: UsageView {
        UsageView(
            ring: UsageRing(account: 1, leftPercent: 9, nextLeftPercent: 34, standing: .nearlyOut),
            accounts: [claude, codex, antigravity, key], activityMark: 1)
    }

    /// Claude's five hours used up, so it refuses work until they reset.
    public var blocked: UsageView {
        var spent = claude
        spent.limits[0] = limit(300, left: 0, .blocked, resets: 47)
        spent.tightest = 0
        return UsageView(
            ring: UsageRing(account: 0, leftPercent: 0, nextLeftPercent: 46, standing: .blocked),
            accounts: [spent, antigravity], activityMark: 1)
    }

    /// Everyone well within their limits.
    public var fine: UsageView {
        UsageView(
            ring: UsageRing(account: 0, leftPercent: 46, nextLeftPercent: 58, standing: .fine),
            accounts: [claude, antigravity], activityMark: 1)
    }

    /// Paid by use alone, so there is no level to show.
    public var noLimits: UsageView { UsageView(accounts: [key, bedrock], activityMark: 1) }

    public func page(_ usage: UsageView, range: ActivityRange = .week, missing: [String] = []) -> UsagePage {
        UsagePage(usage: usage, range: range, activity: activity(usage, range, missing: missing), now: now)
    }

    private func account(
        _ key: [UInt8], _ provider: String, _ name: String, plan: String, on: AccountOn = .anyDevice,
        limits: [LimitView], tightest: UInt32? = nil, resets: [ResetView] = [], tokens: UInt64
    ) -> UsageAccount {
        UsageAccount(
            key: key, provider: provider, providerName: name, email: on == .anyDevice ? "ada@example.com" : "",
            plan: plan, on: on, signedIn: true, limits: limits, tightest: tightest, readAtMs: after(minutes: -2),
            resets: resets, redeemOn: Self.mac, tokens7d: tokens)
    }

    private func limit(
        _ minutes: UInt32, scope: String = "", left: UInt8, _ standing: LimitStanding = .fine, resets: Int64? = nil,
        even: UInt8? = nil, empties: Int64? = nil
    ) -> LimitView {
        LimitView(
            minutes: minutes, scope: scope, leftPercent: left, standing: standing,
            resetsAtMs: resets.map(after(minutes:)),
            pace: even.map { PaceView(evenLeftPercent: $0, emptiesAtMs: empties.map(after(minutes:))) })
    }

    // MARK: - Activity

    /// One agent's work, which every way the page folds it adds up from.
    private struct Work {
        let account: [UInt8]
        let provider: String
        let model: String
        let repository: Repository
        let agent: String
        var device: String?
        var deleted = false
        /// Dollars a million tokens, all in; nil for a model with no price.
        let price: Double?
        /// Millions of tokens in each bar, over and over.
        let shape: [Double]
    }

    private static func repository(_ name: String, _ mark: String, _ colour: UInt32) -> Repository {
        Repository(key: "github.com/ada/\(name)", name: name, mark: mark, tint: 0, colour: colour)
    }

    private static let work: [Work] = {
        let amux = repository("amux", "am", 0x4F6BD8)
        let infra = repository("infra", "in", 0x2E8B74)
        let site = repository("site", "si", 0xB4508C)
        return [
            Work(
                account: claudeKey, provider: "claude", model: "Opus 5.5", repository: amux,
                agent: "Retry the relay handshake", price: 1.4, shape: [21, 34, 12, 4, 41, 38, 26]),
            Work(
                account: claudeKey, provider: "claude", model: "Haiku 5.5", repository: site,
                agent: "Rewrite the pricing page", price: 0.2, shape: [3, 5, 2, 0, 8, 9, 6]),
            Work(
                account: codexKey, provider: "codex", model: "GPT-6.2 Sol", repository: amux,
                agent: "Split the scheduler", price: 1.1, shape: [9, 14, 0, 0, 19, 23, 11]),
            Work(
                account: codexKey, provider: "codex", model: "GPT Reserve", repository: infra,
                agent: "Rotate the certificates", device: "build-box", deleted: true, price: nil,
                shape: [4, 0, 0, 0, 7, 6, 3]),
            Work(
                account: antigravityKey, provider: "antigravity", model: "Gemini 3.5 Pro", repository: site,
                agent: "Check the copy", price: 0.8, shape: [0, 1, 0, 0, 2, 1, 0]),
            Work(
                account: keyKey, provider: "claude", model: "Sonnet 5.5", repository: infra, agent: "Nightly triage",
                device: "build-box", price: 0.6, shape: [4, 5, 4, 4, 5, 5, 4]),
            Work(
                account: bedrockKey, provider: "codex", model: "openai.gpt-6", repository: infra,
                agent: "Tidy the alerts", price: nil, shape: [1, 2, 0, 0, 2, 3, 1]),
        ]
    }()

    private struct Sum {
        var tokens = 0.0
        var dollars = 0.0
        var unpriced = false
        var priced = false

        mutating func add(_ millions: Double, at price: Double?) {
            guard millions > 0 else { return }
            tokens += millions * 1e6
            dollars += millions * (price ?? 0)
            if price == nil { unpriced = true } else { priced = true }
        }

        var used: UsedView {
            UsedView(
                tokens: UInt64(tokens), outputTokens: UInt64(tokens * 0.012), cachedPercent: tokens > 0 ? 91 : nil,
                costMicros: priced ? UInt64(dollars * 1e6) : nil, unpriced: unpriced, workMs: UInt64(tokens * 0.36))
        }
    }

    private func starts(_ range: ActivityRange) -> [Date] {
        let calendar = Calendar.current
        let midnight = calendar.startOfDay(for: now)
        switch range {
        case .today: return (0..<24).map { calendar.date(byAdding: .hour, value: $0, to: midnight)! }
        case .week: return (-6...0).map { calendar.date(byAdding: .day, value: $0, to: midnight)! }
        case .month: return (-29...0).map { calendar.date(byAdding: .day, value: $0, to: midnight)! }
        }
    }

    private func summary(_ work: [Work], _ range: ActivityRange) -> ActivitySummary {
        let starts = starts(range)
        func millions(_ work: Work, _ bar: Int) -> Double {
            switch range {
            // Work from eight until the hour it is.
            case .today:
                bar < 8 || starts[bar] > now ? 0 : work.shape[bar % work.shape.count] / 7
            case .week, .month: work.shape[(bar + 35 - starts.count) % work.shape.count]
            }
        }
        func sum(_ work: [Work], _ bars: Range<Int>) -> UsedView {
            var sum = Sum()
            for each in work { for bar in bars { sum.add(millions(each, bar), at: each.price) } }
            return sum.used
        }
        let whole = starts.indices
        func parts(_ bars: Range<Int>) -> [ProviderPart] {
            [("claude", "Claude", 0xD97757), ("codex", "Codex", 0x338CF0), ("antigravity", "Antigravity", 0x00A380)]
                .map { id, name, colour in
                    ProviderPart(
                        provider: id, providerName: name, colour: colour,
                        used: sum(work.filter { $0.provider == id }, bars))
                }
                .filter { $0.used.tokens > 0 }
        }
        let repositories = Dictionary(grouping: work, by: \.repository.key).values
        return ActivitySummary(
            used: sum(work, whole),
            bars: starts.enumerated().map { index, start in
                ActivityBar(
                    startsAtMs: Int64(start.timeIntervalSince1970 * 1000), parts: parts(index..<index + 1))
            },
            providers: parts(whole),
            models: work.map { ModelUse(provider: $0.provider, name: $0.model, used: sum([$0], whole)) }
                .sorted { $0.used.tokens > $1.used.tokens },
            repositories: repositories.map {
                RepositoryUse(repository: $0[0].repository, agents: UInt32($0.count), used: sum($0, whole))
            }.sorted { $0.used.tokens > $1.used.tokens },
            agents: work.enumerated().map { index, work in
                AgentUse(
                    agent: AgentKey(host: Self.mac, agent: [UInt8(index)]), provider: work.provider, name: work.agent,
                    repository: work.repository, device: work.device, deleted: work.deleted, used: sum([work], whole))
            }.sorted { $0.used.tokens > $1.used.tokens })
    }

    private func activity(_ usage: UsageView, _ range: ActivityRange, missing: [String]) -> ActivityView {
        let keys = usage.accounts.map(\.key)
        let work = Self.work.filter { keys.contains($0.account) }
        return ActivityView(
            range: range, all: summary(work, range),
            accounts: keys.map { key in
                AccountActivity(key: key, activity: summary(work.filter { $0.account == key }, range))
            },
            devices: 3, missing: missing)
    }
}
