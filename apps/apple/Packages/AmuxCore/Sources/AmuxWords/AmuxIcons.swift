import CoreGraphics
import Foundation

/// One step of drawing an icon, in its 24-unit square (`AmuxIconData.swift`,
/// generated from `apps/icons`).
enum AmuxIconOp {
    case stroke(String)
    case fill(String)
    /// Filled and stroked: a solid shape the size of its outline.
    case solid(String)
    /// Erased along the path at a width, so a shape behind another stops
    /// short of it.
    case erase(String, CGFloat)
    case eraseFill(String)
}

extension AmuxIcon {
    /// The side of the square every icon is drawn in.
    public static let side: CGFloat = 24

    /// Whether it has a filled form, for the place you are on.
    public var hasSolid: Bool { solid != nil }

    /// Draws the icon into a `side`-point square at the context's origin, y
    /// down, in `ink`: its filled form when `solid` and it has one. Each
    /// client wraps this in its own image.
    public func draw(in context: CGContext, side drawn: CGFloat, ink: CGColor, solid wantsSolid: Bool = false) {
        let ops = (wantsSolid ? solid : nil) ?? outline
        context.saveGState()
        defer { context.restoreGState() }
        context.scaleBy(x: drawn / Self.side, y: drawn / Self.side)
        // Erasing clears only what this icon drew, never what is under it.
        // The layer is the icon's size: with none given it is the whole
        // page's, blended over it once for every icon.
        context.beginTransparencyLayer(
            in: CGRect(x: -1, y: -1, width: Self.side + 2, height: Self.side + 2), auxiliaryInfo: nil)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.setFillColor(ink)
        context.setStrokeColor(ink)
        for op in ops {
            context.setBlendMode(.normal)
            context.setLineWidth(Self.lineWidth)
            switch op {
            case .stroke(let d):
                context.addPath(IconPaths.path(d))
                context.strokePath()
            case .fill(let d):
                context.addPath(IconPaths.path(d))
                context.fillPath()
            case .solid(let d):
                context.addPath(IconPaths.path(d))
                context.drawPath(using: .fillStroke)
            case .erase(let d, let width):
                context.setBlendMode(.clear)
                context.setLineWidth(width)
                context.addPath(IconPaths.path(d))
                context.strokePath()
            case .eraseFill(let d):
                context.setBlendMode(.clear)
                context.addPath(IconPaths.path(d))
                context.fillPath()
            }
        }
        context.endTransparencyLayer()
    }
}

/// Each icon's paths, parsed once and kept: a row asks after its icon for
/// free.
private enum IconPaths {
    static func path(_ data: String) -> CGPath {
        lock.lock()
        defer { lock.unlock() }
        if let kept = kept[data] { return kept }
        let path = SVGPath.parse(data)
        kept[data] = path
        return path
    }

    private static let lock = NSLock()
    nonisolated(unsafe) private static var kept: [String: CGPath] = [:]
}
