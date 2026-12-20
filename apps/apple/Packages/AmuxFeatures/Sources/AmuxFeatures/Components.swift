import AmuxCore
import AmuxDesign
import AmuxWords
import UIKit

/// One line of what a destructive act does: a check for what stays, a cross
/// in the colour of what a change takes away for what goes.
final class ConsequenceView: AmuxView {
    init(_ glyph: AmuxIcon, kept: Bool, _ text: String, design: Design = .app) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        let icon = AmuxIconView(
            glyph, size: 14, tint: kept ? design.inkMuted.uiColor : design.removed.uiColor)
        let label = AmuxLabel(text, role: .detail, ink: design.inkMuted, design: design)
        let row = HStackView(spacing: 9, alignment: .firstBaseline, arrangedSubviews: [icon, label])
        addPinnedSubview(row)
        isAccessibilityElement = true
        accessibilityLabel = text
    }
}

/// The accent dot a list row or tab carries while something needs the person.
public final class NeedsYouDotView: AmuxView {
    public init(design: Design = .app) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        constrainSize(width: 8, height: 8)
        layer.cornerRadius = 4
        backgroundColor = design.accent.uiColor
    }
}

/// Settings-style row: leading optional glyph, label, optional trailing value
/// (with optional provider mark) and optional chevron. Stacks label over value
/// at accessibility Dynamic Type sizes.
public final class SettingsFieldRow: AmuxView {
    private let iconView: AmuxIconView?
    private let labelView: AmuxLabel
    private let markView: ProviderMarkUIView?
    private let valueLabel: AmuxLabel?
    private let chevronView: AmuxIconView?
    private let textStack: HStackView

    public init(
        label: String,
        value: String? = nil,
        mono: Bool = false,
        glyph: AmuxIcon? = nil,
        chevron: Bool = true,
        tint: UIColor? = nil,
        mark: String? = nil,
        truncation: NSLineBreakMode = .byTruncatingHead,
        design: Design = .app
    ) {
        self.iconView = glyph.map { AmuxIconView($0, size: 18, tint: design.inkMuted.uiColor) }
        self.labelView = AmuxLabel(label, role: .body, ink: design.ink, design: design)
        if let tint { labelView.textColor = tint }
        labelView.setContentCompressionResistancePriority(.required, for: .horizontal)
        labelView.setContentHuggingPriority(.defaultHigh, for: .horizontal)

        if let mark, ProviderMarks.has(mark) {
            let mv = ProviderMarkUIView(provider: mark, name: value ?? mark, size: 15, ink: design.inkMuted.uiColor, design: design)
            mv.isAccessibilityElement = false
            self.markView = mv
        } else {
            self.markView = nil
        }

        if let value {
            let vl = AmuxLabel(value, role: mono ? .mono : .body, ink: design.inkMuted, lines: 1, design: design)
            vl.lineBreakMode = truncation
            vl.textAlignment = .right
            vl.setContentHuggingPriority(.defaultLow, for: .horizontal)
            self.valueLabel = vl
        } else {
            self.valueLabel = nil
        }

        self.chevronView = chevron ? AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor) : nil

        var middleViews: [UIView] = [labelView]
        if let valueLabel {
            if let markView {
                let valueCluster = HStackView(spacing: 6, alignment: .center, arrangedSubviews: [markView, valueLabel])
                middleViews.append(valueCluster)
            } else {
                middleViews.append(valueLabel)
            }
        }
        self.textStack = HStackView(
            spacing: 10,
            alignment: .center,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: 2,
            arrangedSubviews: middleViews
        )

        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 44)

        var outerViews: [UIView] = []
        if let iconView {
            let slot = UIView()
            slot.translatesAutoresizingMaskIntoConstraints = false
            slot.constrainSize(width: 20)
            slot.addSubview(iconView)
            iconView.center(in: slot)
            outerViews.append(slot)
        }
        outerViews.append(textStack)
        if let chevronView {
            outerViews.append(chevronView)
        }
        let outer = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 13, left: 14, bottom: 13, right: 14),
            arrangedSubviews: outerViews
        )
        addPinnedSubview(outer)
        updateValueWrapping()
    }

    public func updateValue(_ value: String) {
        valueLabel?.text = value
    }

    public override func applyAppearance() {
        super.applyAppearance()
        updateValueWrapping()
    }

    private func updateValueWrapping() {
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        valueLabel?.numberOfLines = accessible ? 0 : 1
        valueLabel?.textAlignment = accessible ? .natural : .right
    }
}

