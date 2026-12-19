import AppKit
import CoreGraphics

/// What setup's drawing shows: one scene for each moment of the run.
public enum SetupScene: Equatable, Sendable {
    /// The Mac with an agent at work, the phone's place drawn faint.
    case welcome
    /// The phone beside the Mac, the link between them moving.
    case pair
    /// The link broken: the phone could not reach the Mac.
    case pairHelp
    /// The link solid and checked: the agent's questions reach the phone
    /// and are answered there.
    case paired
    /// The phone away, the link and the questions going through the
    /// relay's padlock.
    case signIn
    /// The phone pairing through the relay, the link moving.
    case pairAccount
    /// Folders fanning in to the Mac, the phone still linked.
    case repositories
}

/// Setup's one line drawing: the Mac with an agent at work on its screen;
/// the phone arrives, links, moves away behind the relay, and folders fan
/// in. Each scene moves the parts, and the view over them, rather than
/// cutting; only live motion moves on its own, and blue is kept for what
/// passes between the two.
public final class SetupDrawingView: MacView {
    /// The moment to hold where the drawing does not move: an answered
    /// prompt, with the next one's steps under way.
    public static let held: TimeInterval = AgentAtWork.settled

    private var scene: SetupScene
    /// Drawn at this moment of its motion and held there; nil moves.
    private var moment: TimeInterval?

    private var renderedState: SetupPicture.State
    private var transitionStartState: SetupPicture.State?
    private var transitionTargetState: SetupPicture.State?
    private var transitionStartTime: TimeInterval = 0
    private static let transitionDuration: TimeInterval = 0.7

    private var tickTimer: Timer?

    public init(scene: SetupScene, at moment: TimeInterval? = nil) {
        self.scene = scene
        self.moment = moment
        self.renderedState = Self.state(for: scene)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(false)
    }

    isolated deinit {
        tickTimer?.invalidate()
        tickTimer = nil
    }

    public func update(scene newScene: SetupScene, animated: Bool = true) {
        guard newScene != scene else { return }
        scene = newScene
        let target = Self.state(for: newScene)
        if animated && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion && window != nil {
            transitionStartState = renderedState
            transitionTargetState = target
            transitionStartTime = Date().timeIntervalSinceReferenceDate
            syncTimer()
        } else {
            transitionStartState = nil
            transitionTargetState = nil
            renderedState = target
        }
        needsDisplay = true
    }

    public func update(moment newMoment: TimeInterval?) {
        guard newMoment != moment else { return }
        moment = newMoment
        syncTimer()
        needsDisplay = true
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncTimer()
        needsDisplay = true
    }

    public override func applyAppearance() {
        super.applyAppearance()
        needsDisplay = true
    }

    private var effectiveMoment: TimeInterval? {
        moment ?? (NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? Self.held : nil)
    }

