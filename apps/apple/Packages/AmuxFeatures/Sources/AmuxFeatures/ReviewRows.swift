import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxReview
import AmuxWords
import UIKit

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
        let font = NativeProseTheme.tabularDigits(baseFont)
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

/// A comment where the page placed it: under its lines, under its file's
/// head, or folded when outdated. A draft's bar is the accent, a sent one's
/// muted. One not drawn under its lines shows the code it was written on,
/// as stored with it.
final class ReviewCommentCardView: AmuxView {
    private let barView = UIView()
    private let headingLabel: AmuxLabel
    private let snippetContainer = UIView()
    private let scopeLabel: AmuxLabel
    private let scopeWrapper = UIView()
    private let snippetView = PaintedRowsView()
    private let snippetHeight: NSLayoutConstraint
    private let bodyLabel: AmuxLabel
    private let changedNearRow: HStackView
    private let chevronView: AmuxIconView
    private let chevronWrapper = UIView()

    private var comment: ReviewCommentRow?
    private var codeSize: CGFloat = CodeSize.usual
    private var lastSnippetWidth: CGFloat = 0

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.headingLabel = AmuxLabel("", role: .caption, ink: design.inkMuted, lines: 2, design: design)
        self.scopeLabel = AmuxLabel("", role: .monoSmall, ink: design.inkFaint, lines: 1, design: design)
        self.bodyLabel = AmuxLabel("", role: .body, ink: design.ink, lines: 0, design: design)
        let alertIcon = AmuxIconView(.circleAlert, size: 14, tint: design.inkMuted.uiColor)
        let changedLabel = AmuxLabel(ChatWords.reviewChangedNear, role: .caption, ink: design.inkMuted, design: design)
        self.changedNearRow = HStackView(spacing: 6, alignment: .center, arrangedSubviews: [alertIcon, changedLabel, UIView()])
        self.chevronView = AmuxIconView(.chevronDown, size: 14, tint: design.inkFaint.uiColor)
        self.snippetHeight = snippetView.heightAnchor.constraint(equalToConstant: 0)
        super.init(design: design, frame: frame)

        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.raised.uiColor
        isAccessibilityElement = true

        barView.translatesAutoresizingMaskIntoConstraints = false
        barView.constrainSize(width: 3)

        scopeLabel.lineBreakMode = .byTruncatingHead
        scopeWrapper.translatesAutoresizingMaskIntoConstraints = false
        scopeWrapper.addPinnedSubview(scopeLabel, insets: UIEdgeInsets(top: 5, left: 10, bottom: 5, right: 10))

        snippetView.translatesAutoresizingMaskIntoConstraints = false
        snippetHeight.priority = .defaultHigh
        snippetHeight.isActive = true

        let snippetStack = VStackView(spacing: 0, arrangedSubviews: [scopeWrapper, snippetView])
        snippetContainer.translatesAutoresizingMaskIntoConstraints = false
        snippetContainer.backgroundColor = design.ground.uiColor
        snippetContainer.layer.cornerRadius = 8
        snippetContainer.layer.cornerCurve = .continuous
        snippetContainer.clipsToBounds = true
        snippetContainer.addPinnedSubview(snippetStack)

        let middleStack = VStackView(
            spacing: 6,
            alignment: .fill,
            insets: UIEdgeInsets(top: 8, left: 0, bottom: 8, right: 0),
            arrangedSubviews: [headingLabel, snippetContainer, bodyLabel, changedNearRow]
        )

        chevronWrapper.translatesAutoresizingMaskIntoConstraints = false
        chevronWrapper.addSubview(chevronView)
        NSLayoutConstraint.activate([
            chevronView.topAnchor.constraint(equalTo: chevronWrapper.topAnchor, constant: 10),
            chevronView.leadingAnchor.constraint(equalTo: chevronWrapper.leadingAnchor),
            chevronView.trailingAnchor.constraint(equalTo: chevronWrapper.trailingAnchor),
            chevronView.bottomAnchor.constraint(lessThanOrEqualTo: chevronWrapper.bottomAnchor),
        ])

