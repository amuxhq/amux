import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// A search field whose words the core keeps, drawn as the lists' searches
/// are: each edit goes to the core with the number of the words it was made
/// to, and it takes the keys when the core asks for them there. The arrow
/// keys, Return and Escape are the list's under it.
struct CoreFindField: View {
    let field: FieldId
    let given: Given
    let prompt: String
    var hint = ""
    var move: @MainActor (Int) -> Void = { _ in }
    /// Return, with ⌘ held or not.
    var enter: @MainActor (_ aside: Bool) -> Void = { _ in }
    var escape: @MainActor () -> Void = {}
    @Environment(\.desk) private var desk
    @FocusState private var focused: Bool
    @State private var text = ""
    @State private var rev: UInt64?

    var body: some View {
        HStack(spacing: 8) {
            Icon(.search, size: 14).foregroundStyle(Palette.textTertiary)
            TextField(prompt, text: $text)
                .textFieldStyle(.plain)
                .focused($focused)
                .keysTarget(.field(field), focused: $focused)
                .onKeyPress(.downArrow) { move(1); return .handled }
                .onKeyPress(.upArrow) { move(-1); return .handled }
                .onKeyPress(keys: [.return], phases: .down) { press in
                    enter(press.modifiers.contains(.command))
                    return .handled
                }
                .onKeyPress(.escape) { escape(); return .handled }
            if !text.isEmpty {
                Button { text = "" } label: {
                    Icon(.x, size: 12, optical: false).foregroundStyle(Palette.textSecondary).frame(width: 18, height: 18)
                }
                .buttonStyle(HoverButtonStyle(radius: Radius.tag))
                .help("Clear")
                .accessibilityLabel("Clear")
            } else if !hint.isEmpty {
                Text(hint).font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
            }
        }
        .font(.ui(.body))
        .padding(.horizontal, 10)
        .frame(height: 30)
        .background(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).fill(Palette.hover))
        .onChange(of: given.rev, initial: true) { _, now in
            guard now != rev else { return }
            rev = now
            text = given.words.text
        }
        .onChange(of: text) { _, now in
            guard let rev, now != given.words.text else { return }
            desk.act(fieldTyped(field: field, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
        }
    }
}
