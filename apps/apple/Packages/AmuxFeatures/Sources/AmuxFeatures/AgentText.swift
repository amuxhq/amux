import AmuxCore
import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit

extension Design {
    /// Words an agent wrote, as the inline runs the shared view layer read
    /// them into, rendered as an `NSAttributedString` with links underlined
    /// and inline code in the mono face a step under `role`.
    func inlineAttributed(
        _ runs: [InlineRun],
        _ role: Role,
        traits: UITraitCollection,
        muted: Bool = false
    ) -> NSAttributedString {
        let baseFont = uiFont(role, traits: traits)
        let baseColor = (muted ? inkMuted : ink).uiColor
        let codeFont = uiCode(beside: role, traits: traits)
        let codeColor = (muted ? ink : inkMuted).uiColor
        let out = NSMutableAttributedString()
        for run in runs {
            var attrs: [NSAttributedString.Key: Any] = [
                .foregroundColor: run.code ? codeColor : baseColor,
            ]
            if run.code {
                attrs[.font] = codeFont
            } else {
                let weight: UIFont.Weight? = run.strong ? .semibold : nil
                attrs[.font] = (run.strong || run.emphasis)
                    ? uiFont(role, traits: traits, weight: weight, italic: run.emphasis)
                    : baseFont
            }
            if run.strikethrough {
                attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if let link = run.link, let url = URL(string: link) {
                attrs[.link] = url
                attrs[.foregroundColor] = accent.uiColor
                attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
            }
            out.append(NSAttributedString(string: run.text, attributes: attrs))
        }
        return out
    }

    /// Plain text with backtick-delimited inline code rendered in the mono face.
    func withCodeAttributed(
        _ text: String,
        role: Role = .detail,
        traits: UITraitCollection,
        ink color: Ramp? = nil
    ) -> NSAttributedString {
        let baseFont = uiFont(role, traits: traits)
        let baseColor = (color ?? inkMuted).uiColor
        let codeFont = uiCode(beside: role, traits: traits)
        let out = NSMutableAttributedString()
        let parts = text.split(separator: "`", omittingEmptySubsequences: false)
        for (index, part) in parts.enumerated() {
            let isCode = index % 2 == 1 && index < parts.count - 1
            let attrs: [NSAttributedString.Key: Any] = [
                .font: isCode ? codeFont : baseFont,
                .foregroundColor: isCode ? ink.uiColor : baseColor,
            ]
            out.append(NSAttributedString(string: String(part), attributes: attrs))
        }
        return out
    }
}
