import AmuxDesign
import AmuxTerminal
import AmuxValues
import AmuxWords
import GameController
import SwiftUI

/// A terminal of the agent's workspace, over its chat: the shell runs on the
/// agent's device, and what is typed goes straight to it, so its
/// suggestions, completion and history are its own. The row above the
/// keyboard has the keys the keyboard lacks.
///
/// A terminal out of reach keeps its last screen, dimmed, until it answers
/// again. Nothing raises a question over someone typing.
public struct TerminalPage: View {
    @Environment(\.design) private var design
    @Environment(\.colorScheme) private var scheme
    let surface: any TerminalSurface
    /// The terminal to open, where the page was opened for one; else the one
    /// used last, or a new one.
    let wanted: String?
    let openLink: (TerminalLink) -> Void
    /// Back to the chat, which has what was sent to it, or once the shell
    /// finished.
    let toChat: () -> Void

    @State private var hands = TerminalHands()
    @State private var size: (cols: Int, rows: Int)?
    @State private var width: CGFloat = 0
    /// What this page opened last, to leave it by.
    @State private var opening: Int?
    /// The terminal the page was showing when something covered it.
    @State private var last: String?
    /// The terminal whose keyboard was raised, once each.
    @State private var raised: String?
    @State private var renaming: String?
    @State private var name = ""
    @State private var ending: TerminalItem?
    @State private var pasting: String?
    /// Whether the row of keys stands above the keyboard, when a still says.
    private let told: Bool?
    /// A keyboard is connected to the phone, which has the row's keys; the
    /// row still stands over the phone's own keyboard when that is up.
    @State private var attached = GCKeyboard.coalesced != nil

    public init(
        surface: any TerminalSurface, terminal: String? = nil,
        keyRow: Bool? = nil,
        openLink: @escaping (TerminalLink) -> Void, toChat: @escaping () -> Void
    ) {
        self.surface = surface
        wanted = terminal
        told = keyRow
        self.openLink = openLink
        self.toChat = toChat
    }

    private var header: TerminalHeader? { surface.terminal?.header }

