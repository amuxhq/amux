import AmuxValues

/// Where a finished turn's closing words go: a failure's reason, or the
/// provider's exit ("Claude exited: exit code 1"). They draw under the
/// turn's final message, the row its line names as `answer`, which the
/// feed draws after the line (after its work too, once opened); under the
/// line itself when the turn left no message.
public enum TurnClosing {
    /// The line whose words draw under the row at `place`, `row(at:)`
    /// reading the row held at a place; nil when no turn's words go under
    /// it. A turn's answer follows its line with only the turn's work
    /// between, so the search goes up to the nearest line; a row the list
    /// does not hold yet ends it, as does a prompt that opens another turn.
    public static func under(place: Int, row: (Int) -> Row?) -> TurnLine? {
        guard let here = row(place) else { return nil }
        if case .turnLine(let line) = here.kind {
            return line.answer == nil && !line.detail.isEmpty ? line : nil
        }
        var at = place - 1
        while at >= 0 {
            guard let above = row(at) else { return nil }
            if case .turnLine(let line) = above.kind {
                return line.answer == here.id && !line.detail.isEmpty ? line : nil
            }
            if case .prompt(_, let steered) = above.kind, !steered { return nil }
            at -= 1
        }
        return nil
    }
}
