import AmuxDesign
import UIKit

/// A chip in the field as what is drawn over it reads it: where it stands
/// in the field as it shows now, and where its ✕ is.
struct DraftChipPlace: Equatable {
    /// The character it stands at among the field's.
    let at: Int
    let label: String
    let frame: CGRect
    let cross: CGRect
}

/// Transparent overlay over a composer text view that exposes each attachment
/// chip (`chat.attachment`) and its expanded 44×44 remove button
/// (`chat.attachment.remove`) to VoiceOver and touch targets while letting all
/// other touches pass through to the text view below.
@MainActor
final class DraftChipOverlayView: UIView {
    var onRemove: ((Int) -> Void)?
    private var chips: [DraftChipPlace] = []
    private var removeButtons: [AmuxButton] = []
    private let design: Design

    init(design: Design = .app) {
        self.design = design
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    func update(chips: [DraftChipPlace]) {
        guard chips != self.chips else { return }
        self.chips = chips
        for subview in subviews { subview.removeFromSuperview() }
        removeButtons.removeAll(keepingCapacity: true)
        for chip in chips {
            let marker = UIView(frame: chip.frame)
            marker.backgroundColor = .clear
            marker.isUserInteractionEnabled = false
            marker.isAccessibilityElement = true
            marker.accessibilityIdentifier = "chat.attachment"
            marker.accessibilityLabel = chip.label
            marker.setAmuxReport("chat.attachment", label: chip.label)
            addSubview(marker)

            let removeBtn = AmuxButton(
                identifier: "chat.attachment.remove",
                label: String(localized: "Remove \(chip.label)"),
                style: .control,
                design: design
            )
            removeBtn.translatesAutoresizingMaskIntoConstraints = true
            removeBtn.frame = chip.cross
            removeBtn.setAmuxReport("chat.attachment.remove", label: String(localized: "Remove"))
            let index = chip.at
            removeBtn.onTap = { [weak self] in self?.onRemove?(index) }
            addSubview(removeBtn)
            removeButtons.append(removeBtn)
        }
    }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        for button in removeButtons {
            let converted = button.convert(point, from: self)
            if button.point(inside: converted, with: event) {
                return button
            }
        }
        return nil
    }
}
