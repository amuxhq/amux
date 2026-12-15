import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import SwiftUI

/// The Mac app: a client of the amux daemon on this Mac and nothing more.
///
/// One window holds the whole app, drawn from the desk core's screen, and
/// Settings has a window of its own. Which is open, and everything in them,
/// is the core's to say.
@main
struct AmuxMacApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var app: MacApp
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings

    init() {
        let app = MacApp()
        _app = State(initialValue: app)
        AppDelegate.app = app
        // Started with the app, not with a window: a launch that restores no
        // window still reaches amux, and a window opened later shows it.
        Task { await app.start() }
    }

    var body: some Scene {
        let _ = app.open = Opening(main: { [openWindow] in openWindow(id: MacApp.mainWindow) }, settings: openSettings)
        // One window holds the whole app: a second would show the same
        // place, so there is no New Window and no tabs.
        Window("amux", id: MacApp.mainWindow) {
            DeskWindow(app: app)
                .frame(minWidth: least.width, minHeight: least.height)
                // Paths, names, model ids and messages to agents are typed
                // in this window's fields: the Mac must not rewrite them.
                .autocorrectionDisabled()
                .environment(\.desk, app.doing)
        }
        // The app draws its own title row: the system's title and its band
        // must never come back over it.
        .windowStyle(.hiddenTitleBar)
        .defaultSize(MainWindowSize.first)
        .windowResizability(.contentMinSize)
        // Opened only to tell of an ask, the app starts with no window; the
        // core opens it when the person answers.
        .defaultLaunchBehavior(MacApp.openedForAsk ? .suppressed : .automatic)
        .commands { DeskCommands(app: app) }
        Settings {
            DeskSettings(app: app)
                .autocorrectionDisabled()
                .environment(\.desk, app.doing)
        }
    }

    private var least: CGSize {
        MainWindowSize.least(tools: app.mirror?.frame.tools?.open == true)
    }
}

/// Brings the window back from the Dock, and puts a newer app in place as
/// the app quits.
final class AppDelegate: NSObject, NSApplicationDelegate {
    @MainActor static var app: MacApp?

    func applicationWillFinishLaunching(_ notification: Notification) {
        // One window, so View › Show Tab Bar would only make a second one
        // showing the same place.
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    /// The Dock and a second launch bring the window back.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        // A window in the Dock comes back out of it the system's way.
        guard !hasVisibleWindows, !sender.windows.contains(where: \.isMiniaturized) else { return true }
        MainActor.assumeIsolated { Self.app?.desk?.send(.window(.show)) }
        return false
    }

    func applicationWillTerminate(_ notification: Notification) {
        MainActor.assumeIsolated {
            Self.app?.desk?.send(.window(.quitting))
            Self.app?.desk?.stop()
            MacApp.applyUpdate()
        }
    }
}
