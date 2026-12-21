import UIKit

/// The ground, solid against one edge of a page and fading out into it, so
/// rows scrolled under a header or a reply box dissolve before they reach its
/// words.
///
/// It stands in for the system's scroll edge effect on a page that opens
/// already scrolled. That effect belongs to the navigation bar: UIKit takes it
/// off while a page is pushed and puts it back once the push ends, so rows
/// showed sharp behind the title for as long as the page slid in. This one is
/// part of the page and has nothing to switch, since over bare ground it is
/// not seen.
public final class EdgeFadeView: AmuxView {
    public enum Edge { case top, bottom }

    /// How far from its inner side the fade reaches before it is solid.
    private let fade: CGFloat
    private let edge: Edge
    private let gradient = CAGradientLayer()

    /// Eased at both ends; a straight ramp shows a line where it starts.
    private static let steps: [(at: CGFloat, alpha: CGFloat)] = [
        (0, 0), (0.2, 0.1), (0.4, 0.35), (0.6, 0.65), (0.8, 0.9), (1, 1),
    ]

    public init(edge: Edge, fade: CGFloat, design: Design = .app) {
        self.edge = edge
        self.fade = fade
        super.init(design: design)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        // From the inner side to the page's edge.
        gradient.startPoint = CGPoint(x: 0.5, y: edge == .top ? 1 : 0)
        gradient.endPoint = CGPoint(x: 0.5, y: edge == .top ? 0 : 1)
        layer.addSublayer(gradient)
        applyAppearance()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        let foot = edge == .bottom && design.surfaces.graduated
        let ground = (foot ? design.sunken : design.ground).uiColor.resolvedColor(with: traitCollection)
        gradient.colors = Self.steps.map { ground.withAlphaComponent($0.alpha).cgColor }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.height > 0 else { return }
        let reach = min(1, fade / bounds.height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        gradient.frame = bounds
        gradient.locations = Self.steps.map { NSNumber(value: Double($0.at * reach)) }
        CATransaction.commit()
    }
}