/// Quiet uppercase section heading.
public final class SectionHeadView: AmuxView {
    public init(title: String, trailing: String? = nil, design: Design = .app) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        let titleLabel = AmuxLabel(title.uppercased(), role: .sectionTitle, ink: design.inkFaint, design: design)
        var views: [UIView] = [titleLabel, UIView()]
        if let trailing {
            views.append(AmuxLabel(trailing, role: .caption, ink: design.inkFaint, design: design))
        }
        let row = HStackView(
            spacing: 8,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: 2, bottom: 0, right: 0),
            arrangedSubviews: views
        )
        addPinnedSubview(row)
        isAccessibilityElement = true
        accessibilityTraits = [.header]
        accessibilityLabel = [title, trailing].compactMap { $0 }.joined(separator: ", ")
    }
}

/// Four-weight action button matching `ActionLabel.Kind`.
public enum ActionKind: Sendable {
    case primary, destructive, quiet, outline, plain
}

/// Styled `AmuxButton` pill/filled button for primary, destructive, quiet,
/// outline, and plain actions.
public final class ActionButton: AmuxView {
    public let button: AmuxButton
    private let pill = UIView()
    private let titleLabel: AmuxLabel
    private var kind: ActionKind

    public init(
        _ title: String,
        kind: ActionKind = .primary,
        fill: Bool = false,
        identifier: String,
        accessibilityLabel: String? = nil,
        design: Design = .app,
        action: @escaping @MainActor () -> Void = {}
    ) {
        self.kind = kind
        self.titleLabel = AmuxLabel(title, role: .bodyEmphasis, ink: design.ink, lines: 1, alignment: .center, design: design)
        self.button = AmuxButton(
            identifier: identifier,
            label: accessibilityLabel ?? title,
            style: .control,
            design: design
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        pill.translatesAutoresizingMaskIntoConstraints = false
        pill.layer.cornerRadius = design.metrics.controlRadius
        pill.layer.cornerCurve = .continuous
        pill.constrainMinSize(height: 44)
        pill.addPinnedSubview(titleLabel, insets: UIEdgeInsets(top: 11, left: 16, bottom: 11, right: 16))
        if !fill {
            setContentHuggingPriority(.required, for: .horizontal)
        }
        button.setContent(pill)
        button.onTap = action
        addPinnedSubview(button)
        applyAppearance()
    }

    public func setTitle(_ title: String, accessibilityLabel: String? = nil) {
        titleLabel.text = title
        button.accessibilityLabel = accessibilityLabel ?? title
    }

    public func setEnabled(_ enabled: Bool) {
        button.isEnabled = enabled
    }

    public func setKind(_ kind: ActionKind) {
        guard self.kind != kind else { return }
        self.kind = kind
        applyAppearance()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        switch kind {
        case .primary:
            titleLabel.textColor = design.ground.uiColor
            pill.backgroundColor = design.ink.uiColor
            pill.layer.borderWidth = 0
        case .destructive:
            titleLabel.textColor = .white
            pill.backgroundColor = design.removed.uiColor
            pill.layer.borderWidth = 0
        case .quiet:
            titleLabel.textColor = design.ink.uiColor
            pill.backgroundColor = design.sunken.uiColor
            pill.layer.borderWidth = 0
        case .outline:
            titleLabel.textColor = design.ink.uiColor
            pill.backgroundColor = .clear
            pill.layer.borderWidth = 1
            pill.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
        case .plain:
            titleLabel.textColor = design.accent.uiColor
            pill.backgroundColor = .clear
            pill.layer.borderWidth = 0
        }
    }
}

/// Pair of equal-width buttons that automatically stack vertically at
/// accessibility Dynamic Type sizes.
final class ButtonPairView: HStackView {
    init(_ buttons: [UIView]) {
        super.init(
            spacing: 10,
            alignment: .fill,
            distribution: .fillEqually,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .fill,
            accessibilitySpacing: 8,
            arrangedSubviews: buttons
        )
    }
}

/// Floating frosted container pinned at the bottom of a screen above the home
/// indicator.
public final class BottomActionView: AmuxView {
    public let frosted: FrostedView
    public let stack = VStackView(spacing: 8)

