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
            let least = MainWindowSize.least(tools: model.changesShown)
            AppWindow(model: model)
                .frame(minWidth: least.width, minHeight: least.height)
                // Not drawn, the title bar being the app's own, but the
                // Window menu and Mission Control name the window by it.
                .navigationTitle(model.place.agent.flatMap { model.row($0)?.name } ?? "amux")
                .environment(\.codeHighlighting, .bridge)
        }
        .defaultSize(MainWindowSize.first)
        .windowResizability(.contentMinSize)
        .commands { AppCommands(model: model) }
        Settings {
            SettingsWindow(model: model)
        }
    }
}

/// Applies a staged update as the app quits, however it quits, and closes
/// a pairing window setting up holds open first.
final class AppDelegate: NSObject, NSApplicationDelegate {
    @MainActor static var model: AppModel?

    func applicationWillFinishLaunching(_ notification: Notification) {
        // One window, so View › Show Tab Bar would only make a second one
        // showing the same place.
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated {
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
        MainActor.assumeIsolated { Self.model?.applyUpdate() }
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
            .disabled(!ready || (main != nil && model.place.surface == .agents && model.place.agent == nil))
        }
        CommandGroup(before: .toolbar) {
            // As the window shows it: its width can have set the sidebar
            // aside for the tools while it is on.
            Button((main?.sidebarShown ?? model.place.sidebar) ? "Hide Sidebar" : "Show Sidebar") {
                if let main { main.toggleSidebar() } else { model.place.sidebar.toggle() }
            }
            .keyboardShortcut("s", modifiers: [.control, .command])
            Button(model.changesShown ? "Hide Tools" : "Show Tools") { model.place.changes.toggle() }
                .keyboardShortcut("i", modifiers: [.option, .command])
                .disabled(!ready || model.place.agent.flatMap { model.row($0) }.map { $0.native } ?? true)
            Divider()
            Button("Agents") { model.place.surface = .agents }
                .keyboardShortcut("1")
            Button("Devices") { model.place.surface = .hosts }
                .keyboardShortcut("2")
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
        }
        CommandMenu("Agent") {
            AgentCommandItems(commands: ready ? main : nil)
        }
    }

    private var ready: Bool { model.stores != nil && model.setup?.content == nil }

    private func exists(_ agent: AgentKey) -> Bool { model.row(agent) != nil }
}
