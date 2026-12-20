import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit

/// How a working agent's mark moves.
public enum WorkingMark: String, CaseIterable, Sendable {
    case breathing
    case typing
    case orbit
    case filling
}

/// The working marks' motion, as functions of the reference-date clock: what
/// the still frame draws at one instant and ``WorkingMotionView`` animates
/// over a period.
enum MarkMotion {
    static let stroke: CGFloat = 1.5

    static let breathPeriod = 2.2
    static func breath(at t: Double) -> Double { (sin(t * .pi / 1.1) + 1) / 2 }
    static func breathScale(_ phase: Double) -> CGFloat { 0.55 + 0.45 * phase }
    static func breathOpacity(_ phase: Double) -> Double { 0.35 + 0.5 * phase }

    static let typingPeriod = 1 / 1.2
    static let typingDiameter: CGFloat = 2.6
    static func typing(_ dot: Int, at t: Double) -> Double {
        (sin((t * 2.4 - Double(dot) * 0.7) * .pi) + 1) / 2
    }
    static func typingOpacity(_ phase: Double) -> Double { 0.3 + 0.7 * phase }
    static func typingDot(_ dot: Int, phase: Double, center: CGPoint) -> CGRect {
        let spacing: CGFloat = 1.5
        let row = 3 * typingDiameter + 2 * spacing
        return CGRect(
            x: center.x - row / 2 + CGFloat(dot) * (typingDiameter + spacing),
            y: center.y - typingDiameter / 2 - 1.5 * phase,
            width: typingDiameter, height: typingDiameter)
    }

    static let orbitPeriod = 1.4
    static let orbitArc = 0.22
    static func orbitTurn(at t: Double) -> Double {
        t.truncatingRemainder(dividingBy: orbitPeriod) / orbitPeriod * 2 * .pi
    }

    static let fillingPeriod = 2.4
    static func filling(at t: Double) -> (start: Double, end: Double) {
        let phase = t.truncatingRemainder(dividingBy: fillingPeriod) / fillingPeriod
        return phase < 0.5 ? (0, phase * 2) : ((phase - 0.5) * 2, 1)
    }

    static func ringBounds(_ size: CGSize) -> CGRect {
        CGRect(origin: .zero, size: size).insetBy(dx: stroke / 2, dy: stroke / 2)
    }
}

/// Core Animation view that runs a working agent's mark in the render server,
/// keeping the main thread idle while nothing changes.
public final class WorkingMotionView: UIView {
    public enum Kind: Equatable {
        case mark(WorkingMark)
    }

    private var shown: (kind: Kind, ink: CGColor, ring: CGColor?, reduced: Bool, still: Bool)?
    private var builtFor: CGSize = .zero
    private(set) var builtAt: MotionClock?

    public init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        NotificationCenter.default.addObserver(
            self, selector: #selector(rebuild), name: UIApplication.willEnterForegroundNotification,
            object: nil)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    public func show(
        _ kind: Kind, ink: CGColor, ring: CGColor?, reduced: Bool = false, still: Bool = false
    ) {
        if let shown, shown.kind == kind, shown.ink == ink, shown.ring == ring,
           shown.reduced == reduced, shown.still == still { return }
        shown = (kind, ink, ring, reduced, still)
        rebuild()
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.size != builtFor { rebuild() }
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { rebuild() }
    }

    @objc private func rebuild() {
        layer.sublayers?.forEach { $0.removeFromSuperlayer() }
        builtFor = bounds.size
        guard let shown, window != nil, bounds.width > 0, bounds.height > 0 else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let clock = MotionClock()
        builtAt = clock
        switch shown.kind {
        case .mark(let style) where shown.still:
            drawStill(style, ink: shown.ink, ring: shown.ring, at: 0.25)
        case .mark(let style) where shown.reduced:
            fading(style, ink: shown.ink, ring: shown.ring, clock: clock)
        case .mark(let style):
            mark(style, ink: shown.ink, ring: shown.ring, clock: clock)
        }
        CATransaction.commit()
    }

