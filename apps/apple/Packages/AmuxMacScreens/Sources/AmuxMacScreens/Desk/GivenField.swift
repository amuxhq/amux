import AmuxAppCore
import AmuxValues
import SwiftUI

/// A one-line field whose words the core keeps: each edit goes to it with
/// the number of the words it was made to, and words the core changes come
/// back in.
public struct GivenField: View {
    let field: FieldId
    let given: Given
    let prompt: String
    @Environment(\.desk) private var desk
    @State private var text = ""
    @State private var rev: UInt64?

    public init(_ field: FieldId, given: Given, prompt: String) {
        self.field = field
        self.given = given
        self.prompt = prompt
    }

    public var body: some View {
        TextField(prompt, text: $text)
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
