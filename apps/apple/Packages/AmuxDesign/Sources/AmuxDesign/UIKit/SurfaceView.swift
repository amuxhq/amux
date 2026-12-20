import UIKit

/// The app's backdrop view: solid `design.ground` or vertical gradient when
/// `design.surfaces.graduated` is enabled.
public final class GroundView: AmuxView {
    private var gradientLayer: CAGradientLayer?

    public override init(design: Design = .app, frame: CGRect = .zero) {
        super.init(design: design, frame: frame)
        if design.surfaces.graduated {
            let gradient = CAGradientLayer()
            gradient.startPoint = CGPoint(x: 0.5, y: 0)
            gradient.endPoint = CGPoint(x: 0.5, y: 1)
            layer.insertSublayer(gradient, at: 0)
            gradientLayer = gradient
        }
        applyAppearance()
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        gradientLayer?.frame = bounds
    }

    public override func applyAppearance() {
        if let gradient = gradientLayer {
            let top = design.ground.uiColor.resolvedColor(with: traitCollection).cgColor
            let bottom = design.sunken.uiColor.resolvedColor(with: traitCollection).cgColor
            gradient.colors = [top, bottom]
        } else {
            backgroundColor = design.ground.uiColor
        }
    }
}

/// A 0.5 pt (`design.metrics.hairline`) divider line.
public final class HairlineView: UIView {
    public enum Axis { case horizontal, vertical }

    public init(axis: Axis = .horizontal, design: Design = .app) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.hairline.uiColor
        switch axis {
        case .horizontal:
            heightAnchor.constraint(equalToConstant: design.metrics.hairline).isActive = true
        case .vertical:
            widthAnchor.constraint(equalToConstant: design.metrics.hairline).isActive = true
        }
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }
}

/// Floating surface implementing the app's two finishes (`Frost.glass` using
/// native iOS 26 `UIGlassEffect` and `Frost.panel` using system blur material),
/// automatically switching to solid `design.raised` + hairline rim when
/// `AmuxEnvironment.current.reducesTransparency` is true and refreshing
/// `CGColor` borders on Dark Mode transitions.
public final class FrostedView: AmuxView {
    public let contentView = UIView()

    public var finish: Frost {
        didSet {
            if finish != oldValue { setNeedsUpdateProperties() }
        }
    }
    public var wash: Double {
        didSet {
            if wash != oldValue { setNeedsUpdateProperties() }
        }
    }
    public var cornerRadius: CGFloat {
        didSet {
            if cornerRadius != oldValue { applyCornerRadius() }
        }
    }
    public var isCapsule: Bool {
        didSet {
            if isCapsule != oldValue { setNeedsLayout() }
        }
    }

    private let effectView = UIVisualEffectView(effect: nil)
    private let washView = UIView()
    private let borderLayer = CAShapeLayer()
    private var lastReducedTransparency: Bool?
    private var lastAppliedFinish: Frost?

    public init(
        finish: Frost = .panel,
        wash: Double = Glass.wash,
        cornerRadius: CGFloat = Design.app.metrics.cardRadius,
        capsule: Bool = false,
        design: Design = .app
    ) {
        self.finish = finish
        self.wash = wash
        self.cornerRadius = cornerRadius
        self.isCapsule = capsule
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        layer.cornerCurve = .continuous
        clipsToBounds = true

        effectView.isUserInteractionEnabled = false
        addPinnedSubview(effectView)

        washView.isUserInteractionEnabled = false
        effectView.contentView.addPinnedSubview(washView)

        addPinnedSubview(contentView)

        borderLayer.fillColor = nil
        layer.addSublayer(borderLayer)

        applyCornerRadius()
        applySurface(reducedTransparency: AmuxEnvironment.current.reducesTransparency)
    }

    public override func updateProperties() {
        super.updateProperties()
        let reduced = AmuxEnvironment.current.reducesTransparency
        applySurface(reducedTransparency: reduced)
    }

    public override func applyAppearance() {
        super.applyAppearance()
        applySurface(reducedTransparency: AmuxEnvironment.current.reducesTransparency)
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        let radius = isCapsule ? bounds.height / 2 : cornerRadius
        if layer.cornerRadius != radius {
            layer.cornerRadius = radius
            effectView.layer.cornerRadius = radius
        }
        borderLayer.frame = bounds
        let inset = design.metrics.hairline / 2
        borderLayer.path = UIBezierPath(
            roundedRect: bounds.insetBy(dx: inset, dy: inset),
            cornerRadius: max(0, radius - inset)
        ).cgPath
    }

    private func applyCornerRadius() {
        let radius = isCapsule ? bounds.height / 2 : cornerRadius
        layer.cornerRadius = radius
        effectView.layer.cornerRadius = radius
        effectView.layer.cornerCurve = .continuous
        effectView.clipsToBounds = true
        setNeedsLayout()
    }

    private func applySurface(reducedTransparency: Bool) {
        if reducedTransparency {
            if lastReducedTransparency != true {
                effectView.effect = nil
            }
            backgroundColor = design.raised.uiColor
            washView.backgroundColor = .clear
            borderLayer.strokeColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
            borderLayer.lineWidth = design.metrics.hairline
            borderLayer.isHidden = false
        } else {
            backgroundColor = .clear
            switch finish {
            case .glass:
                if lastReducedTransparency != false || lastAppliedFinish != .glass {
                    let glass = UIGlassEffect(style: .regular)
                    glass.isInteractive = false
                    effectView.effect = glass
                }
                washView.backgroundColor = design.ground.uiColor.withAlphaComponent(wash)
                borderLayer.isHidden = true
            case .panel:
                if lastReducedTransparency != false || lastAppliedFinish != .panel {
                    effectView.effect = UIBlurEffect(style: .systemMaterial)
                }
                washView.backgroundColor = design.raised.uiColor.withAlphaComponent(wash)
                borderLayer.strokeColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
                borderLayer.lineWidth = design.metrics.hairline
                borderLayer.isHidden = false
            }
        }
        lastReducedTransparency = reducedTransparency
        lastAppliedFinish = finish
    }
}

/// Raised card or glass surface matching `Design.surfaces.separation`.
public final class SurfaceView: AmuxView {
    public let contentView = UIView()
    private let prominence: Design.Prominence
    private let always: Bool
    private let cornerRadius: CGFloat
    private var frosted: FrostedView?
    private var drawsCardBorder = false

    public init(
        radius: CGFloat? = nil,
        prominence: Design.Prominence = .plain,
        always: Bool = false,
        design: Design = .app
    ) {
        self.prominence = prominence
        self.always = always
        self.cornerRadius = radius ?? design.metrics.cardRadius
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        let mode: Design.Separation = prominence == .subject ? .glass : design.surfaces.separation
        switch mode {
        case .glass:
            let f = FrostedView(finish: .panel, cornerRadius: cornerRadius, design: design)
            addPinnedSubview(f)
            f.contentView.addPinnedSubview(contentView)
            frosted = f
        case .card:
            configureCard()
        case .rule:
            if always {
                configureCard()
            } else {
                addPinnedSubview(contentView)
            }
        }
    }

    private func configureCard() {
        drawsCardBorder = true
        backgroundColor = design.raised.uiColor
        layer.cornerRadius = cornerRadius
        layer.cornerCurve = .continuous
        layer.borderWidth = design.metrics.hairline
        clipsToBounds = true
        addPinnedSubview(contentView)
        applyAppearance()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        if drawsCardBorder {
            layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
        }
    }
}
