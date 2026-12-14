import UIKit

/// The page of a scroll view drawn in strips that stay where they are in it:
/// a scroll moves what they have drawn, and draws only those that come on
/// screen.
///
/// Each is an 8-bit opaque layer the width of the screen, far inside Metal's
/// limit on a layer's size and clear of the blending a 16-bit one costs.
@MainActor
final class CodeStrips {
    private static let height: CGFloat = 128

    private unowned let page: UIScrollView
    private let draw: (CGContext, CGRect) -> Void
    /// The strips on screen, by their place from the page's top.
    private var strips: [Int: Strip] = [:]
    private var spare: [Strip] = []

    /// `draw` draws a part of `page`, in the page's own coordinates.
    init(_ page: UIScrollView, draw: @escaping (CGContext, CGRect) -> Void) {
        self.page = page
        self.draw = draw
    }

    /// Puts a strip over every part of the screen, those already there left
    /// as they are drawn.
    func cover() {
        let seen = page.bounds
        guard seen.width > 0, seen.height > 0 else { return }
        let first = Int((seen.minY / Self.height).rounded(.down))
        let last = Int((seen.maxY / Self.height).rounded(.up)) - 1
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for (index, strip) in strips where index < first || index > last {
            strips[index] = nil
            strip.isHidden = true
            spare.append(strip)
        }
        for index in first...last {
            let place = CGRect(x: 0, y: CGFloat(index) * Self.height, width: seen.width, height: Self.height)
            let strip = strips[index] ?? next()
            strips[index] = strip
            if strip.frame != place || strip.isHidden {
                strip.frame = place
                strip.isHidden = false
                strip.layer.setNeedsDisplay()
            }
        }
        CATransaction.commit()
    }

    private func next() -> Strip {
        if let strip = spare.popLast() {
            strip.rescale()
            return strip
        }
        let strip = Strip(frame: .zero)
        strip.onDraw = draw
        page.insertSubview(strip, at: 0)
        return strip
    }

    /// Draws `rect` of the page again, or all that is on screen.
    func redraw(_ rect: CGRect? = nil) {
        cover()
        for strip in strips.values {
            guard let rect else {
                strip.layer.setNeedsDisplay()
                continue
            }
            let part = rect.intersection(strip.frame)
            guard !part.isNull, !part.isEmpty else { continue }
            strip.layer.setNeedsDisplay(part.offsetBy(dx: 0, dy: -strip.frame.minY))
        }
    }

    func rescale() {
        for strip in strips.values { strip.rescale() }
    }
}

private final class StripLayer: CALayer {
    nonisolated(unsafe) weak var owner: Strip?

    override func draw(in context: CGContext) {
        nonisolated(unsafe) let owner = owner
        nonisolated(unsafe) let context = context
        MainActor.assumeIsolated { owner?.draw(context) }
    }
}

private final class Strip: UIView {
    var onDraw: ((CGContext, CGRect) -> Void)?

    override class var layerClass: AnyClass { StripLayer.self }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        isUserInteractionEnabled = false
        contentMode = .redraw
        (layer as? StripLayer)?.owner = self
        layer.isOpaque = true
        layer.contentsFormat = .RGBA8Uint
        layer.needsDisplayOnBoundsChange = false
        layer.actions = ["position": NSNull(), "bounds": NSNull(), "contents": NSNull()]
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        rescale()
    }

    func rescale() {
        let scale = window?.screen.scale ?? traitCollection.displayScale
        if scale > 0, layer.contentsScale != scale { layer.contentsScale = scale }
    }

    func draw(_ context: CGContext) {
        let clip = context.boundingBoxOfClipPath
        guard !clip.isEmpty else { return }
        context.saveGState()
        context.translateBy(x: 0, y: -frame.minY)
        onDraw?(context, clip.offsetBy(dx: 0, dy: frame.minY))
        context.restoreGState()
    }
}
