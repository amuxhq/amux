import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// One device, opened from the sidebar: how this Mac stands with it, what it
/// is, and what there is to do about that. Its agents are the fleet's, in
/// the sidebar; a list of them here only repeated it.
struct HostPage: View {
    let row: DeviceRow
    let now: Date

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                // The window's bar says Devices: the page opens on the
                // device's name, what it is and how it is reached.
                VStack(alignment: .leading, spacing: 8) {
                    Text(PlaceNames.host(row.name)).font(.ui(.heading, weight: .semibold)).textSelection(.enabled)
                    HStack(spacing: 8) {
                        Icon(HostWords.symbol(row.platform), size: 14)
                        Text(summary).textSelection(.enabled)
                    }
                    .foregroundStyle(Palette.textSecondary)
                    if !unpaired, let meaning = DeviceWords.meaning(row) {
                        Text(meaning).foregroundStyle(Palette.textSecondary).fixedSize(horizontal: false, vertical: true)
                    }
                    // Why the last try to reach it failed, in the dialler's
                    // words, where the summary only says that it did.
                    if let error = row.lastError {
                        Text("Last try: \(error)")
                            .foregroundStyle(Palette.textSecondary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                if unpaired { offered } else { known }
            }
            .font(.ui(.body))
            .frame(maxWidth: 620, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
    }

    /// Nobody paired it: ready to pair, or ignored.
    private var unpaired: Bool { row.place == .ready || row.place == .ignored }

    /// One nobody paired: what pairing gives, Pair, and Ignore in plain sight.
    private var offered: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Pair to see its agents here and start new ones on it.")
                .font(.ui(.title))
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                ActButton("Pair", row.pair).buttonStyle(PillButtonStyle(prominent: true))
                ActButton("Ignore", row.ignore).buttonStyle(PillButtonStyle())
                ActButton("Restore", row.restore).buttonStyle(PillButtonStyle())
            }
            addresses
        }
    }

    @ViewBuilder private var known: some View {
        if !row.tools.isEmpty {
            Titled("Coding tools") {
                ForEach(row.tools, id: \.provider) { ToolLine(tool: $0) }
            }
        }
        let paired = DeviceWords.paired(row, now: now)
        let seen = row.place == .thisDevice ? nil : DeviceWords.lastSeen(row, now: now)
        if paired != nil || seen != nil || row.signedIn != nil {
            Titled("Device") {
                if let paired { fact("Paired", paired) }
                if let seen { fact("Last seen", seen) }
                if let signedIn = row.signedIn {
                    fact("amux account", signedIn ? "Signed in" : "Not signed in", quiet: !signedIn)
                }
            }
        }
        addresses
        HStack(spacing: 8) {
            ActButton(row.newAgent) { Text("New Agent on \(PlaceNames.host(row.name))") }
                .buttonStyle(PillButtonStyle(prominent: true))
            // It is lost to both already, so Remove asks nothing.
            ActButton("Pair Again", row.pair).buttonStyle(PillButtonStyle(prominent: true))
            ActButton("Remove", row.remove).buttonStyle(PillButtonStyle())
            ActButton(FilesWords.browse, row.files).buttonStyle(PillButtonStyle())
            ActButton(row.unpair) { Text("Unpair \(PlaceNames.host(row.name))…") }
                .buttonStyle(PillButtonStyle(destructive: true))
        }
    }

    /// Where it was found nearby, which pairing dials.
    @ViewBuilder private var addresses: some View {
        if !row.addresses.isEmpty {
            Titled(row.addresses.count == 1 ? "Address" : "Addresses") {
                ForEach(row.addresses, id: \.self) { address in
                    HStack(spacing: 8) {
                        Text(address)
                            .font(.mono(.callout))
                            .foregroundStyle(Palette.textSecondary)
                            .textSelection(.enabled)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Spacer(minLength: 12)
                        CopyButton(address, help: "Copy address")
                    }
                    .padding(.horizontal, 14)
                    .frame(minHeight: 36)
                }
            }
        }
    }

    /// "Connected · Local · Linux · amux 0.9.0".
    private var summary: String {
        let version = row.version.map { "amux \($0)" }
        return [DeviceWords.status(row, now: now), row.platform.name, version].compactMap { $0 }
            .joined(separator: " · ")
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

/// A coding tool on a device: signed in, or the command that does it there,
/// or where to get it.
private struct ToolLine: View {
    let tool: DeviceTool
    @Environment(\.openURL) private var openURL

    var body: some View {
        HStack(spacing: 8) {
            Text(tool.name)
            Spacer(minLength: 12)
            switch tool.state {
            case .signedIn:
                Text("Signed in").foregroundStyle(Palette.textSecondary)
            case .signedOut(let command) where command.isEmpty:
                Text("Not signed in").foregroundStyle(Palette.textTertiary)
            case .signedOut(let command):
                Text("Not signed in. Run there:").foregroundStyle(Palette.textSecondary)
                Command(command)
            case .notInstalled(let url):
                Text("Not installed").foregroundStyle(Palette.textTertiary)
                if let url = URL(string: url) { InlineLink("Install…") { openURL(url) } }
            }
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

/// A command to run on another device, and a way to take it there.
struct Command: View {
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

/// Copies `text`, and says so for a moment.
struct CopyButton: View {
    let text: String
    let help: String
    @State private var copied = false

    init(_ text: String, help: String) {
        self.text = text
        self.help = help
    }

    var body: some View {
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
