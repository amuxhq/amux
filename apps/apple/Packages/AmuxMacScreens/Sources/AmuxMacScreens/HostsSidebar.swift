import AmuxValues
import AppKit
import AmuxWords
import SwiftUI

/// The machines the profile trusts: this Mac first, then the rest, those
/// reachable now ahead of those that are not.
struct HostsSidebar: View {
    let content: MainContent
    @Binding var place: Place
    var actions = MainActions()
    @State private var unpairing: HostView?

    var body: some View {
        VStack(spacing: 0) {
            // Where the agents' bar starts its search, in its weight.
            WindowBar(leading: 14, rule: false) {
                Text("Devices").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                Spacer()
            }
            list
        }
        .confirmationDialog(
            "Unpair \(unpairing.map { PlaceNames.host($0.name) } ?? "")?",
            isPresented: Binding(get: { unpairing != nil }, set: { if !$0 { unpairing = nil } }),
            presenting: unpairing
        ) { host in
            Button("Unpair", role: .destructive) { actions.unpair(host.hostId) }
        }
    }

    private var list: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 2) {
                // This Mac's row says so itself.
                if let mac = content.thisMac {
                    item(mac).padding(.top, 6)
                }
                if !content.hosts.isEmpty {
                    SectionTitle(text: "Paired", first: content.thisMac == nil)
                    ForEach(content.hosts, id: \.hostId) { host in item(host) }
                } else if content.thisMac != nil {
                    // Nothing paired yet: setup's picture of this Mac with
                    // a phone's place beside it, still.
                    VStack(spacing: 10) {
                        SetupDrawing(scene: .welcome, at: SetupDrawing.held).frame(maxWidth: 220)
                        Text("Devices you pair show up here.")
                            .font(.ui(.meta))
                            .foregroundStyle(Palette.textTertiary)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 9)
                    .padding(.top, 22)
                }
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
        }
        .overlay {
            if content.thisMac == nil, content.hosts.isEmpty {
                Text("No devices yet").foregroundStyle(Palette.textSecondary)
            }
        }
    }

    private func item(_ host: HostView) -> some View {
        HostRow(host: host, selected: place.host == host.hostId)
            .onTapGesture { place.host = host.hostId }
            .accessibilityAddTraits(place.host == host.hostId ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { place.host = host.hostId }
            .contextMenu {
                if let address = host.addrs.first {
                    Button("Copy Address") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(address, forType: .string)
                    }
                }
                if !host.local {
                    if !host.addrs.isEmpty { Divider() }
                    Button("Unpair…", role: .destructive) { unpairing = host }
                }
            }
    }
}

/// A machine as the agent rows are drawn: its kind's icon in the column
/// the agents' marks take, its name, and how this Mac reaches it. One it
/// cannot reach reads quieter.
struct HostRow: View {
    let host: HostView
    let selected: Bool
    @State private var hovering = false

    var body: some View {
        let reachable = host.local || HostWords.online(host)
        HStack(spacing: 10) {
            HostTile(host: host, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(PlaceNames.host(host.name))
                    .font(.ui(.row, weight: .medium))
                    .foregroundStyle(reachable ? Palette.text : Palette.text.opacity(0.75))
                    .lineLimit(1)
                    .frame(height: 20)
                Text(HostWords.reach(host))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .frame(height: 16)
            }
            Spacer(minLength: 0)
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
            .opacity(host.local || HostWords.online(host) ? 1 : 0.6)
    }
}

/// How the Mac words a host's reach and kind.
enum HostWords {
    static func online(_ host: HostView) -> Bool {
        if case .online = host.reach { return true }
        return false
    }

    static func reach(_ host: HostView) -> String {
        switch host.group {
        case .thisDevice: return "This Mac"
        case .local: return "Connected · Local"
        case .direct: return "Connected · Direct"
        case .ssh: return "Connected over SSH"
        case .relayed: return "Connected · Relayed"
        case .online: return "Connected"
        case .connecting: return "Connecting"
        case .away: return "Online · needs Pro"
        case .offline:
            switch host.reach {
            case .offline(.revoked): return "Unpaired · pair again to reconnect"
            case .offline(.signedOut): return "Offline · sign in to reach it"
            default: return "Offline"
            }
        }
    }

    /// Why no agent can be started there now; nil while one can.
    static func unstartable(_ host: HostView) -> String? {
        if online(host) { return nil }
        let name = host.local ? "This Mac" : PlaceNames.host(host.name)
        switch host.group {
        case .connecting: return "Connecting to \(name)…"
        case .away: return "\(name) needs Pro to be reached from here."
        default:
            switch host.reach {
            case .offline(.revoked): return "\(name) is unpaired. Pair it again to start agents there."
            case .offline(.signedOut): return "\(name) is offline. Sign in to reach it."
            default: return "\(name) is offline. You can start agents there once it’s back."
            }
        }
    }

    /// The host's kind as one of the app's icons.
    static func symbol(_ host: HostView) -> AmuxIcon {
        switch host.platform {
        case .ios, .android: .phone
        case .linux, .windows: .server
        case .macos, .unspecified, nil: .laptop
        }
    }
}
