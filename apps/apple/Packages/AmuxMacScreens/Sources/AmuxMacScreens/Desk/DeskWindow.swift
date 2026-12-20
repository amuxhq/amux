import AmuxAppCore
import AmuxMirror
import AmuxValues
import AppKit

/// The main window once amux is reached: setting up while that is under
/// way, else the rail, the list, the middle and the tools; and over either,
/// what stands over everything.
public final class DeskWindowView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let feeds: Feeds
    private let keys: FocusFollower<KeysTarget>?
    private let over: OverEverythingView

    private var setup: SetupPartView?
    private var screen: DeskScreenView?
    private var followed: KeysWanted?

    public init(
        mirror: DeskMirror, desk: DeskDoing, feeds: Feeds = Feeds(), keys: FocusFollower<KeysTarget>? = nil
    ) {
        self.mirror = mirror
        self.desk = desk
        self.feeds = feeds
        self.keys = keys
        self.over = OverEverythingView(mirror: mirror, desk: desk)
        super.init(frame: .zero)
        addPinnedSubview(over)
        MacEnvironment.current.keys = keys
    }

    public override func updateProperties() {
        super.updateProperties()
        let pages = mirror.shared.pages
        let codeSize = Double(mirror.frame.codeSize)
        if MacEnvironment.current.codeSize != codeSize { MacEnvironment.current.codeSize = codeSize }
        if let wanted = pages.keys, wanted != followed {
            followed = wanted
            keys?.follow(wanted.target, request: wanted.asked)
        }

        if let step = pages.setup, step.step != nil {
            screen?.removeFromSuperview()
            screen = nil
            if let setup {
                setup.update(setup: step)
            } else {
                let made = SetupPartView(setup: step, pages: pages, desk: desk)
                addSubview(made, positioned: .below, relativeTo: over)
                made.pin(to: self)
                setup = made
            }
        } else {
            setup?.removeFromSuperview()
            setup = nil
            if screen == nil {
                let made = DeskScreenView(mirror: mirror, desk: desk, feeds: feeds)
                made.translatesAutoresizingMaskIntoConstraints = false
                addSubview(made, positioned: .below, relativeTo: over)
                made.pin(to: self)
                screen = made
            }
        }
    }
}
