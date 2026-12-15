import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// One of the tool window's terminals: a bar with the folder its shell is
/// in and what can be done to it, the grid, and what the core says of it
/// around them. Off screen it lets go of its shell; come back to, it shows
/// as it was left until the shell answers.
struct TerminalPane: View {
    let chat: ChatId
    let view: UInt64
    let terminals: TerminalsView
    let lines: [AmuxAppCore.TerminalLine]

    @Environment(\.desk) private var desk
    @Environment(\.keys) private var keys
    @Environment(\.colorScheme) private var scheme
    @Environment(\.codeSize) private var codeSize
    @State private var renaming = false
    @State private var name = ""

    /// The screen, while it is this tab's.
    private var screen: TerminalScreenView? { terminals.screen.flatMap { $0.view == view ? $0 : nil } }
    private var tab: TerminalTab? { terminals.tabs.first { $0.view == view } }
    private var state: TerminalState? { screen?.state ?? tab?.state }

    var body: some View {
        VStack(spacing: 0) {
            bar
            if let problem = terminals.problem { said(problem) }
            if case .for(let device, let take) = screen?.sized, !ended { sizedElsewhere(device, take) }
            grid
            if case .ended(let code) = state { exited(code) }
        }
        .alert(
            "Paste \(screen?.paste?.lines ?? 0) lines?", isPresented: shown(screen?.paste != nil, else: keepPaste),
            presenting: screen?.paste
        ) { ask in
            Button("Cancel", role: .cancel) { desk.press(ask.keep) }
            Button("Paste") { desk.press(ask.paste) }
        } message: { _ in
            Text("Each line runs as a command as soon as it is pasted.")
        }
        .alert("End Terminal?", isPresented: shown(screen?.ending != nil, else: keepRunning), presenting: screen?.ending)
        { ask in
            Button("Cancel", role: .cancel) { desk.press(ask.keep) }
            Button("End", role: .destructive) { desk.press(ask.end) }
        } message: { ask in
            Text(
                ask.command.isEmpty
                    ? String(localized: "The command running in it stops.")
                    : String(localized: "\(ask.command) is running, and stops with it."))
        }
        .alert("Rename Terminal", isPresented: $renaming) {
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Rename") { rename() }
        }
    }

    private var ended: Bool {
        if case .ended = state { true } else { false }
    }

    /// A question the core asks stays up while it asks it; put away any
    /// other way, it is answered as its Cancel.
    private func shown(_ asked: Bool, else cancel: @escaping () -> Void) -> Binding<Bool> {
        Binding(get: { asked }, set: { if !$0, asked { cancel() } })
    }

    private func keepPaste() { if let ask = screen?.paste { desk.press(ask.keep) } }
    private func keepRunning() { if let ask = screen?.ending { desk.press(ask.keep) } }

    /// The name typed, in place of the one the rename offer carries.
    private func rename() {
        guard case .ready(.terminals(let chat, .rename(let view, _))) = screen?.rename else { return }
        desk.act(.terminals(chat, .rename(view: view, name: name)))
    }

    private var grid: some View {
        TerminalGrid(
            chat: chat, view: view, screen: screen, lines: screen == nil ? [] : lines,
            fontSize: CGFloat(codeSize), dark: scheme == .dark, sends: screen?.sendScreen.ready != nil,
            act: { [desk, chat] in desk.act(.terminals(chat, $0)) }, keys: keys
        )
        .opacity(state == .lost ? 0.45 : 1)
        .overlay { coming }
    }

    @ViewBuilder private var coming: some View {
        switch state {
        case .failed(let why)?:
            VStack(spacing: 10) {
                Text(Self.words(why)).font(.ui(.body)).foregroundStyle(Palette.textSecondary)
                    .multilineTextAlignment(.center)
                if let screen { ActButton("Try Again", screen.tryAgain) }
            }
            .padding(24)
        case .making?, nil:
            ProgressView().controlSize(.small)
        case .coming? where lines.isEmpty:
            ProgressView().controlSize(.small)
        default:
            EmptyView()
        }
    }

    // MARK: - Around the grid

