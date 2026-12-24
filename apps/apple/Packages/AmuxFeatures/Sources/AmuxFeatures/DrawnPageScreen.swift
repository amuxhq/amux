import AmuxAppCore
import AmuxDesign
import UIKit

/// What a screen of this package lends the page drawn in its stead.
@MainActor
protocol DrawnPageOwner {
    /// Its own field, where a plain one would not do.
    func pageField(_ field: FieldId) -> (any PageField)?
    func pick(photos: Bool)
    /// Back from a page that is part of this one, while it shows.
    var back: (() -> Void)? { get }
}

extension DrawnPageOwner {
    func pageField(_ field: FieldId) -> (any PageField)? { nil }
    func pick(photos: Bool) {}
    var back: (() -> Void)? { nil }
}

/// The screen of a page the core's toolkit draws, where this package has one
/// of its own for it. That one stays behind it unseen, for the bar it fills
/// and what it presents.
public final class DrawnPageScreen: AmuxViewController, DrawnPageHost {
    private var own: UIViewController!
    private var drawn: DrawnPage!
    private lazy var fields = PageFields { [unowned self] in
        owner?.pageField($0.field) ?? PlainPageField($0, phone: phone, design: design)
    }
    private let phone: PhoneDoing
    private lazy var search = makeNavIconButton(
        icon: .search, identifier: "page.search", label: String(localized: "Search"), design: design
    ) { [weak self] in self?.search(true) }
    private lazy var back = makeNavIconButton(
        icon: .chevronLeft, identifier: "page.back", label: String(localized: "Back"), design: design
    ) { [weak self] in self?.owner?.back?() }
    private var searching = false

    private var owner: (any DrawnPageOwner)? { own as? any DrawnPageOwner }

    private init(phone: PhoneDoing, design: Design) {
        self.phone = phone
        super.init(design: design)
    }

    /// The page drawn, over this package's own; none where it is not drawn.
    public static func drawing(
        _ place: PhonePlace, phone: PhoneDoing, design: Design, over own: () -> UIViewController
    ) -> DrawnPageScreen? {
        let screen = DrawnPageScreen(phone: phone, design: design)
        guard let drawn = phone.drawnPage(place, screen) else { return nil }
        screen.own = own()
        // It puts its fields where it wants them as it loads, so before they
        // are lent.
        screen.own.loadViewIfNeeded()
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
        fillBar()
    }

    private func fillBar() {
        copyBar(from: own)
        let shown = own.navigationItem
        // A large title shrinks with a scroll view the system can follow.
        navigationItem.largeTitleDisplayMode = .never
        let left = owner?.back == nil ? shown.leftBarButtonItems : [back]
        if navigationItem.leftBarButtonItems != left { navigationItem.leftBarButtonItems = left }
        // The page has a search of its own, and only the way in is the bar's.
        if shown.searchController != nil, !searching {
            navigationItem.rightBarButtonItems = [search] + (shown.rightBarButtonItems ?? [])
        }
    }

    private func search(_ on: Bool) {
        searching = on
        setNeedsUpdateProperties()
        drawn.searches(on)
    }

    public func writes(in fields: [DrawnPageField]) { self.fields.show(fields) }
    public func pick(photos: Bool) { owner?.pick(photos: photos) }
    public func clear(_ field: FieldId) { fields.clear(field) }
    public func finishWriting() { fields.finish() }
    public func beginReport() { phone.beginReport() }
    public func leaveField() { view.endEditing(true) }

    public func endSearch() {
        searching = false
        setNeedsUpdateProperties()
    }
}
