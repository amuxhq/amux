import SwiftUI

/// What setup's drawing shows: one scene for each moment of the run.
public enum SetupScene: Equatable, Sendable {
    /// The Mac with an agent at work, the phone's place drawn faint.
    case welcome
    /// The phone beside the Mac, the link between them moving.
    case pair
    /// The link broken: the phone could not reach the Mac.
    case pairHelp
    /// The link solid and checked.
    case paired
    /// The phone away, the link going through the relay's padlock.
    case signIn
    /// The phone pairing through the relay, the link moving.
    case pairAccount
    /// Folders fanning in to the Mac, the phone still linked.
    case repositories
}

/// Setup's one line drawing: the Mac stays put with an agent at work on
/// its screen; the phone arrives, links, moves away behind the relay, and
/// folders fan in. Each scene moves the parts rather than cutting, and
/// only live motion (the link being made, a line being typed) moves on
/// its own; blue is kept for that motion.
public struct SetupDrawing: View {
    let scene: SetupScene
    /// Drawn without its live motion: an empty list's picture, which sits
    /// on screen for as long as the list stays empty.
    let still: Bool
    @Environment(\.accessibilityReduceMotion) private var reducesMotion

    public init(scene: SetupScene, still: Bool = false) {
        self.scene = scene
        self.still = still
    }

    /// The drawing's own space: the prototype's view box, (144, 6) to
    /// (596, 182).
    static let size = CGSize(width: 452, height: 176)
    static let origin = CGPoint(x: 144, y: 6)

    public var body: some View {
        AnimatedPicture(state: state, colors: colors, still: still || reducesMotion)
            .aspectRatio(Self.size, contentMode: .fit)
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
        switch scene {
        case .welcome: SetupPicture.State(phone: CGPoint(x: 470, y: 52), ghost: 1)
        case .pair: SetupPicture.State(phone: CGPoint(x: 452, y: 52), link: 1, flowing: 1)
        case .pairHelp: SetupPicture.State(phone: CGPoint(x: 452, y: 52), broken: 1)
        case .paired: SetupPicture.State(phone: CGPoint(x: 452, y: 52), link: 1, paired: 1)
        case .signIn: SetupPicture.State(phone: CGPoint(x: 540, y: 62), relay: 1)
        case .pairAccount: SetupPicture.State(phone: CGPoint(x: 540, y: 62), relay: 1, relayFlowing: 1)
        case .repositories: SetupPicture.State(phone: CGPoint(x: 452, y: 52), link: 1, paired: 1, folders: 1)
        }
    }
}

/// The drawing at a scene's numbers, or at numbers on the way between two
/// scenes while they animate; the link and the typing move with time.
private struct AnimatedPicture: View, @preconcurrency Animatable {
    var state: SetupPicture.State
    let colors: SetupPicture.Colors
    let still: Bool

    var animatableData: SetupPicture.State.AnimatableData {
        get { state.animatableData }
        set { state.animatableData = newValue }
    }

    var body: some View {
        TimelineView(.animation(paused: still)) { timeline in
            let time = still ? 0 : timeline.date.timeIntervalSinceReferenceDate
            Canvas { context, size in
                let box = SetupDrawing.size
                let scale = min(size.width / box.width, size.height / box.height)
                context.translateBy(
                    x: (size.width - box.width * scale) / 2, y: (size.height - box.height * scale) / 2)
                context.scaleBy(x: scale, y: scale)
                context.translateBy(x: -SetupDrawing.origin.x, y: -SetupDrawing.origin.y)
                SetupPicture(state: state, time: time, colors: colors).draw(in: &context)
            }
        }
    }
}

/// The drawing itself, in the view box's coordinates.
struct SetupPicture {
    struct Colors {
        let ink: Color
        let ghost: Color
        let fill: Color
        let accent: Color
        let solid: Color
    }

    /// Where the phone is, and how much of each part shows, 0 to 1.
    struct State: Equatable {
        var phone: CGPoint
        var ghost: CGFloat = 0
        var link: CGFloat = 0
        var flowing: CGFloat = 0
        var broken: CGFloat = 0
        var paired: CGFloat = 0
        var relay: CGFloat = 0
        var relayFlowing: CGFloat = 0
        var folders: CGFloat = 0

        typealias AnimatableData = AnimatablePair<
            AnimatablePair<AnimatablePair<CGFloat, CGFloat>, AnimatablePair<CGFloat, CGFloat>>,
            AnimatablePair<
                AnimatablePair<CGFloat, CGFloat>,
                AnimatablePair<AnimatablePair<CGFloat, CGFloat>, AnimatablePair<CGFloat, CGFloat>>
            >
        >

