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
    /// The profile whose list it is on, which its files are looked through
    /// in.
    let profile: ByteKey
    let now: Date
    @Environment(\.desk) private var desk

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
                    if !unpaired, let meaning = HostWords.meaning(row) {
                        Text(meaning).foregroundStyle(Palette.textSecondary).fixedSize(horizontal: false, vertical: true)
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
        }
    }

    @ViewBuilder private var known: some View {
        if row.place != .thisDevice, let seen = HostWords.lastSeen(row, now: now) {
            Titled("Device") { fact("Last seen", seen) }
        }
        HStack(spacing: 8) {
            // It is lost to both already, so Remove asks nothing.
            ActButton("Pair Again", row.pair).buttonStyle(PillButtonStyle(prominent: true))
            ActButton("Remove", row.remove).buttonStyle(PillButtonStyle())
            if row.line != .unpaired, HostWords.runsAgents(row.platform) {
                Button(FilesWords.browse) { desk.send(.openFilesOf(profile: profile, host: row.host)) }
                    .buttonStyle(PillButtonStyle())
            }
            ActButton(row.unpair) { Text("Unpair \(PlaceNames.host(row.name))…") }
                .buttonStyle(PillButtonStyle(destructive: true))
        }
    }

    /// "Connected · Local · Linux".
    private var summary: String {
        [HostWords.status(row, now: now), row.platform.name].compactMap { $0 }.joined(separator: " · ")
    }

    private func fact(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label)
            Spacer(minLength: 12)
            Text(value).foregroundStyle(Palette.textSecondary).textSelection(.enabled)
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