    private func drawStill(_ style: WorkingMark, ink: CGColor, ring: CGColor?, at t: Double) {
        let size = bounds.size
        let center = CGPoint(x: size.width / 2, y: size.height / 2)
        switch style {
        case .breathing:
            let phase = MarkMotion.breath(at: t)
            let side = min(size.width, size.height) * MarkMotion.breathScale(phase)
            let dot = CALayer()
            dot.backgroundColor = ink
            dot.opacity = Float(MarkMotion.breathOpacity(phase))
            dot.frame = CGRect(x: center.x - side / 2, y: center.y - side / 2, width: side, height: side)
            dot.cornerRadius = side / 2
            layer.addSublayer(dot)
        case .typing:
            for index in 0..<3 {
                let phase = MarkMotion.typing(index, at: t)
                let dot = CALayer()
                dot.backgroundColor = ink
                dot.opacity = Float(MarkMotion.typingOpacity(phase))
                dot.frame = MarkMotion.typingDot(index, phase: phase, center: center)
                dot.cornerRadius = MarkMotion.typingDiameter / 2
                layer.addSublayer(dot)
            }
        case .orbit:
            addRing(ring)
            let arc = arcLayer(ink: ink)
            arc.strokeEnd = MarkMotion.orbitArc
            arc.setAffineTransform(CGAffineTransform(rotationAngle: MarkMotion.orbitTurn(at: t)))
        case .filling:
            addRing(ring)
            let arc = arcLayer(ink: ink)
            let (start, end) = MarkMotion.filling(at: t)
            arc.strokeStart = start
            arc.strokeEnd = end
            arc.setAffineTransform(CGAffineTransform(rotationAngle: -.pi / 2))
        }
    }

    private func mark(_ style: WorkingMark, ink: CGColor, ring: CGColor?, clock: MotionClock) {
        let size = bounds.size
        let center = CGPoint(x: size.width / 2, y: size.height / 2)
        let at = clock.sinceReference
        switch style {
        case .breathing:
            let side = min(size.width, size.height)
            let dot = CALayer()
            dot.backgroundColor = ink
            dot.frame = CGRect(x: center.x - side / 2, y: center.y - side / 2, width: side, height: side)
            dot.cornerRadius = side / 2
            layer.addSublayer(dot)
            let period = MarkMotion.breathPeriod
            dot.add(
                clock.endless(
                    [
                        keyframes("transform.scale", period: period, from: at) {
                            MarkMotion.breathScale(MarkMotion.breath(at: $0))
                        },
                        keyframes("opacity", period: period, from: at) {
                            CGFloat(MarkMotion.breathOpacity(MarkMotion.breath(at: $0)))
                        },
                    ], period: period, at: at),
                forKey: "motion")
        case .typing:
            let period = MarkMotion.typingPeriod
            for index in 0..<3 {
                let dot = CALayer()
                dot.backgroundColor = ink
                dot.frame = MarkMotion.typingDot(index, phase: 0, center: center)
                dot.cornerRadius = MarkMotion.typingDiameter / 2
                layer.addSublayer(dot)
                let resting = dot.position.y
                dot.add(
                    clock.endless(
                        [
                            keyframes("position.y", period: period, from: at) {
                                resting - 1.5 * MarkMotion.typing(index, at: $0)
                            },
                            keyframes("opacity", period: period, from: at) {
                                CGFloat(MarkMotion.typingOpacity(MarkMotion.typing(index, at: $0)))
                            },
                        ], period: period, at: at),
                    forKey: "motion")
            }
        case .orbit:
            addRing(ring)
            let arc = arcLayer(ink: ink)
            arc.strokeEnd = MarkMotion.orbitArc
            let period = MarkMotion.orbitPeriod
            let turn = CABasicAnimation(keyPath: "transform.rotation.z")
            let from = MarkMotion.orbitTurn(at: at)
            turn.fromValue = from
            turn.toValue = from + 2 * .pi
            arc.add(clock.endless([turn], period: period, at: at, aligned: false), forKey: "motion")
        case .filling:
            addRing(ring)
            let arc = arcLayer(ink: ink)
            arc.setAffineTransform(CGAffineTransform(rotationAngle: -.pi / 2))
            let period = MarkMotion.fillingPeriod
            arc.add(
                clock.endless(
                    [
                        keyframes("strokeStart", period: period, from: at) {
                            CGFloat(MarkMotion.filling(at: $0).start)
                        },
                        keyframes("strokeEnd", period: period, from: at) {
                            CGFloat(MarkMotion.filling(at: $0).end)
                        },
                    ], period: period, at: at),
                forKey: "motion")
        }
    }