    public var body: some View {
        VStack(spacing: 0) {
            if let header, header.connected, !header.sizedHere, !header.exited { sizedElsewhere(header) }
            grid
            if let header {
                if header.exited { exited(header) } else if told ?? !(attached && !hands.onGlass) { keys(header) }
            }
        }
        .background { Ground() }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .navigationTitle(title)
        .backBar()
        .toolbar { bar }
        .onAppear { if size != nil, surface.terminal == nil { open(last) } }
        .onDisappear {
            last = header?.id ?? last
            if let opening { surface.leaveTerminal(opening) }
        }
        .onChange(of: header?.id) { _, id in raiseKeyboard(for: id) }
        .onChange(of: header?.finished) { _, finished in if finished == true { toChat() } }
        .onChange(of: header?.exited) { _, exited in if exited == true { hands.putDown() } }
        .onChange(of: scheme) { _, scheme in surface.terminalAppearance(dark: scheme == .dark) }
        .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidConnect)) { _ in attached = true }
        .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidDisconnect)) { _ in
            attached = GCKeyboard.coalesced != nil
        }
        .alert("End Terminal?", isPresented: shown($ending), presenting: ending) { item in
            Button("Cancel", role: .cancel) {}
            Button("End", role: .destructive) { surface.endTerminal(item.id) }
        } message: { item in
            Text(TerminalWords.endQuestion(item))
        }
        .alert("Rename Terminal", isPresented: shown($renaming), presenting: renaming) { id in
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Rename") { surface.renameTerminal(id, to: name) }
        }
        .alert("Paste Several Lines?", isPresented: shown($pasting), presenting: pasting) { text in
            Button("Cancel", role: .cancel) {}
            Button("Paste") { surface.pasteTerminal(text) }
        } message: { _ in
            Text("Each line runs as a command as soon as it is pasted.")
        }
        .accessibilityElement(children: .contain)
        .reported("terminal", value: header.map { $0.connected ? "connected" : "reconnecting" } ?? "opening")
    }

    private func shown<T>(_ question: Binding<T?>) -> Binding<Bool> {
        Binding(get: { question.wrappedValue != nil }, set: { if !$0 { question.wrappedValue = nil } })
    }

    private var grid: some View {
        TerminalGrid(
            surface: surface, screen: surface.terminal, revision: surface.terminal?.revision ?? 0,
            dark: scheme == .dark, hands: hands, sized: sized, openLink: openLink,
            send: send, confirmPaste: { pasting = $0 }
        )
        .identified("terminal.grid", label: String(localized: "Terminal"), value: surface.terminal?.text)
        // The first row stands clear of the bar.
        .padding(.top, Space.xs)
        .opacity(header?.connected == false ? 0.45 : 1)
        // Its ground runs to the glass's edge, whatever stands below it.
        .background {
            Color(cgColor: TerminalTheme.appearance(dark: scheme == .dark).background.cgColor)
                .ignoresSafeArea(.container, edges: .bottom)
        }
        .overlay { if surface.terminal == nil { coming } }
    }

    /// The grid's first size opens the terminal at it; each after resizes it.
    private func sized(_ cols: Int, _ rows: Int) {
        let first = size == nil
        size = (cols, rows)
        if first { open(wanted) } else { surface.resizeTerminal(cols: cols, rows: rows) }
    }

    private func open(_ id: String?, new: Bool = false) {
        guard let size else { return }
        opening = surface.openTerminal(id, new: new, cols: size.cols, rows: size.rows, dark: scheme == .dark)
    }

    /// The keyboard comes up by itself where there is a prompt to type at;
    /// a command already running is there to be watched.
    private func raiseKeyboard(for id: String?) {
        guard let id, raised != id else { return }
        raised = id
        if header?.item.state == .prompt { hands.type() }
    }

    private func send(_ of: TerminalCaptureOf) {
        surface.sendToChat(of)
        toChat()
    }

    @ViewBuilder private var coming: some View {
        if let problem = surface.terminalProblem {
            VStack(spacing: Space.m) {
                Text(problem)
                    .designFont(.body, design)
                    .foregroundStyle(design.inkMuted.color)
                    .multilineTextAlignment(.center)
                    .identified("terminal.problem", value: problem)
                Button("Try Again") { open(last ?? wanted) }
                    .buttonStyle(.bordered)
                    .identified("terminal.again", label: String(localized: "Try Again"))
            }
            .padding(design.metrics.gutter)
        } else {
            WaitingLine(title: String(localized: "Opening a terminal")).identified("terminal.opening")
        }
    }

    // MARK: - The bar

    private var title: String { header.map { TerminalWords.name($0.item) } ?? String(localized: "Terminal") }

    @ToolbarContentBuilder private var bar: some ToolbarContent {
        ToolbarItem(placement: .principal) { switcher }
        ToolbarItem(placement: .topBarTrailing) { more }
    }

    /// The open terminal's name, opening the workspace's others.
    private var switcher: some View {
        Menu {
            ForEach(surface.terminals?.terminals ?? [], id: \.id) { item in
                Toggle(isOn: Binding(get: { item.id == header?.id }, set: { if $0 { open(item.id) } })) {
                    Text(TerminalWords.line(item))
                    if let said = TerminalWords.said(item) { Text(said) }
                }
            }
            Divider()
            Button { open(nil, new: true) } label: { Label("New Terminal", icon: .plus) }
        } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.xxs) {
                    Text(title).designFont(.bodyEmphasis, design).foregroundStyle(design.ink.color).lineLimit(1)
                    Icon(.chevronDown, size: 14, fixed: true).foregroundStyle(design.inkMuted.color)
                }
                if let under {
                    Text(under).designFont(.caption, design).foregroundStyle(design.inkMuted.color)
                        .lineLimit(1).truncationMode(.head)
                }
            }
            .modifier(Capped(width: titleWidth))
        }
        .accessibilityLabel(title)
        .accessibilityHint("Shows the workspace’s terminals")
        .identified("terminal.switcher", label: title)
    }

    /// The room between the way back and the menu, the same on either side
    /// of the middle the bar puts the title in: it draws a wider one under
    /// them both.
    private var titleWidth: CGFloat { max(96, width - 2 * 72) }

    private var under: String? { TerminalWords.under(header, unsent: surface.terminalUnsent) }

    private var more: some View {
        Menu {
            Button { open(nil, new: true) } label: { Label("New Terminal", icon: .plus) }
            if let header {
                Button { send(.screen) } label: { Label("Send Screen to Chat", icon: .messageSquareText) }
                Button {
                    name = header.item.name
                    renaming = header.id
                } label: { Label("Rename…", icon: .pencil) }
                if !header.exited {
                    Button(role: .destructive) {
                        if header.item.state == .running { ending = header.item } else { surface.endTerminal(header.id) }
                    } label: { Label("End Terminal", icon: .x) }
                }
            }
        } label: {
            Icon(.ellipsis, fixed: true).foregroundStyle(design.ink.color).accessibilityLabel("More")
        }
        .accessibilityLabel("More")
        .identified("terminal.more", label: String(localized: "More"))
    }

    // MARK: - Around the grid

    /// The last device to open it or type in it sizes it; until asked, it is
    /// drawn here at that device's size.
    private func sizedElsewhere(_ header: TerminalHeader) -> some View {
        note(TerminalWords.sizedFor(header.sizedFor), action: String(localized: "Use This Phone"), id: "terminal.raise") {
            surface.raiseTerminal()
        }
    }

    private func exited(_ header: TerminalHeader) -> some View {
        note(TerminalWords.ended(header.exitCode), action: String(localized: "New Terminal"), id: "terminal.new") {
            open(nil, new: true)
        }
    }

    private func note(_ said: String, action: String, id: String, _ act: @escaping () -> Void) -> some View {
        HStack(spacing: Space.s) {
            Text(said).designFont(.detail, design).foregroundStyle(design.inkMuted.color).lineLimit(1)
            Spacer(minLength: 0)
            Button(action: act) {
                Text(action).designFont(.detail, design).fontWeight(.medium).foregroundStyle(design.accent.color)
                    .frame(minHeight: 44).contentShape(Rectangle())
            }
            .identified(id, label: action)
        }
        .padding(.horizontal, design.metrics.gutter)
    }

    private func keys(_ header: TerminalHeader) -> some View {
        TerminalKeyRow(
            keys: header.keys, control: header.control, typing: hands.typing,
            press: { key in
                hands.typed()
                surface.terminalRowKey(key)
            },
            arm: { surface.terminalControl(double: $0) },
            keyboard: { if hands.typing { hands.putDown() } else { hands.type() } })
    }
}

