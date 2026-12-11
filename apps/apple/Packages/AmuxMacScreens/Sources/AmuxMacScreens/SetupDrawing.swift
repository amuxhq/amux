import SwiftUI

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
public struct SetupDrawing: View {
    let scene: SetupScene
    /// Drawn at this moment of its motion and held there; nil moves.
    let moment: TimeInterval?
    @Environment(\.accessibilityReduceMotion) private var reducesMotion

    public init(scene: SetupScene, at moment: TimeInterval? = nil) {
        self.scene = scene
        self.moment = moment
    }

    /// The moment to hold where the drawing does not move: an answered
    /// prompt, with the next one's steps under way.
    public static let held: TimeInterval = AgentAtWork.settled

    public var body: some View {
        AnimatedPicture(state: state, colors: colors, moment: moment ?? (reducesMotion ? Self.held : nil))
            .aspectRatio(CGSize(width: 2, height: 1), contentMode: .fit)
            .animation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.7), value: scene)
            .accessibilityHidden(true)
    }

    private var colors: SetupPicture.Colors {
        SetupPicture.Colors(
            ink: Palette.textSecondary, ghost: Palette.textQuaternary, fill: Palette.content,
            accent: Palette.accent, solid: Palette.text)
    }

    /// Where each part is in the scene, as numbers that animate.
    var state: SetupPicture.State {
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

/// The drawing at a scene's numbers, or at numbers on the way between two
/// scenes while they animate; the rest moves with time.
private struct AnimatedPicture: View, @preconcurrency Animatable {
    var state: SetupPicture.State
    let colors: SetupPicture.Colors
    let moment: TimeInterval?

    var animatableData: SetupPicture.State.Numbers {
        get { state.animatableData }
        set { state.animatableData = newValue }
    }

    var body: some View {
        TimelineView(.animation(paused: moment != nil)) { timeline in
            let time = moment ?? timeline.date.timeIntervalSinceReferenceDate
            Canvas { context, size in
                let scale = size.width / state.view.width
                context.translateBy(x: size.width / 2, y: size.height / 2)
                context.scaleBy(x: scale, y: scale)
                context.translateBy(x: -state.view.middle, y: -89)
                SetupPicture(state: state, time: time, colors: colors).draw(in: &context)
            }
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

/// The drawing itself, in its own coordinates: the Mac from (14, 26), the
/// phone to its right, the folders to its left.
struct SetupPicture {
    struct Colors {
        let ink: Color
        let ghost: Color
        let fill: Color
        let accent: Color
        let solid: Color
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

        /// The state's numbers as one value SwiftUI can step between.
        struct Numbers: VectorArithmetic {
            var lanes: SIMD16<Double>

            static let zero = Numbers(lanes: .zero)
            static func + (a: Numbers, b: Numbers) -> Numbers { Numbers(lanes: a.lanes + b.lanes) }
            static func - (a: Numbers, b: Numbers) -> Numbers { Numbers(lanes: a.lanes - b.lanes) }
            mutating func scale(by by: Double) { lanes *= by }
            var magnitudeSquared: Double { (lanes * lanes).sum() }
        }

        private static let parts: [WritableKeyPath<State, CGFloat> & Sendable] = [
            \.view.middle, \.view.width, \.phone.x, \.phone.y, \.ghost, \.link, \.flowing, \.broken, \.paired,
            \.relay, \.relayFlowing, \.folders, \.asking,
        ]

        var animatableData: Numbers {
            get {
                var numbers = Numbers.zero
                for (lane, part) in Self.parts.enumerated() { numbers.lanes[lane] = self[keyPath: part] }
                return numbers
            }
            set {
                for (lane, part) in Self.parts.enumerated() { self[keyPath: part] = newValue.lanes[lane] }
            }
        }
    }

    let state: State
    let time: TimeInterval
    let colors: Colors

    private let line = StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round)

    /// The dash a link moving along has, its phase running with time.
    private var flow: StrokeStyle {
        StrokeStyle(
            lineWidth: 1.6, lineCap: .round, lineJoin: .round, dash: [2, 7],
            dashPhase: CGFloat(-18 * (time.truncatingRemainder(dividingBy: 1.1) / 1.1)))
    }

    private let dotted = StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round, dash: [2, 6])

    func draw(in context: inout GraphicsContext) {
        folders(context)
        link(context)
        relay(context)
        mac(context)
        phone(context)
    }

    /// `context` with everything in it at `opacity`; nil when that is none.
    private func faded(_ context: GraphicsContext, _ opacity: CGFloat) -> GraphicsContext? {
        guard opacity > 0 else { return nil }
        var layer = context
        layer.opacity *= opacity
        return layer
    }

    private func bar(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) -> Path {
        Path(roundedRect: CGRect(x: x, y: y, width: width, height: height), cornerRadius: height / 2)
    }

    private func dot(_ at: CGPoint, _ radius: CGFloat) -> Path {
        Path(ellipseIn: CGRect(x: at.x - radius, y: at.y - radius, width: 2 * radius, height: 2 * radius))
    }

    // MARK: Folders, fanning in from the left

    private func folders(_ context: GraphicsContext) {
        guard var layer = faded(context, state.folders) else { return }
        layer.translateBy(x: (1 - state.folders) * 40, y: 0)
        for (x, y, turn) in [(-104.0, 42.0, -8.0), (-62.0, 80.0, 4.0), (-104.0, 118.0, -3.0)] {
            var folder = layer
            folder.translateBy(x: x, y: y)
            folder.rotate(by: .degrees(turn))
            var shape = Path()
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
            folder.fill(shape, with: .color(colors.fill))
            folder.stroke(shape, with: .color(colors.ink), style: line)
            var label = Path()
            label.move(to: CGPoint(x: 8, y: 18))
            label.addLine(to: CGPoint(x: 22, y: 18))
            folder.stroke(label, with: .color(colors.ink.opacity(0.6)), style: line)
        }
        for (from, one, two, to) in [
            (CGPoint(x: -56, y: 54), CGPoint(x: -20, y: 54), CGPoint(x: -4, y: 78), CGPoint(x: 24, y: 82)),
            (CGPoint(x: -13, y: 96), CGPoint(x: 0, y: 95), CGPoint(x: 10, y: 93), CGPoint(x: 24, y: 93)),
            (CGPoint(x: -56, y: 132), CGPoint(x: -20, y: 132), CGPoint(x: -4, y: 108), CGPoint(x: 24, y: 104)),
        ] {
            var path = Path()
            path.move(to: from)
            path.addCurve(to: to, control1: one, control2: two)
            layer.stroke(path, with: .color(colors.ink.opacity(0.7)), style: flow)
        }
    }

    // MARK: What passes between the two

    /// From the Mac to the phone beside it.
    private static let direct: Path = {
        var path = Path()
        path.move(to: CGPoint(x: 234, y: 110))
        path.addCurve(to: CGPoint(x: 296, y: 112), control1: CGPoint(x: 256, y: 110), control2: CGPoint(x: 274, y: 112))
        return path
    }()

    /// From the Mac up to the relay, and from there to the phone.
    private static let toRelay: Path = {
        var path = Path()
        path.move(to: CGPoint(x: 234, y: 86))
        path.addCurve(to: CGPoint(x: 290, y: 32), control1: CGPoint(x: 256, y: 50), control2: CGPoint(x: 268, y: 32))
        return path
    }()
    private static let fromRelay: Path = {
        var path = Path()
        path.move(to: CGPoint(x: 322, y: 32))
        path.addCurve(to: CGPoint(x: 386, y: 70), control1: CGPoint(x: 350, y: 32), control2: CGPoint(x: 370, y: 48))
        return path
    }()

    /// Where the question is on its way to the phone, or its answer on the
    /// way back: 0 at the Mac, 1 at the phone.
    private var onItsWay: CGFloat? {
        guard let since = AgentAtWork.question(at: time) else { return nil }
        typealias Trip = AgentAtWork.Trip
        switch since {
        case Trip.leaves..<Trip.arrives: return AgentAtWork.glide((since - Trip.leaves) / (Trip.arrives - Trip.leaves))
        case Trip.answered..<Trip.returns:
            return 1 - AgentAtWork.glide((since - Trip.answered) / (Trip.returns - Trip.answered))
        default: return nil
        }
    }

    /// The question or its answer, `along` the paths, 0 to 1.
    private func traveller(_ context: GraphicsContext, along paths: [Path]) {
        guard let along = onItsWay, let layer = faded(context, state.asking) else { return }
        let leg = min(Int(along * CGFloat(paths.count)), paths.count - 1)
        let within = along * CGFloat(paths.count) - CGFloat(leg)
        let path = paths[leg]
        guard let at = path.trimmedPath(from: 0, to: max(within, 0.001)).currentPoint else { return }
        layer.fill(dot(at, 4), with: .color(colors.accent))
    }

    private func link(_ context: GraphicsContext) {
        if let layer = faded(context, state.link) {
            if state.flowing > 0.5 {
                layer.stroke(Self.direct, with: .color(colors.accent), style: flow)
            } else {
                layer.stroke(Self.direct, with: .color(colors.ink), style: line)
                traveller(layer, along: [Self.direct])
            }
        }
        if let layer = faded(context, state.broken) {
            layer.stroke(Self.direct.trimmedPath(from: 0, to: 0.3), with: .color(colors.ink), style: dotted)
            layer.stroke(Self.direct.trimmedPath(from: 0.7, to: 1), with: .color(colors.ink), style: dotted)
            var cross = Path()
            cross.move(to: CGPoint(x: 260, y: 105))
            cross.addLine(to: CGPoint(x: 270, y: 117))
            cross.move(to: CGPoint(x: 270, y: 105))
            cross.addLine(to: CGPoint(x: 260, y: 117))
            layer.stroke(cross, with: .color(colors.ink.opacity(0.7)), style: line)
        }
        if let layer = faded(context, state.paired) {
            layer.fill(dot(CGPoint(x: 265, y: 111), 9), with: .color(colors.solid))
            var check = Path()
            check.move(to: CGPoint(x: 260.9, y: 111.3))
            check.addLine(to: CGPoint(x: 263.7, y: 114.1))
            check.addLine(to: CGPoint(x: 269.2, y: 108.2))
            layer.stroke(
                check.trimmedPath(from: 0, to: state.paired), with: .color(colors.fill),
                style: StrokeStyle(lineWidth: 1.9, lineCap: .round, lineJoin: .round))
        }
    }

    // MARK: The relay, up and between

    private func relay(_ context: GraphicsContext) {
        guard let layer = faded(context, state.relay) else { return }
        for path in [Self.toRelay, Self.fromRelay] {
            if state.relayFlowing > 0.5 {
                layer.stroke(path, with: .color(colors.accent), style: flow)
            } else {
                layer.stroke(path, with: .color(colors.ink), style: dotted)
            }
        }
        // Behind the padlock as it passes: the relay carries it sealed.
        traveller(layer, along: [Self.toRelay, Self.fromRelay])
        let node = dot(CGPoint(x: 306, y: 32), 15)
        layer.fill(node, with: .color(colors.fill))
        layer.stroke(node, with: .color(colors.ink), style: line)
        var shackle = Path()
        shackle.move(to: CGPoint(x: 301.7, y: 31))
        shackle.addLine(to: CGPoint(x: 301.7, y: 27.6))
        shackle.addArc(
            center: CGPoint(x: 306, y: 27.6), radius: 4.3, startAngle: .degrees(180), endAngle: .degrees(0),
            clockwise: false)
        shackle.addLine(to: CGPoint(x: 310.3, y: 31))
        layer.stroke(shackle, with: .color(colors.ink), style: line)
        let body = Path(roundedRect: CGRect(x: 299, y: 31, width: 14, height: 10), cornerRadius: 2.4)
        layer.stroke(body, with: .color(colors.ink), style: line)
        layer.fill(dot(CGPoint(x: 306, y: 36), 1.4), with: .color(colors.ink))
    }

    // MARK: The Mac

    private func mac(_ context: GraphicsContext) {
        let lid = Path(roundedRect: CGRect(x: 30, y: 26, width: 202, height: 130), cornerRadius: 12)
        context.fill(lid, with: .color(colors.fill))
        context.stroke(lid, with: .color(colors.ink), style: line)
        let screen = Path(roundedRect: CGRect(x: 40, y: 36, width: 182, height: 110), cornerRadius: 5)
        context.stroke(screen, with: .color(colors.ink.opacity(0.3)), style: line)
        var feed = context
        feed.clip(to: Path(roundedRect: CGRect(x: 42, y: 38, width: 178, height: 106), cornerRadius: 4))
        for (placed, since, y) in AgentAtWork.shown(at: time) {
            // Gone by the time it meets the top edge, which would cut it
            // through.
            let top = y + 139
            guard let row = faded(feed, min(1, max(0, (top - 38) / 9))) else { continue }
            show(placed, since: since, at: top, in: row)
        }

        var base = Path()
        base.move(to: CGPoint(x: 14, y: 162))
        base.addLine(to: CGPoint(x: 248, y: 162))
        base.addQuadCurve(to: CGPoint(x: 241, y: 169), control: CGPoint(x: 248, y: 169))
        base.addLine(to: CGPoint(x: 21, y: 169))
        base.addQuadCurve(to: CGPoint(x: 14, y: 162), control: CGPoint(x: 14, y: 169))
        base.closeSubpath()
        context.fill(base, with: .color(colors.fill))
        context.stroke(base, with: .color(colors.ink), style: line)
        var hinge = Path()
        hinge.move(to: CGPoint(x: 118, y: 162))
        hinge.addLine(to: CGPoint(x: 144, y: 162))
        context.stroke(hinge, with: .color(colors.ink.opacity(0.6)), style: line)
    }

    /// One thing the agent's feed holds, `since` it landed.
    private func show(_ placed: AgentAtWork.Placed, since: TimeInterval, at y: CGFloat, in feed: GraphicsContext) {
        let grown = AgentAtWork.ease(since / 0.5)
        switch placed.entry {
        case .prompt(let width):
            // The person's, at the right.
            feed.fill(
                Path(roundedRect: CGRect(x: 212 - width, y: y + 8, width: width, height: 11), cornerRadius: 5.5),
                with: .color(colors.ink.opacity(0.22 * Double(AgentAtWork.ease(since / 0.35)))))
        case .step(let glyph, let width, let asks):
            let middle = CGPoint(x: 55, y: y + 4)
            feed.fill(bar(63, y + 2.4, width * grown, 3.2), with: .color(colors.ink.opacity(0.5)))
            let took = placed.done - placed.at
            // What it did, once the dot has gone on to the next.
            if let mark = faded(feed, AgentAtWork.ease((since - took) / 0.35)) {
                draw(glyph, at: middle, in: mark)
            }
            guard since < took else { return }
            let pulse = 0.675 + 0.325 * cos(time / 1.2 * 2 * .pi)
            let waiting = asks && since < AgentAtWork.Trip.returns ? state.asking : 0
            if let ink = faded(feed, 1 - waiting) {
                ink.fill(dot(middle, 2.6), with: .color(colors.ink.opacity(pulse)))
            }
            if let asked = faded(feed, waiting) {
                let swelling = AgentAtWork.ease(since / 0.3)
                asked.fill(dot(middle, 2.6 + 0.8 * swelling), with: .color(colors.accent))
            }
        case .reply(let width):
            feed.fill(bar(50, y, width * grown, 3.4), with: .color(colors.ink.opacity(0.75)))
        }
    }

    private func draw(_ glyph: AgentAtWork.Glyph, at middle: CGPoint, in context: GraphicsContext) {
        var path = Path()
        let to = { (x: CGFloat, y: CGFloat) in CGPoint(x: middle.x + x, y: middle.y + y) }
        switch glyph {
        case .read:
            path.addLines([to(-3, -3.5), to(1, -3.5), to(3, -1.5), to(3, 3.5), to(-3, 3.5)])
            path.closeSubpath()
        case .search:
            path.addPath(dot(to(-0.6, -0.6), 2.6))
            path.addLines([to(1.4, 1.4), to(3.4, 3.4)])
        case .edit:
            path.addLines([to(-3, 3), to(-2.4, 0.8), to(1.2, -2.8), to(2.8, -1.2), to(-0.8, 2.4)])
            path.closeSubpath()
        case .run:
            path.addLines([to(-3, -2.5), to(-0.5, 0), to(-3, 2.5)])
            path.addLines([to(0.5, 3), to(3.5, 3)])
        }
        context.stroke(
            path, with: .color(colors.ink), style: StrokeStyle(lineWidth: 1.1, lineCap: .round, lineJoin: .round))
    }

    // MARK: The phone

    private func phone(_ context: GraphicsContext) {
        var phone = context
        phone.translateBy(x: state.phone.x, y: state.phone.y)
        let body = Path(roundedRect: CGRect(x: 0, y: 0, width: 64, height: 118), cornerRadius: 14)
        if let solid = faded(phone, 1 - state.ghost) {
            solid.fill(body, with: .color(colors.fill))
            solid.stroke(body, with: .color(colors.ink), style: line)
            solid.fill(bar(22, 6, 20, 4.5), with: .color(colors.ink.opacity(0.7)))
            for (y, width, opacity) in [(22.0, 46.0, 0.16), (35.0, 46.0, 0.16), (48.0, 30.0, 0.1)] {
                solid.fill(
                    Path(roundedRect: CGRect(x: 9, y: y, width: width, height: 9), cornerRadius: 3),
                    with: .color(colors.ink.opacity(opacity)))
            }
            question(solid)
        }
        if let ghost = faded(phone, state.ghost) {
            ghost.stroke(
                body, with: .color(colors.ghost),
                style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round, dash: [3, 5]))
        }
    }

    /// The agent's question on the phone, and the tap that answers it.
    private func question(_ phone: GraphicsContext) {
        typealias Trip = AgentAtWork.Trip
        guard let since = AgentAtWork.question(at: time), since >= Trip.arrives else { return }
        let up = AgentAtWork.ease((since - Trip.arrives) / 0.35) - AgentAtWork.ease((since - Trip.answered) / 0.25)
        guard var card = faded(phone, min(up, state.asking)) else { return }
        card.translateBy(x: 0, y: 6 * (1 - up))
        let sheet = Path(roundedRect: CGRect(x: 7, y: 62, width: 50, height: 47), cornerRadius: 8)
        card.fill(sheet, with: .color(colors.fill))
        card.stroke(sheet, with: .color(colors.ink.opacity(0.35)), lineWidth: 1)
        card.fill(dot(CGPoint(x: 16, y: 72), 4.4), with: .color(colors.accent))
        card.fill(bar(15.35, 69.4, 1.3, 3.4), with: .color(colors.fill))
        card.fill(dot(CGPoint(x: 16, y: 74.3), 0.8), with: .color(colors.fill))
        card.fill(bar(24, 70.2, 26, 3.6), with: .color(colors.ink.opacity(0.6)))
        card.fill(bar(12, 83, 40, 9), with: .color(colors.solid))
        card.fill(bar(12, 95, 40, 8), with: .color(colors.ink.opacity(0.18)))
        let tap = (since - Trip.tapped) / 0.4
        if (0..<1).contains(tap) {
            card.stroke(
                dot(CGPoint(x: 32, y: 87.5), 4 + 8 * AgentAtWork.ease(tap)),
                with: .color(colors.accent.opacity(1 - tap)), lineWidth: 1.4)
        }
    }
}
