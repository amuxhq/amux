import AmuxValues
import AmuxWords
import AppKit

/// Above the composer while the agent's account needs signing in: who must
/// sign in, the account and what went wrong, how to sign in on the agent's
/// host, and that sending tries again. Nothing in amux can sign the
/// provider in, so the composer under it still sends, and the provider's
/// next good answer takes the notice away.
final class SignInNoticeView: MacView {
    private let notice: ComposerNoticeView

    init(signIn: SignInView, host: String) {
        self.notice = ComposerNoticeView(
            title: ChatWords.needsSignIn(signIn.providerName),
            detail: ChatWords.signInDetail(signIn, host: host)
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(notice)
    }

    func update(signIn: SignInView, host: String) {
        notice.update(
            title: ChatWords.needsSignIn(signIn.providerName),
            detail: ChatWords.signInDetail(signIn, host: host)
        )
    }
}

/// A card above the composer: what is wrong, and what to know or do.
final class ComposerNoticeView: MacView {
    private let surface = MacSurfaceView(
        fill: Palette.nsRaised,
        border: Palette.nsLine,
        borderWidth: 1,
        cornerRadius: Radius.composer
    )
    private let iconView = MacIconView(.circleAlert, size: 15, tint: Palette.nsCaution)
    private let titleLabel = MacLabel("", size: .body, weight: .medium, color: Palette.nsText, lines: 0)
    private let detailLabel = NSTextField(wrappingLabelWithString: "")
    private var detailText = ""

    init(title: String, detail: String) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let iconWrap = NSView()
        iconWrap.translatesAutoresizingMaskIntoConstraints = false
        iconWrap.addPinnedSubview(iconView, insets: NSEdgeInsets(top: 1, left: 0, bottom: 0, right: 0))

        detailLabel.translatesAutoresizingMaskIntoConstraints = false
        detailLabel.isEditable = false
        detailLabel.isSelectable = true
        detailLabel.isBordered = false
        detailLabel.drawsBackground = false
        detailLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let textStack = MacVStackView(spacing: 3, alignment: .leading, arrangedSubviews: [titleLabel, detailLabel])
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        titleLabel.widthAnchor.constraint(lessThanOrEqualTo: textStack.widthAnchor).isActive = true
        detailLabel.widthAnchor.constraint(lessThanOrEqualTo: textStack.widthAnchor).isActive = true

        let row = MacHStackView(
            spacing: 10,
            alignment: .top,
            insets: NSEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: [iconWrap, textStack]
        )
        surface.addPinnedSubview(row)
        addPinnedSubview(surface)

        update(title: title, detail: detail)
    }

    func update(title: String, detail: String) {
        titleLabel.stringValue = title
        detailText = detail
        applyDetailText()
    }

    override func applyAppearance() {
        super.applyAppearance()
        applyDetailText()
    }

    private func applyDetailText() {
        detailLabel.attributedStringValue = Self.attributedWithCode(detailText)
    }

    /// Renders backtick-delimited inline code spans in `Faces.mono(.small)`,
    /// matching `ChatWords.withCode(_:)`.
    private static func attributedWithCode(_ text: String) -> NSAttributedString {
        let baseFont = Faces.ui(.meta)
        let codeFont = Faces.mono(.small)
        let color = Palette.nsTextSecondary
        let baseAttrs: [NSAttributedString.Key: Any] = [.font: baseFont, .foregroundColor: color]
        let codeAttrs: [NSAttributedString.Key: Any] = [.font: codeFont, .foregroundColor: color]

        let parts = text.components(separatedBy: "`")
        guard parts.count >= 3 else {
            return NSAttributedString(string: text, attributes: baseAttrs)
        }
        let out = NSMutableAttributedString()
        for (index, part) in parts.enumerated() {
            let unclosed = index == parts.count - 1 && index % 2 == 1
            if unclosed {
                out.append(NSAttributedString(string: "`" + part, attributes: baseAttrs))
            } else if index % 2 == 1 {
                out.append(NSAttributedString(string: part, attributes: codeAttrs))
            } else {
                out.append(NSAttributedString(string: part, attributes: baseAttrs))
            }
        }
        return out
    }
}
