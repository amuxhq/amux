import AmuxMacScreens
import AmuxMacStories
import AppKit

/// The window sizes a story is drawn at: the app's first size, its smallest
/// and a large one. A story of the Settings window has its one size.
enum StorySize: String, CaseIterable, Codable {
    case regular
    case smallest
    case large

    var points: CGSize {
        switch self {
        case .regular: CGSize(width: 900, height: 640)
        case .smallest: MainWindowSize.least(tools: true)
        case .large: CGSize(width: 1280, height: 860)
        }
    }
}

/// A story's window, with the style the app's own has, so its title bar,
/// toolbar and glass are the ones the app gets.
extension NSWindow {
    private static let settingsSize = CGSize(width: 540, height: 760)
    private static let sheetSize = CGSize(width: 540, height: 640)

    private static let mainStyle: NSWindow.StyleMask = [
        .titled, .closable, .miniaturizable, .resizable, .fullSizeContentView,
    ]

    /// Replaces what the window shows, its top-left corner staying put.
    func draw(_ story: Story, size: StorySize) {
        let top = frame.maxY
        let left = frame.minX
        styleMask =
            switch story.window {
            case .main, .setup: Self.mainStyle
            case .settings: [.titled, .closable, .fullSizeContentView]
            // A sheet has no title bar of its own; it hangs from its window's.
            case .sheet: [.borderless]
            }
        title = story.window == .settings ? "Settings" : "amux"
        let view = story.view()
        view.translatesAutoresizingMaskIntoConstraints = false
        let root = NSView()
        root.addSubview(view)
        if story.window == .sheet, story.size == nil {
            // A sheet is as big as what it holds, as the app sizes it; here
            // it stands in the middle of a window of the usual size.
            NSLayoutConstraint.activate([
                view.centerXAnchor.constraint(equalTo: root.centerXAnchor),
                view.centerYAnchor.constraint(equalTo: root.centerYAnchor),
                view.widthAnchor.constraint(lessThanOrEqualTo: root.widthAnchor),
                view.heightAnchor.constraint(lessThanOrEqualTo: root.heightAnchor),
            ])
        } else {
            NSLayoutConstraint.activate([
                view.topAnchor.constraint(equalTo: root.topAnchor),
                view.leadingAnchor.constraint(equalTo: root.leadingAnchor),
                view.trailingAnchor.constraint(equalTo: root.trailingAnchor),
                view.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            ])
        }
        contentViewController = nil
        contentView = root
        // The main window's least size is the app's, so the smallest story
        // is drawn at the size the app can really reach.
        contentMinSize = story.window == .main ? MainWindowSize.least(tools: true) : .zero
        root.layoutSubtreeIfNeeded()
        let content: CGSize =
            switch story.window {
            case .main: story.size ?? CGSize(width: size.points.width, height: story.height ?? size.points.height)
            case .settings: Self.settingsSize
            case .sheet: story.size ?? Self.sheetSize
            case .setup: SetupWindowSize.size
            }
        setContentSize(
            CGSize(width: max(content.width, contentMinSize.width), height: max(content.height, contentMinSize.height)))
        setFrameTopLeftPoint(NSPoint(x: left, y: top))
    }

    /// Presses at `point`, from the window's top left, by events handed to
    /// this window alone: the Mac's own pointer stays where it is.
    func press(_ point: CGPoint) async {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = NSEvent.mouseEvent(
                with: type, location: NSPoint(x: point.x, y: frame.height - point.y), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: windowNumber, context: nil,
                eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)
            if let event { sendEvent(event) }
            try? await Task.sleep(for: .milliseconds(50))
        }
    }
}
