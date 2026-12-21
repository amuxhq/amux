import UIKit

/// The ground, solid along the foot of a page and fading out above, so rows
/// scrolled under a reply box dissolve instead of showing sharp below it. The
/// system's scroll edge effect covers bars, and the reply box is not one.
public final class FootFadeView: AmuxView {
    /// How far down from the top the fade reaches before it is solid.
    private let fade: CGFloat
    private let gradient = CAGradientLayer()

    /// Eased at both ends; a straight ramp shows a line where it starts.
    private static let steps: [(at: CGFloat, alpha: CGFloat)] = [
        (0, 0), (0.2, 0.1), (0.4, 0.35), (0.6, 0.65), (0.8, 0.9), (1, 1),
    ]

    public init(fade: CGFloat, design: Design = .app) {
        self.fade = fade
        super.init(design: design)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        layer.addSublayer(gradient)
        applyAppearance()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        let ground = (design.surfaces.graduated ? design.sunken : design.ground)
            .uiColor.resolvedColor(with: traitCollection)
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
