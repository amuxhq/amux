import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// The title view of pushed code, file, review and chat pages.
final class NavTitleView: AmuxView {
    private let titleLabel: AmuxLabel
    private let subtitleLabel: AmuxLabel

    init(title: String = "", subtitle: String = "", identifier: String? = nil, design: Design = .app) {
        self.titleLabel = AmuxLabel(title, role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
        self.subtitleLabel = AmuxLabel(subtitle, role: .caption, ink: design.inkMuted, monospacedDigits: true, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        titleLabel.lineBreakMode = .byTruncatingMiddle
        subtitleLabel.lineBreakMode = .byTruncatingTail
        // Cap nav bar text at extraLarge so it fits the navigation bar cleanly.
        maximumContentSizeCategory = .extraLarge
        let stack = VStackView(spacing: 0, alignment: .leading, arrangedSubviews: [titleLabel, subtitleLabel])
        addPinnedSubview(stack)
        if let identifier {
            isAccessibilityElement = true
            accessibilityIdentifier = identifier
        }
        update(title: title, subtitle: subtitle)
    }

    func update(title: String, subtitle: String, attributedSubtitle: NSAttributedString? = nil) {
        titleLabel.text = title
        if let attributedSubtitle {
            subtitleLabel.attributedText = attributedSubtitle
            subtitleLabel.isHidden = attributedSubtitle.length == 0
        } else {
            subtitleLabel.text = subtitle
            subtitleLabel.isHidden = subtitle.isEmpty
        }
        accessibilityLabel = subtitle.isEmpty ? title : "\(title), \(subtitle)"
    }
}

/// A tab's subtitle view under its large navigation title, in the list's
/// preview type and a breath below the title.
///
/// Kept attached to `navigationItem.largeSubtitleView` whether or not there
/// is text to show: adding or removing `largeSubtitleView` while a screen is
/// up leaves `UINavigationBar` laid out for the old height, clipping the top
/// of the large title when a line appears or collapsing to an inline title
/// when it disappears.
final class LargeSubtitleView: AmuxView {
    private let label: AmuxLabel
    private let identifier: String
    private var topConstraint: NSLayoutConstraint!
    private var bottomConstraint: NSLayoutConstraint!
    private var emptyHeightConstraint: NSLayoutConstraint!
    private var currentText: String = ""

    init(identifier: String, design: Design = .app) {
        self.identifier = identifier
        self.label = AmuxLabel("", role: .detail, ink: design.inkMuted, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        label.translatesAutoresizingMaskIntoConstraints = false
        label.isHidden = true
        label.isAccessibilityElement = false
        label.accessibilityIdentifier = identifier
        addSubview(label)

        topConstraint = label.topAnchor.constraint(equalTo: topAnchor)
        bottomConstraint = label.bottomAnchor.constraint(equalTo: bottomAnchor)
        emptyHeightConstraint = heightAnchor.constraint(equalToConstant: 0)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor),
            label.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            emptyHeightConstraint,
        ])
    }

    var text: String {
        get { currentText }
        set {
            guard newValue != currentText else { return }
            currentText = newValue
            refresh()
        }
    }

    override var intrinsicContentSize: CGSize {
        guard !currentText.isEmpty else {
            return CGSize(width: UIView.noIntrinsicMetric, height: 0)
        }
        let labelSize = label.intrinsicContentSize
        return CGSize(
            width: labelSize.width,
            height: labelSize.height + gap
        )
    }

    override func sizeThatFits(_ size: CGSize) -> CGSize {
        guard !currentText.isEmpty else { return CGSize(width: size.width, height: 0) }
        let labelSize = label.sizeThatFits(size)
        return CGSize(width: labelSize.width, height: labelSize.height + gap)
    }

    override func applyAppearance() {
        super.applyAppearance()
        refresh()
    }

    /// The breath below the large title. The bar caps its subtitle at
    /// xxLarge while the title above keeps growing, so at xxLarge+ the line
    /// steps further away.
    private var gap: CGFloat {
        traitCollection.preferredContentSizeCategory >= .extraExtraLarge ? Space.m : Space.xs
    }

    private func refresh() {
        if currentText.isEmpty {
            label.isHidden = true
            label.text = ""
            label.isAccessibilityElement = false
            label.accessibilityLabel = nil
            label.accessibilityValue = nil
            label.amuxReport = nil
            topConstraint.isActive = false
            bottomConstraint.isActive = false
            emptyHeightConstraint.isActive = true
        } else {
            emptyHeightConstraint.isActive = false
            topConstraint.constant = gap
            topConstraint.isActive = true
            bottomConstraint.isActive = true
            label.isHidden = false
            label.text = currentText
            label.isAccessibilityElement = true
            label.accessibilityLabel = currentText
            label.accessibilityValue = currentText
            label.setAmuxReport(identifier, label: currentText, value: currentText)
        }
        invalidateIntrinsicContentSize()
        sizeToFit()
    }
}

final class ChatTitleButton: AmuxView {
    var onTap: (@MainActor () -> Void)?