    public init(design: Design = .app) {
        self.frosted = FrostedView(finish: .panel, cornerRadius: design.metrics.floatRadius, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        frosted.contentView.addPinnedSubview(stack, insets: UIEdgeInsets(top: 12, left: 14, bottom: 12, right: 14))
        addPinnedSubview(frosted, insets: UIEdgeInsets(top: 0, left: 12, bottom: 10, right: 12))
    }
}

/// Supporting prose label, rendering backtick-delimited commands in mono.
public final class ExplainLabel: AmuxView {
    private let label = UILabel()
    private var rawText: String

    public init(_ text: String, design: Design = .app) {
        self.rawText = text
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        label.translatesAutoresizingMaskIntoConstraints = false
        label.numberOfLines = 0
        addPinnedSubview(label)
        refresh()
    }

    public var text: String {
        get { rawText }
        set {
            guard newValue != rawText else { return }
            rawText = newValue
            refresh()
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        refresh()
    }

    private func refresh() {
        label.attributedText = design.withCodeAttributed(rawText, role: .detail, traits: traitCollection)
        accessibilityLabel = rawText
    }
}

/// Radio indicator (chosen or unchosen).
final class RadioView: AmuxView {
    var chosen: Bool {
        didSet { if chosen != oldValue { applyAppearance() } }
    }
    private let outerLayer = CAShapeLayer()
    private let innerLayer = CAShapeLayer()

    init(chosen: Bool, design: Design = .app) {
        self.chosen = chosen
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        constrainSize(width: 18, height: 18)
        layer.addSublayer(outerLayer)
        layer.addSublayer(innerLayer)
        applyAppearance()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        outerLayer.frame = bounds
        outerLayer.path = CGPath(ellipseIn: bounds.insetBy(dx: 1.5, dy: 1.5), transform: nil)
        innerLayer.frame = bounds
        innerLayer.path = CGPath(ellipseIn: bounds.insetBy(dx: 5.5, dy: 5.5), transform: nil)
    }

    override func applyAppearance() {
        super.applyAppearance()
        let mark = design.ink.uiColor.resolvedColor(with: traitCollection).cgColor
        let hairline = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
        outerLayer.fillColor = nil
        outerLayer.strokeColor = chosen ? mark : hairline
        outerLayer.lineWidth = chosen ? 2 : 1
        innerLayer.fillColor = chosen ? mark : nil
    }
}

/// Working indicator paired with a status message (replaces `WaitingLine` and
/// `SigningIn`).
final class WaitingLineView: AmuxView {
    private let mark: StateMarkView
    private let label: AmuxLabel

    init(title: String, role: Design.Role = .bodyEmphasis, design: Design = .app) {
        self.mark = StateMarkView(state: .working, design: design)
        self.label = AmuxLabel(title, role: role, ink: design.ink, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 44)
        let row = HStackView(spacing: 8, alignment: .center, arrangedSubviews: [mark, label])
        addSubview(row)
        row.center(in: self)
        row.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor).isActive = true
        row.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor).isActive = true
        isAccessibilityElement = true
        accessibilityLabel = title
    }

