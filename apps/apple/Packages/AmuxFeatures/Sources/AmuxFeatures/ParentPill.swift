import AmuxDesign
import AmuxWords
import UIKit

/// The way to the agent that started this one, under the bar. It stands over
/// the page and not on it: the system fades all that a page has up there.
final class ParentPill: AmuxView {
    private let surface: FrostedView
    private let button: AmuxButton
    private let words: AmuxLabel
    private let arrow = UIImageView(image: AmuxIcon.arrowUpLeft.uiImage(size: 13))
    private let dot = UIView()
    private var act: (() -> Void)?

    /// `before` goes before the press does anything.
    init(design: Design, before: @escaping () -> Void) {
        surface = FrostedView(finish: .glass, capsule: true, interactive: true, design: design)
        button = AmuxButton(label: "", style: .control, design: design)
        words = AmuxLabel("", role: .caption, ink: design.ink, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        arrow.tintColor = design.inkMuted.uiColor
        dot.backgroundColor = design.accent.uiColor
        dot.layer.cornerRadius = 4
        dot.constrainSize(width: 8, height: 8)
        let row = HStackView(
            spacing: 6, alignment: .center, insets: UIEdgeInsets(top: 7, left: 12, bottom: 7, right: 12),
            arrangedSubviews: [dot, arrow, words])
        for fixed in [dot, arrow] { fixed.setContentCompressionResistancePriority(.required, for: .horizontal) }
        button.setContent(row)
        button.onTap = { [weak self] in
            before()
            self?.act?()
        }
        surface.contentView.addPinnedSubview(button)
        addPinnedSubview(surface)
    }

    func show(_ parent: DrawnBarParent) {
        words.text = parent.said
        button.accessibilityLabel = parent.said
        button.isEnabled = parent.act != nil
        dot.isHidden = !parent.waits
        arrow.isHidden = parent.waits
        act = parent.act
    }
}
