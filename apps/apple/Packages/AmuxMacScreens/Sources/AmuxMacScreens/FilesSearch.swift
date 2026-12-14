import AmuxValues
import AmuxWords
import SwiftUI

/// Finding a file of the open agent's without leaving its chat: a field
/// over the window and what it finds under it. With nothing typed it lists
/// what the agent changed and what was opened lately.
public struct FilesSearch: View {
    let model: FilesModel
    let device: String
    /// Opens a file, in a tab of its own when `aside`.
    let open: @MainActor (_ link: FileLink, _ aside: Bool) -> Void
    /// Shows a folder in the list.
    let look: @MainActor (String) -> Void
    let close: @MainActor () -> Void
    @State private var words = ""
    @State private var cursor: String?
    @State private var focused = true

    public init(
        model: FilesModel, device: String, words: String = "", open: @escaping @MainActor (FileLink, Bool) -> Void,
        look: @escaping @MainActor (String) -> Void, close: @escaping @MainActor () -> Void
    ) {
        self.model = model
        self.device = device
        self.open = open
        self.look = look
        self.close = close
        _words = State(initialValue: words)
    }

    public var body: some View {
        let rows = model.found.map { FilesRows.found($0, on: device) } ?? []
        let at = cursor ?? rows.first(where: \.stops)?.id
        let shape = RoundedRectangle(cornerRadius: Radius.panel, style: .continuous)
        ZStack(alignment: .top) {
            Color.clear.contentShape(Rectangle()).onTapGesture(perform: close)
            VStack(spacing: 0) {
                HStack(spacing: 10) {
                    Icon(.search, size: 16).foregroundStyle(Palette.textTertiary)
                    PanelField(prompt: FilesWords.search, text: $words, focused: $focused) { key in
                        switch key {
                        case .down: cursor = rows.step(from: at, by: 1)
                        case .up: cursor = rows.step(from: at, by: -1)
                        case .enter(let aside): if let row = rows.first(where: { $0.id == at }) { press(row, aside) }
                        case .escape: close()
                        }
                    }
                    Text(device).font(.ui(.meta)).foregroundStyle(Palette.textTertiary).lineLimit(1)
                }
                .padding(.horizontal, 14)
                .frame(height: 46)
                if !rows.isEmpty {
                    Rectangle().fill(Palette.line).frame(height: 1)
                    DrawnList(
                        rows: rows, cursor: at, ground: Palette.nsCard, actions: DrawnListActions(press: press)
                    )
                    .frame(height: min(DrawnList.height(rows), 470 - 47))
                }
            }
            .frame(width: 560)
            .background(shape.fill(Palette.card))
            .clipShape(shape)
            .overlay(shape.strokeBorder(Palette.line))
            .elevation(.floating)
            .padding(.top, 96)
        }
        .onAppear {
            model.begin()
            model.search(words)
        }
        .onChange(of: words) {
            cursor = nil
            model.search(words)
        }
        .onDisappear { model.search(nil) }
    }

    private func press(_ row: DrawnRow, _ aside: Bool) {
        guard let path = row.target else { return }
        if row.id.hasPrefix("m/") {
            model.showAllFound(path)
        } else if row.icon == .folder {
            look(path)
            close()
        } else {
            open(FileLink(path: path, line: row.shape == .text ? row.number.flatMap { UInt32($0) } : nil, lastLine: nil), aside)
            close()
        }
    }
}

/// A panel's own field, with the keys its list uses.
struct PanelField: View {
    enum Key { case up, down, escape, enter(aside: Bool) }

    let prompt: String
    @Binding var text: String
    @Binding var focused: Bool
    var size = TextSize.proseHeading3
    let key: @MainActor (Key) -> Void
    @FocusState private var focus: Bool

    var body: some View {
        TextField(prompt, text: $text)
            .textFieldStyle(.plain)
            .font(.ui(size))
            .focused($focus)
            .onKeyPress(.downArrow) { key(.down); return .handled }
            .onKeyPress(.upArrow) { key(.up); return .handled }
            .onKeyPress(keys: [.return], phases: .down) { press in
                key(.enter(aside: press.modifiers.contains(.command)))
                return .handled
            }
            .onKeyPress(.escape) { key(.escape); return .handled }
            .onAppear { focus = focused }
            .onChange(of: focused) { focus = focused }
            .onChange(of: focus) { focused = focus }
    }
}
