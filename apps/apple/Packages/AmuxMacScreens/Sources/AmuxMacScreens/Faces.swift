import AppKit
import CoreText
import os

/// The two faces the window is set in, both bundled and open-licensed:
/// Geist for words, a plain grotesk drawn for screens whose open letters
/// stay easy over a long answer, and JetBrains Mono for code, whose tall
/// lowercase holds up at the sizes code is set in.
///
/// They travel in this package's resources and are registered with Core
/// Text the first time a font is asked for. Without them (a build missing
/// its resources) the system's own faces stand in.
enum Faces {
    static let files = ["Geist.ttf", "Geist-Italic.ttf", "JetBrainsMono.ttf", "JetBrainsMono-Italic.ttf"]

    /// The face words are set in. `digits` gives every digit one width, for
    /// a count that ticks without moving what is beside it.
    static func ui(
        _ size: TextSize, weight: NSFont.Weight = .regular, italic: Bool = false, digits: Bool = false
    ) -> NSFont {
        font(Asked(mono: false, size: size.rawValue, weight: weight.rawValue, italic: italic, digits: digits))
    }

    /// The face code is set in, without the ligatures it would draw `!=`
    /// and `->` with: code reads as the characters in the file.
    static func mono(_ size: TextSize, weight: NSFont.Weight = .regular, italic: Bool = false) -> NSFont {
        font(Asked(mono: true, size: size.rawValue, weight: weight.rawValue, italic: italic, digits: false))
    }

    /// The face code is set in, at the size the person reads code at
    /// (`CodeSize`).
    static func code(_ size: CGFloat) -> NSFont {
        font(Asked(mono: true, size: size, weight: NSFont.Weight.regular.rawValue, italic: false, digits: false))
    }

    /// Registers the faces once, and says whether every one is there.
    @discardableResult static func register() -> Bool { registered }

    private static let registered: Bool = files.reduce(true) { all, file in
        guard let url = Bundle.module.url(forResource: "Fonts/\(file)", withExtension: nil) else { return false }
        var error: Unmanaged<CFError>?
        if CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error) { return all }
        return all && error.map { CFErrorGetCode($0.takeRetainedValue()) } == CTFontManagerError.alreadyRegistered.rawValue
    }

    private struct Asked: Hashable {
        let mono: Bool
        let size: CGFloat
        let weight: CGFloat
        let italic: Bool
        let digits: Bool
    }

    /// Every font made so far: the screens ask for one each time they draw.
    private static let made = OSAllocatedUnfairLock(uncheckedState: [Asked: NSFont]())

    private static func font(_ asked: Asked) -> NSFont {
        if let font = made.withLockUnchecked({ $0[asked] }) { return font }
        let font = make(asked)
        made.withLockUnchecked { $0[asked] = font }
        return font
    }

    private static func make(_ asked: Asked) -> NSFont {
        let weight = NSFont.Weight(asked.weight)
        let system =
            asked.mono ? NSFont.monospacedSystemFont(ofSize: asked.size, weight: weight)
            : asked.digits ? NSFont.monospacedDigitSystemFont(ofSize: asked.size, weight: weight)
            : NSFont.systemFont(ofSize: asked.size, weight: weight)
        guard registered else {
            return asked.italic ? NSFontManager.shared.convert(system, toHaveTrait: .italicFontMask) : system
        }
        var features: [[NSFontDescriptor.FeatureKey: Int]] = []
        if asked.mono {
            features.append([.typeIdentifier: kContextualAlternatesType, .selectorIdentifier: kContextualAlternatesOffSelector])
        }
        if asked.digits {
            features.append([.typeIdentifier: kNumberSpacingType, .selectorIdentifier: kMonospacedNumbersSelector])
        }
        let name = (asked.mono ? "JetBrainsMono" : "Geist") + (asked.italic ? "-Italic" : "-Regular")
        let descriptor = NSFontDescriptor(fontAttributes: [
            .name: name, .variation: [weightAxis: axis(weight)], .featureSettings: features,
        ])
        return NSFont(descriptor: descriptor, size: asked.size) ?? system
    }

    /// The variable fonts' weight axis, "wght" as Core Text numbers it.
    private static let weightAxis = 0x7767_6874

    private static func axis(_ weight: NSFont.Weight) -> CGFloat {
        switch weight {
        case .medium: 500
        case .semibold: 600
        case .bold: 700
        default: 400
        }
    }
}
