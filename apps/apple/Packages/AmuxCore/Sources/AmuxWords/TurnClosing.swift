import AmuxValues

/// Where a finished turn's closing words go: a failure's reason, or the
/// provider's exit ("Claude exited: exit code 1"). They draw under the
/// turn's final message, which the feed draws after the turn's line (after
/// its work too, once opened) but does not name; under the line itself when
/// the turn left no message.
///
/// Every row a turn drew was stamped by its end, which is the line's own
/// time, and whatever follows the turn was stamped after it; so the words
/// go under the last row after the line stamped no later than the line. A
/// row the list does not hold yet ends the search, as does a prompt that
/// opens another turn.
public enum TurnClosing {
    /// The line whose words draw under the row at `place`, of `count` rows
    /// in order, `row(at:)` reading the row held at a place; nil when no
    /// turn's words go under it.
    public static func under(place: Int, count: Int, row: (Int) -> Row?) -> TurnLine? {
        guard row(place) != nil else { return nil }
        // The nearest line above, and the newest stamp between it and here.
        var at = place
        var latest = Int64.min
        var found: (line: TurnLine, end: Int64)?
        while at >= 0 {
            guard let above = row(at) else { return nil }
            if case .turnLine(let line) = above.kind {
                found = (line, above.atMs)
                break
            }
            if case .prompt(_, let steered) = above.kind, !steered { return nil }
            latest = max(latest, above.atMs)
            at -= 1
        }
        guard let (line, end) = found, !line.detail.isEmpty, latest <= end else { return nil }
        // Here is the turn's last row unless the next one is the turn's too.
        if place + 1 < count, let next = row(place + 1) {
            if case .turnLine = next.kind { return line }
            if case .prompt(_, let steered) = next.kind, !steered { return line }
            if next.atMs <= end { return nil }
        }
        return line
    }
}