        let outer = HStackView(
            spacing: 10,
            alignment: .fill,
            insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: 0, right: 14),
            arrangedSubviews: [barView, middleStack, chevronWrapper]
        )
        addPinnedSubview(outer)
    }

    func configure(comment: ReviewCommentRow, size: CGFloat) {
        self.comment = comment
        self.codeSize = size
        lastSnippetWidth = 0

        barView.backgroundColor = comment.state == .draft ? design.accent.uiColor : design.inkMuted.uiColor
        let heading = Self.heading(for: comment)
        headingLabel.text = heading
        headingLabel.numberOfLines = comment.folded ? 1 : 2

        bodyLabel.text = comment.text
        if comment.folded {
            bodyLabel.ink = design.inkMuted
            bodyLabel.numberOfLines = 1
            bodyLabel.lineBreakMode = .byTruncatingTail
            snippetContainer.isHidden = true
            changedNearRow.isHidden = true
            chevronWrapper.isHidden = false
            snippetHeight.constant = 0
        } else {
            bodyLabel.ink = design.ink
            bodyLabel.numberOfLines = 0
            bodyLabel.lineBreakMode = .byWordWrapping
            chevronWrapper.isHidden = true
            changedNearRow.isHidden = !comment.changedNear
            if !comment.snippet.isEmpty {
                snippetContainer.isHidden = false
                if comment.scope.isEmpty {
                    scopeWrapper.isHidden = true
                } else {
                    scopeWrapper.isHidden = false
                    scopeLabel.text = comment.scope.joined(separator: " \u{203A} ")
                }
                snippetView.show(code: comment.snippet, size: size, design: design)
            } else {
                snippetContainer.isHidden = true
                snippetHeight.constant = 0
            }
        }
        accessibilityLabel = [heading, comment.text, comment.changedNear && !comment.folded ? ChatWords.reviewChangedNear : nil]
            .compactMap { $0 }.joined(separator: ", ")
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        updateSnippetHeightIfNeeded(forCardWidth: bounds.width)
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard width > 0 else { return 44 }
        updateSnippetHeightIfNeeded(forCardWidth: width)
        let target = CGSize(width: width, height: UIView.layoutFittingCompressedSize.height)
        return ceil(systemLayoutSizeFitting(
            target, withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel
        ).height)
    }

    private func updateSnippetHeightIfNeeded(forCardWidth cardWidth: CGFloat) {
        guard let comment, !comment.folded, !comment.snippet.isEmpty, cardWidth > 0 else { return }
        let snippetWidth = max(1, cardWidth - design.metrics.gutter - 14 - 3 - 10)
        guard abs(snippetWidth - lastSnippetWidth) >= 0.5 else { return }
        lastSnippetWidth = snippetWidth
        snippetHeight.constant = ceil(snippetView.height(forWidth: snippetWidth))
    }

    /// "Draft", "Sent in round 2 · The lines changed since", "Draft · On the file · Lines
    /// 41–42": its state, and where it sits when not under its lines.
    private static func heading(for comment: ReviewCommentRow) -> String {
        var parts = [ChatWords.reviewCommentState(comment.state)]
        if let at = ChatWords.reviewCommentAt(comment.at) { parts.append(at) }
        if case .lines(let start, let end) = comment.at, !comment.snippet.isEmpty {
            parts.append(ChatWords.reviewLines(start: start, end: end))
        }
        return parts.joined(separator: " · ")
    }
}

/// What the page says about itself above the files, with what can be done
/// about it when anything: a refresh, or trying a snapshot again.
final class ReviewBannerCardView: AmuxView {
    init(banner: ReviewBanner, design: Design = .app, act: (@MainActor () -> Void)? = nil) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.raised.uiColor
        layer.cornerRadius = design.metrics.controlRadius
        layer.cornerCurve = .continuous

        let words = ChatWords.reviewBanner(banner)
        let icon = AmuxIconView(
            Self.glyph(for: banner),
            size: 18,
            tint: Self.warns(banner) ? design.ink.uiColor : design.inkMuted.uiColor
        )
        let label = AmuxLabel(words, role: .detail, ink: design.ink, design: design)
        let topRow = HStackView(spacing: 10, alignment: .firstBaseline, arrangedSubviews: [icon, label])

