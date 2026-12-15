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
        case .review?:
            ReviewPagePane(chat: chat, wide: tools.wide, menu: mirror.frame.menu, keysWanted: mirror.shared.pages.keys)
                .id(chat.id)
        case .files?: files(alone: nil)
        case .file(let id)?: files(alone: id)
        case .choosing?, nil:
            ToolsPage(tools: tools, terminals: chat.parts.terminals)
        }
    }

    @ViewBuilder private func files(alone: UInt64?) -> some View {
        let of = FilesOf.agent(chat.id)
        if let files = mirror.shared.files[of] {
            FilesPane(
                of: of, files: files, alone: alone, device: tools.device, find: mirror.frame.menu.find,
                keysWanted: mirror.shared.pages.keys)
        } else {
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// A device's own files, looked through over the Devices part, until they
/// are closed.
public struct DeviceFilesPart: View {
    let device: DeviceFilesView
    let mirror: DeskMirror

    public init(device: DeviceFilesView, mirror: DeskMirror) {
        self.device = device
        self.mirror = mirror
    }

    public var body: some View {
        if let files = mirror.shared.files[device.of] {
            FilesPane(
                of: device.of, files: files, device: device.device, back: device.close, find: device.find,
                keysWanted: mirror.shared.pages.keys)
        } else {
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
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
        if let chat = mirror.chat {
            let of = FilesOf.agent(chat.id)
            if let find = mirror.shared.files[of]?.parts.finds.first(where: { $0.at == .over }) {
                FilesSearch(of: of, find: find, device: mirror.frame.tools?.device ?? "")
            }
        }
    }
}