    func setTitle(_ title: String) {
        label.text = title
        accessibilityLabel = title
    }
}

/// How a key is written where a person has to read it.
public enum Fingerprint {
    public static func grouped(_ fingerprint: String) -> String {
        stride(from: 0, to: fingerprint.count, by: 4).map { start in
            String(Array(fingerprint)[start..<min(start + 4, fingerprint.count)])
        }.joined(separator: " ")
    }
}

/// Plain pill/icon bar button helper for navigation bars.
@MainActor
public func makeNavIconButton(
    icon: AmuxIcon,
    size: CGFloat = 22,
    identifier: String,
    label: String,
    design: Design = .app,
    action: @escaping @MainActor () -> Void
) -> UIBarButtonItem {
    let item = UIBarButtonItem(
        image: icon.uiImage(size: size),
        primaryAction: UIAction { _ in action() }
    )
    item.accessibilityIdentifier = identifier
    item.accessibilityLabel = label
    item.tintColor = design.ink.uiColor
    return item
}

/// A repository's tile: the first and last letter of its name in white on
/// its colour, or a folder/agent icon when outside a repository.
public final class RepositoryTileUIView: AmuxView {
    private let label = UILabel()
    private let iconView: AmuxIconView
    private var tileSize: CGFloat

    public init(
        repository: Repository?,
        native: Bool = false,
        size: CGFloat = 16,
        design: Design = .app
    ) {
        self.tileSize = size
        self.iconView = AmuxIconView(native ? .agent : .folder, size: (size * 0.5) * 1.3, fixed: true, tint: design.inkMuted.uiColor)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        layer.cornerRadius = size * 0.25
        layer.cornerCurve = .continuous
        clipsToBounds = true
        constrainSize(width: size, height: size)

        label.translatesAutoresizingMaskIntoConstraints = false
        label.textAlignment = .center
        label.textColor = .white
        let fontSize = max(7, size * 0.5)
        let desc = UIFont.systemFont(ofSize: fontSize, weight: .bold).fontDescriptor.withDesign(.rounded)
        label.font = desc.map { UIFont(descriptor: $0, size: fontSize) } ?? .systemFont(ofSize: fontSize, weight: .bold)
        addPinnedSubview(label)
        addSubview(iconView)
        iconView.center(in: self)

        update(repository: repository, native: native)
    }

    public func update(repository: Repository?, native: Bool = false) {
        if let repository {
            label.isHidden = false
            iconView.isHidden = true
            label.attributedText = NSAttributedString(
                string: repository.mark.uppercased(),
                attributes: [.kern: -0.2, .font: label.font as Any, .foregroundColor: UIColor.white]
            )
            backgroundColor = ProviderMarkUIView.uiColor(repository.colour)
        } else {
            label.isHidden = true
            iconView.isHidden = false
            iconView.icon = native ? .agent : .folder
            backgroundColor = design.sunken.uiColor
        }
    }
}

/// Account monogram / profile picture circle.
public final class InitialsDiscView: AmuxView {
    private let initialsLabel = UILabel()
    private let imageView = UIImageView()
    private var loadedURL: URL?
    private var loadTask: Task<Void, Never>?

    public init(
        name: String,
        pictureURL: URL?,
        signedIn: Bool,
        filled: Bool,
        size: CGFloat = 30,
        design: Design = .app
    ) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        layer.cornerRadius = size / 2
        clipsToBounds = true
        constrainSize(width: size, height: size)

        initialsLabel.translatesAutoresizingMaskIntoConstraints = false
        initialsLabel.textAlignment = .center
        initialsLabel.font = .systemFont(ofSize: size * 0.36, weight: .semibold)
        addPinnedSubview(initialsLabel)

        imageView.translatesAutoresizingMaskIntoConstraints = false
        imageView.contentMode = .scaleAspectFill
        imageView.clipsToBounds = true
        addPinnedSubview(imageView)

        update(name: name, pictureURL: pictureURL, signedIn: signedIn, filled: filled)
    }