    private func syncTimer() {
        let needsTick = window != nil && (effectiveMoment == nil || transitionTargetState != nil)
        if needsTick {
            guard tickTimer == nil else { return }
            let timer = Timer(timeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.tick()
                }
            }
            RunLoop.main.add(timer, forMode: .common)
            tickTimer = timer
        } else {
            tickTimer?.invalidate()
            tickTimer = nil
        }
    }

    private func tick() {
        if let start = transitionStartState, let target = transitionTargetState {
            let elapsed = Date().timeIntervalSinceReferenceDate - transitionStartTime
            let raw = min(max(elapsed / Self.transitionDuration, 0), 1)
            let eased = Self.cubicTiming(raw)
            renderedState = SetupPicture.State.lerp(start, target, t: eased)
            if raw >= 1 {
                transitionStartState = nil
                transitionTargetState = nil
                renderedState = target
                syncTimer()
            }
        }
        needsDisplay = true
    }

    /// Evaluates the cubic timing curve `(0.2, 0.8, 0.2, 1.0)` matching SwiftUI's
    /// `.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.7)`.
    private static func cubicTiming(_ x: Double) -> CGFloat {
        guard x > 0 else { return 0 }
        guard x < 1 else { return 1 }
        let p1x = 0.2, p1y = 0.8, p2x = 0.2, p2y = 1.0
        var t = x
        for _ in 0..<6 {
            let u = 1 - t
            let bx = 3 * u * u * t * p1x + 3 * u * t * t * p2x + t * t * t
            let dbx = 3 * u * u * p1x + 6 * u * t * (p2x - p1x) + 3 * t * t * (1 - p2x)
            guard abs(dbx) > 1e-6 else { break }
            t = min(max(t - (bx - x) / dbx, 0), 1)
        }
        let u = 1 - t
        return CGFloat(3 * u * u * t * p1y + 3 * u * t * t * p2y + t * t * t)
    }

    public override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext,
              bounds.width > 0, bounds.height > 0
        else { return }

        // Fit a 2:1 aspect ratio box centered inside bounds.
        let fittedWidth = min(bounds.width, bounds.height * 2)
        let fittedHeight = fittedWidth / 2
        let box = CGRect(
            x: (bounds.width - fittedWidth) / 2,
            y: (bounds.height - fittedHeight) / 2,
            width: fittedWidth,
            height: fittedHeight
        )

        let colors = SetupPicture.Colors(
            ink: resolvedCGColor(Palette.nsTextSecondary),
            ghost: resolvedCGColor(Palette.nsTextQuaternary),
            fill: resolvedCGColor(Palette.nsContent),
            accent: resolvedCGColor(Palette.nsAccent),
            solid: resolvedCGColor(Palette.nsText)
        )

        let time = effectiveMoment ?? Date().timeIntervalSinceReferenceDate
        let scale = box.width / renderedState.view.width

        context.saveGState()
        context.translateBy(x: box.midX, y: box.midY)
        context.scaleBy(x: scale, y: scale)
        context.translateBy(x: -renderedState.view.middle, y: -89)
        SetupPicture(state: renderedState, time: time, colors: colors).draw(in: context)
        context.restoreGState()
    }

    /// Where each part is in the scene, as numbers that animate.
    static func state(for scene: SetupScene) -> SetupPicture.State {
        let beside = CGPoint(x: 298, y: 50)
        let away = CGPoint(x: 374, y: 56)
        return switch scene {
        case .welcome: SetupPicture.State(phone: beside, ghost: 1)
        case .pair: SetupPicture.State(phone: beside, link: 1, flowing: 1)
        case .pairHelp: SetupPicture.State(phone: beside, broken: 1)
        case .paired: SetupPicture.State(phone: beside, link: 1, paired: 1, asking: 1)
        case .signIn: SetupPicture.State(view: .away, phone: away, relay: 1, asking: 1)
        case .pairAccount: SetupPicture.State(view: .away, phone: away, relay: 1, relayFlowing: 1)
        case .repositories:
            SetupPicture.State(view: .folders, phone: beside, link: 1, paired: 1, folders: 1, asking: 1)
        }
    }
}

/// What the Mac's screen shows: an agent at work, the way a chat draws one.
/// A prompt, steps landing one by one under a dot that is always on the
/// newest, a short reply, a pause, and the next prompt as the feed scrolls
/// on. Now and then a step waits on the person: where a phone is linked the
/// question goes there and its answer comes back, and elsewhere it is a step
/// that took a while.
///
/// Everything is read from the time alone, so the loop has no state to keep
/// and any moment of it can be drawn. It repeats after `period`, with the
/// end of one run scrolling off above the start of the next.
enum AgentAtWork {
    enum Glyph { case read, search, edit, run }

    enum Entry {
        case prompt(width: CGFloat)
        case step(Glyph, width: CGFloat, asks: Bool)
        case reply(width: CGFloat)

        /// How far the feed moves on for it; a prompt keeps its distance
        /// from the reply above it.
        var height: CGFloat {
            switch self {
            case .prompt: 26
            case .step: 12
            case .reply: 7
            }
        }
    }

    /// The legs of a question's round trip, in seconds from its step.
    enum Trip {
        static let leaves = 0.45
        static let arrives = 1.2
        static let tapped = 2.0
        static let answered = 2.5
        static let returns = 3.25
    }

    struct Placed {
        let entry: Entry
        /// When it lands, and how far down the run it is.
        let at: TimeInterval
        let y: CGFloat
        /// When what follows it lands, and it stops being the newest.
        var done: TimeInterval
    }

    private static let script: [(Entry, TimeInterval)] = [
        (.prompt(width: 70), 0.7),
        (.step(.read, width: 74, asks: false), 0.8),
        (.step(.search, width: 98, asks: false), 0.7),
        (.step(.run, width: 58, asks: true), 0.7 + Trip.returns),
        (.step(.edit, width: 88, asks: false), 0.95),
        (.reply(width: 140), 0.26), (.reply(width: 118), 0.26), (.reply(width: 64), 1.96),
        (.prompt(width: 54), 0.7),
        (.step(.search, width: 66, asks: false), 0.75),
        (.step(.read, width: 102, asks: false), 0.9),
        (.step(.edit, width: 80, asks: false), 0.7),
        (.step(.run, width: 94, asks: true), 0.8 + Trip.returns),
        (.step(.edit, width: 52, asks: false), 0.85),
        (.reply(width: 132), 0.26), (.reply(width: 96), 1.96),
        (.prompt(width: 86), 0.7),
        (.step(.read, width: 90, asks: false), 0.7),
        (.step(.read, width: 62, asks: false), 0.85),
        (.step(.edit, width: 100, asks: false), 0.75),
        (.step(.run, width: 72, asks: false), 0.95),
        (.reply(width: 146), 0.26), (.reply(width: 124), 0.26), (.reply(width: 48), 1.96),
    ]

