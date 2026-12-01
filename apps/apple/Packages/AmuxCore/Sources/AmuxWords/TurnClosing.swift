import AmuxValues

/// Where a finished turn's closing words go: a failure's reason, or the
/// provider's exit ("Claude exited: exit code 1"). They draw under the
/// turn's final message, the row its line names as `answer`, which the
/// feed draws after the line (after its work too, once opened); under the
/// line itself when the turn left no message.
public enum TurnClosing {
    /// The shared view names each turn's line `turn-line:<turn>`, so a feed
    /// finds its lines without reading the rows between them.
    public static let linePrefix = "turn-line:"

    /// The rows closing words draw under, by id, each with the line whose
    /// words they are: built once per feed from its turn lines, each given
    /// with its place, and `place`, a row's place in the feed. A line's
    /// answer takes them where the feed holds it below the line; a turn
    /// with no words draws none.
    public static func targets(
        lines: some Sequence<(place: Int, row: Row)>, place: (String) -> Int?
    ) -> [String: TurnLine] {
        var targets: [String: TurnLine] = [:]
        for (at, row) in lines {
            guard case .turnLine(let line) = row.kind, !line.detail.isEmpty else { continue }
            guard let answer = line.answer else {
                targets[row.id] = line
                continue
            }
            if let under = place(answer), under > at { targets[answer] = line }
        }
        return targets
    }

    /// `targets` of a feed held whole.
    public static func targets(in rows: [Row]) -> [String: TurnLine] {
        var places: [String: Int] = [:]
        for (at, row) in rows.enumerated() where places[row.id] == nil { places[row.id] = at }
        return targets(lines: rows.enumerated().map { (place: $0.offset, row: $0.element) }) { places[$0] }
    }
}
