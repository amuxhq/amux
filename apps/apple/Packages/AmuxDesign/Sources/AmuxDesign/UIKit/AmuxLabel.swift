import UIKit

/// A `UILabel` bound to a `Design.Role` and `Ramp`, automatically tracking
/// Dynamic Type changes with the bundled variable font (`Faces`) and exact
/// role tracking (`Design.tracking(_:)`).
public final class AmuxLabel: UILabel {
    public let design: Design
    public var role: Design.Role {
        didSet {
            if role != oldValue { refreshFontAndText() }
        }
    }
    public var weightOverride: UIFont.Weight? {
        didSet {
            if weightOverride != oldValue { refreshFontAndText() }
        }
    }
    public var isItalic: Bool {
        didSet {
            if isItalic != oldValue { refreshFontAndText() }
        }
    }
    public var monospacedDigits: Bool {
        didSet {
            if monospacedDigits != oldValue { refreshFontAndText() }
        }
    }
    public var ink: Ramp {
        didSet {
            if ink != oldValue {
                textColor = ink.uiColor
                if design.tracking(role) != 0 { applyText() }
            }
        }
    }

    private var rawText: String?

    public init(
        _ text: String? = nil,
        role: Design.Role = .body,
        ink: Ramp = Design.app.ink,
        weight: UIFont.Weight? = nil,
        italic: Bool = false,
        monospacedDigits: Bool = false,
        lines: Int = 0,
        alignment: NSTextAlignment = .natural,
        design: Design = .app
    ) {
        self.design = design
        self.role = role
        self.ink = ink
        self.weightOverride = weight
        self.isItalic = italic
        self.monospacedDigits = monospacedDigits
        self.rawText = text
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        numberOfLines = lines
        textAlignment = alignment
        textColor = ink.uiColor
        adjustsFontForContentSizeCategory = false
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (self: Self, _) in
            self.refreshFontAndText()
        }
        refreshFontAndText()
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    public override var text: String? {
        get { rawText ?? super.text }
        set {
            guard newValue == nil || newValue != rawText else { return }
            rawText = newValue
            applyText()
        }
    }

    /// Words with looks of their own, which stay as the font is made anew.
    public override var attributedText: NSAttributedString? {
        get { super.attributedText }
        set {
            rawText = nil
            super.attributedText = newValue
        }
    }

    private func refreshFontAndText() {
        var resolved = design.uiFont(
            role, traits: traitCollection, weight: weightOverride, italic: isItalic)
        if monospacedDigits {
            let descriptor = resolved.fontDescriptor.addingAttributes([
                .featureSettings: [
                    [
                        UIFontDescriptor.FeatureKey.type: kNumberSpacingType,
                        UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
                    ]
                ]
            ])
            resolved = UIFont(descriptor: descriptor, size: resolved.pointSize)
        }
        font = resolved
        if rawText != nil { applyText() }
    }

    private func applyText() {
        let tracking = design.tracking(role)
        guard let value = rawText else {
            super.attributedText = nil
            super.text = nil
            return
        }
        if tracking == 0 {
            super.text = value
        } else {
            let paragraph = NSMutableParagraphStyle()
            paragraph.alignment = textAlignment
            paragraph.lineBreakMode = lineBreakMode
            super.attributedText = NSAttributedString(
                string: value,
                attributes: [
                    .font: font as Any,
                    .foregroundColor: textColor as Any,
                    .kern: tracking,
                    .paragraphStyle: paragraph,
                ]
            )
        }
    }
}
