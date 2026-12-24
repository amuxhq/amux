import AmuxAppCore
import AmuxDesign
import UIKit

/// The overview's card, with what is on it drawn by the core's own toolkit.
@MainActor
final class DrawnOverviewCard: AmuxView, OverviewCard, DrawnPageHost {
    /// It wants another height.
    var resized: () -> Void = {}

    private weak var screen: (any DrawnPageHost)?
    private var drawn: DrawnPage!
    private let ground: OverviewCardGround
    /// How tall all that is on it is, and at which width.
    private var measured = CGSize.zero

    private init(over screen: any DrawnPageHost, design: Design) {
        self.screen = screen
        ground = OverviewCardGround(design: design)
        super.init(design: design, frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(ground)
    }

    /// What is done on it that is the screen's to do is done by `screen`. None
    /// where the card is this package's to draw.
    static func of(
        _ chat: ChatId, phone: PhoneDoing, over screen: any DrawnPageHost, design: Design
    ) -> DrawnOverviewCard? {
        let card = DrawnOverviewCard(over: screen, design: design)
        guard let drawn = phone.drawnPage(.card(chat), card) else { return nil }
        card.drawn = drawn
        // The page has what it stands in laid out as it wants another height.
        let room = LaidOutView { [weak card] in card?.measure() }
        room.addPinnedSubview(drawn.view)
        card.ground.surface.addPinnedSubview(room)
        return card
    }

    func setActive(_ active: Bool) { drawn.onScreen(active) }

    private func measure() {
        let tall = drawn.view.intrinsicContentSize.height
        guard tall != measured.height, bounds.width == measured.width else { return }
        measured.height = tall
        resized()
    }

    override func systemLayoutSizeFitting(
        _ room: CGSize, withHorizontalFittingPriority: UILayoutPriority,
        verticalFittingPriority: UILayoutPriority
    ) -> CGSize {
        if measured.width != room.width {
            // The page is laid out as it stands: how tall it wants to be it
            // knows once it has the width.
            bounds.size = room
            layoutIfNeeded()
            measured = CGSize(width: room.width, height: drawn.view.intrinsicContentSize.height)
        }
        return CGSize(width: room.width, height: min(measured.height, room.height))
    }

    // MARK: - What the page asks

    func show(_ bar: DrawnBar) {}
    func writes(in fields: [DrawnPageField]) {}
    func pick(photos: Bool, for field: FieldId) { screen?.pick(photos: photos, for: field) }
    func attach(to field: FieldId) { screen?.attach(to: field) }
    func clear(_ field: FieldId) { screen?.clear(field) }
    func finishWriting() { screen?.finishWriting() }
    func beginReport() { screen?.beginReport() }
    func leaveField() { screen?.leaveField() }
    func turnWeb(forward: Bool) {}
    func paste() {}
}

/// What the overview stands on: raised from the chat, with an edge and a
/// shadow.
final class OverviewCardGround: AmuxView {
    let surface = UIView()

    override init(design: Design = .app, frame: CGRect = .zero) {
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear
        layer.shadowColor = UIColor.black.cgColor
        layer.shadowOpacity = 0.16
        layer.shadowRadius = 24
        layer.shadowOffset = CGSize(width: 0, height: 12)

        surface.translatesAutoresizingMaskIntoConstraints = false
        surface.layer.cornerRadius = design.metrics.floatRadius
        surface.layer.cornerCurve = .continuous
        surface.layer.borderWidth = design.metrics.hairline
        surface.clipsToBounds = true
        addPinnedSubview(surface)
        dress()
    }

    override func applyAppearance() {
        super.applyAppearance()
        dress()
    }

    private func dress() {
        surface.backgroundColor = design.raised.uiColor
        surface.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        layer.shadowPath = UIBezierPath(
            roundedRect: bounds, cornerRadius: design.metrics.floatRadius).cgPath
    }
}
