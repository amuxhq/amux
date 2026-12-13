import AmuxValues
import AmuxWords
import Foundation

extension ChatCard {
    /// The agent's folder to open in an editor; nil for an agent on another
    /// device.
    var editable: String? { here && !folder.isEmpty ? folder : nil }

    /// The card when there is enough to stand one beside the chat for. A
    /// folder's name with nothing to open says nothing the title row doesn't.
    public var worthShowing: ChatCard? {
        if case .branch = head { return self }
        return editable != nil || parent != nil || !sections.isEmpty ? self : nil
    }
}

/// The card's sections the person folded: theirs, the same in every chat,
/// and kept across launches. Nothing but the person folds or opens one.
struct CardFolds: RawRepresentable, Equatable {
    private(set) var folded: Set<ChatCard.Section> = []

    init() {}

    init(rawValue: String) {
        folded = Set(rawValue.split(separator: ",").compactMap { ChatCard.Section(rawValue: String($0)) })
    }

    var rawValue: String {
        ChatCard.Section.allCases.filter(folded.contains).map(\.rawValue).joined(separator: ",")
    }

    func contains(_ section: ChatCard.Section) -> Bool { folded.contains(section) }

    mutating func toggle(_ section: ChatCard.Section) {
        if folded.remove(section) == nil { folded.insert(section) }
    }
}

/// Where a chat's column stands in the room it has, and whether the card
/// fits beside it.
///
/// The column is centred while the card fits in the space that leaves.
/// Below that it moves left to make room, then narrows, and the card goes
/// only once the column would be too narrow to read. Keeping it centred
/// instead would need a window some 1,730 points wide before the card
/// showed beside the fleet, which no laptop has.
struct ChatColumn: Equatable {
    static let card: CGFloat = 296
    /// The card's distance from the chat's top and right edges.
    static let inset: CGFloat = 20
    /// The least between the column and the card.
    static let gap: CGFloat = 24
    /// The narrowest the column goes to keep the card beside it.
    static let narrowest: CGFloat = 560

    let x: CGFloat
    let width: CGFloat
    let showsCard: Bool

    /// `card` is whether there is one to show.
    init(room: CGFloat, card: Bool) {
        let taken = Self.card + Self.inset + Self.gap
        let alone = max(0, min(Metrics.reading, room - 2 * Metrics.gutter))
        let beside = min(Metrics.reading, room - Metrics.gutter - taken)
        showsCard = card && beside >= Self.narrowest
        width = showsCard ? beside : alone
        let centred = ((room - width) / 2).rounded(.down)
        x = showsCard ? min(centred, room - taken - width) : centred
    }

    /// How far the column's middle is from the room's.
    func shift(in room: CGFloat) -> CGFloat { x + width / 2 - room / 2 }
}
