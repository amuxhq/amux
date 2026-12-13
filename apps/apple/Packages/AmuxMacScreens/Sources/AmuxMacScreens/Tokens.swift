import SwiftUI

/// The window's type scale. Every text size the screens use is one of
/// these, so a change to how a kind of text reads is made once.
struct TextSize: Sendable {
    let rawValue: CGFloat

    /// A count on a badge.
    static let badge = TextSize(rawValue: 10)
    /// A rule's words, a timestamp under a bubble, a shortcut hint.
    static let caption = TextSize(rawValue: 11)
    /// A command's output. Code only.
    static let small = TextSize(rawValue: 12)
    /// Meta beside a row's words, section heads, notes under a row.
    static let meta = TextSize(rawValue: 12)
    /// Code in prose and in a step: smaller than the words around it, whose
    /// lowercase is not as tall. Code only.
    static let callout = TextSize(rawValue: 13)
    /// Controls and what is listed in a pane.
    static let body = TextSize(rawValue: 13)
    /// A row that names something, in the sidebar or the title row, and the
    /// work in a turn.
    static let row = TextSize(rawValue: 14)
    /// The person's prompt: the agent's size, so neither reads louder.
    static let bubble = TextSize(rawValue: 15)
    /// The agent's prose.
    static let prose = TextSize(rawValue: 15)
    /// A card's title.
    static let title = TextSize(rawValue: 15)
    /// A third-level heading in prose: the prose's size and a little more,
    /// with its weight doing the rest.
    static let proseHeading3 = TextSize(rawValue: 16)
    /// A second-level heading in prose.
    static let proseSubheading = TextSize(rawValue: 17)
    /// A first-level heading in prose.
    static let proseHeading = TextSize(rawValue: 20)
    /// A page's heading.
    static let heading = TextSize(rawValue: 22)
    /// Setting up's heading.
    static let display = TextSize(rawValue: 26)
    /// The number two devices show, read from one to the other.
    static let number = TextSize(rawValue: 38)
    /// The one large mark on an empty page.
    static let hero = TextSize(rawValue: 46)
}

extension Font {
    /// The face words are set in, at a step of the scale.
    static func ui(_ size: TextSize, weight: NSFont.Weight = .regular) -> Font {
        Font(Faces.ui(size, weight: weight))
    }

    /// The face code is set in, at a step of the scale.
    static func mono(_ size: TextSize, weight: NSFont.Weight = .regular) -> Font {
        Font(Faces.mono(size, weight: weight))
    }
}

/// Corner radii, from the smallest control to the composer.
enum Radius {
    /// A rail button.
    static let rail: CGFloat = 10
    /// A sidebar row, a small button's hover fill.
    static let row: CGFloat = 8
    /// A hover button's fill, a tab.
    static let control: CGFloat = 8
    /// Wells inside a card: output, code, a field; the rail's tiles.
    static let well: CGFloat = 8
    /// A tag in a line of words: the host's name beside an agent's.
    static let tag: CGFloat = 5
    /// Cards in the feed and lists of hosts.
    static let card: CGFloat = 12
    /// What floats over the feed: the ask, the floating card.
    static let panel: CGFloat = 16
    /// Setting up's cards.
    static let sheet: CGFloat = 14
    /// The composer and the prompt's bubble.
    static let composer: CGFloat = 16
    /// A window on the frame. Concentric with the system's window corner
    /// (20 points on macOS 26) at the frame's gap, so the bottom corners
    /// run parallel to the window's own.
    static let window: CGFloat = 12
}

/// How far a surface stands off what is under it.
enum Elevation {
    /// Resting on the window: the composer, a pill, a chip.
    case raised
    /// Over the feed: the floating card.
    case floating

    var color: Color {
        switch self {
        case .raised: .black.opacity(0.06)
        case .floating: .black.opacity(0.1)
        }
    }

    var radius: CGFloat {
        switch self {
        case .raised: 8
        case .floating: 14
        }
    }

    var y: CGFloat {
        switch self {
        case .raised: 2
        case .floating: 6
        }
    }
}

extension View {
    func elevation(_ level: Elevation) -> some View {
        shadow(color: level.color, radius: level.radius, y: level.y)
    }
}