    private func fading(_ style: WorkingMark, ink: CGColor, ring: CGColor?, clock: MotionClock) {
        let size = bounds.size
        let center = CGPoint(x: size.width / 2, y: size.height / 2)
        let at = clock.sinceReference
        switch style {
        case .breathing:
            let side = min(size.width, size.height)
            let dot = CALayer()
            dot.backgroundColor = ink
            dot.frame = CGRect(x: center.x - side / 2, y: center.y - side / 2, width: side, height: side)
            dot.cornerRadius = side / 2
            layer.addSublayer(dot)
            let period = MarkMotion.breathPeriod
            dot.add(
                clock.endless(
                    [keyframes("opacity", period: period, from: at) {
                        CGFloat(MarkMotion.breathOpacity(MarkMotion.breath(at: $0)))
                    }], period: period, at: at),
                forKey: "motion")
        case .typing:
            let period = MarkMotion.typingPeriod
            for index in 0..<3 {
                let dot = CALayer()
                dot.backgroundColor = ink
                dot.frame = MarkMotion.typingDot(index, phase: 0, center: center)
                dot.cornerRadius = MarkMotion.typingDiameter / 2
                layer.addSublayer(dot)
                dot.add(
                    clock.endless(
                        [keyframes("opacity", period: period, from: at) {
                            CGFloat(MarkMotion.typingOpacity(MarkMotion.typing(index, at: $0)))
                        }], period: period, at: at),
                    forKey: "motion")
            }
        case .orbit:
            addRing(ring)
            let arc = arcLayer(ink: ink)
            arc.strokeEnd = MarkMotion.orbitArc
            arc.setAffineTransform(CGAffineTransform(rotationAngle: -.pi / 2))
            let period = MarkMotion.orbitPeriod
            arc.add(
                clock.endless(
                    [keyframes("opacity", period: period, from: at) {
                        CGFloat(MarkMotion.breathOpacity((sin($0 / period * 2 * .pi) + 1) / 2))
                    }], period: period, at: at),
                forKey: "motion")
        case .filling:
            addRing(ring)
            let arc = arcLayer(ink: ink)
            let period = MarkMotion.fillingPeriod
            arc.add(
                clock.endless(
                    [keyframes("opacity", period: period, from: at) {
                        let filled = MarkMotion.filling(at: $0)
                        return CGFloat(0.15 + 0.85 * (filled.end - filled.start))
                    }], period: period, at: at),
                forKey: "motion")
        }
    }

    private func addRing(_ color: CGColor?) {
        let ring = CAShapeLayer()
        ring.frame = bounds
        ring.path = CGPath(ellipseIn: MarkMotion.ringBounds(bounds.size), transform: nil)
        ring.fillColor = nil
        ring.strokeColor = color
        ring.lineWidth = MarkMotion.stroke
        layer.addSublayer(ring)
    }

    private func arcLayer(ink: CGColor) -> CAShapeLayer {
        let arc = CAShapeLayer()
        arc.frame = bounds
        arc.path = CGPath(ellipseIn: MarkMotion.ringBounds(bounds.size), transform: nil)
        arc.fillColor = nil
        arc.strokeColor = ink
        arc.lineWidth = MarkMotion.stroke
        arc.lineCap = .round
        layer.addSublayer(arc)
        return arc
    }

    private func keyframes(
        _ keyPath: String, period: Double, from at: Double, value: (Double) -> CGFloat
    ) -> CAKeyframeAnimation {
        let start = at - at.truncatingRemainder(dividingBy: period)
        let steps = Int((period * 120).rounded())
        let animation = CAKeyframeAnimation(keyPath: keyPath)
        animation.values = (0..<steps).map { value(start + period * Double($0) / Double(steps)) }
            + [value(start + period - 1e-6)]
        animation.calculationMode = .linear
        return animation
    }
}

