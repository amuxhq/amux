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
        switch tools.tabs.first(where: \.front)?.shows {
        case .terminal(let view)?: TerminalTabPart(view: view, chat: chat)
        case .page(let page)?: PageTabPart(page: page, chat: chat)
        case .review?, .files?, .file?, .choosing?, nil:
            Text("Tools").frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// A device's own files, looked through over the Devices part.
public struct DeviceFilesPart: View {
    let device: DeviceFilesView
    let mirror: DeskMirror

    public init(device: DeviceFilesView, mirror: DeskMirror) {
        self.device = device
        self.mirror = mirror
    }

    public var body: some View {
        Text("Files").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Finding one of the open agent's files, over everything, while the core
/// has a search for one open.
public struct GoToFileOverlay: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        EmptyView()
    }
}
