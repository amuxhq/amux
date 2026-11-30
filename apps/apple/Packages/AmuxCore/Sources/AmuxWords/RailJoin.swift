import AmuxValues

/// How a grid row joins the rail: whether the next row drawn below it is on
/// the rail too.
public struct RailJoin: Equatable, Sendable {
    public var continues = false

    public init(continues: Bool = false) {
        self.continues = continues
    }

    public static let none = RailJoin()

    /// The join for `row` with `next` drawn below it.
    public static func of(_ row: Row, next: Row?) -> RailJoin {
        guard onRail(row) else { return .none }
        return RailJoin(continues: next.map(onRail) ?? false)
    }

    /// Everything drawn on the grid hangs off the rail; what is read rather
    /// than scanned — the prompt, the prose — and the lines and rules that
    /// close a turn break it.
    public static func onRail(_ row: Row) -> Bool {
        switch row.kind {
        case .prompt, .prose, .turnLine, .earlierWork, .turnEnd, .compaction, .boundary, .hidden: false
        default: true
        }
    }
}

/// What a drawn row's height depends on beyond the row itself: how its
/// rail joins the row below, and which finished turn's closing words draw
/// under it. Either moves when rows land or go around it, so a list that
/// measured the row measures it again when this does.
public struct RowJoin: Equatable, Sendable {
    public var rail: RailJoin
    /// The turn whose closing words draw under the row, by its id.
    public var closing: UInt64?

    public init(rail: RailJoin, closing: UInt64?) {
        self.rail = rail
        self.closing = closing
    }
}

extension Row {
    /// The turn a fold row opens and closes: a finished turn's line, or the
    /// running turn's earlier work. Nil for every other row.
    public var foldedTurn: UInt64? {
        switch kind {
        case .turnLine(let line): line.turn
        case .earlierWork(let turn, _, _, _, _): turn
        default: nil
        }
    }
}
