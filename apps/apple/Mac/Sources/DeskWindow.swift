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
        LaunchScreen(state: state, updateReady: false, retry: { Task { await app.start() } }, restartToUpdate: {})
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

/// The sidebar for whichever rail is in front. Each rail visited stays mounted
/// behind an opaque ground so switching back reuses its laid-out views and
/// Core Animation backing stores without re-rasterising text.
private struct SidebarSlot: View {
    let mirror: DeskMirror
    @State private var visited: Set<Rail> = []

    var body: some View {
        let rail = mirror.frame.rail
        ZStack {
            if rail == .agents || visited.contains(.agents) {
                DeskSidebar(mirror: mirror, active: rail == .agents)
                    .keptSurface(active: rail == .agents, sidebar: true)
            }
            if rail == .devices || visited.contains(.devices) {
                DevicesSidebarPart(mirror: mirror, active: rail == .devices)
                    .keptSurface(active: rail == .devices, sidebar: true)
            }
            if rail == .usage || visited.contains(.usage) {
                UsageSidebarPart(mirror: mirror, active: rail == .usage)
                    .keptSurface(active: rail == .usage, sidebar: true)
            }
        }
        .onChange(of: rail, initial: true) { _, now in
            visited.insert(now)
        }
    }
}

/// The middle pane: a chat, New Agent, Devices, or Usage. Each surface visited
/// stays mounted so its views, text fields and staged `ChatFeedView`s keep
/// their layer backing stores across rail and page switches.
private struct DetailSlot: View {
    let mirror: DeskMirror
    @State private var visited: Set<DetailKind> = []
    @State private var lastChat: ChatMirror?

    private enum DetailKind: Hashable {
        case chat
        case newAgent
        case devices
        case usage
    }

    var body: some View {
        let rail = mirror.frame.rail
        let currentChat = rail == .agents ? mirror.chat : nil
        let active: DetailKind =
            switch rail {
            case .agents: currentChat != nil ? .chat : .newAgent
            case .devices: .devices
            case .usage: .usage
            }
        let chat = currentChat ?? lastChat
        ZStack {
            if let chat, active == .chat || visited.contains(.chat) {
                ChatPart(chat: chat, mirror: mirror, active: active == .chat)
                    .keptSurface(active: active == .chat, sidebar: false)
            }
            if active == .newAgent || visited.contains(.newAgent) {
                NewAgentPart(mirror: mirror, active: active == .newAgent)
                    .keptSurface(active: active == .newAgent, sidebar: false)
            }
            if active == .devices || visited.contains(.devices) {
                DevicesPart(mirror: mirror, active: active == .devices)
                    .keptSurface(active: active == .devices, sidebar: false)
            }
            if active == .usage || visited.contains(.usage) {
                UsagePart(mirror: mirror, active: active == .usage)
                    .keptSurface(active: active == .usage, sidebar: false)
            }
        }
        .onChange(of: active, initial: true) { _, now in
            visited.insert(now)
        }
        .onChange(of: currentChat.map(ObjectIdentifier.init), initial: true) { _, _ in
            if let currentChat { lastChat = currentChat }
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

extension View {
    /// Keeps an inactive surface mounted in a `ZStack` with its layer backing
    /// stores warm, occluded behind the active surface's opaque ground.
    fileprivate func keptSurface(active: Bool, sidebar: Bool) -> some View {
        self
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(sidebar ? SurfaceGround.sidebar : SurfaceGround.content)
            .zIndex(active ? 1 : 0)
            .allowsHitTesting(active)
            .accessibilityHidden(!active)
    }
}

private enum SurfaceGround {
    static let content = Color(nsColor: NSColor(name: nil) { appearance in
        appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            ? NSColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
            : NSColor(srgbRed: 0xFC / 255.0, green: 0xFC / 255.0, blue: 0xFC / 255.0, alpha: 1)
    })
    static let sidebar = Color(nsColor: NSColor(name: nil) { appearance in
        appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            ? NSColor(srgbRed: 0x06 / 255.0, green: 0x06 / 255.0, blue: 0x06 / 255.0, alpha: 1)
            : NSColor(srgbRed: 0xF8 / 255.0, green: 0xF8 / 255.0, blue: 0xF9 / 255.0, alpha: 1)
    })
}
