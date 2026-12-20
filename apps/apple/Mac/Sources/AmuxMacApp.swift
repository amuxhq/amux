import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import AppKit

/// The Mac app: a client of the amux daemon on this Mac and nothing more.
///
/// One window holds the whole app, drawn from the desk core's screen, and
/// Settings has a window of its own. Which is open, and everything in them,
/// is the core's to say.
@main
enum AmuxMacMain {
    static func main() {
        MainActor.assumeIsolated {
            // Only the app itself opens pages and files outside; the screens
            // open nothing when a test or the storybook draws them.
            Outside.current = .system
            let application = NSApplication.shared
            let delegate = AppDelegate()
            application.delegate = delegate
            withExtendedLifetime(delegate) { application.run() }
        }
    }
}

/// Opens the windows, brings the window back from the Dock, and puts a
/// newer app in place as the app quits.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let app = MacApp()
    private lazy var main = MainWindowController(app: app)
    private lazy var settings = SettingsWindowController(app: app)
    private lazy var menuBar = MenuBar(app: app)

    func applicationWillFinishLaunching(_ notification: Notification) {
        // One window, so View › Show Tab Bar would only make a second one
        // showing the same place.
        NSWindow.allowsAutomaticWindowTabbing = false
        menuBar.install()
        app.open = Opening(
            main: { [weak self] in self?.showMain() },
            settings: { [weak self] in self?.showSettings() })
        // Started with the app, not with a window: a launch that restores no
        // window still reaches amux, and a window opened later shows it.
        Task { await app.start() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Opened only to tell of an ask, the app starts with no window; the
        // core opens it when the person answers.
        if !MacApp.openedForAsk { showMain() }
    }

    private func showMain() {
        main.showWindow(nil)
        NSApplication.shared.activate()
    }

    private func showSettings() {
        settings.showWindow(nil)
        NSApplication.shared.activate()
    }

    /// The Dock and a second launch bring the window back.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        // A window in the Dock comes back out of it the system's way.
        guard !hasVisibleWindows, !sender.windows.contains(where: \.isMiniaturized) else { return true }
        if let desk = app.desk {
            desk.send(.window(.show))
        } else {
            showMain()
        }
        return false
    }

    func applicationWillTerminate(_ notification: Notification) {
        app.desk?.send(.window(.quitting))
        app.desk?.stop()
        MacApp.applyUpdate()
    }
}
