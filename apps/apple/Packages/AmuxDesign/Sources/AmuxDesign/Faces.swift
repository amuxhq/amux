import CoreText
import Foundation
import UIKit

/// The typefaces the app is set in.
///
/// The system face is the single biggest reason an app reads as an iOS app
/// rather than as itself, so both faces are bundled and open-licensed, and
/// are the ones the Mac app is set in: Geist for words, a plain grotesk drawn
/// for screens whose open letters stay easy over a long answer, and
/// JetBrains Mono for code, paths and commands, whose tall lowercase holds
/// up at the small sizes code is set in. Each has a true italic file.
public struct Faces: Sendable, Equatable {
    public let display: String
    public let body: String
    public let mono: String

    public static let geist = Faces(display: "Geist", body: "Geist", mono: "JetBrains Mono")

    /// A face of the family `family` names, at `size` and `weight`, as UIKit
    /// draws it; the system's own face where the bundled one is missing.
    ///
    /// Both faces are variable fonts, which a weight trait does not reach, so
    /// the weight is set on the weight axis, and the italic is asked for by
    /// its file's own name: a family and an italic trait can come back
    /// slanted by the renderer rather than as the drawn italic. Code is set
    /// without JetBrains Mono's ligatures and contextual alternates, which
    /// would draw `!=` and `->` as glyphs the agent never wrote.
    public static func font(family: String, size: CGFloat, weight: UIFont.Weight, italic: Bool) -> UIFont {
        font(family: family, size: size, axis: axis(weight), fallback: weight, italic: italic)
    }

    /// A face at a weight between UIKit's named ones, as a point on the
    /// weight axis (400 regular, 700 bold).
    public static func font(family: String, size: CGFloat, axis: CGFloat, italic: Bool) -> UIFont {
        let fallback = axes.last { $0.1 <= axis }?.0 ?? .regular
        return font(family: family, size: size, axis: axis, fallback: fallback, italic: italic)
    }

    private static func font(
        family: String, size: CGFloat, axis: CGFloat, fallback weight: UIFont.Weight, italic: Bool
    ) -> UIFont {
        BundledFonts.register()
        let mono = family == geist.mono
        let file: String? = switch family {
        case geist.mono: italic ? "JetBrainsMono-Italic" : "JetBrainsMono-Regular"
        case geist.body: italic ? "Geist-Italic" : "Geist-Regular"
        default: nil
        }
        var attributes: [UIFontDescriptor.AttributeName: Any] = [
            UIFontDescriptor.AttributeName(rawValue: kCTFontVariationAttribute as String): [weightAxis: axis],
        ]
        if let file { attributes[.name] = file } else { attributes[.family] = family }
        if mono {
            // JetBrains Mono draws its code ligatures as contextual
            // alternates; turning those off keeps `!=` two characters.
            attributes[.featureSettings] = [
                [
                    UIFontDescriptor.FeatureKey.type: kContextualAlternatesType,
                    UIFontDescriptor.FeatureKey.selector: kContextualAlternatesOffSelector,
                ]
            ]
        }
        let made = UIFont(descriptor: UIFontDescriptor(fontAttributes: attributes), size: size)
        if made.familyName.caseInsensitiveCompare(family) == .orderedSame { return made }
        let system =
            mono
            ? UIFont.monospacedSystemFont(ofSize: size, weight: weight)
            : UIFont.systemFont(ofSize: size, weight: weight)
        guard italic, let slanted = system.fontDescriptor.withSymbolicTraits(.traitItalic) else { return system }
        return UIFont(descriptor: slanted, size: size)
    }

    /// The variable fonts' weight axis, "wght" as Core Text numbers it.
    private static let weightAxis = 0x7767_6874

    /// UIKit's weights in order, each with where it stands on the axis.
    private static let axes: [(UIFont.Weight, CGFloat)] = [
        (.ultraLight, 100), (.thin, 200), (.light, 300), (.regular, 400), (.medium, 500),
        (.semibold, 600), (.bold, 700), (.heavy, 800), (.black, 900),
    ]

    private static func axis(_ weight: UIFont.Weight) -> CGFloat {
        axes.last { $0.0.rawValue <= weight.rawValue + 0.001 }?.1 ?? 400
    }
}

/// The bundled font files and their registration.
///
/// The faces travel in this package's resource bundle rather than the app
/// bundle, so nothing outside can list them in `UIAppFonts`; they are
/// registered with Core Text at first use instead. Registration is idempotent:
/// a face already registered by an earlier call is not an error.
public enum BundledFonts {
    public static let files = ["Geist.ttf", "Geist-Italic.ttf", "JetBrainsMono.ttf", "JetBrainsMono-Italic.ttf"]

    public static func url(_ file: String) -> URL? {
        Bundle.module.url(forResource: "Fonts/\(file)", withExtension: nil)
    }

    private static let registration: Bool = {
        var registered = true
        for file in files {
            guard let url = url(file) else {
                registered = false
                continue
            }
            var error: Unmanaged<CFError>?
            if !CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error) {
                // A face this process already registered is not a failure.
                let code = error.map { CFErrorGetCode($0.takeRetainedValue()) }
                registered = registered
                    && code == CTFontManagerError.alreadyRegistered.rawValue
            }
        }
        return registered
    }()

    /// Registers the bundled faces once per process and reports whether every
    /// one of them is now available.
    @discardableResult
    public static func register() -> Bool { registration }

    /// Whether Core Text can see a family by name, after registration.
    public static func isAvailable(_ family: String) -> Bool {
        register()
        let families = CTFontManagerCopyAvailableFontFamilyNames() as? [String] ?? []
        return families.contains(family)
    }
}
