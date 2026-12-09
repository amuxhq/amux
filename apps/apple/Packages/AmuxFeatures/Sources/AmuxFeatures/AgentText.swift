import AmuxCore
import AmuxValues
import AmuxDesign
import AmuxWords
import SwiftUI

extension Design {
    /// Words an agent wrote, as the inline runs the shared view layer read
    /// them into, with their links underlined and their code in the mono face
    /// a step under the size of `role`, the way the chat draws an agent's prose: muted,
    /// or in the reading ink where the words around it are `muted`. A
    /// question and its options come read this way too: a file name between
    /// backticks is drawn as code and the backticks are not shown.
    func inline(_ runs: [InlineRun], _ role: Role, muted: Bool = false) -> AttributedString {
        var text = ProseText.attributed(runs)
        let code = code(beside: role)
        for run in text.runs {
            if run.inlinePresentationIntent == .code {
                text[run.range].font = code
                text[run.range].foregroundColor = (muted ? ink : inkMuted).color
            }
            if run.link != nil {
                text[run.range].foregroundColor = accent.color
                text[run.range].underlineStyle = .single
            }
        }
        return text
    }
}
