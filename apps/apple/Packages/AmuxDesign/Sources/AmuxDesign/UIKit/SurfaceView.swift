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
            if isCapsule != oldValue { applyCornerRadius() }
        }
    }
    public var isInteractive: Bool {
        didSet {
            if isInteractive != oldValue { setNeedsUpdateProperties() }
        }
    }

    private let effectView = UIVisualEffectView(effect: nil)
    private let washView = UIView()
    private let borderLayer = CAShapeLayer()
    private var lastReducedTransparency: Bool?
    private var lastAppliedFinish: Frost?
    private var lastAppliedInteractive: Bool?

    public init(
        finish: Frost = .panel,
        wash: Double = Glass.wash,
        cornerRadius: CGFloat = Design.app.metrics.cardRadius,
        capsule: Bool = false,
        interactive: Bool = false,
        design: Design = .app
    ) {
        self.finish = finish
        self.wash = wash
        self.cornerRadius = cornerRadius
        self.isCapsule = capsule
        self.isInteractive = interactive
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        layer.cornerCurve = .continuous

        addPinnedSubview(effectView)
        washView.translatesAutoresizingMaskIntoConstraints = false
        washView.isUserInteractionEnabled = false
        washView.layer.cornerCurve = .continuous
        washView.clipsToBounds = true
        effectView.contentView.addPinnedSubview(contentView)
        placeWashView()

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
        let isNativeGlass = finish == .glass && !AmuxEnvironment.current.reducesTransparency
        if isNativeGlass {
            if layer.cornerRadius != 0 { layer.cornerRadius = 0 }
            if effectView.layer.cornerRadius != 0 { effectView.layer.cornerRadius = 0 }
        } else if layer.cornerRadius != radius {
            layer.cornerRadius = radius
            effectView.layer.cornerRadius = radius
        }
        if washView.layer.cornerRadius != radius {
            washView.layer.cornerRadius = radius
        }
        borderLayer.frame = bounds
        let inset = design.metrics.hairline / 2
        borderLayer.path = UIBezierPath(
            roundedRect: bounds.insetBy(dx: inset, dy: inset),
            cornerRadius: max(0, radius - inset)
        ).cgPath
    }

    private func applyCornerRadius() {
        let config: UICornerConfiguration = isCapsule
            ? .capsule()
            : .corners(radius: .fixed(cornerRadius))
        effectView.cornerConfiguration = config
        washView.cornerConfiguration = config
        setNeedsLayout()
    }

    /// Places `washView` to match the two finishes in `Glass.swift`:
    /// `.glass` washes ground behind `UIGlassEffect` so the glass samples it,
    /// while `.panel` washes `raised` on top of `UIBlurEffect` behind content.
    private func placeWashView() {
        let targetParent: UIView = finish == .panel ? effectView.contentView : self
        guard washView.superview !== targetParent else { return }
        washView.removeFromSuperview()
        if finish == .panel {
            effectView.contentView.insertSubview(washView, belowSubview: contentView)
        } else {
            insertSubview(washView, belowSubview: effectView)
        }
        NSLayoutConstraint.activate([
            washView.topAnchor.constraint(equalTo: targetParent.topAnchor),
            washView.bottomAnchor.constraint(equalTo: targetParent.bottomAnchor),
            washView.leadingAnchor.constraint(equalTo: targetParent.leadingAnchor),
            washView.trailingAnchor.constraint(equalTo: targetParent.trailingAnchor),
        ])
    }

    private func applySurface(reducedTransparency: Bool) {
        placeWashView()
        if reducedTransparency {
            clipsToBounds = true
            effectView.clipsToBounds = true
            if lastReducedTransparency != true {
                effectView.effect = nil
            }
            backgroundColor = design.raised.uiColor
            washView.isHidden = true
            washView.backgroundColor = .clear
            borderLayer.strokeColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
            borderLayer.lineWidth = design.metrics.hairline
            borderLayer.isHidden = false
        } else {
            backgroundColor = .clear
            switch finish {
            case .glass:
                // Never clip a `UIGlassEffect` view or its parent: clipping
                // slices off Liquid Glass's specular rim, lensing, and shadow.
                clipsToBounds = false
                effectView.clipsToBounds = false
                layer.cornerRadius = 0
                effectView.layer.cornerRadius = 0
                if lastReducedTransparency != false
                    || lastAppliedFinish != .glass
                    || lastAppliedInteractive != isInteractive
                {
                    let glass = UIGlassEffect(style: .regular)
                    glass.isInteractive = isInteractive
                    effectView.effect = glass
                }
                if wash > 0 {
                    washView.isHidden = false
                    washView.backgroundColor = design.ground.uiColor.withAlphaComponent(wash)
                } else {
                    washView.isHidden = true
                    washView.backgroundColor = .clear
                }
                borderLayer.isHidden = true
            case .panel:
                clipsToBounds = true
                effectView.clipsToBounds = true
                if lastReducedTransparency != false || lastAppliedFinish != .panel {
                    effectView.effect = UIBlurEffect(style: .systemMaterial)
                }
                washView.isHidden = wash <= 0
                washView.backgroundColor = wash > 0 ? design.raised.uiColor.withAlphaComponent(wash) : .clear
                borderLayer.strokeColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
                borderLayer.lineWidth = design.metrics.hairline
                borderLayer.isHidden = false
            }
        }
        lastReducedTransparency = reducedTransparency
        lastAppliedFinish = finish
        lastAppliedInteractive = isInteractive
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