        var items: [UIView] = [topRow]
        if let act, let action = ChatWords.reviewBannerAction(banner) {
            let button = ActionButton(
                action,
                kind: .outline,
                fill: false,
                identifier: "review.banner.action",
                accessibilityLabel: action,
                design: design,
                action: act
            )
            let buttonRow = HStackView(spacing: 0, alignment: .center, arrangedSubviews: [button, UIView()])
            items.append(buttonRow)
            setAmuxReport("review.banner", label: words)
        } else {
            isAccessibilityElement = true
            accessibilityIdentifier = "review.banner"
            accessibilityLabel = words
        }

        let stack = VStackView(
            spacing: 10,
            alignment: .fill,
            insets: UIEdgeInsets(top: 14, left: 14, bottom: 14, right: 14),
            arrangedSubviews: items
        )
        addPinnedSubview(stack)
    }

    /// The banners that say the page is behind the code catch the eye.
    private static func warns(_ banner: ReviewBanner) -> Bool {
        switch banner {
        case .changedSinceYouStarted, .changedSince, .mergeUnderway, .snapshotFailed: true
        default: false
        }
    }

    private static func glyph(for banner: ReviewBanner) -> AmuxIcon {
        switch banner {
        case .changedSinceYouStarted, .changedSince: .refreshCw
        case .movedDrafts: .cornerDownRight
        case .mergeUnderway, .snapshotFailed: .triangleAlert
        case .unreachable: .offline
        case .notARepository, .roundGone: .info
        }
    }
}

/// What stands above a review's files: the switch between views, page banners,
/// and the empty-review explanation.
final class ReviewAboveView: AmuxView {
    private let stack: VStackView
    private var viewTabs: [ReviewView] = []
    private var onSelectView: (@MainActor (ReviewView) -> Void)?

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.stack = VStackView(
            spacing: Space.s,
            alignment: .fill,
            insets: UIEdgeInsets(
                top: Space.s, left: design.metrics.gutter,
                bottom: Space.s, right: design.metrics.gutter)
        )
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)
    }

    func configure(
        page: ReviewPageView,
        onSelectView: @escaping @MainActor (ReviewView) -> Void,
        onBannerAction: @escaping @MainActor (ReviewBanner) -> Void
    ) {
        self.onSelectView = onSelectView
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        viewTabs = []

        if let header = page.header, header.views.count > 1 {
            viewTabs = header.views.map(\.view)
            let segmented = UISegmentedControl(items: header.views.map { ChatWords.reviewView($0.view) })
            segmented.translatesAutoresizingMaskIntoConstraints = false
            if let index = viewTabs.firstIndex(of: header.view) {
                segmented.selectedSegmentIndex = index
            }
            segmented.accessibilityIdentifier = "review.views"
            segmented.accessibilityLabel = ChatWords.reviewView(header.view)
            segmented.accessibilityValue = header.view.rawValue
            segmented.addAction(UIAction { [weak self, weak segmented] _ in
                guard let self, let segmented else { return }
                let idx = segmented.selectedSegmentIndex
                guard self.viewTabs.indices.contains(idx) else { return }
                let chosen = self.viewTabs[idx]
                segmented.accessibilityLabel = ChatWords.reviewView(chosen)
                segmented.accessibilityValue = chosen.rawValue
                self.onSelectView?(chosen)
            }, for: .valueChanged)
            stack.addArrangedSubview(segmented)
        }

        for banner in page.banners {
            let card = ReviewBannerCardView(banner: banner, design: design) {
                onBannerAction(banner)
            }
            stack.addArrangedSubview(card)
        }

        if let empty = page.empty {
            let label = AmuxLabel(ChatWords.reviewEmpty(empty), role: .body, ink: design.inkMuted, design: design)
            let box = VStackView(
                spacing: 10,
                alignment: .fill,
                insets: UIEdgeInsets(top: Space.m, left: 0, bottom: Space.m, right: 0),
                arrangedSubviews: [label]
            )
            box.isAccessibilityElement = true
            box.accessibilityIdentifier = "review.empty"
            box.accessibilityLabel = ChatWords.reviewEmpty(empty)
            box.accessibilityValue = empty.rawValue
            stack.addArrangedSubview(box)
        }
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard width > 0 else { return 0 }
        let target = CGSize(width: width, height: UIView.layoutFittingCompressedSize.height)
        return ceil(systemLayoutSizeFitting(
            target, withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel
        ).height)
    }
}

