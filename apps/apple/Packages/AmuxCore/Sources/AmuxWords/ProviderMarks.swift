import CoreGraphics
import Foundation

/// The marks of the agent programs the apps carry one for, by the id a host
/// lists the program by, fitted to a 24-point square with how each is
/// coloured. Every Apple client draws them from here and Android from a
/// copy of the same data, so a mark is the same wherever an agent is named.
///
/// Sources and licences are in `ProviderMarks-NOTICE.txt` beside this file.
/// Any other agent, a person's own among them, is named in its mark's
/// place, never given one made up for it.
public enum ProviderMarks {
    /// The side of the square the paths are drawn in.
    public static let side: CGFloat = 24

    /// Whether the apps carry `provider`'s mark.
    public static func has(_ provider: String) -> Bool { source(provider) != nil }

    /// The colour a mark is filled with where its provider is chosen or
    /// named, as 0xRRGGBB, when it has one people know it by: Claude's
    /// terracotta. Codex's and Grok's are drawn in ink, Antigravity's in its
    /// own colours (`spotted`).
    public static func brand(_ provider: String) -> UInt32? {
        source(provider)?.brand
    }

    /// Whether the mark is painted in colours of its own rather than one
    /// fill, so it is never drawn as a template.
    public static func spotted(_ provider: String) -> Bool { !(source(provider)?.spots.isEmpty ?? true) }

    /// `provider`'s mark in the 24-point square, parsed once and kept, and
    /// whether it fills by the even-odd rule; nil when the apps carry none.
    public static func path(_ provider: String) -> (path: CGPath, evenOdd: Bool)? {
        parsed(provider)?.outline
    }

    /// Draws `provider`'s mark into a `side`-point square at the context's
    /// origin, y down: its colours if it has its own, otherwise its brand
    /// colour or `ink`, and a second shape in a lighter `ink` where the mark
    /// has two tones. False, drawing nothing, when the apps carry no mark.
    @discardableResult
    public static func draw(_ provider: String, in context: CGContext, side drawn: CGFloat, ink: CGColor) -> Bool {
        guard let mark = source(provider), let shapes = parsed(provider) else { return false }
        context.saveGState()
        defer { context.restoreGState() }
        context.scaleBy(x: drawn / side, y: drawn / side)
        let rule: CGPathFillRule = shapes.outline.evenOdd ? .evenOdd : .winding
        context.addPath(shapes.outline.path)
        if mark.spots.isEmpty {
            context.setFillColor(mark.brand.map(color) ?? ink)
            context.fillPath(using: rule)
        } else {
            // Soft spots of colour inside the outline, each solid at its
            // middle and fading out over twice its blur past its edge, as
            // the blurred shapes they are taken from do.
            context.saveGState()
            context.clip(using: rule)
            let fit = fitting(mark.box)
            for spot in mark.spots {
                let centre = CGPoint(x: spot.x, y: spot.y).applying(fit)
                let outer = (spot.radius + 2 * spot.blur) * fit.a
                let inner = max(0, spot.radius - 2 * spot.blur) * fit.a
                let (r, g, b) = channels(spot.rgb)
                guard
                    let gradient = CGGradient(
                        colorSpace: sRGB,
                        colorComponents: [r, g, b, 1, r, g, b, 0.5, r, g, b, 0],
                        locations: [inner / outer, spot.radius * fit.a / outer, 1], count: 3)
                else { continue }
                context.drawRadialGradient(
                    gradient, startCenter: centre, startRadius: 0, endCenter: centre, endRadius: outer, options: [])
            }
            context.restoreGState()
        }
        if let second = shapes.second {
            context.addPath(second)
            context.setFillColor(ink.copy(alpha: ink.alpha * 0.35) ?? ink)
            context.fillPath()
        }
        return true
    }

    private static let sRGB = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()

    private static func channels(_ rgb: UInt32) -> (CGFloat, CGFloat, CGFloat) {
        (CGFloat((rgb >> 16) & 0xFF) / 255, CGFloat((rgb >> 8) & 0xFF) / 255, CGFloat(rgb & 0xFF) / 255)
    }

    private static func color(_ rgb: UInt32) -> CGColor {
        let (r, g, b) = channels(rgb)
        return CGColor(colorSpace: sRGB, components: [r, g, b, 1]) ?? CGColor(gray: 0, alpha: 1)
    }

    /// The transform that fits a mark drawn in `box` into the 24-point
    /// square, centred, keeping its proportions.
    private static func fitting(_ box: CGRect) -> CGAffineTransform {
        let scale = side / max(box.width, box.height)
        return CGAffineTransform(
            translationX: (side - box.width * scale) / 2 - box.minX * scale,
            y: (side - box.height * scale) / 2 - box.minY * scale
        ).scaledBy(x: scale, y: scale)
    }

