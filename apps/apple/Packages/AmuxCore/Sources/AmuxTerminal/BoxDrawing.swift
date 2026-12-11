import CoreGraphics
import Foundation

/// Box-drawing (U+2500–257F), block elements (U+2580–259F) and the
/// powerline separators (U+E0B0–E0B7) drawn as shapes filling the cell, so
/// a TUI's frames and a prompt's segments meet edge to edge at any size and
/// in any font, which glyphs from a font never quite do.
///
/// Every app draws these from the same spec: a line has a light weight of
/// about an eighth of the cell's width, heavy twice that, and a double line
/// is two light lines a light line apart; each arm runs from the cell's
/// edge to its centre, and arms meet so corners and tees join cleanly.
public enum BoxDrawing {
    /// Whether `text` is one character drawn as a shape.
    public static func covers(_ text: String) -> Bool {
        guard let scalar = single(text) else { return false }
        return covers(scalar)
    }

    static func covers(_ scalar: UInt32) -> Bool {
        (0x2500...0x259F).contains(scalar) || (0xE0B0...0xE0B7).contains(scalar)
    }

    /// Whether `character` is a patch of colour rather than something read:
    /// a block, or the separator a prompt ends a coloured segment with. It
    /// keeps the colour it was given, to match the cells beside it.
    static func paints(_ character: Character) -> Bool {
        guard let scalar = single(String(character)) else { return false }
        return (0x2580...0x259F).contains(scalar) || (0xE0B0...0xE0B7).contains(scalar)
    }

    static func single(_ text: String) -> UInt32? {
        let scalars = text.unicodeScalars
        guard scalars.count == 1, let first = scalars.first else { return nil }
        return first.value
    }

    /// Draws `text` in `cell` in `colour`; false when it is not one of the
    /// characters drawn as shapes.
    @discardableResult
    public static func draw(_ text: String, in cell: CGRect, colour: CGColor, on context: CGContext) -> Bool {
        guard let scalar = single(text), covers(scalar) else { return false }
        context.saveGState()
        defer { context.restoreGState() }
        context.setFillColor(colour)
        context.setStrokeColor(colour)
        let light = max(1, (cell.width / 8).rounded())
        switch scalar {
        case 0x2580...0x259F: block(scalar, cell, context)
        case 0xE0B0...0xE0B7: powerline(scalar, cell, light, context)
        case 0x2504...0x250B, 0x254C...0x254F: dashes(scalar, cell, light, context)
        case 0x256D...0x2570: arc(scalar, cell, light, context)
        case 0x2571...0x2573: diagonal(scalar, cell, light, context)
        default: arms(scalar, cell, light, context)
        }
        return true
    }

    // MARK: - Lines

    /// Each character's arms, up, right, down, left: 0 none, 1 light,
    /// 2 heavy, 3 double. Dashes, arcs and diagonals are drawn apart.
    private static let table: [UInt32: [UInt8]] = {
        let rows: [(UInt32, String)] = [
            (0x2500, "0101 0202 1010 2020"),
            (0x250C, "0110 0210 0120 0220 0011 0012 0021 0022"),
            (0x2514, "1100 1200 2100 2200 1001 1002 2001 2002"),
            (0x251C, "1110 1210 2110 1120 2120 2210 1220 2220"),
            (0x2524, "1011 1012 2011 1021 2021 2012 1022 2022"),
            (0x252C, "0111 0112 0211 0212 0121 0122 0221 0222"),
            (0x2534, "1101 1102 1201 1202 2101 2102 2201 2202"),
            (0x253C, "1111 1112 1211 1212 2111 1121 2121 2112"),
            (0x2544, "2211 1122 1221 2212 1222 2122 2221 2222"),
            (0x2550, "0303 3030 0310 0130 0330 0013 0031 0033"),
            (0x2558, "1300 3100 3300 1003 3001 3003"),
            (0x255E, "1310 3130 3330 1013 3031 3033"),
            (0x2564, "0313 0131 0333 1303 3101 3303"),
            (0x256A, "1313 3131 3333"),
            (0x2574, "0001 1000 0100 0010 0002 2000 0200 0020"),
            (0x257C, "0201 1020 0102 2010"),
        ]
        var table: [UInt32: [UInt8]] = [:]
        for (start, codes) in rows {
            for (offset, code) in codes.split(separator: " ").enumerated() {
                table[start + UInt32(offset)] = code.map { UInt8(String($0))! }
            }
        }
        return table
    }()

