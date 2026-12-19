import AmuxDesign
import AmuxWords
import CoreGraphics
import UIKit

/// One of the app's icons (`AmuxIcon`, drawn from `apps/icons`; see
/// docs/ICONS.md) at `size` points square at the default text size, tinted
/// like text. Grows and shrinks with Dynamic Type unless `fixed` is true.
public final class AmuxIconView: UIImageView {
    public var icon: AmuxIcon {
        didSet { if icon != oldValue { refresh() } }
    }
    public var baseSize: CGFloat {
        didSet { if baseSize != oldValue { refresh() } }
    }
    public var solid: Bool {
        didSet { if solid != oldValue { refresh() } }
    }
    public let fixed: Bool

    private var widthConstraint: NSLayoutConstraint?
    private var heightConstraint: NSLayoutConstraint?

    public init(
        _ icon: AmuxIcon,
        size: CGFloat = 22,
        solid: Bool = false,
        fixed: Bool = false,
        tint: UIColor = Design.app.ink.uiColor
    ) {
        self.icon = icon
        self.baseSize = size
        self.solid = solid
        self.fixed = fixed
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        contentMode = .scaleAspectFit
        tintColor = tint
        isAccessibilityElement = false
        widthConstraint = widthAnchor.constraint(equalToConstant: size)
        heightConstraint = heightAnchor.constraint(equalToConstant: size)
        NSLayoutConstraint.activate([widthConstraint!, heightConstraint!])
        if !fixed {
            registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (self: Self, _) in
                self.refresh()
            }
        }
        refresh()
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    private func refresh() {
        let drawn: CGFloat
        if fixed {
            drawn = baseSize
        } else {
            let scaled = UIFontMetrics(forTextStyle: .body).scaledValue(for: baseSize, compatibleWith: traitCollection)
            drawn = (scaled * 2).rounded() / 2
        }
        widthConstraint?.constant = drawn
        heightConstraint?.constant = drawn
        image = icon.uiImage(size: drawn, solid: solid)
    }
}

extension AmuxIcon {
    /// The pixels an icon is drawn at for each point: the sharpest screen
    /// an iPhone has, so it is only ever scaled down.
    public static let pixelsPerPoint: CGFloat = 3

    /// The icon as a template `UIImage` `size` points square.
    @MainActor
    public func uiImage(size: CGFloat, solid: Bool = false) -> UIImage {
        UIImage(cgImage: cgImage(size: size, solid: solid), scale: Self.pixelsPerPoint, orientation: .up)
            .withRenderingMode(.alwaysTemplate)
    }

    /// The icon in black on clear, `size` points square at
    /// ``pixelsPerPoint``, made once per size and kept.
    @MainActor
    public func cgImage(size: CGFloat, solid: Bool = false) -> CGImage {
        let key = "\(rawValue)|\(solid)|\(size)"
        if let kept = IconImages.kept[key] { return kept }
        let side = max(1, Int((size * Self.pixelsPerPoint).rounded()))
        let context = CGContext(
            data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        // Core Graphics counts up from the bottom; the paths count down.
        context.translateBy(x: 0, y: CGFloat(side))
        context.scaleBy(x: 1, y: -1)
        draw(in: context, side: CGFloat(side), ink: CGColor(gray: 0, alpha: 1), solid: solid)
        let image = context.makeImage()!
        IconImages.kept[key] = image
        return image
    }
}

@MainActor
private enum IconImages {
    static var kept: [String: CGImage] = [:]
}
