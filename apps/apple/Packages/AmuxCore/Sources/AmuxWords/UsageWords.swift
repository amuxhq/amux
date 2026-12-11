import AmuxValues
import Foundation

/// How the apps word what is left of a provider's subscription and what the
/// agents used.
public enum UsageWords {
    // MARK: - Limits

    /// "5-hour", "Weekly", "Opus weekly".
    public static func window(_ limit: LimitView) -> String {
        let length = length(minutes: limit.minutes)
        guard !limit.scope.isEmpty else { return length }
        return limit.minutes == 0 ? limit.scope : "\(limit.scope) \(length.lowercased())"
    }

    private static func length(minutes: UInt32) -> String {
        switch minutes {
        case 0: String(localized: "Limit")
        case 1_440: String(localized: "Daily")
        case 10_080: String(localized: "Weekly")
        case let days where days % 1_440 == 0: String(localized: "\(days / 1_440)-day")
        case let hours where hours % 60 == 0: String(localized: "\(hours / 60)-hour")
        default: String(localized: "\(minutes)-minute")
        }
    }

    /// "29% left", or "Used up" while the provider refuses work.
    public static func left(_ limit: LimitView) -> String {
        limit.standing == .blocked
            ? String(localized: "Used up") : String(localized: "\(limit.leftPercent)% left")
    }

    /// "Resets 17:00", "Resets Sat 15:00"; nil for a window that has not
    /// started.
    public static func resets(_ limit: LimitView, now: Date) -> String? {
        limit.resetsAtMs.map { String(localized: "Resets \(moment(Date(milliseconds: $0), now: now))") }
    }

    /// "Empty around 16:10 at this pace, 50 min before it resets"; nil when
    /// it lasts until then.
    public static func pace(_ limit: LimitView, now: Date) -> String? {
        guard let empties = limit.pace?.emptiesAtMs, let resets = limit.resetsAtMs else { return nil }
        let at = moment(Date(milliseconds: empties), now: now)
        return String(localized: "Empty around \(at) at this pace, \(span(ms: resets - empties)) before it resets")
    }

    /// The clock within half a day, which leaves no doubt which day's; the
    /// weekday with it this week, the date later on.
    public static func moment(_ at: Date, now: Date) -> String {
        if at.timeIntervalSince(now) < 12 * 3_600 || Calendar.current.isDate(at, inSameDayAs: now) {
            return at.formatted(date: .omitted, time: .shortened)
        }
        if at.timeIntervalSince(now) < 7 * 86_400 {
            return at.formatted(.dateTime.weekday(.abbreviated).hour().minute())
        }
        return at.formatted(.dateTime.day().month(.abbreviated))
    }

    /// "50 min", "3 hours", "2 days": to the nearest of the largest unit
    /// that fits.
    static func span(ms: Int64) -> String {
        let minutes = Double(ms) / 60_000
        if minutes < 90 { return String(localized: "\(max(1, Int(minutes.rounded()))) min") }
        if minutes < 36 * 60 { return String(localized: "\(Int((minutes / 60).rounded())) hours") }
        return String(localized: "\(Int((minutes / 1_440).rounded())) days")
    }

    /// "Updated 2 min ago".
    public static func updated(_ account: UsageAccount, now: Date) -> String? {
        account.readAtMs.map { read in
            let ago = now.timeIntervalSince(Date(milliseconds: read))
            return ago < 60
                ? String(localized: "Updated just now")
                : String(localized: "Updated \(span(ms: Int64(ago * 1000))) ago")
        }
    }

    // MARK: - Accounts

    /// Who the account is: its email, with its workspace where another has
    /// the same one; else the device it is on.
    public static func who(_ account: UsageAccount) -> String {
        switch account.on {
        case .anyDevice: [account.email, account.workspace].compactMap { $0 }.joined(separator: " · ")
        case .thisDevice: String(localized: "This device")
        case .device(let name): PlaceNames.host(name)
        }
    }

    /// Its plan beside who it is: "you@example.com · Max".
    public static func detail(_ account: UsageAccount) -> String {
        var parts = [who(account)]
        if !account.plan.isEmpty { parts.append(account.plan) }
        if !account.signedIn { parts.append(String(localized: "signed out")) }
        return parts.joined(separator: " · ")
    }

    /// Why an account shows no windows: an ordinary way to sign in, not
    /// something gone wrong.
    public static func noLimits(_ account: UsageAccount) -> String {
        account.on == .anyDevice
            ? String(localized: "No limits reported") : String(localized: "Paid by use, so no limits")
    }

    /// "2 resets to redeem"; nil with none.
    public static func toRedeem(_ account: UsageAccount) -> String? {
        switch account.resets.count {
        case 0: nil
        case 1: String(localized: "1 reset to redeem")
        case let count: String(localized: "\(count) resets to redeem")
        }
    }

    /// What a reset resets, in the provider's words.
    public static func reset(_ reset: ResetView) -> String {
        reset.kind.isEmpty ? String(localized: "Limit reset") : reset.kind
    }

    /// "Expires 31 Dec"; nil when it does not.
    public static func expires(_ reset: ResetView, now: Date) -> String? {
        reset.expiresAtMs.map { String(localized: "Expires \(moment(Date(milliseconds: $0), now: now))") }
    }

    /// What redeeming one does, before it is done.
    public static func redeemWarning(_ account: UsageAccount) -> String {
        guard let tightest = account.tightestLimit else {
            return String(localized: "\(account.providerName) resets your limits now. This can’t be undone.")
        }
        let window = window(tightest).lowercased()
        return String(
            localized:
                "\(account.providerName) resets your limits now. Your \(window) limit has \(tightest.leftPercent)% left. This can’t be undone.")
    }

