import AmuxValues
import AmuxWords
import SwiftUI
import UniformTypeIdentifiers

/// Where the person writes to the agent: a field that grows with what is
/// typed, Return to send and Shift-Return for a new line. Under it:
/// attaching files, the permission the agent works under
/// and the model it thinks with, each a menu that changes the agent, then
/// stop or send. Files dropped on it are attached, and so are images and
/// files pasted into it. The commands a "/" draft matches are listed over
/// it, picked with the arrows and Tab or Return.
struct Composer: View {
    let chat: any ChatSurface
    let name: String
    let host: String
    let reach: Reach?
    /// Opens the agent's review page in the tool window.
    var openReview: @MainActor () -> Void = {}

    @FocusState private var focused: Bool
    @State private var dropping = false
    /// The model picker is open over the composer.
    @State private var pickingModel = false
    /// The command the keys pick among those the draft matches.
    @State private var highlighted = 0
    @State private var paste = PasteWatch()
    /// The person is moving through the agents list with the arrow keys.
    @FocusedValue(\.browsingList) private var browsing

    var body: some View {
        ComposerShell(
            placeholder: placeholder, text: draft, lines: 2...12, focused: $focused, highlighted: dropping,
            resetKey: ObjectIdentifier(chat), caretToEnd: chat.replied, submit: submit, key: commandKey
        ) {
            if !chat.slashMatches.isEmpty {
                commands
            }
            if !chat.attachments.isEmpty || chat.reviewChip != nil {
                FlowLayout(spacing: 6) {
                    if let chip = chat.reviewChip {
                        ReviewChipView(chip: chip, open: openReview, discard: { chat.discardReviewDrafts() })
                    }
                    ForEach(Array(chat.attachments.enumerated()), id: \.offset) { index, attachment in
                        Chip(text: Self.chip(attachment)) { chat.removeAttachment(at: index) }
                    }
                }
                .padding(.horizontal, 12)
                .padding(.top, 10)
            }
        } controls: {
            // Every agent's prompts carry files.
            Button(action: pickFiles) {
                Icon("paperclip", size: 16, optical: false)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: Metrics.control, height: Metrics.control)
                    .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .help("Attach files")
            .accessibilityLabel("Attach files")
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
        .onTapGesture { focused = true }
        // A chat opened by arrowing through the agents list leaves the keys
        // there, so the next arrow goes on down the list.
        .onAppear { if browsing != true { focused = true } }
        .onDrop(of: [.fileURL], isTargeted: $dropping) { providers in
            Self.urls(from: providers) { chat.attach(files: $0) }
            return true
        }
        .onChange(of: ObjectIdentifier(chat)) { _, _ in
            dropping = false
            pickingModel = false
            highlighted = 0
            paste.attach = { [chat] in chat.attach(files: $0) }
            if browsing != true { focused = true }
        }
        .onChange(of: chat.slashMatches.map(\.picked)) { highlighted = 0 }
        .onChange(of: focused, initial: true) { _, now in paste.focused = now }
        // A selection quoted into the draft: the reply is typed next.
        .onChange(of: chat.replied) { focused = true }
        .onAppear {
            paste.attach = { [chat] in chat.attach(files: $0) }
            paste.start()
        }
        .onDisappear { paste.stop() }
        .background(KeysReader { window, _ in paste.window = window })
    }

    /// The arrows and Tab while commands are listed: up and down move the
    /// highlight, Tab picks it (Return does too, in `submit`).
    private func commandKey(_ press: KeyPress) -> KeyPress.Result {
        let matches = chat.slashMatches
        guard !matches.isEmpty, press.modifiers.isEmpty || press.modifiers == .shift else { return .ignored }
        let at = min(highlighted, matches.count - 1)
        switch press.key {
        case .upArrow: highlighted = max(at - 1, 0)
        case .downArrow: highlighted = min(at + 1, matches.count - 1)
        case .tab where press.modifiers.isEmpty: chat.pick(matches[at])
        default: return .ignored
        }
        return .handled
    }

    /// The permission the agent works under: a menu where it can be picked
    /// from here, orange where it acts without asking.
    @ViewBuilder private var permission: some View {
        if let settings = chat.settings, let current = settings.permissions.first(where: \.current) {
            let label = ChipLabel(
                icon: current.neverAsks ? "shield-alert" : "lock", text: ChatWords.permission(current),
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

    private var draft: Binding<String> {
        Binding(get: { chat.draft }, set: { chat.draft = $0 })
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

    private func pickFiles() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.message = "Attach files for \(name)"
        if panel.runModal() == .OK { chat.attach(files: panel.urls) }
    }

    /// The file URLs dropped, read off the main thread and handed back on it.
    static func urls(from providers: [NSItemProvider], _ done: @escaping @MainActor ([URL]) -> Void) {
        let group = DispatchGroup()
        let found = Found()
        for provider in providers where provider.canLoadObject(ofClass: URL.self) {
            group.enter()
            _ = provider.loadObject(ofClass: URL.self) { url, _ in
                if let url, url.isFileURL { found.add(url) }
                group.leave()
            }
        }
        group.notify(queue: .main) { MainActor.assumeIsolated { done(found.urls) } }
    }

    private final class Found: @unchecked Sendable {
        private let lock = NSLock()
        private var list: [URL] = []
        func add(_ url: URL) { lock.withLock { list.append(url) } }
        var urls: [URL] { lock.withLock { list } }
    }

    static func chip(_ attachment: DraftAttachment) -> String {
        switch attachment {
        case .image(let blob), .file(let blob): blob.name
        case .text(let name, _): name
        case .page(let page):
            "\(page.title.isEmpty ? page.url : page.title) · \(ChatWords.comments(page.comments.count))"
        }
    }

    /// The slash commands the draft matches, to pick one: the one the keys
    /// pick lit.
    private var commands: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(chat.slashMatches.enumerated()), id: \.offset) { index, match in
                Button {
                    chat.pick(match)
                } label: {
                    HStack(spacing: 8) {
                        Text(ChatWords.command(match.command)).font(.mono(.callout))
                        Text(match.command.description).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                            .lineLimit(1)
                        Spacer()
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 26)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
                            .fill(index == min(highlighted, chat.slashMatches.count - 1) ? Palette.selection : .clear))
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
/// typed into (Return submits, Shift- or Option-Return starts a new line
/// where the caret is), and under it the controls, with the round button
/// at the end. The controls set their own spacing up to the button.
struct ComposerShell<Above: View, Controls: View, Action: View>: View {
    let placeholder: String
    @Binding var text: String
    let lines: ClosedRange<Int>
    var focused: FocusState<Bool>.Binding
    /// Files are being dragged over it.
    var highlighted = false
    /// When set, changing this identity clears the text selection without
    /// tearing down the underlying `NSTextField`.
    var resetKey: ObjectIdentifier? = nil
    /// Bumped when words land in the draft from outside the field (a
    /// selection quoted by Reply): the caret goes to the end, after them.
    var caretToEnd = 0
    let submit: () -> Void
    /// The up and down arrows and Tab, for what is listed over the field
    /// to take before the field moves its caret or the focus.
    var key: (KeyPress) -> KeyPress.Result = { _ in .ignored }
    @ViewBuilder let above: Above
    @ViewBuilder let controls: Controls
    @ViewBuilder let action: Action
    @Environment(\.colorScheme) private var scheme
    /// The draft as the field edits it: the words, their markdown shown as
    /// it will read (`DraftMarkdown`). `text` stays the draft.
    @State private var styled = AttributedString()
    @State private var selection = AttributedTextSelection()
    /// Where the editor draws its text inside itself: the text view's line
    /// padding. The copy that sizes the field and the placeholder stand
    /// where the text does.
    private static var inset: EdgeInsets { EdgeInsets(top: 0, leading: 5, bottom: 0, trailing: 5) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            above
            // The editor does not size to what it holds: the same words
            // laid out as a label, `lines` of them at most, give the
            // field its height; past those the editor scrolls.
            Text(sizing)
                .font(.ui(.prose))
                .lineSpacing(6)
                .lineLimit(lines)
                .padding(Self.inset)
                .frame(maxWidth: .infinity, alignment: .leading)
                .hidden()
                .accessibilityHidden(true)
                .overlay(alignment: .topLeading) {
                    ZStack(alignment: .topLeading) {
                        if styled.characters.isEmpty {
                            Text(placeholder)
                                .font(.ui(.prose))
                                .foregroundStyle(Palette.textTertiary)
                                .padding(Self.inset)
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                        TextEditor(text: $styled, selection: $selection)
                            .font(.ui(.prose))
                            .lineSpacing(6)
                            .scrollContentBackground(.hidden)
                            .scrollIndicators(.never)
                            .focused(focused)
                            .accessibilityLabel(placeholder)
                    }
                }
                .padding(.horizontal, 16 - Self.inset.leading)
                .padding(.top, 14)
                .padding(.bottom, 10)
                .onKeyPress(.return, phases: .down) { press in
                    if press.modifiers.contains(.shift) || press.modifiers.contains(.option) {
                        styled.replaceSelection(&selection, withCharacters: "\n")
                        return .handled
                    }
                    submit()
                    return .handled
                }
                .onKeyPress(keys: [.upArrow, .downArrow, .tab], phases: [.down, .repeat]) { press in
                    // A tab typed into a prompt is never wanted: what is
                    // listed over the field takes Tab, or nothing does.
                    let taken = key(press)
                    return press.key == .tab ? .handled : taken
                }
                .onChange(of: text, initial: true) { _, draft in
                    // Words that reached the draft from elsewhere: sent,
                    // quoted by Reply, a command picked.
                    guard String(styled.characters) != draft else { return }
                    styled = DraftMarkdown.styled(draft, plain: plain, style: style)
                    selection = AttributedTextSelection(insertionPoint: styled.endIndex)
                }
                .onChange(of: styled) { _, now in
                    let typed = String(now.characters)
                    if typed != text { text = typed }
                    // What was typed takes the styles of what it was typed
                    // beside; the draft's own reading puts them right.
                    var restyled = styled
                    DraftMarkdown.restyle(&restyled, plain: plain, style: style)
                    if restyled != styled {
                        styled.transform(updating: &selection) { DraftMarkdown.restyle(&$0, plain: plain, style: style) }
                    }
                }
                .onChange(of: resetKey) { _, _ in selection = AttributedTextSelection() }
                .onChange(of: caretToEnd) { selection = AttributedTextSelection(insertionPoint: styled.endIndex) }
            HStack(spacing: 2) {
                controls
                action.padding(.leading, 4)
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
        }
        .background(RoundedRectangle(cornerRadius: Radius.composer, style: .continuous).fill(Palette.raised))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.composer, style: .continuous)
                .strokeBorder(
                    highlighted ? Palette.accent : (focused.wrappedValue ? Color.primary.opacity(0.16) : Palette.line)))
        // On white a hairline alone leaves it flat; on black a shadow
        // would not show.
        .shadow(color: .black.opacity(scheme == .light ? 0.06 : 0), radius: 10, y: 3)
    }
}

extension ComposerShell {
    /// The draft as the sizing label lays it out: an empty draft and a last
    /// empty line are still a line.
    private var sizing: AttributedString {
        styled.characters.isEmpty || styled.characters.last == "\n" ? styled + AttributedString(" ") : styled
    }

    private var plain: AttributeContainer {
        var plain = AttributeContainer()
        plain.font = .ui(.prose)
        plain.foregroundColor = Palette.text
        return plain
    }

    private func style(_ ink: DraftInk) -> AttributeContainer {
        var out = AttributeContainer()
        if ink.mark || ink.rail {
            out.foregroundColor = Palette.textTertiary
        } else if ink.code {
            out.foregroundColor = Palette.inlineCode
        } else if ink.quote {
            out.foregroundColor = Palette.textSecondary
        }
        // Code in the words' own size, as the chat draws inline code.
        if ink.code || ink.bold || ink.italic {
            var font: Font = ink.code ? .mono(.prose, weight: ink.bold ? .semibold : .regular) : .ui(.prose, weight: ink.bold ? .semibold : .regular)
            if ink.italic { font = font.italic() }
            out.font = font
        }
        return out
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
                    Icon("arrow-up", size: 13, optical: false)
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
    let icon: String?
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
            if menu { Icon("chevron-down", size: 11).foregroundStyle(Palette.textTertiary) }
        }
        .font(.ui(.body))
        .foregroundStyle(tint)
        .padding(.horizontal, 8)
        .frame(height: Metrics.control)
        .contentShape(Rectangle())
    }
}

/// Something going with the draft, which can be taken off it.
private struct Chip: View {
    let text: String
    let remove: () -> Void

    var body: some View {
        HStack(spacing: 5) {
            Icon("paperclip", size: 12).foregroundStyle(Palette.textSecondary)
            Text(text).lineLimit(1)
            Button(action: remove) {
                Icon("x", size: 11).foregroundStyle(Palette.textSecondary)
            }
            .buttonStyle(.plain)
            .help("Remove")
        }
        .font(.ui(.meta))
        .padding(.horizontal, 8)
        .frame(height: 24)
        .background(RoundedRectangle(cornerRadius: Radius.row, style: .continuous).fill(Palette.well))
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
                    Icon("message-square-text", size: 12).foregroundStyle(Palette.textSecondary)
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
                Icon("x", size: 11).foregroundStyle(Palette.textSecondary)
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

/// Takes ⌘V while the composer's field has the keys and the agent takes
/// attachments, when what was copied is files or an image with no words:
/// they are attached as dropped files are. Anything else is the field's to
/// paste. The key is watched rather than the Paste command, which the
/// field's own text view answers before anything around it is asked.
@MainActor
final class PasteWatch {
    /// The composer's field has the keys.
    var focused = false
    /// The composer's window: ⌘V in another is that window's.
    weak var window: NSWindow?
    var attach: ([URL]) -> Void = { _ in }
    var pasteboard = NSPasteboard.general
    private var monitor: Any?

    func start() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            MainActor.assumeIsolated { self?.take(event) ?? false } ? nil : event
        }
    }

    func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }

    /// Attaches what ⌘V would paste, if it is files or an image and the
    /// composer takes them; says whether it did.
    func take(_ event: NSEvent) -> Bool {
        guard event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting(.capsLock) == .command,
            event.charactersIgnoringModifiers?.lowercased() == "v", event.window === window, focused
        else { return false }
        switch Self.pasted(pasteboard) {
        case .files(let urls):
            attach(urls)
        case .image(let png):
            // Written out to be attached as a file is, and gone once read.
            let folder = FileManager.default.temporaryDirectory.appending(path: "amux-paste-\(UUID().uuidString)")
            let file = folder.appending(path: "Pasted image.png")
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try png.write(to: file)
            } catch {
                return false
            }
            attach([file])
            try? FileManager.default.removeItem(at: folder)
        case nil:
            return false
        }
        return true
    }

    enum Pasted: Equatable {
        case files([URL])
        case image(Data)
    }

    /// What on `pasteboard` the composer attaches: files copied in the
    /// Finder, or an image copied without words, such as a screenshot,
    /// as PNG. Words copied with an image are words to paste.
    static func pasted(_ pasteboard: NSPasteboard) -> Pasted? {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        if let urls = pasteboard.readObjects(forClasses: [NSURL.self], options: options) as? [URL], !urls.isEmpty {
            return .files(urls)
        }
        guard pasteboard.string(forType: .string) == nil else { return nil }
        if let png = pasteboard.data(forType: .png) { return .image(png) }
        if let tiff = pasteboard.data(forType: .tiff), let image = NSBitmapImageRep(data: tiff),
            let png = image.representation(using: .png, properties: [:])
        {
            return .image(png)
        }
        return nil
    }
}

/// Isolated model-and-context chip leaf so `chat.context` updates do not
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
        if let chip = ChatWords.chip(chat.frame?.controls ?? empty, context: chat.context)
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