    private struct Shapes {
        let outline: (path: CGPath, evenOdd: Bool)
        let second: CGPath?
    }

    private static func parsed(_ provider: String) -> Shapes? {
        lock.lock()
        defer { lock.unlock() }
        if let kept = kept[provider] { return kept }
        guard let mark = source(provider) else { return nil }
        var fit = fitting(mark.box)
        let outline = SVGPath.parse(mark.d)
        let made = Shapes(
            outline: (outline.copy(using: &fit) ?? outline, mark.evenOdd),
            second: mark.second.map { SVGPath.parse($0) }.map { $0.copy(using: &fit) ?? $0 })
        kept[provider] = made
        return made
    }

    private static let lock = NSLock()
    nonisolated(unsafe) private static var kept: [String: Shapes] = [:]

    /// A spot of colour in a mark painted in its own colours, in the mark's
    /// own box: its centre, the radius it is solid to, the blur its edge
    /// fades over, and its colour as 0xRRGGBB.
    private struct Spot {
        let x: CGFloat
        let y: CGFloat
        let radius: CGFloat
        let blur: CGFloat
        let rgb: UInt32
    }

    /// A mark's drawing: SVG path data in `box`, whether it fills by the
    /// even-odd rule, and how it is coloured: the colour people know it by,
    /// spots of its own colours inside the outline, or a second shape in a
    /// lighter ink.
    private struct Source {
        let d: String
        let evenOdd: Bool
        var brand: UInt32?
        var box = CGRect(x: 0, y: 0, width: 24, height: 24)
        var spots: [Spot] = []
        var second: String?
    }

    /// The marks the apps carry, by the id the host lists a provider by. A
    /// lookup, not a decision: a provider with no entry is named in words.
    private static func source(_ provider: String) -> Source? {
        switch provider {
        // Simple Icons' Claude mark (CC0 1.0), in Claude's terracotta.
        case "claude":
            return Source(
                d: "m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z",
                evenOdd: false, brand: 0xD97757)
        // Lobe Icons' OpenAI mark (MIT), which Codex is drawn by, in ink.
        case "codex":
            return Source(
                d: "M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z",
                evenOdd: true)
        // Lobe Icons' coloured Antigravity mark (MIT): its outline, and its
        // blurred shapes of colour as the spots that stand for them.
        case "antigravity":
            return Source(
                d: "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z",
                evenOdd: false,
                spots: [
                    Spot(x: 6.63, y: -3.12, radius: 7.12, blur: 1.117, rgb: 0xFFE432),
                    Spot(x: 23.7, y: 5.79, radius: 8.57, blur: 5.4, rgb: 0xFC413D),
                    Spot(x: -1.41, y: 7.67, radius: 10.19, blur: 4.591, rgb: 0x00B95C),
                    Spot(x: -1.41, y: 7.67, radius: 10.19, blur: 4.591, rgb: 0x00B95C),
                    Spot(x: -0.78, y: 8.02, radius: 9.13, blur: 4.591, rgb: 0x00B95C),
                    Spot(x: 17.75, y: 25.8, radius: 8.18, blur: 4.363, rgb: 0x3186FF),
                    Spot(x: 11.85, y: -4.02, radius: 9.91, blur: 3.954, rgb: 0xFBBC04),
                    Spot(x: 14, y: 26, radius: 12.94, blur: 3.531, rgb: 0x3186FF),
                    Spot(x: 23.03, y: 12.61, radius: 5.97, blur: 3.159, rgb: 0x749BFF),
                    Spot(x: 22.59, y: 2.54, radius: 10.55, blur: 2.669, rgb: 0xFC413D),
                    Spot(x: 2.74, y: 4.2, radius: 5.48, blur: 3.303, rgb: 0xFFEE48),
                ])
        // OpenCode's own mark, from its repository (MIT): a frame in ink and
        // the lower part of its window in a lighter ink.
        case "opencode":
            return Source(
                d: "M24 8H8V32H24V8ZM32 40H0V0H32V40Z", evenOdd: true,
                box: CGRect(x: -4, y: 0, width: 40, height: 40), second: "M24 32H8V16H24V32Z")
        // The ACP registry's Grok icon (Apache-2.0), in ink.
        case "grok":
            return Source(
                d: "M0.58392448,14.9254204 L0.8326,14.66295 C2.004465,13.42985 3.1678,12.2082 2.45814,10.48105 C1.50813,8.1701 2.061355,5.4619 3.820575,3.70057 C5.6495,1.8709 8.3431,1.40957 10.59295,2.336505 C11.0907,2.52161 11.5245,2.785025 11.86295,3.02993 L9.98425,3.89849 C8.235,3.163775 6.23115,3.66355 5.0081,4.88809 C3.354105,6.5426 3.019895,9.4117 4.95835,11.2656 L-0.335,15.99995 C-0.066496,15.62975 0.2538896,15.275934 0.58392448,14.9254204 Z M14.0391,2.288155 L16.33165,0 L16.20795,0.172288 C14.4658,2.574355 13.6153,3.749045 14.29795,6.6879 C14.76445,8.68415 14.261,10.90255 12.63545,12.53005 C10.5861,14.58325 7.3066,15.0403 4.6059,13.19215 L6.48885,12.3193 C8.2125,12.99705 10.0983,12.69945 11.4536,11.34255 C12.80895,9.9856 13.1133,8.00925 12.4321,6.3647 C12.30265,6.05285 11.9144,5.97455 11.64275,6.1753 L6.102,10.27035 L14.0391,2.288155 Z",
                evenOdd: false, box: CGRect(x: 0, y: 0, width: 16, height: 16))
        default:
            return nil
        }
    }
}