    /// What the glyph says to someone who cannot see it, and on hover
    /// beside its name: "Codex, 9% left".
    public static func glyph(_ usage: UsageView?) -> String {
        guard let usage, let ring = usage.ring, usage.accounts.indices.contains(Int(ring.account)) else {
            return String(localized: "Usage")
        }
        let account = usage.accounts[Int(ring.account)]
        guard let tightest = account.tightestLimit else { return String(localized: "Usage") }
        return String(localized: "Usage: \(account.providerName), \(left(tightest))")
    }

    // MARK: - Activity

    public static func range(_ range: ActivityRange) -> String {
        switch range {
        case .today: String(localized: "Today")
        case .week: String(localized: "7 days")
        case .month: String(localized: "30 days")
        }
    }

    /// "308M", "4.1M", "12K", "940".
    public static func tokens(_ count: UInt64) -> String {
        short(Double(count))
    }

    static func short(_ count: Double) -> String {
        for (unit, letter) in [(1e9, "B"), (1e6, "M"), (1e3, "K")] where count >= unit * 0.9995 {
            let scaled = count / unit
            return scaled < 9.95
                ? scaled.formatted(.number.precision(.fractionLength(0...1))) + letter
                : scaled.formatted(.number.precision(.fractionLength(0))) + letter
        }
        return count.formatted(.number.precision(.fractionLength(0)))
    }

    /// "$412", "$3.20", "Not priced" where no model in it has a price, and
    /// "—" where nothing was used.
    public static func cost(_ used: UsedView) -> String {
        guard let micros = used.costMicros else {
            return used.unpriced ? String(localized: "Not priced") : "—"
        }
        return dollars(Double(micros) / 1e6)
    }

    static func dollars(_ amount: Double) -> String {
        if amount > 0, amount < 0.01 { return "<$0.01" }
        let places = amount < 99.995 && amount > 0 ? 2 : 0
        return "$" + amount.formatted(.number.precision(.fractionLength(places)))
    }

    /// "31 h 12 m", "31 h", "12 m", "<1 m".
    public static func working(ms: UInt64) -> String {
        let minutes = Int((Double(ms) / 60_000).rounded())
        if ms == 0 { return String(localized: "0 m") }
        if minutes == 0 { return String(localized: "<1 m") }
        if minutes < 60 { return String(localized: "\(minutes) m") }
        if minutes % 60 == 0 { return String(localized: "\(minutes / 60) h") }
        return String(localized: "\(minutes / 60) h \(minutes % 60) m")
    }

    /// "86% read from cache".
    public static func cached(_ used: UsedView) -> String? {
        used.cachedPercent.map { String(localized: "\($0)% read from cache") }
    }

    /// "Across 27 agents".
    public static func across(agents: Int) -> String {
        agents == 1 ? String(localized: "By 1 agent") : String(localized: "Across \(agents) agents")
    }

    /// "27 agents", beside a repository's name.
    public static func agents(_ count: Int) -> String {
        count == 1 ? String(localized: "1 agent") : String(localized: "\(count) agents")
    }

    /// Where an agent ran, and that it is gone: "amux · build-box · Deleted".
    public static func place(_ agent: AgentUse) -> String {
        [
            agent.repository?.name, agent.device.map(PlaceNames.host),
            agent.deleted ? String(localized: "Deleted") : nil,
        ].compactMap { $0 }.joined(separator: " · ")
    }

    /// Why there is nothing to show: nothing was used, or nobody could say.
    public static func nothingUsed(_ activity: ActivityView) -> String {
        if activity.devices > 0, activity.missing.count == Int(activity.devices) {
            return String(localized: "None of your devices answered")
        }
        return switch activity.range {
        case .today: String(localized: "Nothing used today")
        case .week: String(localized: "Nothing used in the last 7 days")
        case .month: String(localized: "Nothing used in the last 30 days")
        }
    }

    /// A bar, for someone who cannot see it: "Mon 7 Dec: 12M tokens. Claude
    /// 9M, Codex 3M".
    public static func bar(_ bar: UsageChart.Bar) -> String {
        let total = String(localized: "\(bar.title): \(bar.tokens) tokens")
        guard bar.parts.count > 1 else { return total }
        return total + ". " + bar.parts.map { "\($0.name) \($0.tokens)" }.joined(separator: ", ")
    }

    /// What the money tile stands for: what the same work costs bought by
    /// the token, and that some of it has no price; nil where none has.
    public static func costNote(_ used: UsedView) -> String? {
        guard used.unpriced else { return String(localized: "Not what you pay") }
        return used.costMicros == nil ? nil : String(localized: "Some isn’t priced")
    }

    /// "2 of 3 devices, not build-box"; nil when every device answered.
    public static func missing(_ activity: ActivityView) -> String? {
        guard !activity.missing.isEmpty else { return nil }
        let answered = Int(activity.devices) - activity.missing.count
        let devices = String(localized: "\(answered) of \(activity.devices) devices")
        let names = activity.missing.map(PlaceNames.host)
        guard names.count == 1 else { return devices }
        return String(localized: "\(devices), not \(names[0])")
    }

    // MARK: - Redeeming

    public static func redeemed(_ outcome: ResetRedeemed) -> String {
        switch outcome {
        case .reset: String(localized: "Your limits were reset.")
        case .nothingToReset: String(localized: "Nothing needed resetting, so the reset is kept.")
        case .noCredit: String(localized: "That reset was already used, or has expired.")
        }
    }
}
