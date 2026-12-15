import AmuxValues
import AppKit
import AmuxWords
import SwiftUI

/// A machine as the agent rows are drawn: its kind's icon in the column
/// the agents' marks take, its name, and how this Mac reaches it. One it
/// cannot reach reads quieter; one nobody has looked at has a dot.
struct HostRow<Trailing: View>: View {
    let host: HostView
    let now: Date
    let selected: Bool
    @ViewBuilder let trailing: Trailing
    @State private var hovering = false

    var body: some View {
        let reachable = HostWords.present(host)
        HStack(spacing: 10) {
            HostTile(host: host, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(PlaceNames.host(host.name))
                    .font(.ui(.row, weight: .medium))
                    .foregroundStyle(reachable ? Palette.text : Palette.text.opacity(0.75))
                    .lineLimit(1)
                    .frame(height: 20)
                ViewThatFits(in: .horizontal) {
                    Text(DeviceWords.status(host, now: now))
                    // Who added it matters more than that it has not
                    // connected, which its fainter name says too.
                    if let added = DeviceWords.added(host) { Text(added) }
                }
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .frame(height: 16)
            }
            Spacer(minLength: 0)
            if host.fresh {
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

/// A machine's kind on a plain tile, where a repository would have its
/// letters.
struct HostTile: View {
    let host: HostView
    var size: CGFloat = 30

    var body: some View {
        Icon(HostWords.symbol(host), size: size * 0.6, optical: false)
            .foregroundStyle(Palette.textSecondary)
            .frame(width: size, height: size)
            .background(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).fill(Palette.well))
            .overlay(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).strokeBorder(Palette.line))
            .opacity(HostWords.present(host) ? 1 : 0.6)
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
}
