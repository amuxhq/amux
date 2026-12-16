import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import SwiftUI

/// The app's window: amux installing or being reached, then setting up while
/// that is under way, then the window the core draws.
struct DeskWindow: View {
    let app: MacApp

    var body: some View {
        switch app.phase {
        case .installing: launch(.installing)
        case .attaching: launch(.attaching)
        case .failed(let reason): launch(.failed(reason))
        case .running(let desk): MainWindow(mirror: desk.mirror, keys: app.keys).environment(\.feeds, app.feeds)
        }
    }

    private func launch(_ state: LaunchState) -> some View {
        LaunchScreen(
            state: state,
            updateReady: app.updateReady,
            retry: { Task { await app.start() } },
            restartToUpdate: { MacApp.restart(quietly: false) }
        )
    }
}

/// The window once amux is reached: setting up while that is under way,
/// else the rail, the list, the middle and the tools.
private struct MainWindow: View {
    let mirror: DeskMirror
    let keys: FocusFollower<KeysTarget>

    var body: some View {
        let pages = mirror.shared.pages
        Group {
            if let setup = pages.setup, setup.step != nil {
                SetupPart(setup: setup, pages: pages)
            } else {
                DeskScreen(mirror: mirror) {
                    SidebarSlot(mirror: mirror)
                } detail: {
                    DetailSlot(mirror: mirror)
                } inspector: {
                    ToolsSlot(mirror: mirror)
                }
            }
        }
        .environment(\.keys, keys)
        .environment(\.codeSize, Double(mirror.frame.codeSize))
        .onChange(of: pages.keys, initial: true) { _, wanted in
            if let wanted { keys.follow(wanted.target, request: wanted.asked) }
        }
        .modifier(OverEverything(pages: pages, frame: mirror.frame))
    }
}

/// The sidebar for whichever rail is in front.
private struct SidebarSlot: View {
    let mirror: DeskMirror

    var body: some View {
        switch mirror.frame.rail {
        case .agents: DeskSidebar(mirror: mirror)
        case .devices: DevicesSidebarPart(mirror: mirror)
        case .usage: UsageSidebarPart(mirror: mirror)
        }
    }
}

/// The middle pane: a chat, New Agent, Devices, or Usage.
private struct DetailSlot: View {
    let mirror: DeskMirror

    var body: some View {
        switch mirror.frame.rail {
        case .agents:
            if let chat = mirror.chat {
                ChatPart(chat: chat, mirror: mirror)
            } else {
                NewAgentPart(mirror: mirror)
            }
        case .devices: DevicesPart(mirror: mirror)
        case .usage: UsagePart(mirror: mirror)
        }
    }
}

private struct ToolsSlot: View {
    let mirror: DeskMirror

    var body: some View {
        if let tools = mirror.frame.tools, let chat = mirror.shared.chats[tools.chat] {
            ToolsPart(tools: tools, chat: chat, mirror: mirror)
        }
    }
}
