import AmuxValues
import AppKit
import AmuxWords
import SwiftUI

/// A device asking to pair, then the devices the profile knows, as the
/// shared list places them: this Mac,
/// the ones it is paired with, the ones ready to pair, and at the foot one
/// row for the ones put out of sight.
struct HostsSidebar: View {
    let content: MainContent
    @Binding var place: Place
    var actions = MainActions()
    @State private var unpairing: HostView?
    @State private var shown = false
    @Environment(\.controlActiveState) private var activity

    var body: some View {
        VStack(spacing: 0) {
            // Where the agents' bar starts its search, in its weight.
            WindowBar(leading: 14, rule: false) {
                Text("Devices").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                Spacer()
                BarButton(symbol: .plus, help: "Add a device") { place.host = nil }
            }
            list
            if !content.ignored.isEmpty { ignored }
        }
        .asksToUnpair($unpairing, now: content.fleet.now, unpair: actions.unpair)
        .onAppear { shown = true }
        .onDisappear { shown = false }
        // Looked at only in a window somebody is using: one left on this
        // page behind others would clear the dot for nobody.
        .onChange(of: lookedAt, initial: true) { _, profile in actions.lookAtDevices(profile != nil) }
        // What adding a machine offers leaves out the machines paired and
        // names the others to pair it with, so a pairing changes both.
        .onChange(of: content.hosts.map(\.hostId)) { if lookedAt != nil { actions.lookAtDevices(true) } }
    }

    /// The profile whose list is in front of somebody.
    private var lookedAt: String? { shown && activity != .inactive ? content.profile : nil }

    private var list: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(content.asks, id: \.token) { ask in
                    PairingAskCard(
                        ask: ask, profile: ask.profile == content.profile ? nil : content.profileName(ask.profile),
                        answer: actions.pairing.answer)
                    .padding(.top, 6)
                }
                // This Mac's row says so itself.
                if let mac = content.thisMac {
                    item(mac).padding(.top, 6)
                }
                if !content.hosts.isEmpty {
                    SectionTitle(text: "Paired", first: content.thisMac == nil)
                    ForEach(content.hosts, id: \.hostId) { host in item(host) }
                }
                if !content.ready.isEmpty {
                    SectionTitle(text: "Ready to pair", first: content.thisMac == nil && content.hosts.isEmpty)
                    ForEach(content.ready, id: \.hostId) { host in
                        item(host) { offer(host) }
                    }
                }
                if content.thisMac != nil, content.hosts.isEmpty, content.ready.isEmpty {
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
            if content.thisMac == nil, content.hosts.isEmpty, content.ready.isEmpty {
                Text("No devices yet").foregroundStyle(Palette.textSecondary)
            }
        }
    }

    /// The ones put out of sight, one row until it is pressed.
    private var ignored: some View {
        VStack(spacing: 2) {
            Rectangle().fill(Palette.line).frame(height: 1)
            Button { place.showsIgnored.toggle() } label: {
                HStack(spacing: 8) {
                    Icon(.ban, size: 14)
                    Text("Ignored")
                    Spacer()
                    Text("\(content.ignored.count)").monospacedDigit()
                }
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .padding(.horizontal, 10)
                .frame(height: 30)
                .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .accessibilityLabel("Ignored, \(content.ignored.count)")
            .accessibilityValue(place.showsIgnored ? "Shown" : "Hidden")
            if place.showsIgnored {
                VStack(spacing: 2) {
                    ForEach(content.ignored, id: \.hostId) { host in
                        item(host) {
                            Button("Restore") { actions.ignore(host.hostId, false) }
                                .buttonStyle(PillButtonStyle(small: true))
                        }
                    }
                }
                .padding(.horizontal, 8)
                .padding(.bottom, 8)
            }
        }
    }

    /// Pair, on a device nobody paired, until it is being asked or asks.
    @ViewBuilder private func offer(_ host: HostView) -> some View {
        if host.line == .needsPro {
            Button("Get Pro") { actions.pairing.getPro() }.buttonStyle(PillButtonStyle(small: true))
        } else if !(content.started?.device == host.hostId && content.started?.underWay == true),
            !content.asks.contains(where: { $0.device.hostId == host.hostId }) {
            Button("Pair") { actions.pairing.pair(host.hostId) }.buttonStyle(PillButtonStyle(small: true))
        }
    }

    private func item(_ host: HostView, @ViewBuilder trailing: () -> some View = { EmptyView() }) -> some View {
        HostRow(host: host, now: content.fleet.now, selected: place.host == host.hostId, trailing: trailing)
            // A lazy stack keeps the old row, dot, button and all, for a
            // device that moves to another section under the same identity.
            .id("\(host.place) \(host.hostId)")
            .onTapGesture { place.host = host.hostId }
            .accessibilityAddTraits(place.host == host.hostId ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { place.host = host.hostId }
            .contextMenu {
                if let address = host.addrs.first {
                    Button("Copy Address") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(address, forType: .string)
                    }
                    if !host.local { Divider() }
                }
                switch host.place {
                case .thisDevice: EmptyView()
                case .paired: Button("Unpair…", role: .destructive) { unpairing = host }
                case .ready: Button("Ignore") { actions.ignore(host.hostId, true) }
                case .ignored: Button("Restore") { actions.ignore(host.hostId, false) }
                }
            }
    }
}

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
