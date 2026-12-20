import AmuxDesign
import AmuxWords
import UIKit

/// A provider's mark at `size`, from the paths every client shares
/// (`ProviderMarks`), or its name where the apps carry no mark.
public final class ProviderMarkUIView: AmuxView {
    public var provider: String {
        didSet { if provider != oldValue { rebuild() } }
    }
    public var name: String {
        didSet { if name != oldValue { rebuild() } }
    }
    public var markSize: CGFloat {
        didSet { if markSize != oldValue { rebuild() } }
    }
    public var inkColor: UIColor? {
        didSet { refresh() }
    }

    private let drawView = MarkCanvasView()
    private let fallbackLabel: AmuxLabel
    private var sizeConstraints: [NSLayoutConstraint] = []

    public init(
        provider: String,
        name: String,
        size: CGFloat = 13,
        ink: UIColor? = nil,
        design: Design = .app
    ) {
        self.provider = provider
        self.name = name
        self.markSize = size
        self.inkColor = ink
        self.fallbackLabel = AmuxLabel(name, role: .caption, ink: design.inkFaint, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear
        drawView.translatesAutoresizingMaskIntoConstraints = false
        drawView.backgroundColor = .clear
        addPinnedSubview(drawView)
        addPinnedSubview(fallbackLabel)
        rebuild()
    }

    private func rebuild() {
        NSLayoutConstraint.deactivate(sizeConstraints)
        sizeConstraints = []
        let hasMark = ProviderMarks.has(provider)
        drawView.isHidden = !hasMark
        fallbackLabel.isHidden = hasMark
        if hasMark {
            sizeConstraints = [
                widthAnchor.constraint(equalToConstant: markSize),
                heightAnchor.constraint(equalToConstant: markSize),
            ]
            NSLayoutConstraint.activate(sizeConstraints)
            isAccessibilityElement = true
            accessibilityLabel = name
        } else {
            isAccessibilityElement = false
            fallbackLabel.text = name
        }
        refresh()
    }

    private func refresh() {
        let color = inkColor ?? design.inkFaint.uiColor
        fallbackLabel.textColor = color
        drawView.provider = provider
        drawView.resolvedInk = color.resolvedColor(with: traitCollection).cgColor
        drawView.setNeedsDisplay()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        refresh()
    }

    private final class MarkCanvasView: UIView {
        var provider = ""
        var resolvedInk: CGColor = UIColor.label.cgColor

        override func draw(_ rect: CGRect) {
            guard !provider.isEmpty, let cg = UIGraphicsGetCurrentContext() else { return }
            let side = min(bounds.width, bounds.height)
            guard side > 0 else { return }
            cg.saveGState()
            cg.translateBy(x: (bounds.width - side) / 2, y: (bounds.height - side) / 2)
            ProviderMarks.draw(provider, in: cg, side: side, ink: resolvedInk)
            cg.restoreGState()
        }
    }

    /// A colour given as 0xRRGGBB.
    public static func uiColor(_ rgb: UInt32) -> UIColor {
        UIColor(
            red: CGFloat((rgb >> 16) & 0xFF) / 255,
            green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255,
            alpha: 1)
    }
}
