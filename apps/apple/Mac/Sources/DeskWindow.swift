import AmuxAppCore
import AmuxDesk
import AmuxMacScreens
import AmuxMirror
import AppKit

/// What the app's window holds: amux installing or being reached, then
/// setting up while that is under way, then the window the core draws.
final class AppRootView: MacView {
    private let app: MacApp
    private var launch: LaunchScreenView?
    private var window_: DeskWindowView?
    private weak var shownDesk: Desk?

    init(app: MacApp) {
        self.app = app
        super.init(frame: .zero)
    }

    override func updateProperties() {
        super.updateProperties()
        let state: LaunchState
        switch app.phase {
        case .installing: state = .installing
        case .attaching: state = .attaching
        case .failed(let reason): state = .failed(reason)
        case .running(let desk):
            launch?.removeFromSuperview()
            launch = nil
            guard shownDesk !== desk || window_ == nil else { return }
            window_?.removeFromSuperview()
            let made = DeskWindowView(mirror: desk.mirror, desk: app.doing, feeds: app.feeds, keys: app.keys)
            made.translatesAutoresizingMaskIntoConstraints = false
            addPinnedSubview(made)
            window_ = made
            shownDesk = desk
            return
        }
        window_?.removeFromSuperview()
        window_ = nil
        shownDesk = nil
        let updateReady = app.updateReady
        if let launch {
            launch.update(state: state, updateReady: updateReady)
        } else {
            let app = app
            let made = LaunchScreenView(
                state: state, updateReady: updateReady,
                retry: { Task { await app.start() } },
                restartToUpdate: { MacApp.restart(quietly: false) })
            made.translatesAutoresizingMaskIntoConstraints = false
            addPinnedSubview(made)
            launch = made
        }
    }
}

/// The one window that holds the whole app. The app draws its own title
/// row: the system's title and its band never come over it. A second
/// window would show the same place, so there is no New Window and no tabs.
@MainActor
final class MainWindowController: NSWindowController, NSWindowDelegate {
    private let app: MacApp
    private var sizing: ObservationCycle?

    init(app: MacApp) {
        self.app = app
        let window = PlainTextWindow(
            contentRect: NSRect(origin: .zero, size: MainWindowSize.first),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false)
        window.identifier = NSUserInterfaceItemIdentifier(MacApp.mainWindow)
        window.title = "amux"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isReleasedWhenClosed = false
        window.tabbingMode = .disallowed
        window.collectionBehavior.insert(.fullScreenPrimary)
        window.contentView = AppRootView(app: app)
        window.contentMinSize = MainWindowSize.least(tools: false)
        window.center()
        // Where the person last left it, as the system keeps it.
        window.setFrameAutosaveName("main")
        super.init(window: window)
        window.delegate = self
        sizing = ObservationCycle { [weak self] in self?.followLeast() }
        sizing?.mount()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("built in code") }

    /// The window goes no smaller than the rail, a readable chat, and the
    /// narrowest tool window while it is open.
    private func followLeast() {
        let least = MainWindowSize.least(tools: app.mirror?.frame.tools?.open == true)
        guard let window, window.contentMinSize != least else { return }
        window.contentMinSize = least
        var frame = window.frame
        let content = window.contentRect(forFrameRect: frame)
        if content.width < least.width || content.height < least.height {
            let grown = NSRect(
                origin: content.origin,
                size: CGSize(width: max(content.width, least.width), height: max(content.height, least.height)))
            frame = window.frameRect(forContentRect: grown)
            window.setFrame(frame, display: true, animate: false)
        }
    }
}
