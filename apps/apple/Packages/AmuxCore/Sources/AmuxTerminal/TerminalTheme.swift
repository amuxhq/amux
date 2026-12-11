import AmuxValues
import CoreGraphics
import Foundation

/// An sRGB colour, each channel 0 to 1: what the terminal's theme works in,
/// so its arithmetic is the same on every Apple platform.
public struct TerminalColour: Equatable, Hashable, Sendable, CustomStringConvertible {
    public var red: Double
    public var green: Double
    public var blue: Double

    public init(red: Double, green: Double, blue: Double) {
        (self.red, self.green, self.blue) = (red, green, blue)
    }

    public init(hex: UInt32) {
        self.init(
            red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255)
    }

    public init(_ r: UInt8, _ g: UInt8, _ b: UInt8) {
        self.init(red: Double(r) / 255, green: Double(g) / 255, blue: Double(b) / 255)
    }

    public var cgColor: CGColor {
        CGColor(srgbRed: red, green: green, blue: blue, alpha: 1)
    }

    /// Relative luminance (WCAG 2).
    public var luminance: Double {
        func linear(_ value: Double) -> Double {
            value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
    }

    /// The contrast of this colour against `other` (WCAG 2), 1 to 21.
    public func contrast(with other: TerminalColour) -> Double {
        let (a, b) = (luminance, other.luminance)
        return (max(a, b) + 0.05) / (min(a, b) + 0.05)
    }

    /// This colour `amount` of the way to `other`.
    public func mixed(with other: TerminalColour, _ amount: Double) -> TerminalColour {
        TerminalColour(
            red: red + (other.red - red) * amount, green: green + (other.green - green) * amount,
            blue: blue + (other.blue - blue) * amount)
    }

    public var description: String {
        String(
            format: "#%02X%02X%02X", Int((red * 255).rounded()), Int((green * 255).rounded()),
            Int((blue * 255).rounded()))
    }
}

/// How a terminal's cells are coloured in one appearance.
///
/// A cell names a palette index or a colour of its own; the theme turns it
/// into what is drawn, so devices in different appearances share one
/// terminal and a flip is instant. The sixteen named colours are One Dark
/// Pro's, and in light One Light's, the same the apps draw code in, so a
/// file reads alike in a terminal and in a review. Each is moved from the
/// published one only as far as it needs to read at 4.5:1 on the ground,
/// except the two greys a program uses to step back. Their bright forms sit
/// one step further from the ground, so "bright" always means "stands out
/// more" in either appearance.
///
/// Programs hard-code colours chosen for some other ground, so every
/// foreground is held to `floor` against the ground it is drawn on when it
/// is drawn: light-mode yellow and "white" stay legible whatever asked for
/// them. The host answers a program that asks for its colours with the same
/// sixteen (`crates/terminal/src/theme.rs`).
public struct TerminalTheme: Equatable, Sendable {
    public var dark: Bool
    /// The page's own ground: a terminal is part of the window it is in,
    /// not a panel set into it.
    public var background: TerminalColour
    /// The ink of a cell that names none, at the weight of the prose beside
    /// it. Bold text stands a step further out, in the brightest of `ansi`.
    public var foreground: TerminalColour
    /// ANSI 0–15: black, red, green, yellow, blue, magenta, cyan, white,
    /// then the same eight bright.
    public var ansi: [TerminalColour]
    /// The selection's wash, drawn under the text.
    public var selection: TerminalColour
    public var selectionAlpha: Double
    /// A command that failed: its mark in the margin.
    public var failure: TerminalColour
    /// The mark in the margin by any other command.
    public var mark: TerminalColour
    /// The edge of a card that shows a command and its output.
    public var hairline: TerminalColour

    /// The least contrast a foreground is drawn at.
    public static let floor = 3.0

    public static let light = TerminalTheme(
        dark: false,
        background: TerminalColour(hex: 0xFFFFFF),
        foreground: TerminalColour(hex: 0x2E2D31),
        ansi: [
            0x1D1C1F, 0xCB3544, 0x2E7D2E, 0x956200, 0x2F62E0, 0xA626A4, 0x0079AD, 0x5E5E66,
            0x8A8A93, 0xA92435, 0x1F6420, 0x764E00, 0x1F4BBD, 0x841C84, 0x005E88, 0x1D1C1F,
        ].map(TerminalColour.init(hex:)),
        selection: TerminalColour(hex: 0x0071C2), selectionAlpha: 0.25,
        failure: TerminalColour(hex: 0xCB3544),
        mark: TerminalColour(hex: 0xC6C6CC),
        hairline: TerminalColour(hex: 0x1D1C1F).mixed(with: TerminalColour(hex: 0xFFFFFF), 0.88))

