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
}