/// The keys a phone's keyboard has not, above it: the shell's, or a
/// full-screen program's while one has the screen, as the runtime lists
/// them. ⌃ is armed for one key by a tap and locked by two: filled while it
/// applies, with a bar under it while it stays.
struct TerminalKeyRow: View {
    @Environment(\.design) private var design
    let keys: [TerminalRowKey]
    let control: TerminalControlKey
    /// The keyboard is up.
    let typing: Bool
    let press: (TerminalRowKey) -> Void
    let arm: (_ twice: Bool) -> Void
    let keyboard: () -> Void
    /// When ⌃ was last tapped: the first tap arms it at once rather than
    /// waiting to see whether another follows.
    @State private var armedAt: Date?

    var body: some View {
        HStack(spacing: Space.xs) {
            ForEach(keys, id: \.self) { key in
                let armed = key == .control && control != .off
                Button { pressed(key) } label: {
                    cap(key, armed: armed)
                }
                .buttonStyle(KeyStyle(armed: armed))
                .buttonRepeatBehavior(Self.repeats.contains(key) ? .enabled : .disabled)
                .accessibilityLabel(Self.spoken(key, typing: typing))
                .accessibilityValue(armed ? (control == .locked ? Text("Locked on") : Text("On for the next key")) : Text(verbatim: ""))
                .identified("terminal.key.\(key)", label: Self.spoken(key, typing: typing), value: armed ? "\(control)" : nil)
            }
        }
        .padding(.horizontal, Space.s)
        .padding(.vertical, Space.xs)
    }

    /// The keys held to go on.
    private static let repeats: Set<TerminalRowKey> = [.up, .down, .left, .right, .space]

    private func pressed(_ key: TerminalRowKey) {
        switch key {
        case .control:
            let now = Date.now
            let twice = armedAt.map { now.timeIntervalSince($0) < 0.35 } ?? false
            armedAt = twice ? nil : now
            arm(twice)
        case .keyboard: keyboard()
        default: press(key)
        }
    }

    @ViewBuilder private func cap(_ key: TerminalRowKey, armed: Bool) -> some View {
        ZStack(alignment: .bottom) {
            Group {
                if key == .keyboard {
                    Icon(typing ? .keyboardOff : .keyboard, size: 20, fixed: true)
                } else {
                    Text(Self.label(key)).font(.system(size: 15, weight: .medium)).lineLimit(1).fixedSize()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            if key == .control, control == .locked {
                Capsule().frame(width: 14, height: 2).padding(.bottom, Space.xs)
            }
        }
        .foregroundStyle(armed ? design.ground.color : design.ink.color)
    }

    private struct KeyStyle: ButtonStyle {
        @Environment(\.design) private var design
        let armed: Bool

        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .frame(maxWidth: .infinity)
                .frame(height: 40)
                .background(
                    armed ? design.ink.color : design.sunken.color,
                    in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .opacity(configuration.isPressed ? 0.5 : 1)
                .contentShape(Rectangle().inset(by: -Space.xs / 2))
        }
    }

    static func label(_ key: TerminalRowKey) -> String {
        switch key {
        case .tab: String(localized: "Tab")
        case .right: "→"
        case .up: "↑"
        case .down: "↓"
        case .left: "←"
        case .controlC: "^C"
        case .escape: String(localized: "Esc")
        case .control: String(localized: "Ctrl")
        case .quit: "q"
        case .space: String(localized: "Space")
        case .keyboard: ""
        }
    }

    static func spoken(_ key: TerminalRowKey, typing: Bool) -> String {
        switch key {
        case .tab: String(localized: "Tab")
        case .right: String(localized: "Right arrow")
        case .up: String(localized: "Up arrow")
        case .down: String(localized: "Down arrow")
        case .left: String(localized: "Left arrow")
        case .controlC: String(localized: "Control C")
        case .escape: String(localized: "Escape")
        case .control: String(localized: "Control")
        case .quit: String(localized: "Q, quit")
        case .space: String(localized: "Space")
        case .keyboard: typing ? String(localized: "Hide keyboard") : String(localized: "Show keyboard")
        }
    }
}
