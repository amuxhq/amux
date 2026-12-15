import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// A terminal of the agent's workspace, in its tab.
public struct TerminalTabPart: View {
    let view: UInt64
    let chat: ChatMirror

    public init(view: UInt64, chat: ChatMirror) {
        self.view = view
        self.chat = chat
    }

    public var body: some View {
        if let terminals = chat.parts.terminals {
            TerminalPane(chat: chat.id, view: view, terminals: terminals, lines: chat.terminal)
                .id(view)
                .background(Palette.content)
        } else {
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