    private static func arms(_ scalar: UInt32, _ cell: CGRect, _ light: CGFloat, _ context: CGContext) {
        guard let arms = table[scalar] else { return }
        let (up, right, down, left) = (arms[0], arms[1], arms[2], arms[3])
        let centre = CGPoint(x: snap(cell.midX, light), y: snap(cell.midY, light))
        let gap = light
        func width(_ weight: UInt8) -> CGFloat { weight == 2 ? light * 2 : light }
        // How far past the centre a single arm reaches to cover the arms
        // across it.
        func reach(_ a: UInt8, _ b: UInt8) -> CGFloat {
            [a, b].map { $0 == 3 ? gap + light / 2 : $0 == 0 ? 0 : width($0) / 2 }.max() ?? 0
        }
        let half = light / 2
        // Where a double arm's line on `side` begins, from the centre
        // along the arm: short of it where an arm leaves on that side (at
        // that arm's near edge, or through a double one's line), and past
        // it where none does (to meet a double arm's far line opposite).
        func start(_ side: UInt8, _ opposite: UInt8) -> CGFloat {
            switch side {
            case 3: gap - half
            case 0: opposite == 3 ? -(gap + half) : -half
            default: width(side) / 2
            }
        }
        // Up and down.
        for (weight, sign, end) in [(up, CGFloat(-1), cell.minY), (down, CGFloat(1), cell.maxY)] {
            guard weight != 0 else { continue }
            if weight == 3 {
                for (x, side, opposite) in [
                    (centre.x - gap, left, right), (centre.x + gap, right, left),
                ] {
                    let from = centre.y + sign * start(side, opposite)
                    fill(x - half, from, x + half, end, context)
                }
            } else {
                let w = width(weight) / 2
                fill(centre.x - w, centre.y - sign * reach(left, right), centre.x + w, end, context)
            }
        }
        // Left and right.
        for (weight, sign, end) in [(left, CGFloat(-1), cell.minX), (right, CGFloat(1), cell.maxX)] {
            guard weight != 0 else { continue }
            if weight == 3 {
                for (y, side, opposite) in [
                    (centre.y - gap, up, down), (centre.y + gap, down, up),
                ] {
                    let from = centre.x + sign * start(side, opposite)
                    fill(from, y - half, end, y + half, context)
                }
            } else {
                let w = width(weight) / 2
                fill(centre.x - sign * reach(up, down), centre.y - w, end, centre.y + w, context)
            }
        }
    }

    private static func dashes(_ scalar: UInt32, _ cell: CGRect, _ light: CGFloat, _ context: CGContext) {
        let offset = scalar >= 0x254C ? scalar - 0x254C : scalar - 0x2504
        let count: CGFloat = scalar >= 0x254C ? 2 : offset < 4 ? 3 : 4
        let heavy = offset % 2 == 1
        let vertical = scalar >= 0x254C ? offset >= 2 : (offset % 4) >= 2
        let w = (heavy ? light * 2 : light) / 2
        let length = vertical ? cell.height : cell.width
        let step = length / count
        for index in 0..<Int(count) {
            let from = CGFloat(index) * step + step * 0.15
            let to = from + step * 0.7
            if vertical {
                fill(cell.midX - w, cell.minY + from, cell.midX + w, cell.minY + to, context)
            } else {
                fill(cell.minX + from, cell.midY - w, cell.minX + to, cell.midY + w, context)
            }
        }
    }

    private static func arc(_ scalar: UInt32, _ cell: CGRect, _ light: CGFloat, _ context: CGContext) {
        let centre = CGPoint(x: snap(cell.midX, light), y: snap(cell.midY, light))
        let radius = min(cell.width, cell.height) / 2
        let path = CGMutablePath()
        // ╭ down and right, ╮ down and left, ╯ up and left, ╰ up and right.
        let vertical = scalar <= 0x256E ? cell.maxY : cell.minY
        let horizontal = (scalar == 0x256D || scalar == 0x2570) ? cell.maxX : cell.minX
        path.move(to: CGPoint(x: centre.x, y: vertical))
        path.addArc(
            tangent1End: centre, tangent2End: CGPoint(x: horizontal, y: centre.y), radius: radius)
        path.addLine(to: CGPoint(x: horizontal, y: centre.y))
        context.addPath(path)
        context.setLineWidth(light)
        context.setLineCap(.butt)
        context.strokePath()
    }

    private static func diagonal(_ scalar: UInt32, _ cell: CGRect, _ light: CGFloat, _ context: CGContext) {
        context.setLineWidth(light)
        if scalar != 0x2572 {
            context.move(to: CGPoint(x: cell.maxX, y: cell.minY))
            context.addLine(to: CGPoint(x: cell.minX, y: cell.maxY))
        }
        if scalar != 0x2571 {
            context.move(to: CGPoint(x: cell.minX, y: cell.minY))
            context.addLine(to: CGPoint(x: cell.maxX, y: cell.maxY))
        }
        context.strokePath()
    }

