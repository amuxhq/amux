import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// Setting up a profile, in the whole window, while a step is on show.
public final class SetupPartView: MacView {
    private var setup: SetupView
    private let pages: Parts<Pages>
    private let desk: DeskDoing
    private let openURL: @MainActor (URL) -> Void

    private var screenView: SetupScreenView?

    public init(
        setup: SetupView,
        pages: Parts<Pages>,
        desk: DeskDoing,
        openURL: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.open($0) }
    ) {
        self.setup = setup
        self.pages = pages
        self.desk = desk
        self.openURL = openURL
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        updateProperties()
    }

    public func update(setup: SetupView) {
        self.setup = setup
        setNeedsUpdateProperties()
    }

    public override func updateProperties() {
        let account = pages.account
        let currentSetup = pages.setup ?? setup
        guard let step = currentSetup.step else {
            screenView?.removeFromSuperview()
            screenView = nil
            return
        }
        if let screenView {
            screenView.update(step: step, profile: currentSetup.profile, account: account)
        } else {
            let screen = SetupScreenView(
                step: step,
                profile: currentSetup.profile,
                account: account,
                desk: desk,
                openURL: openURL
            )
            screenView = screen
            addPinnedSubview(screen)
        }
    }
}
