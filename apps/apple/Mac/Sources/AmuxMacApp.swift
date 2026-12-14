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
    @Environment(\.openWindow) private var openWindow

    init() {
        let notices = SystemNotices()
        let model = AppModel(openedForAsk: AppModel.takeOpenedForAsk(), notices: notices)
        notices.clicked = { [weak model] profile, host in
            model?.openAsk(profile: profile, host: host)
            AppDelegate.openWindow?()
            NSApplication.shared.activate()
        }
        _model = State(initialValue: model)
        AppDelegate.model = model
        // Started with the app, not with a window: a launch that restores no
        // window still attaches, and a window opened later shows it.
        Task { await model.start() }
    }

    var body: some Scene {
        let _ = AppDelegate.openWindow = { [openWindow] in openWindow(id: AppWindow.id) }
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
                // Paths, names, model ids and messages to agents are typed
                // in this window's fields: the Mac must not rewrite them.
                .autocorrectionDisabled()
                .onAppear { model.shown() }
                .modifier(CrashTools(model: model))
                .background(WindowReader { model.window = $0 })
        }
        .defaultLaunchBehavior(model.openedForAsk ? .suppressed : .automatic)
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
/// app quits, however it quits.
final class AppDelegate: NSObject, NSApplicationDelegate {
    @MainActor static var model: AppModel?
    @MainActor static var openWindow: (() -> Void)?

    func applicationWillFinishLaunching(_ notification: Notification) {
        // One window, so View › Show Tab Bar would only make a second one
        // showing the same place.
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    /// The Dock and a second launch bring the window back. After a launch
    /// that showed none, the system's own way of doing so opens nothing.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        // A window in the Dock comes back out of it the system's way.
        guard !hasVisibleWindows, !sender.windows.contains(where: \.isMiniaturized) else { return true }
        MainActor.assumeIsolated { Self.openWindow?() }
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated {
            Self.model?.cancelSignIn()
            return .terminateNow
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        MainActor.assumeIsolated {
            Self.model?.withdrawNotices()
            Self.model?.keepDraft()
            Self.model?.applyUpdate()
        }
    }
}

/// The menu bar's commands, each with the shortcut the tools beside this
/// app use for it.
private struct AppCommands: Commands {
    @Bindable var model: AppModel
    /// The window in front's open agent and sidebar.
    @FocusedValue(\.mainCommands) private var main
    /// The search of the tool showing, and the moves through its review.
    @FocusedValue(\.findInTool) private var findInTool
    @FocusedValue(\.reviewMoves) private var moves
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
        // Find searches the review or the files showing; with neither, it
        // reaches the agents' search from anywhere, bringing the sidebar
        // back to show it.
        CommandGroup(after: .pasteboard) {
            Divider()
            Button("Find…") {
                if let findInTool { return findInTool() }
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
                if model.place.showsTerminal { model.place.toolsOpen = false } else { model.showTerminal() }
            }
            .keyboardShortcut("`", modifiers: .control)
            .disabled(!ready || !model.offersTerminals)
            Divider()
            Button("Larger Text") { model.resizeText(.larger) }.keyboardShortcut("+")
            Button("Smaller Text") { model.resizeText(.smaller) }.keyboardShortcut("-")
            Button("Actual Size") { model.resizeText(.reset) }.keyboardShortcut("0")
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
            Button("Go to File…") { model.place.findingFile = true }
                .keyboardShortcut("p")
                .disabled(!ready || model.place.surface != .agents || model.chat == nil)
            Divider()
            // The keys for these, ⌥ with the arrows and ⇧ for files, are the
            // review's own: in a message they move through its words.
            Button("Next Change") { moves?.change(true) }
                .disabled(moves == nil)
            Button("Previous Change") { moves?.change(false) }
                .disabled(moves == nil)
            Button("Next File") { moves?.file(true) }
                .disabled(moves == nil)
            Button("Previous File") { moves?.file(false) }
                .disabled(moves == nil)
            Divider()
            // Down and up the sidebar's list from wherever the keys are,
            // the composer included, whether or not the sidebar shows.
            Button("Next Agent") { step(1) }
                .keyboardShortcut(.downArrow, modifiers: [.option, .command])
                .disabled(!ready)
            Button("Previous Agent") { step(-1) }
                .keyboardShortcut(.upArrow, modifiers: [.option, .command])
                .disabled(!ready)
            Divider()
            // Up and down the person's own messages in the open chat.
            Button("Previous Message") { model.feed?.step(-1) }
                .keyboardShortcut(.upArrow, modifiers: [.control, .command])
                .disabled(!hasMessages)
            Button("Next Message") { model.feed?.step(1) }
                .keyboardShortcut(.downArrow, modifiers: [.control, .command])
                .disabled(!hasMessages)
        }
        CommandMenu("Agent") {
            AgentCommandItems(commands: ready ? main : nil)
        }
    }

    private var ready: Bool { model.stores != nil && model.setup?.content == nil }

    private var hasMessages: Bool {
        ready && model.place.surface == .agents && model.chat?.marks.isEmpty == false
    }

    private func exists(_ agent: AgentKey) -> Bool { model.row(agent) != nil }

    /// Opens what is `by` rows on from the row lit in the sidebar, in its
    /// order: the New Agent page, then the agents it lists, the search's or
    /// the settled ones included.
    private func step(_ by: Int) {
        guard let fleet = model.stores?.fleet else { return }
        let selected = model.place.agent.flatMap { fleet.row($0) != nil ? $0 : model.head(of: $0) }
        let order = SidebarOrder(
            fleet: FleetContent(sections: fleet.sections), place: model.place,
            searching: !fleet.filter.words.isEmpty, offered: model.offer != nil, selected: selected)
        guard let next = order.step(by) else { return }
        model.place.surface = .agents
        model.place.agent = next.agent
    }
}
