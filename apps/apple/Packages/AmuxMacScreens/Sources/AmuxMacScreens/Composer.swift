import AmuxValues
import AmuxWords
import SwiftUI
import os

/// The commands a message matches as it is written.
struct CommandList: View {
    /// Each with whether the keys pick it, and what picking it does.
    let commands: [(command: CommandView, lit: Bool, pick: () -> Void)]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(commands.enumerated()), id: \.offset) { _, one in
                Button(action: one.pick) {
                    HStack(spacing: 8) {
                        Text(ChatWords.command(one.command)).font(.mono(.callout))
                        Text(one.command.description).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                            .lineLimit(1)
                        Spacer()
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 26)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
                            .fill(one.lit ? Palette.selection : .clear))
                    .contentShape(Rectangle())
                }
                .buttonStyle(HoverButtonStyle())
            }
        }
        .padding(.horizontal, 6)
        .padding(.top, 6)
    }
}

/// How a composer is drawn around its field, whoever keeps the message.
struct ComposerFrame<Above: View, Words: View, Controls: View, Action: View>: View {
    let field: DraftFieldHandle
    var dropFolder: (URL) -> Bool = { _ in false }
    @ViewBuilder let above: Above
    /// The field, told whom to tell that it has the keys and that files are
    /// dragged over it.
    @ViewBuilder let words: (_ focused: @escaping (Bool) -> Void, _ dropping: @escaping (Bool) -> Void) -> Words
    @ViewBuilder let controls: Controls
    @ViewBuilder let action: Action
    @Environment(\.colorScheme) private var scheme
    @State private var focused = false
    /// Files are being dragged over the composer, its field or around it.
    @State private var droppingIn = false
    @State private var droppingRound = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            above
            words({ focused = $0 }, { droppingIn = $0 })
            .padding(.horizontal, 16)
            .padding(.top, 14)
            .padding(.bottom, 4)
            HStack(spacing: 2) {
                controls
                action.padding(.leading, 4)
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
        }
        // On white a hairline alone leaves it flat; on black a shadow
        // would not show. Cast by the card alone, so the words in it have
        // none.
        .background(
            RoundedRectangle(cornerRadius: Radius.composer, style: .continuous).fill(Palette.raised)
                .shadow(color: .black.opacity(scheme == .light ? 0.06 : 0), radius: 10, y: 3)
        )
        .overlay(
            RoundedRectangle(cornerRadius: Radius.composer, style: .continuous)
                .strokeBorder(
                    droppingIn || droppingRound
                        ? Palette.accent : (focused ? Color.primary.opacity(0.16) : Palette.line)))
        .onTapGesture { field.focus() }
        // Round the field, where there is no place among the words to drop
        // at: files go where the caret is.
        .onDrop(of: [.fileURL], isTargeted: $droppingRound) { providers in
            Self.urls(from: providers) { urls in
                if let folder = urls.first(where: \.hasDirectoryPath) {
                    _ = dropFolder(folder)
                } else {
                    field.attach(urls)
                }
            }
            return true
        }
    }

    /// The file URLs dropped, read off the main thread and handed back on it.
    private static func urls(from providers: [NSItemProvider], _ done: @escaping @MainActor ([URL]) -> Void) {
        let group = DispatchGroup()
        let found = OSAllocatedUnfairLock(initialState: [URL]())
        for provider in providers where provider.canLoadObject(ofClass: URL.self) {
            group.enter()
            _ = provider.loadObject(ofClass: URL.self) { url, _ in
                if let url, url.isFileURL { found.withLock { $0.append(url) } }
                group.leave()
            }
        }
        group.notify(queue: .main) { MainActor.assumeIsolated { done(found.withLock { $0 }) } }
    }
}

/// Picks files to attach where the field's caret is.
struct AttachButton: View {
    let field: DraftFieldHandle
    let message: String

    var body: some View {
        Button(action: pick) {
            Icon(.paperclip, size: 16, optical: false)
                .foregroundStyle(Palette.textSecondary)
                .frame(width: Metrics.control, height: Metrics.control)
                .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .help("Attach files")
        .accessibilityLabel("Attach files")
    }

    private func pick() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.message = message
        if panel.runModal() == .OK { field.attach(panel.urls) }
    }
}

/// The round button at the composer's end: send, stop, or a spinner while
/// an agent starts. Resuming an agent that exited is sending to it.
struct RoundButton: View {
    enum Face {
        case send
        case stop
        case starting
    }

    let face: Face
    let enabled: Bool
    let help: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Group {
                switch face {
                case .stop:
                    // A third of the disc, as the phone's stop is.
                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                        .frame(width: 9, height: 9)
                case .starting:
                    ProgressView().controlSize(.small)
                case .send:
                    Icon(.send, size: 14, optical: false)
                }
            }
            // Ready or stopping: the text's ink, the action expected, its
            // glyph saying which; stopping is ordinary, not an alarm. Not
            // ready: a grey disc, there but not asking.
            .foregroundStyle(glyph)
            .frame(width: Metrics.send, height: Metrics.send)
            .background(Circle().fill(fill))
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        // Not ready is drawn as such, not dimmed again by disabling.
        .allowsHitTesting(enabled)
        .accessibilityRespondsToUserInteraction(enabled)
        .accessibilityLabel(spoken)
        .help(help)
    }

    /// What VoiceOver calls it: its glyph says it to the eye.
    private var spoken: String {
        switch face {
        case .send: "Send"
        case .stop: "Stop"
        case .starting: "Starting"
        }
    }

    private var fill: Color {
        guard enabled else { return Color.primary.opacity(0.12) }
        return Palette.primary
    }

    private var glyph: Color {
        guard enabled else { return Palette.textSecondary }
        return Palette.onPrimary
    }
}

/// A control under the composer: what it is set to, perhaps an icon, and
/// a chevron where it opens a menu.
struct ChipLabel: View {
    let icon: Glyph?
    let text: String?
    /// Said after the text, quieter: the effort after the model.
    var detail: String?
    var tint: Color = Palette.textSecondary
    var menu = true

    var body: some View {
        HStack(spacing: 5) {
            if let icon { Icon(icon, size: 13, brand: true) }
            if let text { Text(text).lineLimit(1) }
            if let detail { Text(detail).foregroundStyle(Palette.textSecondary).lineLimit(1) }
            if menu { Icon(.chevronDown, size: 11).foregroundStyle(Palette.textTertiary) }
        }
        .font(.ui(.body))
        .foregroundStyle(tint)
        .padding(.horizontal, 8)
        .frame(height: Metrics.control)
        .contentShape(Rectangle())
    }
}

extension String {
    /// Puts a line break where the field's caret is, over what is selected,
    /// and the caret after it; at the end when the field has said nothing
    /// of its caret, or of one in some other text.
    mutating func insertLine(at selection: inout TextSelection?) {
        guard case .selection(let range) = selection?.indices, range.upperBound <= endIndex else {
            self += "\n"
            selection = TextSelection(insertionPoint: endIndex)
            return
        }
        let at = distance(from: startIndex, to: range.lowerBound)
        replaceSubrange(range, with: "\n")
        selection = TextSelection(insertionPoint: index(startIndex, offsetBy: at + 1))
    }
}
