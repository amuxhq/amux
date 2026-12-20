import UIKit

/// Base view for amux UIKit views that react to `Design`, appearance, and
/// Dynamic Type changes through iOS 26's native `updateProperties()`.
open class AmuxView: UIView {
    public let design: Design

    public init(design: Design = .app, frame: CGRect = .zero) {
        self.design = design
        super.init(frame: frame)
        registerForTraitChanges([
            UITraitUserInterfaceStyle.self,
            UITraitPreferredContentSizeCategory.self,
            UITraitAccessibilityContrast.self,
        ]) { (self: Self, _) in
            self.applyAppearance()
            self.setNeedsUpdateProperties()
        }
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported; build views in code")
    }

    /// Override to refresh `CGColor` borders, shadows, or trait-dependent
    /// layer properties when appearance or Dynamic Type changes.
    open func applyAppearance() {}
}

/// Base view controller for amux UIKit screens.
///
/// Screens build their subview hierarchy once in `viewDidLoad()` and apply
/// reactive state from `PhoneMirror` / `Parts<Whole>` idempotently inside
/// `updateProperties()`. User actions emit core intents and never push or
/// present other screens directly.
open class AmuxViewController: UIViewController {
    public let design: Design

    public init(design: Design = .app) {
        self.design = design
        super.init(nibName: nil, bundle: nil)
        registerForTraitChanges([
            UITraitUserInterfaceStyle.self,
            UITraitPreferredContentSizeCategory.self,
            UITraitAccessibilityContrast.self,
        ]) { (self: Self, _) in
            self.applyAppearance()
            self.setNeedsUpdateProperties()
        }
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported; build view controllers in code")
    }

    /// Override to refresh `CGColor` borders or trait-dependent layer
    /// styling when appearance or Dynamic Type changes.
    open func applyAppearance() {}

    /// Forwards `contentScrollView(for:)` through host wrapper controllers
    /// so `UINavigationController` and `UITabBarController` track the
    /// embedded screen's scroll view for large-title collapse and edge glass.
    open override func contentScrollView(for edge: NSDirectionalRectEdge) -> UIScrollView? {
        if let own = super.contentScrollView(for: edge) {
            return own
        }
        for child in children where !child.view.isHidden {
            if let scroll = child.contentScrollView(for: edge) {
                return scroll
            }
        }
        return nil
    }

    /// A screen hosted inside another shows its bar through its host, which
    /// copies this screen's navigation item when the host updates. Call after
    /// changing the item, so a button that comes later reaches the bar.
    ///
    /// The host is only nudged when its bar differs: a host updating hands
    /// this screen fresh state, and a nudge every time would update the two
    /// back and forth forever.
    public func barChanged() {
        guard let parent, !(parent is UINavigationController),
              !parent.navigationItem.shows(navigationItem)
        else { return }
        parent.setNeedsUpdateProperties()
    }

    /// Shows a hosted screen's bar as this screen's own.
    public func copyBar(from child: UIViewController) {
        let item = navigationItem, shown = child.navigationItem
        guard !item.shows(shown) else { return }
        item.title = shown.title
        item.titleView = shown.titleView
        item.rightBarButtonItems = shown.rightBarButtonItems
        item.largeTitleDisplayMode = shown.largeTitleDisplayMode
        barChanged()
    }
}

private extension UINavigationItem {
    /// Whether this item already shows what a hosted screen's item does.
    func shows(_ other: UINavigationItem) -> Bool {
        title == other.title && titleView === other.titleView
            && rightBarButtonItems == other.rightBarButtonItems
            && largeTitleDisplayMode == other.largeTitleDisplayMode
    }
}