    static let period = script.reduce(0) { $0 + $1.1 }
    static let height = script.reduce(0) { $0 + $1.0.height }
    /// Mid-way down the second prompt's steps.
    static let settled = run[11].at + 0.6

    static let run: [Placed] = {
        var at = 0.0
        var y: CGFloat = 0
        return script.map { entry, lasts in
            defer { (at, y) = (at + lasts, y + entry.height) }
            return Placed(entry: entry, at: at, y: y, done: at + lasts)
        }
    }()

    /// The run's entries as `time` has them, the last run's above them, each
    /// with the seconds since it landed and where it stands above the feed's
    /// foot.
    static func shown(at time: TimeInterval) -> [(placed: Placed, since: TimeInterval, y: CGFloat)] {
        let now = time - (time / period).rounded(.down) * period
        // How far the feed has come, each entry easing its own height in.
        let come = run.reduce(CGFloat(0)) { $0 + $1.entry.height * ease((now - $1.at) / 0.45) }
        return [(period, -height), (0, 0)].flatMap { ago, above in
            run.compactMap { placed in
                let since = now + ago - placed.at
                let y = placed.y + above - come
                return since < 0 || y < -130 ? nil : (placed, since, y)
            }
        }
    }

    /// The question under way and the seconds into it, if one is.
    static func question(at time: TimeInterval) -> TimeInterval? {
        let now = time - (time / period).rounded(.down) * period
        return run.lazy.compactMap { placed -> TimeInterval? in
            guard case .step(_, _, true) = placed.entry else { return nil }
            let since = now - placed.at
            return (0..<Trip.returns).contains(since) ? since : nil
        }.first
    }

    /// Quick to start and slow to settle, as the app's own motion is.
    static func ease(_ progress: Double) -> CGFloat {
        let left = 1 - min(max(progress, 0), 1)
        return CGFloat(1 - left * left * left)
    }

    /// Slow at both ends: something making its way along a path.
    static func glide(_ progress: Double) -> CGFloat {
        let p = min(max(progress, 0), 1)
        return CGFloat(p < 0.5 ? 2 * p * p : 1 - pow(-2 * p + 2, 2) / 2)
    }
}

/// A cubic bezier curve in 2D with exact point evaluation and De Casteljau
/// subcurve trimming.
private struct CubicCurve {
    let p0: CGPoint
    let c1: CGPoint
    let c2: CGPoint
    let p3: CGPoint

    func path() -> CGPath {
        let p = CGMutablePath()
        p.move(to: p0)
        p.addCurve(to: p3, control1: c1, control2: c2)
        return p
    }

    func point(at t: CGFloat) -> CGPoint {
        let u = 1 - t
        let uu = u * u
        let tt = t * t
        let x = uu * u * p0.x + 3 * uu * t * c1.x + 3 * u * tt * c2.x + tt * t * p3.x
        let y = uu * u * p0.y + 3 * uu * t * c1.y + 3 * u * tt * c2.y + tt * t * p3.y
        return CGPoint(x: x, y: y)
    }

    private static func mix(_ a: CGPoint, _ b: CGPoint, _ t: CGFloat) -> CGPoint {
        CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t)
    }

    func split(at t: CGFloat) -> (left: CubicCurve, right: CubicCurve) {
        let p01 = Self.mix(p0, c1, t)
        let p12 = Self.mix(c1, c2, t)
        let p23 = Self.mix(c2, p3, t)
        let p012 = Self.mix(p01, p12, t)
        let p123 = Self.mix(p12, p23, t)
        let mid = Self.mix(p012, p123, t)
        return (
            CubicCurve(p0: p0, c1: p01, c2: p012, p3: mid),
            CubicCurve(p0: mid, c1: p123, c2: p23, p3: p3)
        )
    }

    func trimmed(from t0: CGFloat, to t1: CGFloat) -> CGPath {
        if t0 <= 0 && t1 >= 1 { return path() }
        if t0 <= 0 { return split(at: t1).left.path() }
        if t1 >= 1 { return split(at: t0).right.path() }
        let right = split(at: t0).right
        let localT = (t1 - t0) / (1 - t0)
        return right.split(at: localT).left.path()
    }
}

