import CoreGraphics
import Foundation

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
