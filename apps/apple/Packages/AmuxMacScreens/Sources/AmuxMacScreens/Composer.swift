import AmuxValues
import AmuxWords
import SwiftUI
import os

/// Where the person writes to the agent: a field that grows with what is
/// typed, Return to send and Shift-Return for a new line. Under it:
/// attaching files, the permission the agent works under
/// and the model it thinks with, each a menu that changes the agent, then
/// stop or send. Files dropped on it are attached where they are dropped
/// among the words, and images and files pasted into it where the caret is;
/// each stands there as a chip. The commands a "/" draft matches are listed over
/// it, picked with the arrows and Tab or Return.
struct Composer: View {
    let chat: any ChatSurface
    let name: String
    let host: String
    let reach: Reach?
    /// Opens the agent's review page in the tool window.
    var openReview: @MainActor () -> Void = {}

    @State private var field = DraftFieldHandle()
    /// The model picker is open over the composer.
    @State private var pickingModel = false
    /// The command the keys pick among those the draft matches.
    @State private var highlighted = 0
    /// The person is moving through the agents list with the arrow keys.
    @Environment(\.browsingList) private var browsing

    var body: some View {
        ComposerShell(
            surface: chat, field: field, placeholder: placeholder, lines: 2...12, submit: submit, key: commandKey
        ) {
            if !chat.slashMatches.isEmpty {
                commands
            }
            if let chip = chat.reviewChip {
                ReviewChipView(chip: chip, open: openReview, discard: { chat.discardReviewDrafts() })
                    .padding(.horizontal, 12)
                    .padding(.top, 10)
            }
        } controls: {
            // Every agent's prompts carry files.
            AttachButton(field: field, message: "Attach files for \(name)")
            Spacer(minLength: 8)
            ComposerModelChip(chat: chat, pickingModel: $pickingModel)
            permission
        } action: {
            // One button for both: Stop while the agent works and there is
            // nothing to send, else Send (which queues while it works, and
            // starts an agent that exited again with the message as its
            // first prompt). ⌘. stops either way.
            let stopping = working && !chat.hasMessage
            RoundButton(
                face: stopping ? .stop : .send, enabled: stopping || ready,
                help: stopping ? "Stop (⌘.)" : (working ? "Queue (↩)" : "Send (↩)")
            ) {
                if stopping { chat.interrupt() } else { submit() }
            }
            .background {
                Button("Stop") { chat.interrupt() }
                    .keyboardShortcut(".", modifiers: .command)
                    .disabled(!working)
                    .opacity(0)
                    .frame(width: 0, height: 0)
                    .accessibilityHidden(true)
            }
        }
        // A chat opened by arrowing through the agents list leaves the keys
        // there, so the next arrow goes on down the list.
        .onAppear { if !browsing { field.focus() } }
        .onChange(of: ObjectIdentifier(chat)) { _, _ in
            pickingModel = false
            highlighted = 0
            if !browsing { field.focus() }
        }
        .onChange(of: chat.slashMatches.map(\.picked)) { highlighted = 0 }
        // A selection quoted into the draft: the reply is typed next.
        .onChange(of: chat.replied) { field.focus() }
    }

    /// The arrows and Tab while commands are listed: up and down move the
    /// highlight, Tab picks it (Return does too, in `submit`).
    private func commandKey(_ key: DraftKey) -> Bool {
        let matches = chat.slashMatches
        guard !matches.isEmpty else { return false }
        let at = min(highlighted, matches.count - 1)
        switch key {
        case .up: highlighted = max(at - 1, 0)
        case .down: highlighted = min(at + 1, matches.count - 1)
        case .tab: chat.pick(matches[at])
        }
        return true
    }

    /// The permission the agent works under: a menu where it can be picked
    /// from here, orange where it acts without asking.
    @ViewBuilder private var permission: some View {
        if let settings = chat.settings, let current = settings.permissions.first(where: \.current) {
            let label = ChipLabel(
                icon: .icon(current.neverAsks ? .shieldAlert : .lock), text: ChatWords.permission(current),
                tint: current.neverAsks ? Palette.caution : Palette.textSecondary, menu: settings.changeable.permission)
            if settings.changeable.permission {
                Menu {
                    ForEach(settings.permissions.filter(\.settable), id: \.value) { choice in
                        Toggle(
                            isOn: Binding(get: { choice.current }, set: { _ in chat.change(.permission(choice.value)) })
                        ) {
                            Text(ChatWords.permission(choice))
                            if !ChatWords.permissionDetail(choice).isEmpty {
                                Text(ChatWords.permissionDetail(choice))
                            }
                        }
                    }
                } label: {
                    label
                }
                .menuStyle(.button)
                .buttonStyle(HoverButtonStyle())
                .menuIndicator(.hidden)
                .fixedSize()
                .help("Permission")
            } else {
                label.help("Permission")
            }
        }
    }

    private var working: Bool {
        guard let phase = chat.frame?.phase else { return false }
        if case .working = phase { return true }
        return false
    }

    /// Words, an attachment or the review's drafts to send: the review goes
    /// with or without words.
    private var ready: Bool {
        chat.hasMessage && (chat.canResume || chat.canSend)
    }