    public static let dark = TerminalTheme(
        dark: true,
        background: TerminalColour(hex: 0x000000),
        foreground: TerminalColour(hex: 0xDEDEE2),
        ansi: [
            0x3F4451, 0xE05561, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF,
            0x6B7280, 0xFF616E, 0xA5E075, 0xFFD68A, 0x4DC4FF, 0xDE73FF, 0x4CD1E0, 0xF5F5F7,
        ].map(TerminalColour.init(hex:)),
        selection: TerminalColour(hex: 0x3B90DF), selectionAlpha: 0.32,
        failure: TerminalColour(hex: 0xE05561),
        mark: TerminalColour(hex: 0x48484C),
        hairline: TerminalColour(hex: 0xF5F5F7).mixed(with: TerminalColour(hex: 0x000000), 0.86))

    public static func appearance(dark: Bool) -> TerminalTheme { dark ? .dark : .light }

    /// The colour of palette entry `index`: the sixteen named ones, then
    /// xterm's 6×6×6 cube and its 24 greys.
    public func palette(_ index: UInt8) -> TerminalColour {
        let index = Int(index)
        if index < 16 { return ansi[index] }
        if index < 232 {
            let levels: [UInt8] = [0, 95, 135, 175, 215, 255]
            let cube = index - 16
            return TerminalColour(levels[cube / 36], levels[(cube / 6) % 6], levels[cube % 6])
        }
        let grey = UInt8(8 + (index - 232) * 10)
        return TerminalColour(grey, grey, grey)
    }

    /// `ink` as a colour, `fallback` standing for the cell's default.
    public func colour(_ ink: TerminalInk, fallback: TerminalColour) -> TerminalColour {
        switch ink {
        case .default: fallback
        case .palette(let index): palette(index)
        case .rgb(let r, let g, let b): TerminalColour(r, g, b)
        }
    }

    /// What a span is drawn in: its ground (nil for the terminal's own) and
    /// its text, with inverse, bold-as-bright, faint and the floor applied.
    public func inks(of span: TerminalSpan) -> (ground: TerminalColour?, text: TerminalColour) {
        var fgInk = span.fg
        // Bold names the bright form of the eight named colours, as most
        // terminals draw it; not where they are the ground, which has to
        // match its neighbours'.
        if span.bold, !span.inverse {
            if case .palette(let index) = fgInk, index < 8 {
                fgInk = .palette(index: index + 8)
            } else if fgInk == .default {
                fgInk = .palette(index: 15)
            }
        }
        var text = colour(fgInk, fallback: foreground)
        var ground: TerminalColour? = span.bg == .default ? nil : colour(span.bg, fallback: background)
        if span.inverse {
            let under = ground ?? background
            ground = text
            text = under
        }
        let drawnOn = ground ?? background
        if span.faint { text = text.mixed(with: drawnOn, 0.45) }
        return (ground, Self.lifted(text, on: drawnOn))
    }

    /// What a span's blocks and separators are filled with: its text's
    /// colour as it was asked for, neither brightened nor held to the floor.
    func paint(of span: TerminalSpan) -> TerminalColour {
        let ground = colour(span.bg, fallback: background)
        let text = span.inverse ? ground : colour(span.fg, fallback: foreground)
        guard span.faint else { return text }
        return text.mixed(with: span.inverse ? colour(span.fg, fallback: foreground) : ground, 0.45)
    }

    /// `text` moved toward black or white, whichever is further from
    /// `ground`, until it reads at `floor` against it.
    public static func lifted(_ text: TerminalColour, on ground: TerminalColour, to least: Double = floor)
        -> TerminalColour
    {
        if text.contrast(with: ground) >= least { return text }
        let white = TerminalColour(red: 1, green: 1, blue: 1)
        let black = TerminalColour(red: 0, green: 0, blue: 0)
        let away = white.contrast(with: ground) > black.contrast(with: ground) ? white : black
        var (low, high) = (0.0, 1.0)
        for _ in 0..<16 {
            let middle = (low + high) / 2
            if text.mixed(with: away, middle).contrast(with: ground) >= least {
                high = middle
            } else {
                low = middle
            }
        }
        return text.mixed(with: away, high)
    }
}
