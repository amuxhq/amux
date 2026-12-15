import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The tool window beside the chat: the tab in front.
public struct ToolsPart: View {
    let tools: ToolsView
    let chat: ChatMirror
    let mirror: DeskMirror

    public init(tools: ToolsView, chat: ChatMirror, mirror: DeskMirror) {
        self.tools = tools
        self.chat = chat
        self.mirror = mirror
    }

    public var body: some View {
        Text("Tools").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
