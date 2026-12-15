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
        Text("Terminal").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