/// An agent's state as a 10×10 mark: accent dot for needs-you, Core Animation
/// `WorkingMotionView` for working/starting, empty ring for idle, dashed ring
/// for away/offline, faint dot for exited/settled.
public final class StateMarkView: AmuxView {
    public static let size: CGFloat = 10

    public var state: RowState {
        didSet { if state != oldValue { refresh() } }
    }
    public var workingMark: WorkingMark = .breathing {
        didSet { if workingMark != oldValue { refresh() } }
    }

    private let shapeLayer = CAShapeLayer()
    private let motionView = WorkingMotionView()

    public init(state: RowState, design: Design = .app) {
        self.state = state
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        isUserInteractionEnabled = false
        constrainSize(width: Self.size, height: Self.size)
        layer.addSublayer(shapeLayer)
        addPinnedSubview(motionView)
        refresh()
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        shapeLayer.frame = bounds
        let rect = bounds.insetBy(dx: 0.75, dy: 0.75)
        switch state {
        case .needsYou, .exited, .settled, .unsupported:
            shapeLayer.path = CGPath(ellipseIn: bounds, transform: nil)
        case .idle, .hostAway, .hostOffline:
            shapeLayer.path = CGPath(ellipseIn: rect, transform: nil)
        case .working, .starting:
            shapeLayer.path = nil
        }
    }

    public override func updateProperties() {
        super.updateProperties()
        refresh()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        refresh()
    }

    private func refresh() {
        let still = AmuxEnvironment.current.photographed
        let reduced = AmuxEnvironment.current.reducesMotion
        switch state {
        case .working, .starting:
            shapeLayer.isHidden = true
            motionView.isHidden = false
            let ink = design.ink.uiColor.resolvedColor(with: traitCollection).cgColor
            let ring = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
            motionView.show(.mark(workingMark), ink: ink, ring: ring, reduced: reduced, still: still)
        case .needsYou:
            motionView.isHidden = true
            shapeLayer.isHidden = false
            shapeLayer.fillColor = design.accent.uiColor.resolvedColor(with: traitCollection).cgColor
            shapeLayer.strokeColor = nil
            shapeLayer.lineDashPattern = nil
        case .idle:
            motionView.isHidden = true
            shapeLayer.isHidden = false
            shapeLayer.fillColor = nil
            shapeLayer.strokeColor = design.inkFaint.uiColor.resolvedColor(with: traitCollection).cgColor
            shapeLayer.lineWidth = 1.5
            shapeLayer.lineDashPattern = nil
        case .hostAway, .hostOffline:
            motionView.isHidden = true
            shapeLayer.isHidden = false
            shapeLayer.fillColor = nil
            shapeLayer.strokeColor = design.inkFaint.uiColor.resolvedColor(with: traitCollection).cgColor
            shapeLayer.lineWidth = 1.5
            shapeLayer.lineDashPattern = [2, 2.2]
        case .exited, .settled, .unsupported:
            motionView.isHidden = true
            shapeLayer.isHidden = false
            shapeLayer.fillColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
            shapeLayer.strokeColor = nil
            shapeLayer.lineDashPattern = nil
        }
        setNeedsLayout()
    }
}

struct MotionClock {
    let media = CACurrentMediaTime()
    let since1970 = Date().timeIntervalSince1970
    var sinceReference: Double { since1970 - Date.timeIntervalBetween1970AndReferenceDate }

    func endless(
        _ animations: [CAAnimation], period: Double, at: Double, aligned: Bool = true
    ) -> CAAnimation {
        let group = CAAnimationGroup()
        group.animations = animations
        for animation in animations { animation.duration = period }
        group.duration = period
        group.repeatCount = .infinity
        group.isRemovedOnCompletion = false
        group.beginTime = aligned ? media - at.truncatingRemainder(dividingBy: period) : media
        return group
    }
}