    private let button: AmuxButton
    private let nameLabel: AmuxLabel
    private let dashedIcon: AmuxIconView
    private let placeLabel: AmuxLabel

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.nameLabel = AmuxLabel("", role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
        self.dashedIcon = AmuxIconView(.circleDashed, size: 12, fixed: true, tint: design.inkFaint.uiColor)
        self.placeLabel = AmuxLabel("", role: .caption, ink: design.inkMuted, lines: 1, design: design)
        self.button = AmuxButton(identifier: "chat.title", label: "", style: .control, design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        maximumContentSizeCategory = .extraLarge

        nameLabel.lineBreakMode = .byTruncatingTail
        placeLabel.lineBreakMode = .byTruncatingTail
        dashedIcon.isHidden = true

        let chev = AmuxIconView(.chevronRight, size: 13, fixed: true, tint: design.inkFaint.uiColor)
        let topRow = HStackView(spacing: 3, alignment: .center, arrangedSubviews: [nameLabel, chev])
        let bottomRow = HStackView(spacing: Space.xs, alignment: .center, arrangedSubviews: [dashedIcon, placeLabel])
        let stack = VStackView(spacing: 0, alignment: .leading, arrangedSubviews: [topRow, bottomRow])
        stack.maximumContentSizeCategory = .extraLarge

        button.setContent(stack, insets: UIEdgeInsets(top: 0, left: Space.s, bottom: 0, right: Space.s))
        button.onTap = { [weak self] in self?.onTap?() }
        addPinnedSubview(button)
        widthAnchor.constraint(lessThanOrEqualToConstant: 220).isActive = true
    }

    func update(
        agentName: String,
        placeLine: String,
        dashed: Bool,
        headerValue: String,
        overviewOpen: Bool
    ) {
        nameLabel.text = agentName
        dashedIcon.isHidden = !dashed
        placeLabel.text = placeLine
        button.accessibilityLabel = "\(agentName), \(placeLine)"
        button.accessibilityValue = agentName
        button.accessibilityHint = overviewOpen
            ? String(localized: "Back to the chat")
            : String(localized: "Opens the overview")
        button.setAmuxReport("chat.title", label: agentName, value: agentName)
        placeLabel.setAmuxReport("chat.header", label: placeLine, value: headerValue)
    }

    func update(name: String, under: String) {
        update(agentName: name, placeLine: under, dashed: false, headerValue: under, overviewOpen: false)
    }
}

final class ChatChangesButton: AmuxView {
    var onTap: (@MainActor () -> Void)?

    private let button: AmuxButton
    private let addedLabel: AmuxLabel
    private let removedLabel: AmuxLabel

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.addedLabel = AmuxLabel("", role: .caption, ink: design.added, monospacedDigits: true, lines: 1, design: design)
        self.removedLabel = AmuxLabel("", role: .caption, ink: design.removed, monospacedDigits: true, lines: 1, design: design)
        self.button = AmuxButton(identifier: "chat.changes", label: "", style: .control, design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        maximumContentSizeCategory = .extraLarge

        addedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        removedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        let row = HStackView(
            spacing: Space.xs,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: Space.s, bottom: 0, right: Space.xs),
            arrangedSubviews: [addedLabel, removedLabel]
        )
        button.setContent(row)
        button.accessibilityHint = String(localized: "Opens the review")
        button.onTap = { [weak self] in self?.onTap?() }
        addPinnedSubview(button)
        heightAnchor.constraint(equalToConstant: 36).isActive = true
    }

    func update(changes: ChangeTotals) {
        update(
            added: changes.added, removed: changes.removed,
            label: ChatWords.changes(files: Int(changes.files), added: changes.added, removed: changes.removed))
    }

    func update(added: UInt32, removed: UInt32, label: String) {
        addedLabel.text = "+\(added)"
        removedLabel.text = "\u{2212}\(removed)"
        button.accessibilityLabel = label
        button.setAmuxReport("chat.changes", label: "+\(added) \u{2212}\(removed)")
    }
}

// What stands among and around a review's code, as native UIKit views:
// the page, map, files, and a sent review's round share these views.

/// "+18 −28" in the diff's own green and red, leaving out a side that
/// changed nothing.
final class DeltaView: AmuxView {
    private let addedLabel: AmuxLabel
    private let removedLabel: AmuxLabel

    init(
        added: UInt32 = 0,
        removed: UInt32 = 0,
        role: Design.Role = .detail,
        design: Design = .app
    ) {
        self.addedLabel = AmuxLabel("", role: role, ink: design.added, monospacedDigits: true, lines: 1, design: design)
        self.removedLabel = AmuxLabel("", role: role, ink: design.removed, monospacedDigits: true, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        addedLabel.setContentHuggingPriority(.required, for: .horizontal)
        removedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        removedLabel.setContentHuggingPriority(.required, for: .horizontal)
        let stack = HStackView(spacing: 4, alignment: .firstBaseline, arrangedSubviews: [addedLabel, removedLabel])
        addPinnedSubview(stack)
        update(added: added, removed: removed)
    }

    func update(added: UInt32, removed: UInt32) {
        addedLabel.text = added > 0 ? "+\(added)" : nil
        addedLabel.isHidden = added == 0
        removedLabel.text = removed > 0 ? "\u{2212}\(removed)" : nil
        removedLabel.isHidden = removed == 0
        isHidden = added == 0 && removed == 0
    }

    static func attributed(
        added: UInt32,
        removed: UInt32,
        role: Design.Role = .caption,
        design: Design = .app,
        traits: UITraitCollection
    ) -> NSAttributedString {
        let out = NSMutableAttributedString()
        let baseFont = design.uiFont(role, traits: traits)
        // Every digit one width.
        let font = UIFont(
            descriptor: baseFont.fontDescriptor.addingAttributes([
                .featureSettings: [[
                    UIFontDescriptor.FeatureKey.type: kNumberSpacingType,
                    UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
                ]],
            ]),
            size: baseFont.pointSize)
        if added > 0 {
            out.append(NSAttributedString(
                string: "+\(added)",
                attributes: [.font: font, .foregroundColor: design.added.uiColor]
            ))
        }
        if removed > 0 {
            if out.length > 0 {
                out.append(NSAttributedString(string: " ", attributes: [.font: font]))
            }
            out.append(NSAttributedString(
                string: "\u{2212}\(removed)",
                attributes: [.font: font, .foregroundColor: design.removed.uiColor]
            ))
        }
        return out
    }
}
