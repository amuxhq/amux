import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// One device on a list: what it is, its name, and how it stands with this
/// phone, with the one thing there is to do about it at the end of the row.
///
/// The Devices tab and the empty home screen draw the same row, so a device
/// found before anything is paired looks as it will once something is.
struct DeviceRow: View {
    /// What stands at the end of the row.
    enum End {
        /// The row opens the device's page; `new` marks one nobody has
        /// looked at yet.
        case opens(new: Bool)
        case button(String, identifier: String, act: @MainActor () -> Void)
    }

    @Environment(\.design) private var design
    let host: HostView
    let now: Date
    /// On the empty home rather than the Devices tab. Home stays drawn behind
    /// that tab, so the two lists' rows go by names of their own.
    var onHome = false
    let end: End
    let open: @MainActor () -> Void

    /// Something can be done with it now, or is about to be possible: it
    /// answers, or it is there to pair with. Anything else reads quieter.
    private var present: Bool {
        switch host.place {
        case .thisDevice, .ready: true
        case .paired: host.online || host.line == .connecting
        case .ignored: false
        }
    }

    var body: some View {
        HStack(spacing: 10) {
            Button { open() } label: {
                HStack(spacing: 11) {
                    Icon(Self.glyph(host), size: 20)
                        .foregroundStyle(present ? design.inkMuted.color : design.inkFaint.color)
                        .frame(width: 22)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(host.name)
                            .designFont(.identifier, design)
                            .foregroundStyle(present ? design.ink.color : design.inkMuted.color)
                            .lineLimit(1)
                        Text(DeviceWords.line(host, now: now))
                            .designFont(.detail, design)
                            .foregroundStyle(design.inkMuted.color)
                    }
                    Spacer(minLength: 6)
                    if case .opens(let new) = end {
                        if new { NeedsYouDot() }
                        Icon(.chevronRight, size: 14).foregroundStyle(design.inkFaint.color)
                    }
                }
                .padding(.leading, 14)
                .padding(.trailing, opens ? 14 : 0)
                .padding(.vertical, 12)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .accessibilityLabel(spoken)
            .identified("\(onHome ? "home.device" : "hosts.row").\(Self.key(host))", label: spoken, value: host.line.name)
            if case .button(let title, let identifier, let act) = end {
                Button { act() } label: {
                    Text(title)
                        .designFont(.detail, design)
                        .fontWeight(.semibold)
                        .foregroundStyle(design.ink.color)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 32)
                        .background(Capsule().fill(design.sunken.color))
                        .thumbTarget(y: 6)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel("\(title) \(host.name)")
                .identified(identifier, label: "\(title) \(host.name)")
                .reclaimingThumbTarget(y: 6)
            }
        }
        .padding(.trailing, opens ? 0 : 14)
    }

    private var opens: Bool { if case .opens = end { true } else { false } }

    /// What a row says to somebody who cannot see it, in the order the row
    /// says it: which device, what it is, and how it stands.
    private var spoken: String {
        "\(host.name), \(DeviceWords.line(host, now: now))"
    }

    /// What a driver names a device's row by.
    static func key(_ host: HostView) -> String { host.id?.description ?? host.name }

    /// The device drawn as the kind of device it said it was.
    static func glyph(_ host: HostView) -> AmuxIcon { glyph(host.platform) }

    static func glyph(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .linux: .server
        case .ios, .android: .phone
        case .windows, .macos, .unspecified, nil: .desktop
        }
    }

    /// What can be done with a device nobody paired: pair it, or, when only
    /// the relay reaches it and the plan does not carry that, subscribe.
    static func offer(
        _ host: HostView, onHome: Bool = false, pair: @escaping @MainActor (HostId) -> Void, subscribe: @escaping @MainActor () -> Void
    ) -> End {
        if host.line == .needsPro {
            return .button(
                String(localized: "Get Pro"), identifier: "\(onHome ? "home" : "hosts").subscribe.\(key(host))", act: subscribe)
        }
        return .button(String(localized: "Pair"), identifier: "\(onHome ? "home" : "hosts").pair.\(key(host))") {
            if let id = host.id { pair(id) }
        }
    }
}