    public func update(name: String, pictureURL: URL?, signedIn: Bool, filled: Bool) {
        initialsLabel.text = Self.initials(of: name)
        initialsLabel.textColor = filled ? design.onAccent.uiColor : design.inkMuted.uiColor
        backgroundColor = filled ? design.accent.uiColor : design.sunken.uiColor
        alpha = signedIn ? 1 : 0.5
        if pictureURL != loadedURL {
            loadTask?.cancel()
            loadedURL = pictureURL
            if let url = pictureURL {
                if let cached = AccountPictureCache.shared.image(for: url) {
                    imageView.image = cached
                } else {
                    imageView.image = nil
                    loadTask = Task { [weak self] in
                        guard let image = await AccountPictureCache.shared.load(url), !Task.isCancelled else { return }
                        self?.imageView.image = image
                    }
                }
            } else {
                imageView.image = nil
            }
        }
    }

    public static func initials(of name: String) -> String {
        let words = name.split(separator: " ").prefix(2)
        guard let first = words.first else { return "?" }
        let letters = words.count > 1
            ? words.compactMap(\.first).map(String.init).joined()
            : String(first.prefix(2))
        return letters.uppercased()
    }
}

/// Shared in-memory cache of downloaded account profile pictures used by
/// `InitialsDiscView` and the home account menu renderer.
@MainActor
final class AccountPictureCache {
    static let shared = AccountPictureCache()

    private var images: [URL: UIImage] = [:]
    private var attempted: Set<URL> = []

    func hasAttempted(_ url: URL) -> Bool {
        attempted.contains(url)
    }

    func image(for url: URL) -> UIImage? {
        images[url]
    }

    func load(_ url: URL) async -> UIImage? {
        if let existing = images[url] { return existing }
        attempted.insert(url)
        guard let (data, _) = try? await URLSession.shared.data(from: url),
              !Task.isCancelled,
              let image = UIImage(data: data)
        else { return nil }
        images[url] = image
        return image
    }
}

/// Something a list asks of the person, above its rows.
struct CalloutItem: Identifiable {
    let id: String
    let glyph: AmuxIcon
    let title: String
    let detail: String?
    let button: String?
    let identifier: String?
    let working: Bool
    let action: @MainActor () -> Void
    let dismiss: (@MainActor () -> Void)?

    init(
        id: String,
        glyph: AmuxIcon,
        title: String,
        detail: String? = nil,
        button: String? = nil,
        identifier: String? = nil,
        working: Bool = false,
        dismiss: (@MainActor () -> Void)? = nil,
        action: @escaping @MainActor () -> Void
    ) {
        self.id = id
        self.glyph = glyph
        self.title = title
        self.detail = detail
        self.button = button
        self.identifier = identifier
        self.working = working
        self.dismiss = dismiss
        self.action = action
    }
}

/// Horizontal strip (or single full-width card) of callouts above a list.
final class CalloutStripView: AmuxView {
    private let scrollView = UIScrollView()
    private let stack = HStackView(spacing: Space.s, alignment: .fill)
    private var cardWidthConstraints: [NSLayoutConstraint] = []

