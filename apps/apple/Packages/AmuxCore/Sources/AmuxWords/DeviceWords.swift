import AmuxAppCore
import AmuxValues
import Foundation

extension HostView {
    /// This device itself.
    public var local: Bool { place == .thisDevice }
    /// Nobody paired it: ready to pair, or ignored.
    public var unpaired: Bool { place == .ready || place == .ignored }
}

extension DevicePlace {
    /// What a driver reads a device's place in the list as.
    public var name: String {
        switch self {
        case .thisDevice: "this-device"
        case .paired: "paired"
        case .ready: "ready"
        case .ignored: "ignored"
        }
    }
}

extension DeviceLine {
    /// What a driver reads a device's line as.
    public var name: String {
        switch self {
        case .thisDevice: "this-device"
        case .local: "local"
        case .direct: "direct"
        case .ssh: "ssh"
        case .relayed: "relayed"
        case .online: "online"
        case .connecting: "connecting"
        case .away: "away"
        case .notYet: "not-yet"
        case .signedOut: "signed-out"
        case .unpaired: "unpaired"
        case .offline: "offline"
        case .onAccount: "on-account"
        case .nearby: "nearby"
        case .through: "through"
        case .needsPro: "needs-pro"
        case .notAround: "not-around"
        }
    }
}

extension Platform {
    /// The system's name for itself, as a person reads it; nil when the
    /// host never said.
    public var name: String? {
        switch self {
        case .macos: "macOS"
        case .linux: "Linux"
        case .windows: "Windows"
        case .ios: "iOS"
        case .android: "Android"
        case .unspecified: nil
        }
    }
}

/// How a device list says how a device stands with this one, the same on
/// the phone and the Mac.
public enum DeviceWords {
    #if os(macOS)
    /// What the person calls the device they are holding.
    public static var here: String { String(localized: "this Mac") }
    private static var itself: String { String(localized: "This Mac") }
    #else
    public static var here: String { String(localized: "this phone") }
    private static var itself: String { String(localized: "This phone") }
    #endif

    /// A row's second line in full: "Connected · Local", "Offline · seen
    /// yesterday".
    public static func status(_ host: HostView, now: Date) -> String {
        if added(host) != nil { return line(host, now: now) }
        return status(host.line, seen: host.lastSeenMs, now: now)
    }

    /// The same for a row of the core's list.
    public static func status(_ row: DeviceRow, now: Date) -> String {
        if let added = added(row) { return "\(added) · \(short(row.line, seen: row.lastSeenMs, now: now))" }
        return status(row.line, seen: row.lastSeenMs, now: now)
    }

    private static func status(_ line: DeviceLine, seen lastSeenMs: Int64?, now: Date) -> String {
        switch line {
        case .local, .direct, .ssh, .relayed:
            String(localized: "Connected · \(short(line, seen: lastSeenMs, now: now))")
        case .offline:
            seen(lastSeenMs, now: now).map { String(localized: "Offline · \($0)") } ?? String(localized: "Offline")
        default: short(line, seen: lastSeenMs, now: now)
        }
    }

    /// A row's second line where what the device runs is said first, so the
    /// route stands for being connected and the day for being gone: "macOS ·
    /// Local", "Windows · seen yesterday". Until somebody has looked, a
    /// device another one brought along says which: nobody paired it here.
    public static func line(_ host: HostView, now: Date) -> String {
        let words = short(host.line, seen: host.lastSeenMs, now: now)
        if let added = added(host) { return "\(added) · \(words)" }
        guard !host.unpaired, let platform = host.platform?.name else { return words }
        return "\(platform) · \(words)"
    }

    public static func line(_ row: DeviceRow, now: Date) -> String {
        let words = short(row.line, seen: row.lastSeenMs, now: now)
        if let added = added(row) { return "\(added) · \(words)" }
        let unpaired = row.place == .ready || row.place == .ignored
        guard !unpaired, let platform = row.platform.name else { return words }
        return "\(platform) · \(words)"
    }

    /// "Added by laptop", until somebody has looked at a device another one
    /// brought along.
    public static func added(_ host: HostView) -> String? {
        guard host.fresh else { return nil }
        return added(by: host.introducedBy)
    }

    public static func added(_ row: DeviceRow) -> String? {
        guard row.new else { return nil }
        return added(by: row.introducedBy)
    }

    private static func added(by: String?) -> String? {
        by.map { String(localized: "Added by \(PlaceNames.host($0))") }
    }