    private var placeholder: String {
        ChatWords.placeholder(
            chat.frame?.composer.mode, host: host, reach: reach ?? .online(.direct), working: working, device: .mac)
    }

    private func submit() {
        let matches = chat.slashMatches
        if !matches.isEmpty {
            chat.pick(matches[min(highlighted, matches.count - 1)])
        } else if chat.canResume, ready {
            chat.resume()
        } else if ready {
            chat.send()
        }
    }

    /// The slash commands the draft matches, to pick one: the one the keys
    /// pick lit.
    private var commands: some View {
        let lit = min(highlighted, chat.slashMatches.count - 1)
        return CommandList(commands: chat.slashMatches.enumerated().map { at, match in
            (match.command, at == lit, { chat.pick(match) })
        })
    }
}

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

/// The composer's frame, the chat's and the New Agent page's alike: what
/// goes with the message above the field, a field that grows as it is
/// typed into, its attachments among the words (`DraftField`; Return
/// submits, Shift- or Option-Return starts a new line where the caret is),
/// and under it the controls, with the round button at the end. The
/// controls set their own spacing up to the button.
struct ComposerShell<Above: View, Controls: View, Action: View>: View {
    let surface: any DraftSurface
    let field: DraftFieldHandle
    let placeholder: String
    let lines: ClosedRange<Int>
    let submit: () -> Void
    /// The up and down arrows and Tab, for what is listed over the field
    /// to take before the field moves its caret; says whether it did.
    var key: (DraftKey) -> Bool = { _ in false }
    /// Takes a folder dropped on the field; says whether it did.
    var dropFolder: (URL) -> Bool = { _ in false }
    @ViewBuilder let above: Above
    @ViewBuilder let controls: Controls
    @ViewBuilder let action: Action

    var body: some View {
        ComposerFrame(field: field, dropFolder: dropFolder) {
            above
        } words: { focused, dropping in
            DraftField(
                surface: surface, message: surface.message, placeholder: placeholder, lines: lines, handle: field,
                submit: submit, key: key, dropFolder: dropFolder, focused: focused, dropping: dropping)
        } controls: {
            controls
        } action: {
            action
        }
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

/// The agent's review riding on the next send: "Review · 3 comments",
/// which opens the page, and its ✕, which discards the drafts once the
/// person says so. There is no taking the review off without discarding:
/// the drafts are the host's, and whatever holds them is what is sent.
private struct ReviewChipView: View {
    let chip: ReviewChip
    let open: @MainActor () -> Void
    let discard: @MainActor () -> Void
    @State private var confirming = false

    var body: some View {
        HStack(spacing: 5) {
            Button(action: open) {
                HStack(spacing: 5) {
                    Icon(.messageSquareText, size: 12).foregroundStyle(Palette.textSecondary)
                    Text(ChatWords.reviewChip(chip)).lineLimit(1)
                    if chip.moved {
                        Text(ChatWords.reviewChipMoved).foregroundStyle(Palette.textTertiary).lineLimit(1)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Open the review")
            Button {
                confirming = true
            } label: {
                Icon(.x, size: 11).foregroundStyle(Palette.textSecondary)
            }
            .buttonStyle(.plain)
            .help("Discard drafts")
        }
        .font(.ui(.meta))
        .padding(.horizontal, 8)
        .frame(height: 24)
        .background(RoundedRectangle(cornerRadius: Radius.row, style: .continuous).fill(Palette.well))
        .confirmationDialog(ChatWords.discardDrafts(chip.comments), isPresented: $confirming) {
            Button("Discard Drafts", role: .destructive, action: discard)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(ChatWords.discardDraftsDetail)
        }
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

/// The model chip is a leaf of its own, so a settings change does not
/// invalidate `Composer` or re-measure its `TextField`.
private struct ComposerModelChip: View {
    let chat: any ChatSurface
    @Binding var pickingModel: Bool

    private var empty: ControlsSummary { ControlsSummary(model: nil, effort: nil, permission: nil, mode: nil) }

    var body: some View {
        let settings = chat.settings
        let picks = settings.map {
            $0.changeable.model || $0.changeable.effort || $0.changeable.mode
        } ?? false
        if let chip = ChatWords.chip(chat.frame?.controls ?? empty)
            ?? (picks ? (model: "", detail: "", unusual: []) : nil)
        {
            let glyph = chat.frame.flatMap { ProviderMark.glyph($0.provider.provider) }
            let named = glyph == nil ? chat.frame.map(\.provider.name) : nil
            let label = ChipLabel(
                icon: glyph,
                text: [named, chip.model.isEmpty ? nil : chip.model].compactMap { $0 }.joined(separator: " · "),
                detail: chip.detail.isEmpty ? nil : chip.detail, tint: .primary, menu: picks)
            if settings != nil, picks {
                Button { pickingModel.toggle() } label: { label }
                    .buttonStyle(HoverButtonStyle())
                    .fixedSize()
                    .popover(isPresented: $pickingModel, arrowEdge: .top) {
                        ModelPicker(
                            provider: nil, settings: chat.settings,
                            chooseModel: { chat.change(.model($0)) },
                            chooseEffort: { chat.change(.effort($0)) },
                            chooseMode: { chat.change(.mode($0)) })
                    }
                    .help("Model, effort and mode")
            } else {
                label
            }
        }
    }
}
