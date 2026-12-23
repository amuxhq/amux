import AmuxCore
import AmuxDesign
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

/// Bottom glass search bar for Files, Review Map, and Folder Picker screens.
final class SearchBarView: AmuxView, UITextFieldDelegate {
    let field = UITextField()
    var onTextChanged: ((String) -> Void)?
    var onSubmit: (() -> Void)?
    var onFocusChanged: ((Bool) -> Void)?
    var onClose: (() -> Void)?

    private let capsule: FrostedView
    private let clearButton: AmuxButton
    private let closeContainer: FrostedView
    private let closeButton: AmuxButton
    private var searching = false

    init(prompt: String, identifier: String, design: Design = .app) {
        self.capsule = FrostedView(finish: .glass, capsule: true, design: design)
        let clearIcon = AmuxIconView(.x, size: 14, fixed: true, tint: design.inkMuted.uiColor)
        clearIcon.constrainSize(width: 14, height: 14)
        self.clearButton = AmuxButton(
            identifier: "\(identifier).clear",
            label: String(localized: "Clear"),
            style: .control,
            design: design,
            content: clearIcon
        )
        self.closeContainer = FrostedView(finish: .glass, capsule: true, interactive: true, design: design)
        let closeIcon = AmuxIconView(.x, size: 20, fixed: true, tint: design.ink.uiColor)
        self.closeButton = AmuxButton(
            identifier: "\(identifier).close",
            label: String(localized: "Cancel"),
            style: .control,
            design: design,
            content: closeIcon
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        let searchIcon = AmuxIconView(.search, size: 18, fixed: true, tint: design.inkMuted.uiColor)
        field.translatesAutoresizingMaskIntoConstraints = false
        field.placeholder = prompt
        field.font = design.uiFont(.body, traits: traitCollection)
        field.textColor = design.ink.uiColor
        field.autocorrectionType = .no
        field.autocapitalizationType = .none
        field.returnKeyType = .search
        field.delegate = self
        field.accessibilityIdentifier = identifier
        field.accessibilityLabel = prompt
        field.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            let text = self.field.text ?? ""
            self.field.accessibilityValue = text
            self.updateButtons()
            self.onTextChanged?(text)
        }, for: .editingChanged)

        clearButton.constrainSize(width: 32, height: 44)
        clearButton.onTap(owner: self) { view in
            view.field.text = ""
            view.field.accessibilityValue = ""
            view.updateButtons()
            view.onTextChanged?("")
        }

        let inner = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: 16, bottom: 0, right: 10),
            arrangedSubviews: [searchIcon, field, clearButton]
        )
        capsule.constrainMinSize(height: 48)
        capsule.contentView.addPinnedSubview(inner)

        closeButton.constrainSize(width: 48, height: 48)
        closeButton.onTap(owner: self) { view in
            view.field.resignFirstResponder()
            view.onClose?()
        }
        closeContainer.constrainSize(width: 48, height: 48)
        closeContainer.contentView.addPinnedSubview(closeButton)

        let row = HStackView(
            spacing: Space.s,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: Space.s, right: design.metrics.gutter),
            arrangedSubviews: [capsule, closeContainer]
        )
        addPinnedSubview(row)
        updateButtons()
    }

    func setSearching(_ active: Bool, text: String? = nil) {
        searching = active
        if let text, field.text != text {
            field.text = text
            field.accessibilityValue = text
        }
        updateButtons()
    }

    private func updateButtons() {
        let hasText = !(field.text ?? "").isEmpty
        clearButton.isHidden = !(searching && hasText)
        closeContainer.isHidden = !searching
    }

    func textFieldDidBeginEditing(_ textField: UITextField) {
        searching = true
        updateButtons()
        onFocusChanged?(true)
    }

    func textFieldDidEndEditing(_ textField: UITextField) {
        updateButtons()
        onFocusChanged?(false)
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        onSubmit?()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        field.font = design.uiFont(.body, traits: traitCollection)
    }
}

/// Bottom glass bar showing selected line range + primary action (Comment / Add to Message).
final class PickedBarView: AmuxView {
    private let frosted: FrostedView
    private let clearButton: AmuxButton
    private let wordsLabel: AmuxLabel
    private let actionButton: AmuxButton
    private let actionPill = UIView()
    private let actionLabel: AmuxLabel
    private var enabled = true

