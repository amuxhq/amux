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
    /// What to run there before amux starts by itself when it restarts, for
    /// a machine just added.
    let runThere: String?
    /// Opens its files.
    let browse: @MainActor () -> Void
    let newAgent: @MainActor ([UInt8]) -> Void
    @State private var unpairing: HostView?
    @State private var removal: String?

    public init(
        host: HostView, now: Date = Date(), unpair: @escaping Unpair = { _, _ in nil },
        ignore: @escaping @MainActor ([UInt8], Bool) -> Void = { _, _ in },
        pairing: PairingActions = PairingActions(), runThere: String? = nil,
        browse: @escaping @MainActor () -> Void = {},
        newAgent: @escaping @MainActor ([UInt8]) -> Void = { _ in }
    ) {
        self.host = host
        self.now = now
        self.unpair = unpair
        self.ignore = ignore
        self.pairing = pairing
        self.runThere = runThere
        self.browse = browse
        self.newAgent = newAgent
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
        if let runThere {
            Titled("Start when it restarts") {
                VStack(alignment: .leading, spacing: 6) {
                    Text("amux is running, but won’t start by itself until you run this there:")
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Command(runThere)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
            }
        }
        let tools = tools
        if !tools.isEmpty {
            Titled("Coding tools") {
                ForEach(tools, id: \.provider) { ToolLine(tool: $0) }
            }
        }
        let paired = DeviceWords.paired(host, now: now), seen = DeviceWords.lastSeen(host, now: now)
        if !host.local, paired != nil || seen != nil {
            Titled("Device") {
                if let paired { fact("Paired", paired) }
                if let seen { fact("Last seen", seen) }
                if let signedIn = host.signedIn {
                    fact("amux account", signedIn ? "Signed in" : "Not signed in", quiet: !signedIn)
                }
            }
        }
        if !host.addrs.isEmpty {
            Titled(host.addrs.count == 1 ? "Address" : "Addresses") {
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
        } else if host.runsAgents || !host.local {
            HStack(spacing: 8) {
                if !host.local, host.reach.online, host.providers.contains(where: \.installed) {
                    Button("New Agent on \(PlaceNames.host(host.name))") { newAgent(host.hostId) }
                        .buttonStyle(PillButtonStyle(prominent: true))
                }
                // A phone has no files to read.
                if host.runsAgents {
                    Button(FilesWords.browse, action: browse).buttonStyle(PillButtonStyle())
                }
                if !host.local {
                    Button("Unpair \(PlaceNames.host(host.name))…") { unpairing = host }
                        .buttonStyle(PillButtonStyle(destructive: true))
                }
            }
        }
    }

    /// The tools it has that it has asked whether they are signed in; with
    /// none there, the ones most people start with, to install.
    private var tools: [HostProvider] {
        // A phone runs no agents.
        guard HostWords.symbol(host) != .phone else { return [] }
        let named = host.providers.filter { !$0.provider.isEmpty }
        let installed = named.filter(\.installed)
        return installed.isEmpty ? named.filter { !$0.installUrl.isEmpty } : installed.filter { $0.signedIn != nil }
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
}

/// A titled group of lines on one surface, split by hairlines, as a desktop
/// settings pane groups them.
struct Titled<Content: View>: View {
    let title: String
    let content: Content

    init(_ title: String, @ViewBuilder _ content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.ui(.meta, weight: .medium)).foregroundStyle(Palette.textSecondary).padding(.leading, 2)
            Separated { content }
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
        }
    }
}

/// A coding tool on a device: signed in, or the command that does it there,
/// or where to get it.
private struct ToolLine: View {
    let tool: HostProvider
    @Environment(\.openURL) private var openURL

    var body: some View {
        HStack(spacing: 8) {
            Text(tool.name)
            Spacer(minLength: 12)
            if !tool.installed {
                Text("Not installed").foregroundStyle(Palette.textTertiary)
                if let url = URL(string: tool.installUrl) { InlineLink("Install…") { openURL(url) } }
            } else if tool.signedIn == true {
                Text("Signed in").foregroundStyle(Palette.textSecondary)
            } else if tool.signInCommand.isEmpty {
                Text("Not signed in").foregroundStyle(Palette.textTertiary)
            } else {
                Text("Not signed in. Run there:").foregroundStyle(Palette.textSecondary)
                Command(tool.signInCommand)
            }
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
    }
}

/// A command to run on another device, and a way to take it there.
private struct Command: View {
    let words: String

    init(_ words: String) { self.words = words }

    var body: some View {
        HStack(spacing: 4) {
            Text(words)
                .font(.mono(.callout))
                .textSelection(.enabled)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Palette.well))
            CopyButton(words, help: "Copy command")
        }
    }
}

/// One of a host's addresses: what kind it is, the address, and a copy
/// button while the pointer is on the line.
private struct AddressLine: View {
    let address: String
    @State private var hovering = false

    var body: some View {
        // The copy button stands before the address while the pointer is
        // on the line, so the address ends where every other value does.
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(kind)
            Spacer(minLength: 12)
            CopyButton(address, help: "Copy address", shown: hovering)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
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
}

/// Copies `text`, and says so for a moment.
struct CopyButton: View {
    let text: String
    let help: String
    /// Out of sight until then, as where a pointer has to be on the line.
    let shown: Bool
    @State private var copied = false

    init(_ text: String, help: String, shown: Bool = true) {
        self.text = text
        self.help = help
        self.shown = shown
    }

    var body: some View {
        if shown || copied {
            Button(action: copy) {
                Icon(copied ? .check : .copy, size: 14)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 24, height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .help(copied ? "Copied" : help)
            .accessibilityLabel("Copy \(text)")
        }
    }

    private func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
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
