import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The New Agent page in the middle of the window.
public final class NewAgentPartView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private var pageView: NewAgentPageView?

    public init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        updateProperties()
    }

    public override func updateProperties() {
        let pages = mirror.shared.pages
        guard let page = pages.newAgent else {
            pageView?.removeFromSuperview()
            pageView = nil
            return
        }
        if let pageView {
            pageView.update(page: page)
        } else {
            let view = NewAgentPageView(page: page, pages: pages, desk: desk)
            pageView = view
            addPinnedSubview(view)
        }
    }
}
