import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// One device, opened from the sidebar: how this Mac stands with it, what it
/// is, and what there is to do about that. Its agents are the fleet's, in
/// the sidebar; a list of them here only repeated it.
public struct HostPage: View {
    let host: HostView
    let now: Date
    let unpair: Unpair
    let ignore: @MainActor ([UInt8], Bool) -> Void
    let pairing: PairingActions
    @State private var unpairing: HostView?
    @State private var removal: String?

    public init(
        host: HostView, now: Date = Date(), unpair: @escaping Unpair = { _, _ in nil },
        ignore: @escaping @MainActor ([UInt8], Bool) -> Void = { _, _ in },
        pairing: PairingActions = PairingActions()
    ) {
        self.host = host
        self.now = now
        self.unpair = unpair
        self.ignore = ignore
        self.pairing = pairing
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                // The window's bar names the host: the page opens on what
                // it is and how it is reached, in one line.
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        Icon(HostWords.symbol(host), size: 14)
                        Text(summary).textSelection(.enabled)
                    }
                    .foregroundStyle(Palette.textSecondary)
                    if let meaning = host.unpaired ? nil : DeviceWords.meaning(host) {
                        Text(meaning).foregroundStyle(Palette.textSecondary).fixedSize(horizontal: false, vertical: true)
                    }
                    // Why the last try to reach it failed, in the dialler's
                    // words, where the summary only says that it did.
                    if let error = failure {
                        Text("Last try: \(error)")
                            .foregroundStyle(Palette.textSecondary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                if host.unpaired { offered } else { known }
            }
            .font(.ui(.body))
            .frame(maxWidth: 620, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
        .asksToUnpair($unpairing, now: now, unpair: unpair)
    }

    /// One nobody paired: what pairing gives, Pair, and Ignore in plain sight.
    private var offered: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Pair to see its agents here and start new ones on it.")
                .font(.ui(.title))
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                if host.line == .needsPro {
                    Button("Get Pro") { pairing.getPro() }.buttonStyle(PillButtonStyle(prominent: true))
                } else if host.place != .ignored {
                    Button("Pair") { pairing.pair(host.hostId) }.buttonStyle(PillButtonStyle(prominent: true))
                }
                Button(host.place == .ignored ? "Restore" : "Ignore") {
                    ignore(host.hostId, host.place != .ignored)
                }
                .buttonStyle(PillButtonStyle())
            }
        }
    }

    @ViewBuilder private var known: some View {
        // Only an agent the host has asked says whether it is signed in.
        let providers = host.providers.filter { !$0.provider.isEmpty && $0.signedIn != nil }
        if !providers.isEmpty {
            group("Coding tools") {
                ForEach(providers, id: \.provider) { offered in
                    let signedIn = offered.signedIn == true
                    fact(offered.name, signedIn ? "Signed in" : "Not signed in", quiet: !signedIn)
                }
            }
        }
        let paired = DeviceWords.paired(host, now: now), seen = DeviceWords.lastSeen(host, now: now)
        if !host.local, paired != nil || seen != nil {
            group("Device") {
                if let paired { fact("Paired", paired) }
                if let seen { fact("Last seen", seen) }
                if let signedIn = host.signedIn {
                    fact("amux account", signedIn ? "Signed in" : "Not signed in", quiet: !signedIn)
                }
            }
        }
        if !host.addrs.isEmpty {
            group(host.addrs.count == 1 ? "Address" : "Addresses") {
                ForEach(host.addrs, id: \.self) { address in
                    AddressLine(address: address)
                }
            }
        }
        if host.line == .unpaired {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Button("Pair Again") { pairing.pair(host.hostId) }
                        .buttonStyle(PillButtonStyle(prominent: true))
                    // It is lost to both already, so there is nothing to ask.
                    Button("Remove") { Task { removal = await unpair(host.hostId, false) } }
                        .buttonStyle(PillButtonStyle())
                }
                if let removal { Text(removal).foregroundStyle(Palette.failure).textSelection(.enabled) }
            }
        } else if !host.local {
            Button("Unpair \(PlaceNames.host(host.name))…") { unpairing = host }
                .buttonStyle(PillButtonStyle(destructive: true))
        }
    }

    /// Why the last try to reach an unreachable host failed, when one did.
    private var failure: String? {
        guard !host.reach.online, host.place == .paired, host.line != .unpaired,
            let error = host.lastDialError, !error.isEmpty
        else { return nil }
        return error
    }

    /// "Connected · Local · Linux · amux 0.9.0".
    private var summary: String {
        let version = host.version.map { "amux \($0)" }
        return [DeviceWords.status(host, now: now), host.platform?.name, version]
            .compactMap { $0 }.joined(separator: " · ")
    }

    private func fact(_ label: String, _ value: String, quiet: Bool = false) -> some View {
        HStack {
            Text(label)
            Spacer(minLength: 12)
            Text(value).foregroundStyle(quiet ? Palette.textTertiary : Palette.textSecondary).textSelection(.enabled)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
    }

    /// A titled group of lines on one surface, split by hairlines, as a
    /// desktop settings pane groups them.
    private func group(_ title: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.ui(.meta, weight: .medium)).foregroundStyle(Palette.textSecondary).padding(.leading, 2)
            Separated { content() }
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
        }
    }
}

/// One of a host's addresses: what kind it is, the address, and a copy
/// button while the pointer is on the line.
private struct AddressLine: View {
    let address: String
    @State private var hovering = false
    @State private var copied = false

    var body: some View {
        // The copy button stands before the address while the pointer is
        // on the line, so the address ends where every other value does.
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(kind)
            Spacer(minLength: 12)
            if hovering || copied {
                Button(action: copy) {
                    Icon(copied ? .check : .copy, size: 14)
                        .foregroundStyle(Palette.textSecondary)
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(HoverButtonStyle())
                .help(copied ? "Copied" : "Copy address")
                .accessibilityLabel("Copy \(address)")
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
            }
            Text(address)
                .font(.mono(.callout))
                .foregroundStyle(Palette.textSecondary)
                .textSelection(.enabled)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
    }

    /// IPv6 when it is bracketed or has more than one colon, IPv4 when it
    /// is dotted digits, a hostname otherwise.
    private var kind: String {
        if address.hasPrefix("[") || address.split(separator: ":").count > 2 { return "IPv6" }
        let dotted = (address.split(separator: ":").first ?? "").split(separator: ".")
        if dotted.count == 4, dotted.allSatisfy({ UInt8($0) != nil }) { return "IPv4" }
        return "Hostname"
    }

    private func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(address, forType: .string)
        copied = true
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}

/// Lines with a hairline between each.
struct Separated<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) {
            Group(subviews: content) { lines in
                ForEach(Array(lines.enumerated()), id: \.offset) { index, line in
                    if index > 0 {
                        Rectangle().fill(Palette.line).frame(height: 1).padding(.leading, 14)
                    }
                    line
                }
            }
        }
    }
}