    /// The folder the shell is in, its name being on the tab, and what can
    /// be done to it.
    private var bar: some View {
        HStack(spacing: 8) {
            if let under {
                Text(under).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    .lineLimit(1).truncationMode(.head)
            }
            Spacer(minLength: 0)
            if let screen, screen.views > 1 {
                Icon(.devices, size: 14).foregroundStyle(Palette.textTertiary)
                    .help("Open on another device too")
                    .accessibilityLabel("Open on another device too")
            }
            Menu {
                ActButton(terminals.new) { Text("New Terminal") }.keyboardShortcut("t")
                if let screen {
                    Divider()
                    if screen.rename.shown {
                        Button("Rename…") {
                            name = tab?.shell?.name ?? ""
                            renaming = true
                        }
                        .disabled(screen.rename.ready == nil)
                    }
                    ActButton("Send Screen to Chat", screen.sendScreen)
                    ActButton(screen.end) { Text("End Terminal") }
                }
            } label: {
                Icon(.ellipsis, size: 15, optical: false)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 28, height: 26)
                    .contentShape(Rectangle())
            }
            .menuStyle(.button)
            .buttonStyle(HoverButtonStyle())
            .menuIndicator(.hidden)
            .fixedSize()
            .help("More")
        }
        // The folder stands over the first column.
        .padding(.leading, TerminalGridView.gutter)
        .padding(.trailing, 8)
        .frame(height: 36)
    }

    /// Beside the terminal's name: that what was typed at it out of reach
    /// was dropped, that it is out of reach, or the folder the shell is in.
    private var under: String? {
        if screen?.unsent == true, !ended { return String(localized: "What you typed wasn’t sent") }
        if state == .lost { return String(localized: "Reconnecting…") }
        let folder = tab?.shell?.cwd ?? ""
        return folder.isEmpty ? nil : PlaceNames.path(folder)
    }

    /// Something asked of a terminal that did not happen.
    private func said(_ problem: TerminalsProblem) -> some View {
        HStack(spacing: 8) {
            Text(Self.words(problem)).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            Spacer(minLength: 0)
            ActButton(terminals.dismiss) { Icon(.x, size: 12, optical: false) }
                .buttonStyle(.plain)
                .foregroundStyle(Palette.textSecondary)
                .help("Dismiss")
        }
        .padding(.horizontal, 12)
        .frame(height: 28)
        .background(Palette.well)
    }

    /// The last viewer to open it, or type in it, sizes it; here it is
    /// another device, so this view draws it at that device's size until
    /// asked.
    private func sizedElsewhere(_ device: String, _ take: Offer) -> some View {
        HStack(spacing: 8) {
            Text(
                device.isEmpty
                    ? String(localized: "Sized for another window") : String(localized: "Sized for \(device)")
            )
            .font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            Spacer(minLength: 0)
            ActButton("Use This Window", take)
                .buttonStyle(.plain)
                .font(.ui(.meta, weight: .medium))
                .foregroundStyle(Palette.accent)
        }
        .padding(.horizontal, 12)
        .frame(height: 28)
        .background(Palette.well)
    }

    private func exited(_ code: Int32?) -> some View {
        HStack(spacing: 8) {
            Text(
                code.map { $0 != 0 } == true
                    ? String(localized: "Ended with exit \(code ?? 0)") : String(localized: "Ended")
            )
            .font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            Spacer(minLength: 0)
            if let screen {
                ActButton("New Terminal", screen.new)
                    .buttonStyle(.plain)
                    .font(.ui(.meta, weight: .medium))
                    .foregroundStyle(Palette.accent)
            }
        }
        .padding(.horizontal, 12)
        .frame(height: 32)
        .background(Palette.well)
    }

    // MARK: - Words

    static func words(_ why: TerminalProblem) -> String {
        switch why {
        case .unreachable: String(localized: "The device couldn’t be reached in time.")
        case .notOffered: String(localized: "This device doesn’t run terminals.")
        case .ended: String(localized: "The device no longer has this terminal.")
        case .unreadable: String(localized: "Not all of it could be read in time.")
        case .said(let said): said
        }
    }

    static func words(_ problem: TerminalsProblem) -> String {
        let did = switch problem.did {
        case .send: String(localized: "Couldn’t send it to the chat")
        case .copy: String(localized: "Couldn’t copy it")
        case .end: String(localized: "Couldn’t end the terminal")
        case .rename: String(localized: "Couldn’t rename the terminal")
        }
        return "\(did): \(words(problem.why))"
    }
}