/// Pure-CoreGraphics stroke parameters.
private struct Stroke {
    let lineWidth: CGFloat
    var dash: [CGFloat] = []
    var dashPhase: CGFloat = 0
}

/// The drawing itself, in its own coordinates: the Mac from (14, 26), the
/// phone to its right, the folders to its left.
struct SetupPicture {
    struct Colors {
        let ink: CGColor
        let ghost: CGColor
        let fill: CGColor
        let accent: CGColor
        let solid: CGColor
    }

    /// Where the phone is, what is in view, and how much of each part
    /// shows, 0 to 1.
    struct State: Equatable {
        /// The stretch of the drawing in view: its middle and its width.
        struct View: Equatable {
            var middle: CGFloat
            var width: CGFloat

            /// The Mac and the phone beside it.
            static let pair = View(middle: 188, width: 392)
            /// The phone further off, the relay between.
            static let away = View(middle: 226, width: 468)
            /// The folders too.
            static let folders = View(middle: 130, width: 510)
        }

        var view = View.pair
        var phone: CGPoint
        var ghost: CGFloat = 0
        var link: CGFloat = 0
        var flowing: CGFloat = 0
        var broken: CGFloat = 0
        var paired: CGFloat = 0
        var relay: CGFloat = 0
        var relayFlowing: CGFloat = 0
        var folders: CGFloat = 0
        /// The agent's questions go to the phone.
        var asking: CGFloat = 0

        static func lerp(_ a: State, _ b: State, t: CGFloat) -> State {
            func m(_ x: CGFloat, _ y: CGFloat) -> CGFloat { x + (y - x) * t }
            return State(
                view: View(middle: m(a.view.middle, b.view.middle), width: m(a.view.width, b.view.width)),
                phone: CGPoint(x: m(a.phone.x, b.phone.x), y: m(a.phone.y, b.phone.y)),
                ghost: m(a.ghost, b.ghost),
                link: m(a.link, b.link),
                flowing: m(a.flowing, b.flowing),
                broken: m(a.broken, b.broken),
                paired: m(a.paired, b.paired),
                relay: m(a.relay, b.relay),
                relayFlowing: m(a.relayFlowing, b.relayFlowing),
                folders: m(a.folders, b.folders),
                asking: m(a.asking, b.asking)
            )
        }
    }

    let state: State
    let time: TimeInterval
    let colors: Colors

    private let line = Stroke(lineWidth: 1.6)
    private let dotted = Stroke(lineWidth: 1.6, dash: [2, 6])

    /// The dash a link moving along has, its phase running with time.
    private var flow: Stroke {
        Stroke(
            lineWidth: 1.6,
            dash: [2, 7],
            dashPhase: CGFloat(-18 * (time.truncatingRemainder(dividingBy: 1.1) / 1.1))
        )
    }

    func draw(in context: CGContext) {
        folders(context, alpha: 1)
        link(context, alpha: 1)
        relay(context, alpha: 1)
        mac(context, alpha: 1)
        phone(context, alpha: 1)
    }

    // MARK: Primitives

    private func color(_ base: CGColor, opacity: CGFloat) -> CGColor {
        base.copy(alpha: base.alpha * opacity) ?? base
    }

    private func fill(_ path: CGPath, with cgColor: CGColor, alpha: CGFloat, in context: CGContext) {
        guard alpha > 0 else { return }
        context.saveGState()
        context.setFillColor(color(cgColor, opacity: alpha))
        context.addPath(path)
        context.fillPath()
        context.restoreGState()
    }

    private func stroke(_ path: CGPath, with cgColor: CGColor, alpha: CGFloat, style: Stroke, in context: CGContext) {
        guard alpha > 0 else { return }
        context.saveGState()
        context.setStrokeColor(color(cgColor, opacity: alpha))
        context.setLineWidth(style.lineWidth)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        if !style.dash.isEmpty {
            context.setLineDash(phase: style.dashPhase, lengths: style.dash)
        }
        context.addPath(path)
        context.strokePath()
        context.restoreGState()
    }

    private func roundedRect(_ rect: CGRect, radius: CGFloat) -> CGPath {
        CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
    }

    private func bar(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) -> CGPath {
        let w = max(0, width)
        let r = min(height / 2, w / 2)
        return roundedRect(CGRect(x: x, y: y, width: w, height: height), radius: r)
    }

