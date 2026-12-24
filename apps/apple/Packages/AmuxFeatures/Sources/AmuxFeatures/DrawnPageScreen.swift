import AmuxAppCore
import AmuxDesign
import UIKit

/// The screen of a page the core's toolkit draws, where this package has one
/// of its own for it. That one stays behind it unseen, for the bar it fills
/// and what it presents.
public final class DrawnPageScreen: AmuxViewController, DrawnPageHost {
    private let own: UIViewController
    private var drawn: DrawnPage!
    private let fields: PageFields

    private init(over own: UIViewController, phone: PhoneDoing, design: Design) {
        self.own = own
        fields = PageFields { PlainPageField($0, phone: phone, design: design) }
        super.init(design: design)
    }

    /// The page drawn, or this package's own where it is not.
    public static func over(
        _ own: UIViewController, page: PhonePage, phone: PhoneDoing, design: Design = .app
    ) -> UIViewController {
        let screen = DrawnPageScreen(over: own, phone: phone, design: design)
        guard let drawn = phone.drawnPage(page, screen) else { return own }
        screen.drawn = drawn
        screen.fields.page = drawn
        return screen
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        addChild(own)
        own.view.isHidden = true
        view.addPinnedSubview(own.view)
        own.didMove(toParent: self)
        view.addPinnedSubview(drawn.view)
        drawn.view.topEdgeEffect.style = .soft
        setContentScrollView(drawn.view, for: .top)
    }

    public override func updateProperties() {
        super.updateProperties()
        copyBar(from: own)
    }

    public func writes(in fields: [DrawnPageField]) { self.fields.show(fields) }
    public func pick(photos: Bool) { (own as? any DrawnPageHost)?.pick(photos: photos) }
    public func finishWriting() { fields.finish() }
    public func leaveField() { view.endEditing(true) }
}
