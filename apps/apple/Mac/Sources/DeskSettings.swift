import AmuxDesk
import AmuxMacScreens
import AmuxMirror
import AppKit

/// The Settings window, once amux is reached; empty before.
@MainActor
final class SettingsWindowController: NSWindowController {
    private let app: MacApp
    private weak var shownDesk: Desk?
    private var following: ObservationCycle?

    init(app: MacApp) {
        self.app = app
        let window = PlainTextWindow(
            contentRect: NSRect(x: 0, y: 0, width: 480, height: 240),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false)
        window.identifier = NSUserInterfaceItemIdentifier(MacApp.settingsWindow)
        window.title = "Settings"
        window.isReleasedWhenClosed = false
        window.tabbingMode = .disallowed
        window.contentView = NSView(frame: NSRect(x: 0, y: 0, width: 480, height: 240))
        window.center()
        window.setFrameAutosaveName("settings")
        super.init(window: window)
        following = ObservationCycle { [weak self] in self?.follow() }
        following?.mount()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("built in code") }

    private func follow() {
        guard let window, let desk = app.desk, desk !== shownDesk, let mirror = app.mirror else { return }
        shownDesk = desk
        let part = SettingsPartView(mirror: mirror, desk: app.doing)
        part.translatesAutoresizingMaskIntoConstraints = false
        let root = NSView()
        root.addPinnedSubview(part)
        window.contentView = root
        root.layoutSubtreeIfNeeded()
        window.setContentSize(root.fittingSize)
    }
}