    private func dot(_ at: CGPoint, _ radius: CGFloat) -> CGPath {
        CGPath(
            ellipseIn: CGRect(x: at.x - radius, y: at.y - radius, width: 2 * radius, height: 2 * radius),
            transform: nil
        )
    }

    // MARK: Folders, fanning in from the left

    private func folders(_ context: CGContext, alpha: CGFloat) {
        let a = alpha * state.folders
        guard a > 0 else { return }
        context.saveGState()
        context.translateBy(x: (1 - state.folders) * 40, y: 0)
        for (x, y, turn) in [(-104.0, 42.0, -8.0), (-62.0, 80.0, 4.0), (-104.0, 118.0, -3.0)] {
            context.saveGState()
            context.translateBy(x: x, y: y)
            context.rotate(by: turn * .pi / 180)
            let shape = CGMutablePath()
            shape.move(to: CGPoint(x: 0, y: 4))
            shape.addQuadCurve(to: CGPoint(x: 4, y: 0), control: .zero)
            shape.addLine(to: CGPoint(x: 15, y: 0))
            shape.addLine(to: CGPoint(x: 19, y: 5))
            shape.addLine(to: CGPoint(x: 38, y: 5))
            shape.addQuadCurve(to: CGPoint(x: 42, y: 9), control: CGPoint(x: 42, y: 5))
            shape.addLine(to: CGPoint(x: 42, y: 27))
            shape.addQuadCurve(to: CGPoint(x: 38, y: 31), control: CGPoint(x: 42, y: 31))
            shape.addLine(to: CGPoint(x: 4, y: 31))
            shape.addQuadCurve(to: CGPoint(x: 0, y: 27), control: CGPoint(x: 0, y: 31))
            shape.closeSubpath()
            fill(shape, with: colors.fill, alpha: a, in: context)
            stroke(shape, with: colors.ink, alpha: a, style: line, in: context)

            let label = CGMutablePath()
            label.move(to: CGPoint(x: 8, y: 18))
            label.addLine(to: CGPoint(x: 22, y: 18))
            stroke(label, with: colors.ink, alpha: a * 0.6, style: line, in: context)
            context.restoreGState()
        }
        for (from, one, two, to) in [
            (CGPoint(x: -56, y: 54), CGPoint(x: -20, y: 54), CGPoint(x: -4, y: 78), CGPoint(x: 24, y: 82)),
            (CGPoint(x: -13, y: 96), CGPoint(x: 0, y: 95), CGPoint(x: 10, y: 93), CGPoint(x: 24, y: 93)),
            (CGPoint(x: -56, y: 132), CGPoint(x: -20, y: 132), CGPoint(x: -4, y: 108), CGPoint(x: 24, y: 104)),
        ] {
            let path = CGMutablePath()
            path.move(to: from)
            path.addCurve(to: to, control1: one, control2: two)
            stroke(path, with: colors.ink, alpha: a * 0.7, style: flow, in: context)
        }
        context.restoreGState()
    }

    // MARK: What passes between the two

    /// From the Mac to the phone beside it.
    private static let direct = CubicCurve(
        p0: CGPoint(x: 234, y: 110),
        c1: CGPoint(x: 256, y: 110),
        c2: CGPoint(x: 274, y: 112),
        p3: CGPoint(x: 296, y: 112)
    )

    /// From the Mac up to the relay, and from there to the phone.
    private static let toRelay = CubicCurve(
        p0: CGPoint(x: 234, y: 86),
        c1: CGPoint(x: 256, y: 50),
        c2: CGPoint(x: 268, y: 32),
        p3: CGPoint(x: 290, y: 32)
    )
    private static let fromRelay = CubicCurve(
        p0: CGPoint(x: 322, y: 32),
        c1: CGPoint(x: 350, y: 32),
        c2: CGPoint(x: 370, y: 48),
        p3: CGPoint(x: 386, y: 70)
    )

    /// Where the question is on its way to the phone, or its answer on the
    /// way back: 0 at the Mac, 1 at the phone.
    private var onItsWay: CGFloat? {
        guard let since = AgentAtWork.question(at: time) else { return nil }
        typealias Trip = AgentAtWork.Trip
        switch since {
        case Trip.leaves..<Trip.arrives:
            return AgentAtWork.glide((since - Trip.leaves) / (Trip.arrives - Trip.leaves))
        case Trip.answered..<Trip.returns:
            return 1 - AgentAtWork.glide((since - Trip.answered) / (Trip.returns - Trip.answered))
        default: return nil
        }
    }

