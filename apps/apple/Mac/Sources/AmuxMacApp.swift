import AmuxCore
import AmuxMacScreens
import AmuxValues
import AmuxWords
import SwiftUI

/// The Mac app: a client of the amux daemon on this Mac and nothing more.
///
/// Its window sets a profile up the first time (the daemon's steps, drawn
/// natively), then lists the profile's agents; Settings changes this Mac's
/// everyday settings through the daemon.
@main
struct AmuxMacApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var model: AppModel

    init() {
        let model = AppModel()
        _model = State(initialValue: model)
        AppDelegate.model = model
        // Started with the app, not with a window: a launch that restores no
        // window still attaches, and a window opened later shows it.
        Task { await model.start() }
    }

    var body: some Scene {
        // One window holds the whole app: a second would show the same
        // place, so there is no New Window and no tabs, and ⌘N reopens
        // this one when it was closed.
        Window("amux", id: AppWindow.id) {
            let least = MainWindowSize.least(tools: model.place.showsTools)
            AppWindow(model: model)
                .frame(minWidth: least.width, minHeight: least.height)
                // Not drawn, the title bar being the app's own, but the
                // Window menu and Mission Control name the window by it.
                .windowTitle(model.place.agent.flatMap { model.row($0)?.name } ?? "amux")
                .environment(\.codeHighlighting, .bridge)
                // Paths, names, model ids and messages to agents are typed
                // in this window's fields: the Mac must not rewrite them.
                .autocorrectionDisabled()
        }
        // The app draws its own title row: the system's title and its band
        // must never come back over it.
        .windowStyle(.hiddenTitleBar)
        .defaultSize(MainWindowSize.first)
        .windowResizability(.contentMinSize)
        .commands { AppCommands(model: model) }
        Settings {
            SettingsWindow(model: model)
                .autocorrectionDisabled()
        }
    }
}

/// Keeps what is written to a new agent and applies a staged update as the
/// app quits, however it quits, and closes a pairing window setting up holds
/// open first.
final class AppDelegate: NSObject, NSApplicationDelegate {
    @MainActor static var model: AppModel?

    func applicationWillFinishLaunching(_ notification: Notification) {
        // One window, so View › Show Tab Bar would only make a second one
        // showing the same place.
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated {
            Self.model?.cancelSignIn()
            guard let setup = Self.model?.setup else { return .terminateNow }
            // Whichever comes first, the window closed or two seconds, lets
            // the app go: a daemon that does not answer does not hold it
            // open. Closing ignores cancellation, so nothing waits for it
            // to end once the time is up.
            let reply = QuitReply(sender)
            Task { @MainActor in
                await setup.closeForQuit()
                reply.send()
            }
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(2))
                reply.send()
            }
            return .terminateLater
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        MainActor.assumeIsolated {
            Self.model?.keepDraft()
            Self.model?.applyUpdate()
        }
    }
}

/// Answers a deferred quit once, whichever of its answers comes first.
@MainActor
private final class QuitReply {
    private var sender: NSApplication?

    init(_ sender: NSApplication) { self.sender = sender }

    func send() {
        sender?.reply(toApplicationShouldTerminate: true)
        sender = nil
    }
}

/// The menu bar's commands, each with the shortcut the tools beside this
/// app use for it.
private struct AppCommands: Commands {
    @Bindable var model: AppModel
    /// The window in front's open agent and sidebar.
    @FocusedValue(\.mainCommands) private var main
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        // One window holds the whole app, so ⌘N starts an agent.
        CommandGroup(replacing: .newItem) {
            Button("New Agent") {
                model.newAgent()
                // With the window closed, ⌘N brings it back on the page.
                openWindow(id: AppWindow.id)
            }
            .keyboardShortcut("n")
            .disabled(!ready)
        }
        // Find reaches the agents' search from anywhere, bringing the
        // sidebar back to show it.
        CommandGroup(after: .pasteboard) {
            Divider()
            Button("Find…") {
                // A sidebar the window's width set aside for the tools
                // comes back in their place, as its toggle brings it.
                if let main, !main.sidebarShown, model.place.sidebar { main.toggleSidebar() }
                model.place.find()
            }
                .keyboardShortcut("f")
                .disabled(!ready)
        }
        CommandGroup(before: .toolbar) {
            // As the window shows it: its width can have set the sidebar
            // aside for the tools while it is on.
            Button((main?.sidebarShown ?? model.place.sidebar) ? "Hide Sidebar" : "Show Sidebar") {
                if let main { main.toggleSidebar() } else { model.place.sidebar.toggle() }
            }
            .keyboardShortcut("s", modifiers: [.control, .command])
            Button(model.place.showsTools ? "Hide Tools" : "Show Tools") { model.place.toolsOpen.toggle() }
                .keyboardShortcut("i", modifiers: [.option, .command])
                .disabled(!ready || !model.offersTools)
            Button(model.place.showsToolsWide ? "Show Chat" : "Expand Tools") { model.place.toolsWide.toggle() }
                .keyboardShortcut("i", modifiers: [.shift, .option, .command])
                .disabled(!ready || !model.place.showsTools)
            Button(model.place.showsTerminal ? "Hide Terminal" : "Terminal") {
                if model.place.showsTerminal { model.place.toolsOpen = false } else { model.place.show(.terminal) }
            }
            .keyboardShortcut("`", modifiers: .control)
            .disabled(!ready || !model.offersTerminals)
            Divider()
            Button("Agents") { model.place.surface = .agents }
                .keyboardShortcut("1")
            Button("Devices") { model.place.surface = .hosts }
                .keyboardShortcut("2")
            Button("Usage") { model.place.surface = .usage }
                .keyboardShortcut("3")
            Divider()
        }
        // The stock item says help isn't available; the guide is online.
        CommandGroup(replacing: .help) {
            Link("amux Help", destination: URL(string: "https://amux.sh/docs")!)
        }
        CommandMenu("Go") {
            Button("Back") { model.place.goBack(where: exists) }
                .keyboardShortcut("[")
                .disabled(!model.place.canGoBack(where: exists))
            Button("Forward") { model.place.goForward(where: exists) }
                .keyboardShortcut("]")
                .disabled(!model.place.canGoForward(where: exists))
            Divider()
            // Down and up the sidebar's list from wherever the keys are,
            // the composer included, whether or not the sidebar shows.
            Button("Next Agent") { step(1) }
                .keyboardShortcut(.downArrow, modifiers: [.option, .command])
                .disabled(!ready)
            Button("Previous Agent") { step(-1) }
                .keyboardShortcut(.upArrow, modifiers: [.option, .command])
                .disabled(!ready)
        }
        CommandMenu("Agent") {
            AgentCommandItems(commands: ready ? main : nil)
        }
    }

    private var ready: Bool { model.stores != nil && model.setup?.content == nil }

    private func exists(_ agent: AgentKey) -> Bool { model.row(agent) != nil }

    /// Opens what is `by` rows on from the row lit in the sidebar, in its
    /// order: the New Agent page, then the agents it lists, the search's or
    /// the settled ones included.
    private func step(_ by: Int) {
        guard let fleet = model.stores?.fleet else { return }
        let selected = model.place.agent.flatMap { fleet.row($0) != nil ? $0 : model.head(of: $0) }
        let order = SidebarOrder(
            fleet: FleetContent(sections: fleet.sections), place: model.place,
            searching: !fleet.filter.words.isEmpty, selected: selected)
        guard let next = order.step(by) else { return }
        model.place.surface = .agents
        model.place.agent = next.agent
    }
}
