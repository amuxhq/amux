import UIKit

extension Design {
    /// Type roles, so a screen asks for meaning rather than a point size.
    public enum Role: String, Sendable, CaseIterable {
        case screenTitle
        case sectionTitle
        case identifier         // an agent or host name — something you could type
        case body
        case bodyEmphasis
        case detail             // supporting prose, one step down
        case caption            // timestamps, counts, metadata
        case mono               // commands, paths, diff bodies
        case monoSmall
    }

    /// A role resolved to type: the face it is set in, its size at the default
    /// content size, the weight asked for up front, and the text style its
    /// size scales with under Dynamic Type.
    public struct FontSpec: Sendable, Equatable {
        public let family: String
        public let size: CGFloat
        public let weight: UIFont.Weight
        public let relativeTo: UIFont.TextStyle
        public let tracking: CGFloat
    }

    public func spec(_ role: Role) -> FontSpec {
        let body = type.bodySize
        return switch role {
        case .screenTitle:
            FontSpec(family: faces.display, size: type.titleSize,
                     weight: type.titleWeight, relativeTo: .title1, tracking: type.tightTracking)
        case .sectionTitle:
            FontSpec(family: faces.body, size: 13,
                     weight: .semibold, relativeTo: .footnote, tracking: 0)
        case .identifier:
            type.identifierIsMono
                ? FontSpec(family: faces.mono, size: body - 0.5,
                           weight: .medium, relativeTo: .subheadline, tracking: 0)
                : FontSpec(family: faces.body, size: body + 1,
                           weight: .semibold, relativeTo: .subheadline, tracking: 0)
        case .body:
            FontSpec(family: faces.body, size: body,
                     weight: .regular, relativeTo: .callout, tracking: 0)
        case .bodyEmphasis:
            FontSpec(family: faces.body, size: body,
                     weight: .semibold, relativeTo: .callout, tracking: 0)
        case .detail:
            FontSpec(family: faces.body, size: body - 1,
                     weight: .regular, relativeTo: .subheadline, tracking: 0)
        case .caption:
            FontSpec(family: faces.body, size: 13,
                     weight: .regular, relativeTo: .footnote, tracking: 0)
        case .mono:
            FontSpec(family: faces.mono, size: body - 2,
                     weight: .regular, relativeTo: .footnote, tracking: 0)
        case .monoSmall:
            FontSpec(family: faces.mono, size: body - 3.5,
                     weight: .regular, relativeTo: .caption1, tracking: 0)
        }
    }

    /// The role as UIKit draws it at the reader's text size `category`.
    public func uiFont(
        _ role: Role, at category: UIContentSizeCategory, weight: UIFont.Weight? = nil, italic: Bool = false
    ) -> UIFont {
        uiFont(role, traits: UITraitCollection(preferredContentSizeCategory: category),
               weight: weight, italic: italic)
    }

    /// The role as UIKit draws it for `traits`' content size.
    public func uiFont(
        _ role: Role, traits: UITraitCollection = UITraitCollection.current,
        weight: UIFont.Weight? = nil, italic: Bool = false
    ) -> UIFont {
        let spec = spec(role)
        let base = Faces.font(
            family: spec.family, size: spec.size, weight: weight ?? spec.weight, italic: italic)
        return UIFontMetrics(forTextStyle: spec.relativeTo).scaledFont(for: base, compatibleWith: traits)
    }

    /// Code among words of `role`: a step under them, since its lowercase
    /// stands taller than theirs at one size, and scaled as they are.
    public func uiCode(
        beside role: Role, traits: UITraitCollection? = nil, weight: UIFont.Weight = .regular, italic: Bool = false
    ) -> UIFont {
        let words = spec(role)
        let step = spec(.body).size - spec(.mono).size
        let base = Faces.font(family: faces.mono, size: words.size - step, weight: weight, italic: italic)
        let metrics = UIFontMetrics(forTextStyle: words.relativeTo)
        return traits.map { metrics.scaledFont(for: base, compatibleWith: $0) } ?? metrics.scaledFont(for: base)
    }

    public func tracking(_ role: Role) -> CGFloat { spec(role).tracking }
}