    /// The question or its answer, `along` the curves, 0 to 1.
    private func traveller(_ context: CGContext, alpha: CGFloat, along curves: [CubicCurve]) {
        let a = alpha * state.asking
        guard a > 0, let along = onItsWay else { return }
        let leg = min(Int(along * CGFloat(curves.count)), curves.count - 1)
        let within = max(0.001, along * CGFloat(curves.count) - CGFloat(leg))
        let at = curves[leg].point(at: min(within, 1))
        fill(dot(at, 4), with: colors.accent, alpha: a, in: context)
    }

    private func link(_ context: CGContext, alpha: CGFloat) {
        let linkAlpha = alpha * state.link
        if linkAlpha > 0 {
            if state.flowing > 0.5 {
                stroke(Self.direct.path(), with: colors.accent, alpha: linkAlpha, style: flow, in: context)
            } else {
                stroke(Self.direct.path(), with: colors.ink, alpha: linkAlpha, style: line, in: context)
                traveller(context, alpha: linkAlpha, along: [Self.direct])
            }
        }
        let brokenAlpha = alpha * state.broken
        if brokenAlpha > 0 {
            stroke(Self.direct.trimmed(from: 0, to: 0.3), with: colors.ink, alpha: brokenAlpha, style: dotted, in: context)
            stroke(Self.direct.trimmed(from: 0.7, to: 1), with: colors.ink, alpha: brokenAlpha, style: dotted, in: context)
            let cross = CGMutablePath()
            cross.move(to: CGPoint(x: 260, y: 105))
            cross.addLine(to: CGPoint(x: 270, y: 117))
            cross.move(to: CGPoint(x: 270, y: 105))
            cross.addLine(to: CGPoint(x: 260, y: 117))
            stroke(cross, with: colors.ink, alpha: brokenAlpha * 0.7, style: line, in: context)
        }
        let pairedAlpha = alpha * state.paired
        if pairedAlpha > 0 {
            fill(dot(CGPoint(x: 265, y: 111), 9), with: colors.solid, alpha: pairedAlpha, in: context)
            let check = trimmedCheck(fraction: state.paired)
            stroke(check, with: colors.fill, alpha: pairedAlpha, style: Stroke(lineWidth: 1.9), in: context)
        }
    }

    private func trimmedCheck(fraction: CGFloat) -> CGPath {
        let p0 = CGPoint(x: 260.9, y: 111.3)
        let p1 = CGPoint(x: 263.7, y: 114.1)
        let p2 = CGPoint(x: 269.2, y: 108.2)
        let d1 = hypot(p1.x - p0.x, p1.y - p0.y)
        let d2 = hypot(p2.x - p1.x, p2.y - p1.y)
        let total = d1 + d2
        let target = min(max(fraction, 0), 1) * total
        let path = CGMutablePath()
        path.move(to: p0)
        if target <= d1 {
            let t = d1 > 0 ? target / d1 : 0
            path.addLine(to: CGPoint(x: p0.x + (p1.x - p0.x) * t, y: p0.y + (p1.y - p0.y) * t))
        } else {
            path.addLine(to: p1)
            let t = d2 > 0 ? (target - d1) / d2 : 0
            path.addLine(to: CGPoint(x: p1.x + (p2.x - p1.x) * t, y: p1.y + (p2.y - p1.y) * t))
        }
        return path
    }

    // MARK: The relay, up and between

    private func relay(_ context: CGContext, alpha: CGFloat) {
        let a = alpha * state.relay
        guard a > 0 else { return }
        for curve in [Self.toRelay, Self.fromRelay] {
            if state.relayFlowing > 0.5 {
                stroke(curve.path(), with: colors.accent, alpha: a, style: flow, in: context)
            } else {
                stroke(curve.path(), with: colors.ink, alpha: a, style: dotted, in: context)
            }
        }
        // Behind the padlock as it passes: the relay carries it sealed.
        traveller(context, alpha: a, along: [Self.toRelay, Self.fromRelay])
        let node = dot(CGPoint(x: 306, y: 32), 15)
        fill(node, with: colors.fill, alpha: a, in: context)
        stroke(node, with: colors.ink, alpha: a, style: line, in: context)

        let shackle = CGMutablePath()
        shackle.move(to: CGPoint(x: 301.7, y: 31))
        shackle.addLine(to: CGPoint(x: 301.7, y: 27.6))
        // In flipped coordinates (y down), increasing angle from pi through 3*pi/2 to 2*pi arches upward.
        shackle.addArc(
            center: CGPoint(x: 306, y: 27.6),
            radius: 4.3,
            startAngle: .pi,
            endAngle: 0,
            clockwise: false
        )
        shackle.addLine(to: CGPoint(x: 310.3, y: 31))
        stroke(shackle, with: colors.ink, alpha: a, style: line, in: context)

        let body = roundedRect(CGRect(x: 299, y: 31, width: 14, height: 10), radius: 2.4)
        stroke(body, with: colors.ink, alpha: a, style: line, in: context)
        fill(dot(CGPoint(x: 306, y: 36), 1.4), with: colors.ink, alpha: a, in: context)
    }

