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
        case .prompt, .prose, .turnLine, .turnEnd, .compaction, .boundary, .hidden: false
        default: true
        }
    }
}