/// A comment being written on the lines picked, or one written before being
/// changed, at the foot of the page over the keyboard: the lines it is about
/// stay in sight.
final class ReviewCommentFieldView: AmuxView, UITextViewDelegate {
    var onTextChanged: (@MainActor (String) -> Void)?
    var onDelete: (@MainActor () -> Void)?
    var onCancel: (@MainActor () -> Void)?
    var onSave: (@MainActor () -> Void)?

    private let frosted: FrostedView
    private let headerRow: HStackView
    private let headerLabel: AmuxLabel
    private let deleteButton: AmuxButton
    private let cancelButton: AmuxButton
    private let textContainer = UIView()
    private let noteView = UITextView()
    private let placeholderLabel: AmuxLabel
    private let noteHeight: NSLayoutConstraint
    private let saveButton: AmuxButton
    private let saveCircle = UIView()
    private let saveIcon: AmuxIconView

    private var canDelete = false
    private var suppressCallback = false

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.frosted = FrostedView(finish: .panel, cornerRadius: 25, design: design)
        self.headerLabel = AmuxLabel("", role: .caption, ink: design.inkMuted, design: design)
        let deleteLabel = AmuxLabel(String(localized: "Delete"), role: .detail, ink: design.removed, alignment: .center, design: design)
        self.deleteButton = AmuxButton(
            identifier: "review.delete",
            label: String(localized: "Delete"),
            style: .control,
            design: design,
            content: deleteLabel
        )
        self.headerRow = HStackView(
            spacing: 8,
            alignment: .center,
            insets: UIEdgeInsets(top: 4, left: 16, bottom: 0, right: 12),
            arrangedSubviews: [headerLabel, UIView(), deleteButton]
        )

        let xIcon = AmuxIconView(.x, size: 20, fixed: true, tint: design.ink.uiColor)
        self.cancelButton = AmuxButton(
            identifier: "review.cancel",
            label: String(localized: "Cancel"),
            style: .control,
            design: design,
            content: xIcon
        )
        self.placeholderLabel = AmuxLabel("", role: .body, ink: design.inkFaint, lines: 1, design: design)
        self.saveIcon = AmuxIconView(.arrowUp, size: 20, fixed: true, tint: design.inkFaint.uiColor)
        self.saveButton = AmuxButton(
            identifier: "review.add",
            label: String(localized: "Comment"),
            style: .control,
            design: design
        )
        self.noteHeight = noteView.heightAnchor.constraint(equalToConstant: 44)
        super.init(design: design, frame: frame)

        translatesAutoresizingMaskIntoConstraints = false

        deleteButton.constrainMinSize(width: 44, height: 36)
        deleteButton.onTap(owner: self) { view in view.onDelete?() }

        cancelButton.constrainSize(width: 44, height: 44)
        cancelButton.onTap(owner: self) { view in view.onCancel?() }

        noteView.translatesAutoresizingMaskIntoConstraints = false
        noteView.backgroundColor = .clear
        noteView.textColor = design.ink.uiColor
        noteView.font = design.uiFont(.body, traits: traitCollection)
        noteView.textContainerInset = UIEdgeInsets(top: 12, left: 0, bottom: 12, right: 0)
        noteView.textContainer.lineFragmentPadding = 0
        noteView.isScrollEnabled = false
        noteView.delegate = self
        noteView.accessibilityIdentifier = "review.note"
        noteHeight.priority = .defaultHigh
        noteHeight.isActive = true

        placeholderLabel.isUserInteractionEnabled = false
        placeholderLabel.isAccessibilityElement = false