    // MARK: The Mac

    private func mac(_ context: CGContext, alpha: CGFloat) {
        let lid = roundedRect(CGRect(x: 30, y: 26, width: 202, height: 130), radius: 12)
        fill(lid, with: colors.fill, alpha: alpha, in: context)
        stroke(lid, with: colors.ink, alpha: alpha, style: line, in: context)
        let screen = roundedRect(CGRect(x: 40, y: 36, width: 182, height: 110), radius: 5)
        stroke(screen, with: colors.ink, alpha: alpha * 0.3, style: line, in: context)

        context.saveGState()
        context.addPath(roundedRect(CGRect(x: 42, y: 38, width: 178, height: 106), radius: 4))
        context.clip()
        for (placed, since, y) in AgentAtWork.shown(at: time) {
            let top = y + 139
            let rowAlpha = alpha * min(1, max(0, (top - 38) / 9))
            guard rowAlpha > 0 else { continue }
            show(placed, since: since, at: top, alpha: rowAlpha, in: context)
        }
        context.restoreGState()

        let base = CGMutablePath()
        base.move(to: CGPoint(x: 14, y: 162))
        base.addLine(to: CGPoint(x: 248, y: 162))
        base.addQuadCurve(to: CGPoint(x: 241, y: 169), control: CGPoint(x: 248, y: 169))
        base.addLine(to: CGPoint(x: 21, y: 169))
        base.addQuadCurve(to: CGPoint(x: 14, y: 162), control: CGPoint(x: 14, y: 169))
        base.closeSubpath()
        fill(base, with: colors.fill, alpha: alpha, in: context)
        stroke(base, with: colors.ink, alpha: alpha, style: line, in: context)

        let hinge = CGMutablePath()
        hinge.move(to: CGPoint(x: 118, y: 162))
        hinge.addLine(to: CGPoint(x: 144, y: 162))
        stroke(hinge, with: colors.ink, alpha: alpha * 0.6, style: line, in: context)
    }

    /// One thing the agent's feed holds, `since` it landed.
    private func show(_ placed: AgentAtWork.Placed, since: TimeInterval, at y: CGFloat, alpha: CGFloat, in context: CGContext) {
        let grown = AgentAtWork.ease(since / 0.5)
        switch placed.entry {
        case .prompt(let width):
            let promptRect = roundedRect(CGRect(x: 212 - width, y: y + 8, width: width, height: 11), radius: 5.5)
            fill(promptRect, with: colors.ink, alpha: alpha * 0.22 * AgentAtWork.ease(since / 0.35), in: context)
        case .step(let glyph, let width, let asks):
            let middle = CGPoint(x: 55, y: y + 4)
            fill(bar(63, y + 2.4, width * grown, 3.2), with: colors.ink, alpha: alpha * 0.5, in: context)
            let took = placed.done - placed.at
            let markAlpha = alpha * AgentAtWork.ease((since - took) / 0.35)
            if markAlpha > 0 {
                draw(glyph, at: middle, alpha: markAlpha, in: context)
            }
            guard since < took else { return }
            let pulse = CGFloat(0.675 + 0.325 * cos(time / 1.2 * 2 * .pi))
            let waiting = asks && since < AgentAtWork.Trip.returns ? state.asking : 0
            if alpha * (1 - waiting) > 0 {
                fill(dot(middle, 2.6), with: colors.ink, alpha: alpha * (1 - waiting) * pulse, in: context)
            }
            if alpha * waiting > 0 {
                let swelling = AgentAtWork.ease(since / 0.3)
                fill(dot(middle, 2.6 + 0.8 * swelling), with: colors.accent, alpha: alpha * waiting, in: context)
            }
        case .reply(let width):
            fill(bar(50, y, width * grown, 3.4), with: colors.ink, alpha: alpha * 0.75, in: context)
        }
    }

