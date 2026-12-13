import AmuxTerminal
import AmuxValues
import AmuxWords
import SwiftUI

/// One of the tool window's terminals: what its tab is of, or a new one. It
/// is left as the pane goes, so a terminal nobody looks at takes its size
/// from whoever does; come back to, it shows as it was left until it
/// answers.
public struct TerminalPane: View {
    let surface: any TerminalSurface
    /// The terminal the tab shows; nil until one is found or made.
    let terminal: String?
    /// With no terminal yet, makes a new one rather than open the one used
    /// last.
    let new: Bool
    /// Takes the keyboard as it shows: the person asked for the terminal
    /// rather than came to an agent whose tools were left on it.
    @Binding var focus: Bool
    /// The terminal the tab shows from now.
    let opened: @MainActor (String) -> Void
    /// ⌘T: another terminal, in a tab of its own.
    let another: () -> Void
    let openLink: (TerminalLink) -> Void
    /// Closes the tab, once its shell finished.
    let close: () -> Void

    @Environment(\.colorScheme) private var scheme
    @State private var size: (cols: Int, rows: Int)?
    /// What this pane opened last, to leave it by.
    @State private var opening: Int?
    @AppStorage(TerminalZoom.key) private var fontSize = TerminalZoom.usual
    @State private var renaming: String?
    @State private var name = ""
    /// A terminal to end whose command would stop with it, asked about.
    @State private var ending: TerminalItem?

    public init(
        surface: any TerminalSurface, terminal: String? = nil, new: Bool = true,
        focus: Binding<Bool> = .constant(false), opened: @escaping @MainActor (String) -> Void = { _ in },
        another: @escaping () -> Void = {}, openLink: @escaping (TerminalLink) -> Void = { _ in },
        close: @escaping () -> Void = {}
    ) {
        self.surface = surface
        self.terminal = terminal
        self.new = new
        _focus = focus
        self.opened = opened
        self.another = another
        self.openLink = openLink
        self.close = close
    }

    private var screen: TerminalScreen? { terminal.flatMap { surface.terminalScreen($0) } }
    private var header: TerminalHeader? { screen?.header }

    public var body: some View {
        VStack(spacing: 0) {
            bar
            if let header, !header.sizedHere, !header.exited { sizedElsewhere(header) }
            grid
            if let header, header.exited { exited(header) }
        }
        .onDisappear { if let opening { surface.leaveTerminal(opening) } }
        .onChange(of: header?.finished) { _, finished in if finished == true { close() } }
        .alert("End Terminal?", isPresented: endingShown, presenting: ending) { item in
            Button("Cancel", role: .cancel) { ending = nil }
            Button("End", role: .destructive) {
                surface.endTerminal(item.id)
                ending = nil
            }
        } message: { item in
            Text(TerminalWords.endQuestion(item))
        }
        .alert("Rename Terminal", isPresented: renamingShown) {
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) { renaming = nil }
            Button("Rename") {
                if let id = renaming { surface.renameTerminal(id, to: name) }
                renaming = nil
            }
        }
    }

    private func end(_ header: TerminalHeader) {
        if header.item.state == .running { ending = header.item } else { surface.endTerminal(header.id) }
    }

    private var endingShown: Binding<Bool> {
        Binding(get: { ending != nil }, set: { if !$0 { ending = nil } })
    }

    private var grid: some View {
        TerminalGrid(
            surface: surface, screen: screen, revision: screen?.revision ?? 0,
            fontSize: CGFloat(fontSize), dark: scheme == .dark, focus: focus, focused: { focus = false },
            sized: { cols, rows in sized(cols, rows) },
            another: another, zoom: { fontSize = TerminalZoom.stepped(fontSize, $0) }, openLink: openLink
        )
        .opacity(header?.connected == false ? 0.45 : 1)
        .overlay { if screen == nil { coming } }
        .onChange(of: scheme) { _, scheme in surface.terminalAppearance(dark: scheme == .dark) }
    }

    /// The grid's first size opens the terminal at it; each after resizes it.
    private func sized(_ cols: Int, _ rows: Int) {
        let first = size == nil
        size = (cols, rows)
        if first { open(new: terminal == nil && new) } else { surface.resizeTerminal(cols: cols, rows: rows) }
    }

    /// Opens the tab's terminal, or one for it.
    private func open(new: Bool) {
        guard let size else { return }
        opening = surface.openTerminal(
            new ? nil : terminal, new: new, cols: size.cols, rows: size.rows, dark: scheme == .dark, opened: opened)
    }

    @ViewBuilder private var coming: some View {
        if let problem = surface.terminalProblem {
            VStack(spacing: 10) {
                Text(problem).font(.ui(.body)).foregroundStyle(Palette.textSecondary)
                    .multilineTextAlignment(.center)
                Button("Try Again") { open(new: new) }
            }
            .padding(24)
        } else {
            ProgressView().controlSize(.small)
        }
    }

    // MARK: - Around the grid

    /// The folder the shell is in, its name being on the tab, and what can
    /// be done to it.
    private var bar: some View {
        HStack(spacing: 8) {
            if let under = header.flatMap({ TerminalWords.under($0) }) {
                Text(under).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    .lineLimit(1).truncationMode(.head)
            }
            Spacer(minLength: 0)
            if let header, header.views > 1 {
                Icon(.devices, size: 14).foregroundStyle(Palette.textTertiary)
                    .help("Open on another device too")
                    .accessibilityLabel("Open on another device too")
            }
            Menu {
                Button("New Terminal", action: another).keyboardShortcut("t")
                if let header {
                    Divider()
                    Button("Rename…") {
                        name = header.item.name
                        renaming = header.id
                    }
                    Button("End Terminal", role: .destructive) { end(header) }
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

    /// The last viewer to open it, or type in it, sizes it; here it is
    /// another device, so this view draws it at that device's size until
    /// asked.
    private func sizedElsewhere(_ header: TerminalHeader) -> some View {
        HStack(spacing: 8) {
            Text(TerminalWords.sizedFor(header.sizedFor)).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            Spacer(minLength: 0)
            Button("Use This Window") { surface.raiseTerminal() }
                .buttonStyle(.plain)
                .font(.ui(.meta, weight: .medium))
                .foregroundStyle(Palette.accent)
        }
        .padding(.horizontal, 12)
        .frame(height: 28)
        .background(Palette.well)
    }

    private func exited(_ header: TerminalHeader) -> some View {
        HStack(spacing: 8) {
            Text(TerminalWords.ended(header.exitCode)).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            Spacer(minLength: 0)
            Button("New Terminal") { open(new: true) }
                .buttonStyle(.plain)
                .font(.ui(.meta, weight: .medium))
                .foregroundStyle(Palette.accent)
        }
        .padding(.horizontal, 12)
        .frame(height: 32)
        .background(Palette.well)
    }

    private var renamingShown: Binding<Bool> {
        Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })
    }
}
