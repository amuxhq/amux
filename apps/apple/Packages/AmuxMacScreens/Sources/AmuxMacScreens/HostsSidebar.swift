import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// A device as the agent rows are drawn: its kind's icon in the column
/// the agents' marks take, its name, and how this Mac reaches it. One it
/// cannot reach reads quieter; one nobody has looked at has a dot.
struct HostRow<Trailing: View>: View {
    let row: DeviceRow
    let now: Date
    let selected: Bool
    @ViewBuilder let trailing: Trailing
    @State private var hovering = false

    var body: some View {
        let present = HostWords.present(row)
        HStack(spacing: 10) {
            HostTile(platform: row.platform, present: present, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(PlaceNames.host(row.name))
                    .font(.ui(.row, weight: .medium))
                    .foregroundStyle(present ? Palette.text : Palette.text.opacity(0.75))
                    .lineLimit(1)
                    .frame(height: 20)
                ViewThatFits(in: .horizontal) {
                    Text(HostWords.status(row, now: now))
                    // Who added it matters more than that it has not
                    // connected, which its fainter name says too.
                    if let added = HostWords.added(row) { Text(added) }
                }
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .frame(height: 16)
            }
            Spacer(minLength: 0)
            if row.new {
                Circle().fill(Palette.accent).frame(width: 7, height: 7).accessibilityLabel("New")
            }
            trailing
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background {
            let shape = RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
            shape.fill(selected ? Palette.selection : (hovering ? Palette.hover : .clear))
                .overlay(shape.strokeBorder(selected ? Palette.selectionRing : .clear))
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .accessibilityElement(children: .combine)
    }
}

/// A device's kind on a plain tile, where a repository would have its
/// letters.
struct HostTile: View {
    let platform: Platform?
    var present = true
    var size: CGFloat = 30

    var body: some View {
        Icon(HostWords.symbol(platform), size: size * 0.6, optical: false)
            .foregroundStyle(Palette.textSecondary)
            .frame(width: size, height: size)
            .background(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).fill(Palette.well))
            .overlay(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).strokeBorder(Palette.line))
            .opacity(present ? 1 : 0.6)
    }
}

/// How the Mac says what can be done with a device, past the words every
/// device list shares.
enum HostWords {
    /// It answers now, or is there to pair with; anything else reads
    /// quieter.
    static func present(_ host: HostView) -> Bool {
        host.place == .thisDevice || host.place == .ready || host.reach.online && host.place == .paired
    }

    /// Why no agent can be started there now; nil while one can.
    static func unstartable(_ host: HostView) -> String? {
        if host.reach.online { return nil }
        let name = host.local ? "This Mac" : PlaceNames.host(host.name)
        return switch host.line {
        case .connecting: "Connecting to \(name)…"
        case .away: "\(name) needs Pro to be reached from here."
        case .unpaired: "\(name) is unpaired. Pair it again to start agents there."
        case .signedOut: "\(name) is offline. Sign in to reach it."
        default: "\(name) is offline. You can start agents there once it’s back."
        }
    }

    /// The host's kind as one of the app's icons.
    static func symbol(_ host: HostView) -> AmuxIcon { symbol(host.platform) }

    static func symbol(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .ios, .android: .phone
        case .linux, .windows: .server
        case .macos, .unspecified, nil: .laptop
        }
    }

    /// Whether agents run on it: a phone only follows them, and has no files
    /// to look through.
    static func runsAgents(_ platform: Platform) -> Bool { platform != .ios && platform != .android }
}

// MARK: - A row of the core's list

extension HostWords {
    static func present(_ row: DeviceRow) -> Bool {
        switch row.place {
        case .thisDevice, .ready: true
        case .paired: row.line.connected
        case .ignored: false
        }
    }

    /// A row's second line in full: "Connected · Local", "Offline · seen
    /// yesterday".
    static func status(_ row: DeviceRow, now: Date) -> String {
        if let added = added(row) { return "\(added) · \(short(row, now: now))" }
        return switch row.line {
        case .local, .direct, .ssh, .relayed: "Connected · \(short(row, now: now))"
        case .offline: seen(row, now: now).map { "Offline · \($0)" } ?? "Offline"
        default: short(row, now: now)
        }
    }

    /// "Added by laptop", until somebody has looked at a device another one
    /// brought along.
    static func added(_ row: DeviceRow) -> String? {
        guard row.new, let by = row.introducedBy else { return nil }
        return "Added by \(PlaceNames.host(by))"
    }

    private static func short(_ row: DeviceRow, now: Date) -> String {
        switch row.line {
        case .thisDevice: "This Mac"
        case .local: "Local"
        case .direct: "Direct"
        case .ssh: "over SSH"
        case .relayed: "Relayed"
        case .online: "Connected"
        case .connecting: "Connecting"
        case .away: "Online, needs Pro"
        case .notYet: "Hasn’t connected yet"
        case .signedOut: "Offline · sign in to reach it"
        case .unpaired: "Unpaired this Mac"
        case .offline: seen(row, now: now) ?? "Offline"
        case .onAccount: "On your account"
        case .nearby: "Nearby"
        case .through(let name): "Through \(PlaceNames.host(name))"
        case .needsPro: "Needs Pro"
        case .notAround: "Not around"
        }
    }

    private static func seen(_ row: DeviceRow, now: Date) -> String? {
        row.lastSeenMs.map { "seen \(day($0, now: now))" }
    }

    /// When the two were last connected, for a device's own page; nil when
    /// they have been and nobody kept the time.
    static func lastSeen(_ row: DeviceRow, now: Date) -> String? {
        if row.line.connected { return "Now" }
        if row.line == .notYet { return "Not yet" }
        return row.lastSeenMs.map { sentence(day($0, now: now)) }
    }

    /// What being out of reach means for its agents, or for the two: nil
    /// when the status has said it all.
    static func meaning(_ row: DeviceRow) -> String? {
        switch row.line {
        case .away:
            "It’s online, but only a relayed connection reaches it, and relayed connections need Pro."
        case .notYet:
            "It hears about this the next time both are on. Nothing to do here."
        case .unpaired:
            "\(PlaceNames.host(row.name)) no longer trusts this Mac. Pair again to reach it, or remove it from your list."
        case .offline, .signedOut:
            runsAgents(row.platform) ? "Its agents’ status updates when it’s back online." : nil
        default: nil
        }
    }

    /// The day a time fell on: "today", "yesterday", else the date, with
    /// its year when that is not this one.
    private static func day(_ milliseconds: Int64, now: Date) -> String {
        let calendar = Calendar.current
        let at = Date(milliseconds: milliseconds)
        let days = calendar.dateComponents(
            [.day], from: calendar.startOfDay(for: at), to: calendar.startOfDay(for: now)).day ?? 0
        if days <= 0 { return "today" }
        if days == 1 { return "yesterday" }
        var style = Date.FormatStyle.dateTime.day().month(.abbreviated)
        if calendar.component(.year, from: at) != calendar.component(.year, from: now) { style = style.year() }
        return at.formatted(style)
    }

    private static func sentence(_ words: String) -> String {
        words.prefix(1).uppercased() + words.dropFirst()
    }
}

extension DeviceLine {
    /// A link stands to the device now, or it is this one.
    var connected: Bool {
        switch self {
        case .thisDevice, .local, .direct, .ssh, .relayed, .online: true
        default: false
        }
    }
}
