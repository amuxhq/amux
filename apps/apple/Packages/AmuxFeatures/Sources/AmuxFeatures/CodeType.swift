import AmuxCore
import AmuxDesign
import AmuxReview
import AmuxWords
import UIKit

extension CodeSize {
    /// Past this, text that only followed the phone's own size leaves a line
    /// of code too few columns to read; a pinch may still go further.
    private static let followed: CGFloat = 20

    /// The size code is drawn at on this phone: the one last pinched to,
    /// `kept`, and until there is one the usual size at the reader's own
    /// text size.
    @MainActor static func drawn(_ kept: Double, traits: UITraitCollection) -> CGFloat {
        guard kept == 0 else { return clamped(kept) }
        return min(followed, UIFontMetrics(forTextStyle: .footnote).scaledValue(for: usual, compatibleWith: traits))
    }
}

/// Two fingers on code set the size of all code on the phone, in half points
/// as they move.
@MainActor
final class CodePinch: UIPinchGestureRecognizer {
    private var from: CGFloat = 0
    private var at: CGFloat = 0
    private let size: () -> CGFloat
    private let set: (_ size: CGFloat, _ done: Bool) -> Void

    init(size: @escaping () -> CGFloat, set: @escaping (_ size: CGFloat, _ done: Bool) -> Void) {
        self.size = size
        self.set = set
        super.init(target: nil, action: nil)
        addTarget(self, action: #selector(pinched))
    }

    convenience init(size: @escaping () -> CGFloat) {
        self.init(size: size) { size, _ in CodePinch.keep(size) }
    }

    static func keep(_ size: CGFloat) {
        let value = Double(size)
        UserDefaults.standard.set(value, forKey: CodeSize.key)
        AmuxEnvironment.current.codeSize = value
    }

    @objc private func pinched() {
        switch state {
        case .began:
            from = size()
            at = from
        case .changed, .ended, .cancelled:
            let next = (CodeSize.clamped(from * scale) * 2).rounded() / 2
            let done = state != .changed
            guard next != at || done else { return }
            at = next
            set(next, done)
        default: break
        }
    }
}

extension ReviewPainter {
    /// The painter for a page `width` wide. `digits` is the longest line
    /// number on it.
    static func phone(
        width: CGFloat, size: CGFloat, digits: Int, design: Design, traits: UITraitCollection,
        lines: ReviewLineCache
    ) -> ReviewPainter {
        BundledFonts.register()
        // Cap header type at accessibilityLarge so sticky headers leave room for code.
        let cappedCategory: UIContentSizeCategory =
            traits.preferredContentSizeCategory > .accessibilityLarge
            ? .accessibilityLarge : traits.preferredContentSizeCategory
        let cappedTraits = UITraitCollection(preferredContentSizeCategory: cappedCategory)
        let mono = { (size: CGFloat) in
            Faces.font(family: design.faces.mono, size: size, weight: .regular, italic: false) as CTFont
        }
        let words = design.uiFont(.caption, traits: cappedTraits)
        let code = mono(size)
        let faces = ReviewFaces(
            code: code, number: mono(size * CodeMetrics.numberScale),
            name: design.uiFont(.bodyEmphasis, traits: cappedTraits) as CTFont, words: words as CTFont,
            digits: NativeProseTheme.tabularDigits(words) as CTFont, place: mono(words.pointSize - 0.5))
        func resolved(_ ramp: Ramp) -> CGColor { ramp.uiColor.resolvedColor(with: traits).cgColor }
        var syntax: [TokenKind: CGColor] = [:]
        for kind in HighlightedCode.tokenKinds { syntax[kind] = resolved(design.ink(kind)) }
        let ink = ReviewInk(
            dark: traits.userInterfaceStyle == .dark, ground: resolved(design.ground), line: resolved(design.hairline),
            hover: resolved(design.sunken), text: resolved(design.ink), secondary: resolved(design.inkMuted),
            tertiary: resolved(design.inkFaint), accent: resolved(design.accent), added: resolved(design.added),
            removed: resolved(design.removed), syntax: syntax)
        return ReviewPainter(
            faces: faces, ink: ink, metrics: CodeMetrics(size: size, font: code, digits: digits, compact: true),
            width: width, compact: true, lines: lines)
    }
}