/// SVG path data as a `CGPath`: every command of the path grammar, absolute
/// and relative, with the compact number forms icon sets write ("1.5.5",
/// "-.2-.3", arc flags run together).
enum SVGPath {
    static func parse(_ data: String) -> CGPath {
        var scanner = Scanner(Array(data.utf8))
        let path = CGMutablePath()
        var current = CGPoint.zero
        var start = CGPoint.zero
        /// The last curve's second control point, for a smooth curve's
        /// reflection, and which kind of curve it was.
        var lastControl: CGPoint?
        var lastQuadratic: CGPoint?
        var command: UInt8 = 0
        while true {
            scanner.skipSeparators()
            guard let next = scanner.peek() else { break }
            if Scanner.isCommand(next) {
                command = next
                scanner.advance()
            } else if command == 0 {
                break
            }
            let relative = command >= 97
            let base = relative ? current : .zero
            func point() -> CGPoint? {
                guard let x = scanner.number(), let y = scanner.number() else { return nil }
                return CGPoint(x: base.x + x, y: base.y + y)
            }
            var control: CGPoint?
            var quadratic: CGPoint?
            switch command | 0x20 {
            case UInt8(ascii: "m"):
                guard let to = point() else { return path }
                path.move(to: to)
                current = to
                start = to
                // Pairs after a move are lines.
                command = relative ? UInt8(ascii: "l") : UInt8(ascii: "L")
            case UInt8(ascii: "l"):
                guard let to = point() else { return path }
                path.addLine(to: to)
                current = to
            case UInt8(ascii: "h"):
                guard let x = scanner.number() else { return path }
                current = CGPoint(x: (relative ? current.x : 0) + x, y: current.y)
                path.addLine(to: current)
            case UInt8(ascii: "v"):
                guard let y = scanner.number() else { return path }
                current = CGPoint(x: current.x, y: (relative ? current.y : 0) + y)
                path.addLine(to: current)
            case UInt8(ascii: "c"):
                guard let c1 = point(), let c2 = point(), let to = point() else { return path }
                path.addCurve(to: to, control1: c1, control2: c2)
                control = c2
                current = to
            case UInt8(ascii: "s"):
                guard let c2 = point(), let to = point() else { return path }
                let c1 = lastControl.map { CGPoint(x: 2 * current.x - $0.x, y: 2 * current.y - $0.y) } ?? current
                path.addCurve(to: to, control1: c1, control2: c2)
                control = c2
                current = to
            case UInt8(ascii: "q"):
                guard let c = point(), let to = point() else { return path }
                path.addQuadCurve(to: to, control: c)
                quadratic = c
                current = to
            case UInt8(ascii: "t"):
                guard let to = point() else { return path }
                let c = lastQuadratic.map { CGPoint(x: 2 * current.x - $0.x, y: 2 * current.y - $0.y) } ?? current
                path.addQuadCurve(to: to, control: c)
                quadratic = c
                current = to
            case UInt8(ascii: "a"):
                guard let rx = scanner.number(), let ry = scanner.number(), let rotation = scanner.number(),
                    let large = scanner.flag(), let sweep = scanner.flag(), let to = point()
                else { return path }
                addArc(
                    to: path, from: current, to: to, radii: CGSize(width: rx, height: ry),
                    rotation: rotation * .pi / 180, large: large, sweep: sweep)
                current = to
            case UInt8(ascii: "z"):
                path.closeSubpath()
                current = start
            default:
                return path
            }
            lastControl = control
            lastQuadratic = quadratic
        }
        return path
    }