    override init(design: Design = .app, frame: CGRect = .zero) {
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.alwaysBounceVertical = false
        scrollView.clipsToBounds = false
        addPinnedSubview(scrollView)
        scrollView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            stack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor, constant: Space.margin),
            stack.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor, constant: -Space.margin),
            stack.heightAnchor.constraint(equalTo: scrollView.frameLayoutGuide.heightAnchor),
        ])
    }

    func update(callouts: [CalloutItem]) {
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        cardWidthConstraints = []
        let single = callouts.count == 1
        scrollView.isScrollEnabled = !single
        for callout in callouts {
            let card = makeCard(callout)
            stack.addArrangedSubview(card)
            let width = card.widthAnchor.constraint(
                equalTo: scrollView.frameLayoutGuide.widthAnchor,
                multiplier: single ? 1.0 : 0.86,
                constant: single ? -(Space.margin * 2) : -(Space.margin * 2 * 0.86)
            )
            width.isActive = true
            cardWidthConstraints.append(width)
        }
    }

    private func makeCard(_ callout: CalloutItem) -> UIView {
        let id = callout.identifier ?? "home.callout.\(callout.id)"

        let leadingSlot = UIView()
        leadingSlot.translatesAutoresizingMaskIntoConstraints = false
        leadingSlot.constrainSize(width: 24, height: 24)
        let leading: UIView = callout.working
            ? StateMarkView(state: .working, design: design)
            : AmuxIconView(callout.glyph, size: 23, fixed: true, tint: design.inkMuted.uiColor)
        leadingSlot.addSubview(leading)
        leading.center(in: leadingSlot)

        let titleLabel = AmuxLabel(callout.title, role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
        var textViews: [UIView] = [titleLabel]
        if let detail = callout.detail {
            textViews.append(AmuxLabel(detail, role: .caption, ink: design.inkMuted, lines: 1, design: design))
        }
        let words = VStackView(spacing: Space.xxs, alignment: .leading, arrangedSubviews: textViews)
        words.setContentHuggingPriority(.defaultLow, for: .horizontal)
        words.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let trailing: UIView
        if let buttonTitle = callout.button {
            let pill = UIView()
            pill.translatesAutoresizingMaskIntoConstraints = false
            pill.backgroundColor = design.accent.uiColor
            pill.layer.cornerRadius = 15
            pill.layer.cornerCurve = .continuous
            pill.constrainSize(height: 30)
            let pillLabel = AmuxLabel(
                buttonTitle,
                role: .caption,
                ink: design.onAccent,
                weight: .semibold,
                lines: 1,
                design: design
            )
            pill.addPinnedSubview(pillLabel, insets: UIEdgeInsets(top: 0, left: Space.m, bottom: 0, right: Space.m))
            pill.setContentHuggingPriority(.required, for: .horizontal)
            pill.setContentCompressionResistancePriority(.required, for: .horizontal)
            trailing = pill
        } else {
            let chevron = AmuxIconView(.chevronRight, size: 16, fixed: true, tint: design.inkFaint.uiColor)
            chevron.setContentHuggingPriority(.required, for: .horizontal)
            chevron.setContentCompressionResistancePriority(.required, for: .horizontal)
            trailing = chevron
        }

        let face = HStackView(
            spacing: Space.m,
            alignment: .center,
            insets: UIEdgeInsets(
                top: Space.s,
                left: Space.m,
                bottom: Space.s,
                right: callout.dismiss == nil ? Space.m : 0
            ),
            arrangedSubviews: [leadingSlot, words, trailing]
        )
        face.constrainMinSize(height: 60)

        let faceButton = AmuxButton(
            identifier: id,
            label: callout.title,
            style: .control,
            design: design,
            content: face
        )
        faceButton.isEnabled = !callout.working
        faceButton.accessibilityValue = callout.working ? "working" : nil
        faceButton.onTap = {
            guard !callout.working else { return }
            callout.action()
        }

        let container = UIView()
        container.translatesAutoresizingMaskIntoConstraints = false
        container.backgroundColor = design.sunken.uiColor
        container.layer.cornerRadius = design.metrics.controlRadius
        container.layer.cornerCurve = .continuous
        container.clipsToBounds = true
        container.constrainMinSize(height: 60)

        if let dismiss = callout.dismiss {
            let xIcon = AmuxIconView(.x, size: 16, fixed: true, tint: design.inkFaint.uiColor)
            let xHolder = UIView()
            xHolder.translatesAutoresizingMaskIntoConstraints = false
            xHolder.addSubview(xIcon)
            xIcon.center(in: xHolder)
            let dismissBtn = AmuxButton(
                identifier: "\(id).dismiss",
                label: String(localized: "Dismiss"),
                style: .control,
                design: design,
                content: xHolder
            )
            dismissBtn.constrainSize(width: 44, height: 60)
            dismissBtn.onTap = dismiss
            let row = HStackView(spacing: 0, alignment: .fill, arrangedSubviews: [faceButton, dismissBtn])
            container.addPinnedSubview(row)
        } else {
            container.addPinnedSubview(faceButton)
        }
        return container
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