    // MARK: - Blocks

    private static func block(_ scalar: UInt32, _ cell: CGRect, _ context: CGContext) {
        let (x, y, w, h) = (cell.minX, cell.minY, cell.width, cell.height)
        func rect(_ fx: CGFloat, _ fy: CGFloat, _ fw: CGFloat, _ fh: CGFloat) {
            context.fill(CGRect(x: x + w * fx, y: y + h * fy, width: w * fw, height: h * fh))
        }
        switch scalar {
        case 0x2580: rect(0, 0, 1, 0.5)
        case 0x2581...0x2588:
            let eighths = CGFloat(scalar - 0x2580) / 8
            rect(0, 1 - eighths, 1, eighths)
        case 0x2589...0x258F:
            rect(0, 0, CGFloat(0x2590 - scalar) / 8, 1)
        case 0x2590: rect(0.5, 0, 0.5, 1)
        case 0x2591...0x2593:
            context.setAlpha(CGFloat(scalar - 0x2590) * 0.25)
            rect(0, 0, 1, 1)
        case 0x2594: rect(0, 0, 1, 0.125)
        case 0x2595: rect(0.875, 0, 0.125, 1)
        default:
            // Quadrants: upper left, upper right, lower left, lower right.
            let quadrants: [UInt32: [Bool]] = [
                0x2596: [false, false, true, false], 0x2597: [false, false, false, true],
                0x2598: [true, false, false, false], 0x2599: [true, false, true, true],
                0x259A: [true, false, false, true], 0x259B: [true, true, true, false],
                0x259C: [true, true, false, true], 0x259D: [false, true, false, false],
                0x259E: [false, true, true, false], 0x259F: [false, true, true, true],
            ]
            guard let on = quadrants[scalar] else { return }
            if on[0] { rect(0, 0, 0.5, 0.5) }
            if on[1] { rect(0.5, 0, 0.5, 0.5) }
            if on[2] { rect(0, 0.5, 0.5, 0.5) }
            if on[3] { rect(0.5, 0.5, 0.5, 0.5) }
        }
    }

    // MARK: - Powerline

    private static func powerline(_ scalar: UInt32, _ cell: CGRect, _ light: CGFloat, _ context: CGContext) {
        let (minX, maxX, minY, maxY, midY) = (cell.minX, cell.maxX, cell.minY, cell.maxY, cell.midY)
        let path = CGMutablePath()
        switch scalar {
        case 0xE0B0, 0xE0B1:
            path.move(to: CGPoint(x: minX, y: minY))
            path.addLine(to: CGPoint(x: maxX, y: midY))
            path.addLine(to: CGPoint(x: minX, y: maxY))
        case 0xE0B2, 0xE0B3:
            path.move(to: CGPoint(x: maxX, y: minY))
            path.addLine(to: CGPoint(x: minX, y: midY))
            path.addLine(to: CGPoint(x: maxX, y: maxY))
        case 0xE0B4, 0xE0B5:
            path.move(to: CGPoint(x: minX, y: minY))
            path.addCurve(
                to: CGPoint(x: minX, y: maxY), control1: CGPoint(x: maxX * 1.0 + (maxX - minX) * 0.33, y: minY),
                control2: CGPoint(x: maxX + (maxX - minX) * 0.33, y: maxY))
        default:
            path.move(to: CGPoint(x: maxX, y: minY))
            path.addCurve(
                to: CGPoint(x: maxX, y: maxY), control1: CGPoint(x: minX - (maxX - minX) * 0.33, y: minY),
                control2: CGPoint(x: minX - (maxX - minX) * 0.33, y: maxY))
        }
        context.addPath(path)
        if scalar % 2 == 0 {
            context.closePath()
            context.fillPath()
        } else {
            context.setLineWidth(light)
            context.strokePath()
        }
    }

    // MARK: - Helpers

    private static func fill(_ x0: CGFloat, _ y0: CGFloat, _ x1: CGFloat, _ y1: CGFloat, _ context: CGContext) {
        context.fill(CGRect(x: min(x0, x1), y: min(y0, y1), width: abs(x1 - x0), height: abs(y1 - y0)))
    }

    /// A centre on the pixel grid, so a light line of odd width is crisp.
    private static func snap(_ value: CGFloat, _ light: CGFloat) -> CGFloat {
        let whole = value.rounded(.down)
        return Int(light) % 2 == 1 ? whole + 0.5 : whole
    }
}