    private static func short(_ line: DeviceLine, seen lastSeenMs: Int64?, now: Date) -> String {
        switch line {
        case .thisDevice: itself
        case .local: String(localized: "Local")
        case .direct: String(localized: "Direct")
        case .ssh: String(localized: "over SSH")
        case .relayed: String(localized: "Relayed")
        case .online: String(localized: "Connected")
        case .connecting: String(localized: "Connecting")
        case .away: String(localized: "Online, needs Pro")
        case .notYet: String(localized: "Hasn’t connected yet")
        case .signedOut: String(localized: "Offline · sign in to reach it")
        case .unpaired: String(localized: "Unpaired \(here)")
        case .offline: seen(lastSeenMs, now: now) ?? String(localized: "Offline")
        case .onAccount: String(localized: "On your account")
        case .nearby: String(localized: "Nearby")
        case .through(let name): String(localized: "Through \(PlaceNames.host(name))")
        case .needsPro: String(localized: "Needs Pro")
        case .notAround: String(localized: "Not around")
        }
    }

    private static func seen(_ lastSeenMs: Int64?, now: Date) -> String? {
        lastSeenMs.map { String(localized: "seen \(day($0, now: now))") }
    }

    /// When the two were last connected, for a device's own page; nil when
    /// they have been and nobody kept the time.
    public static func lastSeen(_ host: HostView, now: Date) -> String? {
        if host.reach.online { return String(localized: "Now") }
        if host.line == .notYet { return String(localized: "Not yet") }
        return host.lastSeenMs.map { sentence(day($0, now: now)) }
    }

    /// None where the core keeps no such day, as for this device itself.
    public static func lastSeen(_ row: DeviceRow, now: Date) -> String? {
        guard let seen = row.lastSeenMs else { return row.line == .notYet ? String(localized: "Not yet") : nil }
        if row.reach.online { return String(localized: "Now") }
        return sentence(day(seen, now: now))
    }

    /// When this device paired with it, for its own page.
    public static func paired(_ host: HostView, now: Date) -> String? {
        host.pairedAtMs.map { sentence(day($0, now: now)) }
    }

    public static func paired(_ row: DeviceRow, now: Date) -> String? {
        row.pairedAtMs.map { sentence(day($0, now: now)) }
    }

    /// The day a time fell on: "today", "yesterday", else the date, with
    /// its year when that is not this one.
    static func day(_ milliseconds: Int64, now: Date, calendar: Calendar = .current) -> String {
        let at = Date(milliseconds: milliseconds)
        let days = calendar.dateComponents(
            [.day], from: calendar.startOfDay(for: at), to: calendar.startOfDay(for: now)).day ?? 0
        if days <= 0 { return String(localized: "today") }
        if days == 1 { return String(localized: "yesterday") }
        var style = Date.FormatStyle.dateTime.day().month(.abbreviated)
        style.timeZone = calendar.timeZone
        if calendar.component(.year, from: at) != calendar.component(.year, from: now) { style = style.year() }
        return at.formatted(style)
    }

    private static func sentence(_ words: String) -> String {
        words.prefix(1).uppercased() + words.dropFirst()
    }

    /// What being out of reach means for its agents, or for the two: nil
    /// when the status has said it all.
    public static func meaning(_ host: HostView) -> String? {
        meaning(host.line, name: host.name, platform: host.platform)
    }

    public static func meaning(_ row: DeviceRow) -> String? {
        meaning(row.line, name: row.name, platform: row.platform)
    }

    private static func meaning(_ line: DeviceLine, name: String, platform: Platform?) -> String? {
        switch line {
        case .away:
            String(localized: "It’s online, but only a relayed connection reaches it, and relayed connections need Pro.")
        case .notYet:
            String(localized: "It hears about this the next time both are on. Nothing to do here.")
        case .unpaired:
            String(localized: "\(PlaceNames.host(name)) no longer trusts \(here). Pair again to reach it, or remove it from your list.")
        case .offline, .signedOut:
            runsAgents(platform) ? String(localized: "Its agents’ status updates when it’s back online.") : nil
        default: nil
        }
    }

    /// What stands before unpairing: what it takes away from the other
    /// device first, since a lost phone is why most people are here.
    public static func unpairing(_ host: HostView, now: Date) -> String {
        let name = PlaceNames.host(host.name)
        var words: [String] = []
        let since = host.pairedAtMs.map { String(localized: "Paired \(day($0, now: now))") }
        let last: String? =
            host.reach.online ? String(localized: "connected now") : seen(host.lastSeenMs, now: now)
        let facts = [since, last].compactMap { $0 }.joined(separator: ", ")
        if !facts.isEmpty { words.append(sentence(facts) + ".") }
        words.append(
            runsAgents(host.platform)
                ? String(localized: "\(name) can no longer reach \(here), and its agents leave your list.")
                : String(localized: "\(name) can no longer reach \(here)."))
        words.append(String(localized: "To undo this, pair again."))
        return words.joined(separator: " ")
    }

    /// Agents run on computers, never on a phone.
    private static func runsAgents(_ platform: Platform?) -> Bool {
        platform != .ios && platform != .android
    }
}

extension Reach {
    /// A link stands to the host now.
    public var online: Bool {
        if case .online = self { return true }
        return false
    }
}
