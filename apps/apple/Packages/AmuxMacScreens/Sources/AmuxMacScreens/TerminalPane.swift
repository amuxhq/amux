import AmuxTerminal
import AmuxValues
import AmuxWords
import SwiftUI

/// The tool window's terminal: the one open, with the workspace's others a
/// menu away. It opens the one used last, or a new one when there is none,
/// and leaves it when the pane goes.
public struct TerminalPane: View {
    let surface: any TerminalSurface
    /// Takes the keyboard as it shows: the person asked for the terminal
    /// rather than came to an agent whose tools were left on it.
    @Binding var focus: Bool
    /// The terminal asked for by its id, opened and lowered here.
    @Binding var wanted: String?
    let openLink: (TerminalLink) -> Void
    /// Closes the terminal's tab, once its shell finished.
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
        surface: any TerminalSurface, focus: Binding<Bool> = .constant(false),
        wanted: Binding<String?> = .constant(nil),
        openLink: @escaping (TerminalLink) -> Void = { _ in }, close: @escaping () -> Void = {}
    ) {
        self.surface = surface
        _focus = focus
        _wanted = wanted
        self.openLink = openLink
        self.close = close
    }

    private var header: TerminalHeader? { surface.terminal?.header }

    public var body: some View {
        VStack(spacing: 0) {
            bar
            if let header, !header.sizedHere, !header.exited { sizedElsewhere(header) }
            grid
            if let header, header.exited { exited(header) }
        }
        .onDisappear { if let opening { surface.leaveTerminal(opening) } }
        .onChange(of: wanted) { if size != nil { openWanted() } }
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
            surface: surface, screen: surface.terminal, revision: surface.terminal?.revision ?? 0,
            fontSize: CGFloat(fontSize), dark: scheme == .dark, focus: focus, focused: { focus = false },
            sized: { cols, rows in sized(cols, rows) },
            another: { open(nil, new: true) }, zoom: { fontSize = TerminalZoom.stepped(fontSize, $0) }, openLink: openLink
        )
        .opacity(header?.connected == false ? 0.45 : 1)
        .overlay { if surface.terminal == nil { coming } }
        .onChange(of: scheme) { _, scheme in surface.terminalAppearance(dark: scheme == .dark) }
    }

    /// The grid's first size opens the terminal at it; each after resizes it.
    private func sized(_ cols: Int, _ rows: Int) {
        let first = size == nil
        size = (cols, rows)
        if first { openWanted(elseLast: true) } else { surface.resizeTerminal(cols: cols, rows: rows) }
    }

    private func openWanted(elseLast: Bool = false) {
        guard wanted != nil || elseLast else { return }
        open(wanted)
        wanted = nil
    }

    private func open(_ id: String?, new: Bool = false) {
        guard let size else { return }
        opening = surface.openTerminal(id, new: new, cols: size.cols, rows: size.rows, dark: scheme == .dark)
    }

    @ViewBuilder private var coming: some View {
        if let problem = surface.terminalProblem {
            VStack(spacing: 10) {
                Text(problem).font(.ui(.body)).foregroundStyle(Palette.textSecondary)
                    .multilineTextAlignment(.center)
                Button("Try Again") { open(nil) }
            }
            .padding(24)
        } else {
            ProgressView().controlSize(.small)
        }
    }

    // MARK: - Around the grid

    private var bar: some View {
        HStack(spacing: 8) {
            switcher
            if let under = header.flatMap({ TerminalWords.under($0) }) {
                Text(under).font(.ui(.meta)).foregroundStyle(Palette.textTertiary)
                    .lineLimit(1).truncationMode(.head)
            }
            Spacer(minLength: 0)
            if let header, header.views > 1 {
                Icon(.devices, size: 14).foregroundStyle(Palette.textTertiary)
                    .help("Open on another device too")
                    .accessibilityLabel("Open on another device too")
            }
            Button { open(nil, new: true) } label: {
                Icon(.plus, size: 14, optical: false).foregroundStyle(Palette.textSecondary)
                    .frame(width: 26, height: 26).contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .help("New terminal (⌘T)")
            .accessibilityLabel("New terminal")
        }
        // The name stands over the first column.
        .padding(.leading, TerminalGridView.gutter)
        .padding(.trailing, 8)
        .frame(height: 36)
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
            if surface.terminals?.terminals.isEmpty == false { Divider() }
            Button("New Terminal") { open(nil, new: true) }
            if let header {
                Button("Rename…") {
                    name = header.item.name
                    renaming = header.id
                }
                Button("End Terminal", role: .destructive) { end(header) }
            }
        } label: {
            HStack(spacing: 4) {
                Text(header.map { TerminalWords.name($0.item) } ?? "Terminal")
                    .font(.ui(.body, weight: .medium)).foregroundStyle(Palette.text).lineLimit(1)
                Icon(.chevronDown, size: 12, optical: false).foregroundStyle(Palette.textTertiary)
            }
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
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
            Button("New Terminal") { open(nil, new: true) }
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