    /// An elliptical arc as SVG gives it, by its ends, converted to its
    /// centre and drawn as a transformed circle's arc.
    private static func addArc(
        to path: CGMutablePath, from p0: CGPoint, to p1: CGPoint, radii: CGSize, rotation phi: CGFloat,
        large: Bool, sweep: Bool
    ) {
        var rx = abs(radii.width)
        var ry = abs(radii.height)
        guard rx > 0, ry > 0, p0 != p1 else {
            path.addLine(to: p1)
            return
        }
        let cosPhi = cos(phi)
        let sinPhi = sin(phi)
        let dx = (p0.x - p1.x) / 2
        let dy = (p0.y - p1.y) / 2
        let x1 = cosPhi * dx + sinPhi * dy
        let y1 = -sinPhi * dx + cosPhi * dy
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry)
        if lambda > 1 {
            rx *= lambda.squareRoot()
            ry *= lambda.squareRoot()
        }
        let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1
        let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1
        var factor = (max(0, numerator) / denominator).squareRoot()
        if large == sweep { factor = -factor }
        let cx1 = factor * rx * y1 / ry
        let cy1 = -factor * ry * x1 / rx
        let center = CGPoint(
            x: cosPhi * cx1 - sinPhi * cy1 + (p0.x + p1.x) / 2,
            y: sinPhi * cx1 + cosPhi * cy1 + (p0.y + p1.y) / 2)
        func angle(_ ux: CGFloat, _ uy: CGFloat) -> CGFloat { atan2(uy, ux) }
        let start = angle((x1 - cx1) / rx, (y1 - cy1) / ry)
        var delta = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - start
        if sweep, delta < 0 { delta += 2 * .pi }
        if !sweep, delta > 0 { delta -= 2 * .pi }
        let transform = CGAffineTransform(translationX: center.x, y: center.y)
            .rotated(by: phi)
            .scaledBy(x: rx, y: ry)
        path.addArc(
            center: .zero, radius: 1, startAngle: start, endAngle: start + delta, clockwise: !sweep,
            transform: transform)
    }

    private struct Scanner {
        let bytes: [UInt8]
        var at = 0

        init(_ bytes: [UInt8]) { self.bytes = bytes }

        static func isCommand(_ byte: UInt8) -> Bool {
            switch byte | 0x20 {
            case UInt8(ascii: "m"), UInt8(ascii: "l"), UInt8(ascii: "h"), UInt8(ascii: "v"), UInt8(ascii: "c"),
                UInt8(ascii: "s"), UInt8(ascii: "q"), UInt8(ascii: "t"), UInt8(ascii: "a"), UInt8(ascii: "z"):
                return true
            default:
                return false
            }
        }

        func peek() -> UInt8? { at < bytes.count ? bytes[at] : nil }

        mutating func advance() { at += 1 }

        mutating func skipSeparators() {
            while let byte = peek(), byte == 0x20 || byte == 0x2C || byte == 0x0A || byte == 0x0D || byte == 0x09 {
                at += 1
            }
        }

        /// An arc's flag: one digit, which may run straight into the next.
        mutating func flag() -> Bool? {
            skipSeparators()
            guard let byte = peek(), byte == UInt8(ascii: "0") || byte == UInt8(ascii: "1") else { return nil }
            at += 1
            return byte == UInt8(ascii: "1")
        }

        /// A number: a sign, digits with one point at most, an exponent. A
        /// second point or a sign starts the next number.
        mutating func number() -> CGFloat? {
            skipSeparators()
            let begin = at
            if let byte = peek(), byte == UInt8(ascii: "-") || byte == UInt8(ascii: "+") { at += 1 }
            var point = false
            var digits = false
            while let byte = peek() {
                if byte >= UInt8(ascii: "0"), byte <= UInt8(ascii: "9") {
                    digits = true
                    at += 1
                } else if byte == UInt8(ascii: "."), !point {
                    point = true
                    at += 1
                } else {
                    break
                }
            }
            if digits, let byte = peek(), byte == UInt8(ascii: "e") || byte == UInt8(ascii: "E") {
                at += 1
                if let sign = peek(), sign == UInt8(ascii: "-") || sign == UInt8(ascii: "+") { at += 1 }
                while let byte = peek(), byte >= UInt8(ascii: "0"), byte <= UInt8(ascii: "9") { at += 1 }
            }
            guard digits, let text = String(bytes: bytes[begin..<at], encoding: .ascii),
                let value = Double(text)
            else {
                at = begin
                return nil
            }
            return CGFloat(value)
        }
    }
}