    private func draw(_ glyph: AgentAtWork.Glyph, at middle: CGPoint, alpha: CGFloat, in context: CGContext) {
        let path = CGMutablePath()
        let to = { (x: CGFloat, y: CGFloat) in CGPoint(x: middle.x + x, y: middle.y + y) }
        switch glyph {
        case .read:
            path.addLines(between: [to(-3, -3.5), to(1, -3.5), to(3, -1.5), to(3, 3.5), to(-3, 3.5)])
            path.closeSubpath()
        case .search:
            path.addPath(dot(to(-0.6, -0.6), 2.6))
            path.addLines(between: [to(1.4, 1.4), to(3.4, 3.4)])
        case .edit:
            path.addLines(between: [to(-3, 3), to(-2.4, 0.8), to(1.2, -2.8), to(2.8, -1.2), to(-0.8, 2.4)])
            path.closeSubpath()
        case .run:
            path.addLines(between: [to(-3, -2.5), to(-0.5, 0), to(-3, 2.5)])
            path.addLines(between: [to(0.5, 3), to(3.5, 3)])
        }
        stroke(path, with: colors.ink, alpha: alpha, style: Stroke(lineWidth: 1.1), in: context)
    }

    // MARK: The phone

    private func phone(_ context: CGContext, alpha: CGFloat) {
        context.saveGState()
        context.translateBy(x: state.phone.x, y: state.phone.y)
        let body = roundedRect(CGRect(x: 0, y: 0, width: 64, height: 118), radius: 14)

        let solidAlpha = alpha * (1 - state.ghost)
        if solidAlpha > 0 {
            fill(body, with: colors.fill, alpha: solidAlpha, in: context)
            stroke(body, with: colors.ink, alpha: solidAlpha, style: line, in: context)
            fill(bar(22, 6, 20, 4.5), with: colors.ink, alpha: solidAlpha * 0.7, in: context)
            for (y, width, opacity) in [(22.0, 46.0, 0.16), (35.0, 46.0, 0.16), (48.0, 30.0, 0.1)] {
                let row = roundedRect(CGRect(x: 9, y: y, width: width, height: 9), radius: 3)
                fill(row, with: colors.ink, alpha: solidAlpha * opacity, in: context)
            }
            question(context, alpha: solidAlpha)
        }

        let ghostAlpha = alpha * state.ghost
        if ghostAlpha > 0 {
            stroke(body, with: colors.ghost, alpha: ghostAlpha, style: Stroke(lineWidth: 1.6, dash: [3, 5]), in: context)
        }
        context.restoreGState()
    }

    /// The agent's question on the phone, and the tap that answers it.
    private func question(_ context: CGContext, alpha: CGFloat) {
        typealias Trip = AgentAtWork.Trip
        guard let since = AgentAtWork.question(at: time), since >= Trip.arrives else { return }
        let up = AgentAtWork.ease((since - Trip.arrives) / 0.35) - AgentAtWork.ease((since - Trip.answered) / 0.25)
        let cardAlpha = alpha * min(up, state.asking)
        guard cardAlpha > 0 else { return }

        context.saveGState()
        context.translateBy(x: 0, y: 6 * (1 - up))
        let sheet = roundedRect(CGRect(x: 7, y: 62, width: 50, height: 47), radius: 8)
        fill(sheet, with: colors.fill, alpha: cardAlpha, in: context)
        stroke(sheet, with: colors.ink, alpha: cardAlpha * 0.35, style: Stroke(lineWidth: 1), in: context)
        fill(dot(CGPoint(x: 16, y: 72), 4.4), with: colors.accent, alpha: cardAlpha, in: context)
        fill(bar(15.35, 69.4, 1.3, 3.4), with: colors.fill, alpha: cardAlpha, in: context)
        fill(dot(CGPoint(x: 16, y: 74.3), 0.8), with: colors.fill, alpha: cardAlpha, in: context)
        fill(bar(24, 70.2, 26, 3.6), with: colors.ink, alpha: cardAlpha * 0.6, in: context)
        fill(bar(12, 83, 40, 9), with: colors.solid, alpha: cardAlpha, in: context)
        fill(bar(12, 95, 40, 8), with: colors.ink, alpha: cardAlpha * 0.18, in: context)
        let tap = (since - Trip.tapped) / 0.4
        if (0..<1).contains(tap) {
            stroke(
                dot(CGPoint(x: 32, y: 87.5), 4 + 8 * AgentAtWork.ease(tap)),
                with: colors.accent,
                alpha: cardAlpha * CGFloat(1 - tap),
                style: Stroke(lineWidth: 1.4),
                in: context
            )
        }
        context.restoreGState()
    }
}