        textContainer.translatesAutoresizingMaskIntoConstraints = false
        textContainer.addPinnedSubview(noteView)
        textContainer.addSubview(placeholderLabel)
        NSLayoutConstraint.activate([
            placeholderLabel.leadingAnchor.constraint(equalTo: textContainer.leadingAnchor),
            placeholderLabel.trailingAnchor.constraint(lessThanOrEqualTo: textContainer.trailingAnchor),
            placeholderLabel.topAnchor.constraint(equalTo: textContainer.topAnchor, constant: 12),
        ])

        saveCircle.translatesAutoresizingMaskIntoConstraints = false
        saveCircle.constrainSize(width: 36, height: 36)
        saveCircle.layer.cornerRadius = 18
        saveCircle.addSubview(saveIcon)
        saveIcon.center(in: saveCircle)

        let saveSlot = UIView()
        saveSlot.translatesAutoresizingMaskIntoConstraints = false
        saveSlot.constrainSize(width: 44, height: 44)
        saveSlot.addSubview(saveCircle)
        saveCircle.center(in: saveSlot)
        saveButton.setContent(saveSlot)
        saveButton.onTap(owner: self) { view in view.onSave?() }

        let inputRow = HStackView(
            spacing: 4,
            alignment: .bottom,
            insets: UIEdgeInsets(top: 2, left: 4, bottom: 2, right: 4),
            arrangedSubviews: [cancelButton, textContainer, saveButton]
        )

        let outer = VStackView(spacing: 0, arrangedSubviews: [headerRow, inputRow])
        frosted.contentView.addPinnedSubview(outer)
        addPinnedSubview(
            frosted,
            insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: 0, right: design.metrics.gutter)
        )
        refreshState()
    }

    func configure(on heading: String, text: String?, canDelete: Bool) {
        self.canDelete = canDelete
        headerRow.isHidden = !canDelete
        headerLabel.text = heading
        placeholderLabel.text = canDelete ? String(localized: "Comment") : heading
        noteView.accessibilityLabel = heading

        if let text, noteView.text != text {
            suppressCallback = true
            noteView.text = text
            suppressCallback = false
        }
        saveButton.accessibilityIdentifier = canDelete ? "review.save" : "review.add"
        saveButton.accessibilityLabel = canDelete ? String(localized: "Save") : String(localized: "Comment")
        saveIcon.icon = canDelete ? .check : .arrowUp
        refreshState()
    }

    func focus() {
        _ = noteView.becomeFirstResponder()
    }

    func resign() {
        noteView.resignFirstResponder()
    }

    override func applyAppearance() {
        super.applyAppearance()
        noteView.font = design.uiFont(.body, traits: traitCollection)
        updateNoteHeight()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        updateNoteHeight()
    }

    func textViewDidChange(_ textView: UITextView) {
        refreshState()
        guard !suppressCallback else { return }
        onTextChanged?(textView.text ?? "")
    }

    private func refreshState() {
        let text = noteView.text ?? ""
        let blank = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        placeholderLabel.isHidden = !text.isEmpty
        noteView.accessibilityValue = text
        saveButton.isEnabled = !blank
        saveCircle.backgroundColor = blank ? design.sunken.uiColor : design.ink.uiColor
        saveIcon.tintColor = blank ? design.inkFaint.uiColor : design.ground.uiColor
        updateNoteHeight()
    }

    private func updateNoteHeight() {
        let width = noteView.bounds.width
        let lineHeight = (noteView.font ?? design.uiFont(.body, traits: traitCollection)).lineHeight
        let minHeight = ceil(lineHeight + 24)
        let maxHeight = ceil(lineHeight * 6 + 24)
        guard width > 1 else {
            noteHeight.constant = minHeight
            return
        }
        let fitting = ceil(noteView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height)
        let clamped = min(maxHeight, max(minHeight, fitting))
        noteView.isScrollEnabled = fitting > maxHeight + 1
        if abs(noteHeight.constant - clamped) >= 0.5 {
            noteHeight.constant = clamped
        }
    }
}
