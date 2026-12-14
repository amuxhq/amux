import SwiftUI

/// The moves through a review the menu bar offers while one shows.
public struct ReviewMoves {
    /// To the next run of changed lines, or the one before.
    public let change: @MainActor (_ forward: Bool) -> Void
    /// To the next file, or the one before.
    public let file: @MainActor (_ forward: Bool) -> Void
}

extension FocusedValues {
    /// Searches what the tool showing is of, for Edit ▸ Find.
    @Entry public var findInTool: (@MainActor () -> Void)?
    @Entry public var reviewMoves: ReviewMoves?
}
