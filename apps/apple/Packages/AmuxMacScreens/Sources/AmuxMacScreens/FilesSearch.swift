import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Finding a file of the open agent's without leaving its chat, while the
/// core has that search open: a field over the window and what it finds
/// under it. With nothing typed it lists what the agent changed and what
/// was opened lately. A click outside it, or Escape, closes it.
public struct FilesSearch: View {
    let of: FilesOf
    let find: FindView
    /// The device the files are on, as it is called.
    let device: String
    @Environment(\.desk) private var desk
    @FocusState private var focused: Bool
    @State private var text = ""
    @State private var rev: UInt64?
    @State private var cursor: String?

    public init(of: FilesOf, find: FindView, device: String) {
        self.of = of
        self.find = find
        self.device = device
    }

    private var field: FieldId { .findFiles(of, find.at) }

    public var body: some View {
        let rows = FilesRows.found(find.found, on: device)
        let at = cursor ?? rows.first(where: \.stops)?.id
        let shape = RoundedRectangle(cornerRadius: Radius.panel, style: .continuous)
        ZStack(alignment: .top) {
            Color.clear.contentShape(Rectangle()).onTapGesture { desk.press(find.close) }
            VStack(spacing: 0) {
                HStack(spacing: 10) {
                    Icon(.search, size: 16).foregroundStyle(Palette.textTertiary)
                    TextField(FilesWords.search, text: $text)
                        .textFieldStyle(.plain)
                        .font(.ui(TextSize.proseHeading3))
                        .focused($focused)
                        .keysTarget(.field(field), focused: $focused)
                        .onKeyPress(.downArrow) {
                            cursor = rows.step(from: at, by: 1)
                            return .handled
                        }
                        .onKeyPress(.upArrow) {
                            cursor = rows.step(from: at, by: -1)
                            return .handled
                        }
                        .onKeyPress(keys: [.return], phases: .down) { press in
                            if let row = rows.first(where: { $0.id == at }) {
                                self.press(row, press.modifiers.contains(.command))
                            }
                            return .handled
                        }
                        .onKeyPress(.escape) {
                            desk.press(find.close)
                            return .handled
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
        .onChange(of: find.words.rev, initial: true) { _, now in
            guard now != rev else { return }
            rev = now
            text = find.words.words.text
        }
        .onChange(of: text) { _, now in
            cursor = nil
            guard let rev, now != find.words.words.text else { return }
            desk.act(fieldTyped(field: field, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
        }
    }

    /// A file opens, in a tab of its own when `aside`; a folder shows in the
    /// Files tab. Either closes the search.
    private func press(_ row: DrawnRow, _ aside: Bool) {
        guard let path = row.target else { return }
        if row.id.hasPrefix("m/") {
            desk.act(.files(of, .find(find.at, .whole(path))))
        } else if row.icon == .folder {
            desk.act(.files(of, .folder(path)))
            desk.press(find.close)
        } else {
            let line = row.shape == .text ? row.number.flatMap { UInt32($0) } : nil
            desk.act(.files(of, .open(link: FileLink(path: path, line: line, lastLine: nil), aside: aside)))
        }
    }
}
