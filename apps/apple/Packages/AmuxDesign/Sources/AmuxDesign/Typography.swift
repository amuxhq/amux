import SwiftUI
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
    /// content size, the weight asked for up front — a weight modifier applied
    /// afterwards does not reach a bundled variable face — and the text style
    /// its size scales with under Dynamic Type.
    public struct FontSpec: Sendable, Equatable {
        public let family: String
        public let size: CGFloat
        public let weight: Font.Weight
        public let relativeTo: Font.TextStyle
        public let tracking: CGFloat
    }

    public func spec(_ role: Role) -> FontSpec {
        let body = type.bodySize
        return switch role {
        case .screenTitle:
            FontSpec(family: faces.display, size: type.titleSize,
                     weight: type.titleWeight, relativeTo: .title, tracking: type.tightTracking)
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
                     weight: .regular, relativeTo: .caption, tracking: 0)
        }
    }

    /// Every role scales with the reader's content size; nothing is set at a
    /// fixed point size, because a phone's type size is the reader's choice.
    ///
    /// Code takes its face from UIKit at the content size the app runs at,
    /// since SwiftUI cannot turn the face's ligatures off; a screen that
    /// follows the reader's size as it changes sets code with
    /// ``designFont(_:_:)`` or ``font(_:at:)``.
    public func font(_ role: Role) -> Font {
        let spec = spec(role)
        if spec.family == faces.mono {
            let base = Faces.font(family: spec.family, size: spec.size, weight: Self.weight(spec.weight), italic: false)
            return Font(UIFontMetrics(forTextStyle: Self.style(spec.relativeTo)).scaledFont(for: base))
        }
        BundledFonts.register()
        return .custom(spec.family, size: spec.size, relativeTo: spec.relativeTo)
            .weight(spec.weight)
    }

    /// The role at the reader's text size `size`.
    public func font(_ role: Role, at size: DynamicTypeSize) -> Font {
        guard spec(role).family == faces.mono else { return font(role) }
        return Font(uiFont(role, at: size))
    }

    /// The role as UIKit draws it at the reader's text size `size`.
    public func uiFont(
        _ role: Role, at size: DynamicTypeSize, weight: UIFont.Weight? = nil, italic: Bool = false
    ) -> UIFont {
        uiFont(role, traits: UITraitCollection(preferredContentSizeCategory: Self.category(size)),
               weight: weight, italic: italic)
    }

    /// The role as UIKit draws it for `traits`' content size.
    public func uiFont(
        _ role: Role, traits: UITraitCollection, weight: UIFont.Weight? = nil, italic: Bool = false
    ) -> UIFont {
        let spec = spec(role)
        let base = Faces.font(
            family: spec.family, size: spec.size, weight: weight ?? Self.weight(spec.weight), italic: italic)
        return UIFontMetrics(forTextStyle: Self.style(spec.relativeTo)).scaledFont(for: base, compatibleWith: traits)
    }

    /// Code among words of `role`: a step under them, since its lowercase
    /// stands taller than theirs at one size, and scaled as they are.
    public func uiCode(
        beside role: Role, traits: UITraitCollection? = nil, weight: UIFont.Weight = .regular, italic: Bool = false
    ) -> UIFont {
        let words = spec(role)
        let step = spec(.body).size - spec(.mono).size
        let base = Faces.font(family: faces.mono, size: words.size - step, weight: weight, italic: italic)
        let metrics = UIFontMetrics(forTextStyle: Self.style(words.relativeTo))
        return traits.map { metrics.scaledFont(for: base, compatibleWith: $0) } ?? metrics.scaledFont(for: base)
    }

    /// ``uiCode(beside:traits:weight:italic:)`` as SwiftUI sets it, at the
    /// content size the app runs at.
    public func code(beside role: Role) -> Font {
        Font(uiCode(beside: role))
    }

    public func tracking(_ role: Role) -> CGFloat { spec(role).tracking }

    public static func weight(_ weight: Font.Weight) -> UIFont.Weight {
        switch weight {
        case .ultraLight: .ultraLight
        case .thin: .thin
        case .light: .light
        case .medium: .medium
        case .semibold: .semibold
        case .bold: .bold
        case .heavy: .heavy
        case .black: .black
        default: .regular
        }
    }

    public static func style(_ style: Font.TextStyle) -> UIFont.TextStyle {
        switch style {
        case .largeTitle: .largeTitle
        case .title: .title1
        case .title2: .title2
        case .title3: .title3
        case .headline: .headline
        case .subheadline: .subheadline
        case .body: .body
        case .callout: .callout
        case .footnote: .footnote
        case .caption: .caption1
        case .caption2: .caption2
        default: .body
        }
    }

    public static func category(_ size: DynamicTypeSize) -> UIContentSizeCategory {
        switch size {
        case .xSmall: .extraSmall
        case .small: .small
        case .medium: .medium
        case .large: .large
        case .xLarge: .extraLarge
        case .xxLarge: .extraExtraLarge
        case .xxxLarge: .extraExtraExtraLarge
        case .accessibility1: .accessibilityMedium
        case .accessibility2: .accessibilityLarge
        case .accessibility3: .accessibilityExtraLarge
        case .accessibility4: .accessibilityExtraExtraLarge
        case .accessibility5: .accessibilityExtraExtraExtraLarge
        @unknown default: .large
        }
    }
}

extension View {
    public func designFont(_ role: Design.Role, _ design: Design) -> some View {
        modifier(DesignFont(role: role, design: design))
    }
}

/// A role's type, read at the reader's text size so code, which UIKit sets,
/// follows it as words do.
private struct DesignFont: ViewModifier {
    @Environment(\.dynamicTypeSize) private var size
    let role: Design.Role
    let design: Design

    func body(content: Content) -> some View {
        content.font(design.font(role, at: size)).tracking(design.tracking(role))
    }
}