        var animatableData: AnimatableData {
            get {
                AnimatablePair(
                    AnimatablePair(AnimatablePair(phone.x, phone.y), AnimatablePair(ghost, link)),
                    AnimatablePair(
                        AnimatablePair(flowing, broken),
                        AnimatablePair(AnimatablePair(paired, relay), AnimatablePair(relayFlowing, folders))))
            }
            set {
                phone = CGPoint(x: newValue.first.first.first, y: newValue.first.first.second)
                ghost = newValue.first.second.first
                link = newValue.first.second.second
                flowing = newValue.second.first.first
                broken = newValue.second.first.second
                paired = newValue.second.second.first.first
                relay = newValue.second.second.first.second
                relayFlowing = newValue.second.second.second.first
                folders = newValue.second.second.second.second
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
        folders(&context)
        relay(&context)
        mac(&context)
        link(&context)
        phone(&context)
    }

    // MARK: Folders, fanning in from the left

    private func folders(_ context: inout GraphicsContext) {
        guard state.folders > 0 else { return }
        var layer = context
        layer.opacity = state.folders
        layer.translateBy(x: (1 - state.folders) * 40, y: 0)
        for (x, y, turn) in [(150.0, 70.0, -8.0), (188.0, 104.0, 4.0), (150.0, 136.0, -3.0)] {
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
        let paths: [(CGPoint, CGPoint, CGPoint, CGPoint)] = [
            (CGPoint(x: 198, y: 84), CGPoint(x: 230, y: 84), CGPoint(x: 240, y: 96), CGPoint(x: 262, y: 98)),
            (CGPoint(x: 236, y: 120), CGPoint(x: 248, y: 118), CGPoint(x: 252, y: 110), CGPoint(x: 262, y: 108)),
            (CGPoint(x: 198, y: 150), CGPoint(x: 230, y: 150), CGPoint(x: 240, y: 122), CGPoint(x: 262, y: 116)),
        ]
        for (from, one, two, to) in paths {
            var path = Path()
            path.move(to: from)
            path.addCurve(to: to, control1: one, control2: two)
            layer.stroke(path, with: .color(colors.ink.opacity(0.7)), style: flow)
        }
    }

    // MARK: The relay, up and between

    private func relay(_ context: inout GraphicsContext) {
        guard state.relay > 0 else { return }
        var layer = context
        layer.opacity = state.relay
        let node = Path(ellipseIn: CGRect(x: 457, y: 21, width: 26, height: 26))
        layer.fill(node, with: .color(colors.fill))
        layer.stroke(node, with: .color(colors.ink), style: line)
        var shackle = Path()
        shackle.move(to: CGPoint(x: 466, y: 33))
        shackle.addLine(to: CGPoint(x: 466, y: 29.8))
        shackle.addArc(center: CGPoint(x: 470, y: 29.8), radius: 4, startAngle: .degrees(180), endAngle: .degrees(0), clockwise: false)
        shackle.addLine(to: CGPoint(x: 474, y: 33))
        layer.stroke(shackle, with: .color(colors.ink), style: line)
        let body = Path(roundedRect: CGRect(x: 463.5, y: 33, width: 13, height: 9.5), cornerRadius: 2.2)
        layer.stroke(body, with: .color(colors.ink), style: line)
        layer.fill(Path(ellipseIn: CGRect(x: 468.7, y: 36.3, width: 2.6, height: 2.6)), with: .color(colors.ink))

        var toRelay = Path()
        toRelay.move(to: CGPoint(x: 384, y: 86))
        toRelay.addCurve(to: CGPoint(x: 456, y: 34), control1: CGPoint(x: 410, y: 40), control2: CGPoint(x: 438, y: 34))
        var toPhone = Path()
        toPhone.move(to: CGPoint(x: 484, y: 34))
        toPhone.addCurve(to: CGPoint(x: 548, y: 70), control1: CGPoint(x: 510, y: 34), control2: CGPoint(x: 530, y: 50))
        for path in [toRelay, toPhone] {
            if state.relayFlowing > 0.5 {
                layer.stroke(path, with: .color(colors.accent), style: flow)
            } else {
                layer.stroke(path, with: .color(colors.ink), style: dotted)
            }
        }
    }

    // MARK: The Mac, an agent at work on its screen

    private func mac(_ context: inout GraphicsContext) {
        var mac = context
        mac.translateBy(x: 266, y: 46)
        let lid = Path(roundedRect: CGRect(x: 0, y: 0, width: 120, height: 82), cornerRadius: 9)
        mac.fill(lid, with: .color(colors.fill))
        mac.stroke(lid, with: .color(colors.ink), style: line)
        let screen = Path(roundedRect: CGRect(x: 9, y: 9, width: 102, height: 64), cornerRadius: 4)
        mac.stroke(screen, with: .color(colors.ink.opacity(0.35)), style: line)
        // Two lines being written, one waiting.
        let typing = { (delay: Double) -> CGFloat in
            let phase = ((time - delay) / 2.6).truncatingRemainder(dividingBy: 1)
            return CGFloat(0.2 + 0.8 * (0.5 - 0.5 * cos(phase * 2 * .pi)))
        }
        let rows: [(CGFloat, CGFloat, Double, CGFloat)] = [
            (24, 58 * typing(0), 0.8, 0.55),
            (40, 44 * typing(0.5), 0.8, 0.55),
            (56, 30, 0.35, 0.3),
        ]
        for (y, width, dot, bar) in rows {
            mac.fill(Path(ellipseIn: CGRect(x: 19, y: y - 3, width: 6, height: 6)), with: .color(colors.ink.opacity(dot)))
            mac.fill(
                Path(roundedRect: CGRect(x: 30, y: y - 1.5, width: width, height: 3), cornerRadius: 1.5),
                with: .color(colors.ink.opacity(bar)))
        }
        var base = Path()
        base.move(to: CGPoint(x: -14, y: 88))
        base.addLine(to: CGPoint(x: 134, y: 88))
        base.addQuadCurve(to: CGPoint(x: 128, y: 94), control: CGPoint(x: 134, y: 94))
        base.addLine(to: CGPoint(x: -8, y: 94))
        base.addQuadCurve(to: CGPoint(x: -14, y: 88), control: CGPoint(x: -14, y: 94))
        base.closeSubpath()
        mac.fill(base, with: .color(colors.fill))
        mac.stroke(base, with: .color(colors.ink), style: line)
        var hinge = Path()
        hinge.move(to: CGPoint(x: 48, y: 88))
        hinge.addLine(to: CGPoint(x: 72, y: 88))
        mac.stroke(hinge, with: .color(colors.ink.opacity(0.6)), style: line)
    }

    // MARK: The link from the Mac to the phone

    private func link(_ context: inout GraphicsContext) {
        var path = Path()
        path.move(to: CGPoint(x: 386, y: 104))
        path.addCurve(to: CGPoint(x: 446, y: 106), control1: CGPoint(x: 410, y: 104), control2: CGPoint(x: 420, y: 106))
        if state.link > 0 {
            var layer = context
            layer.opacity = state.link
            if state.flowing > 0.5 {
                layer.stroke(path, with: .color(colors.accent), style: flow)
            } else {
                layer.stroke(path, with: .color(colors.ink), style: line)
            }
        }
        if state.broken > 0 {
            var layer = context
            layer.opacity = state.broken
            var near = Path()
            near.move(to: CGPoint(x: 386, y: 104))
            near.addCurve(to: CGPoint(x: 410, y: 105), control1: CGPoint(x: 400, y: 104), control2: CGPoint(x: 406, y: 105))
            var far = Path()
            far.move(to: CGPoint(x: 432, y: 106))
            far.addCurve(to: CGPoint(x: 446, y: 106), control1: CGPoint(x: 438, y: 106), control2: CGPoint(x: 442, y: 106))
            layer.stroke(near, with: .color(colors.ink), style: dotted)
            layer.stroke(far, with: .color(colors.ink), style: dotted)
            var cross = Path()
            cross.move(to: CGPoint(x: 416, y: 99))
            cross.addLine(to: CGPoint(x: 426, y: 111))
            cross.move(to: CGPoint(x: 426, y: 99))
            cross.addLine(to: CGPoint(x: 416, y: 111))
            layer.stroke(cross, with: .color(colors.ink.opacity(0.7)), style: line)
        }
        if state.paired > 0 {
            var layer = context
            layer.opacity = state.paired
            layer.fill(Path(ellipseIn: CGRect(x: 406, y: 95, width: 20, height: 20)), with: .color(colors.solid))
            var check = Path()
            check.move(to: CGPoint(x: 411.5, y: 105.3))
            check.addLine(to: CGPoint(x: 414.5, y: 108.3))
            check.addLine(to: CGPoint(x: 420.5, y: 102))
            layer.stroke(
                check.trimmedPath(from: 0, to: state.paired), with: .color(colors.fill),
                style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
        }
    }

    // MARK: The phone

    private func phone(_ context: inout GraphicsContext) {
        var phone = context
        phone.translateBy(x: state.phone.x, y: state.phone.y)
        let body = Path(roundedRect: CGRect(x: 0, y: 0, width: 50, height: 94), cornerRadius: 11)
        if state.ghost < 1 {
            var solid = phone
            solid.opacity = 1 - state.ghost
            solid.fill(body, with: .color(colors.fill))
            solid.stroke(body, with: .color(colors.ink), style: line)
            solid.fill(Path(roundedRect: CGRect(x: 18, y: 5, width: 14, height: 3.5), cornerRadius: 1.75), with: .color(colors.ink.opacity(0.7)))
            for (y, width, opacity) in [(22.0, 32.0, 0.18), (37.0, 32.0, 0.18), (52.0, 22.0, 0.12)] {
                solid.fill(
                    Path(roundedRect: CGRect(x: 9, y: y, width: width, height: 10), cornerRadius: 3),
                    with: .color(colors.ink.opacity(opacity)))
            }
        }
        if state.ghost > 0 {
            var ghost = phone
            ghost.opacity = state.ghost
            ghost.stroke(
                body, with: .color(colors.ghost),
                style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round, dash: [3, 5]))
        }
    }
}