    init(
        identifiers: (lines: String, clear: String, act: String),
        design: Design = .app,
        onClear: @escaping @MainActor () -> Void,
        onAct: @escaping @MainActor () -> Void
    ) {
        self.frosted = FrostedView(finish: .glass, capsule: true, interactive: true, design: design)
        let xIcon = AmuxIconView(.x, size: 20, fixed: true, tint: design.ink.uiColor)
        self.clearButton = AmuxButton(
            identifier: identifiers.clear,
            label: String(localized: "Cancel"),
            style: .control,
            design: design,
            content: xIcon
        )
        self.wordsLabel = AmuxLabel("", role: .body, ink: design.inkMuted, monospacedDigits: true, lines: 1, design: design)
        self.actionLabel = AmuxLabel("", role: .bodyEmphasis, ink: design.ground, lines: 1, design: design)
        self.actionButton = AmuxButton(
            identifier: identifiers.act,
            label: "",
            style: .control,
            design: design
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        maximumContentSizeCategory = .extraExtraExtraLarge

        clearButton.constrainSize(width: 44, height: 44)
        clearButton.onTap = onClear

        wordsLabel.adjustsFontSizeToFitWidth = true
        wordsLabel.minimumScaleFactor = 0.7
        wordsLabel.accessibilityIdentifier = identifiers.lines

        actionPill.translatesAutoresizingMaskIntoConstraints = false
        actionPill.layer.cornerRadius = 20
        actionPill.constrainMinSize(height: 40)
        actionPill.addPinnedSubview(actionLabel, insets: UIEdgeInsets(top: 0, left: 18, bottom: 0, right: 18))
        actionButton.setContent(actionPill, insets: UIEdgeInsets(top: 2, left: 0, bottom: 2, right: 0))
        actionButton.onTap = onAct

        let row = HStackView(
            spacing: Space.s,
            alignment: .center,
            insets: UIEdgeInsets(top: 3, left: 6, bottom: 3, right: 5),
            arrangedSubviews: [clearButton, wordsLabel, UIView(), actionButton]
        )
        frosted.contentView.addPinnedSubview(row)
        addPinnedSubview(
            frosted,
            insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: Space.s, right: design.metrics.gutter)
        )
        applyAppearance()
    }

    func update(words: String, action: String, enabled: Bool) {
        self.enabled = enabled
        wordsLabel.text = words
        wordsLabel.accessibilityLabel = words
        actionLabel.text = action
        actionButton.accessibilityLabel = action
        actionButton.isEnabled = enabled
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        actionPill.backgroundColor = enabled ? design.ink.uiColor : design.sunken.uiColor
        actionLabel.textColor = enabled ? design.ground.uiColor : design.inkFaint.uiColor
    }
}

/// Attributed string builder for search-highlighted runs (`FoundRun`).
enum LitText {
    static func attributed(
        _ runs: [FoundRun],
        role: Design.Role,
        ink: Ramp? = nil,
        design: Design = .app,
        traits: UITraitCollection
    ) -> NSAttributedString {
        let out = NSMutableAttributedString()
        let normalColor = (ink ?? design.ink).uiColor
        let accentColor = design.accent.uiColor
        for run in runs {
            let font = design.uiFont(role, traits: traits, weight: run.lit ? .semibold : nil)
            out.append(NSAttributedString(
                string: run.text,
                attributes: [
                    .font: font,
                    .foregroundColor: run.lit ? accentColor : normalColor,
                ]
            ))
        }
        return out
    }
}

/// Section heading over plain list rows with optional count.
final class ListHeadingView: AmuxView {
    private let titleLabel: AmuxLabel
    private let countLabel: AmuxLabel

    init(title: String, count: String? = nil, design: Design = .app) {
        self.titleLabel = AmuxLabel(title, role: .caption, ink: design.inkMuted, design: design)
        self.countLabel = AmuxLabel(count, role: .caption, ink: design.inkFaint, monospacedDigits: true, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        countLabel.isHidden = count == nil
        let row = HStackView(
            spacing: Space.s,
            alignment: .firstBaseline,
            insets: UIEdgeInsets(top: 18, left: design.metrics.gutter, bottom: 6, right: design.metrics.gutter),
            arrangedSubviews: [titleLabel, UIView(), countLabel]
        )
        addPinnedSubview(row)
        isAccessibilityElement = true
        accessibilityTraits = [.header]
        accessibilityLabel = [title, count].compactMap { $0 }.joined(separator: ", ")
    }
}

extension UIViewController {
    /// Pops this page off its navigation stack if it is the one on top, and
    /// says whether it did. A page the core closes pops itself this way: the
    /// page that pushed it is out of the window while covered, and UIKit does
    /// not run its `updateProperties()` until it is back.
    @discardableResult
    func popIfOnTop() -> Bool {
        guard let nav = navigationController, nav.topViewController === self, nav.viewControllers.count > 1 else {
            return false
        }
        nav.popViewController(animated: !AmuxEnvironment.current.motionDisabled)
        return true
    }
}
