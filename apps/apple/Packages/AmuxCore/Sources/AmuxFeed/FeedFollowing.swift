import CoreGraphics

/// Whether the reader of a chat follows its newest row, decided from how
/// the list moved, the same way on every Apple client.
///
/// A chat is read from its bottom. The list keeps the bottom while the
/// reader follows and is not moving it; otherwise it holds the reader's
/// place. What changes whether they follow is only where the list is after
/// a move, and who moved it:
///
/// - A move the list made itself (keeping the bottom, holding a place, an
///   inset changing, going to the newest row on request) says nothing about
///   where the reader wants to be.
/// - The reader bringing the bottom within a thumb's slack follows again
///   at once, mid-flick too: by the time they get there, not once the list
///   comes to rest.
/// - Any other move follows only by landing on the bottom itself, as a
///   platform's scroll view does when the rows under a reader shrink; an
///   animation leaving the bottom passes through the slack first.
/// - Only the reader leaves the bottom: rows arriving meanwhile are held
///   for them rather than drawn under them.
///
/// The list reads its distance above the bottom and who is moving it from
/// the platform's scroll view each time, never kept from its callbacks,
/// which a platform skips when something else ends a movement.
public struct FeedFollowing: Sendable {
    /// How far above the bottom a reader moving the list still counts as
    /// at it.
    public static let slack: CGFloat = 24
    /// How near the bottom a move the reader did not make must land to
    /// count as reaching it: rounding, not distance.
    public static let landing: CGFloat = 0.5
    /// How near the oldest row the rows coming into view must be for an
    /// older page to be asked for, so it lands before the reader gets there.
    public static let nearOldest = 20

    /// The model's jump counter when the list last looked.
    private var jumps: Int?

    public init() {}

    /// What a move of the list says about the reader: true when they follow
    /// the newest row now, false when they left it, nil when it says nothing.
    ///
    /// - Parameters:
    ///   - aboveBottom: how far the bottom of the view is above the bottom
    ///     of the rows, after the move.
    ///   - readerMoving: the reader is moving the list or it still moves
    ///     from their movement (a finger, a wheel, a flick's momentum).
    ///   - listMoving: the list is moving itself: keeping the bottom,
    ///     holding a place, an inset changing, a jump.
    public static func moved(aboveBottom: CGFloat, readerMoving: Bool, listMoving: Bool) -> Bool? {
        guard !listMoving else { return nil }
        if readerMoving ? aboveBottom <= slack : aboveBottom <= landing { return true }
        return readerMoving ? false : nil
    }

    /// Whether a layout pass keeps the bottom: the reader follows and is
    /// not moving the list. A reader moving it is not pulled down, and the
    /// pass after they let go is.
    public static func keepsBottom(following: Bool, readerMoving: Bool) -> Bool {
        following && !readerMoving
    }

    /// Whether the model asked to go to the newest row since the list last
    /// looked: a send, a reset, or the reader's jump. The list goes to the
    /// bottom at once, as a move of its own, and keeps it from then on,
    /// since the model follows again. The first look only learns the count.
    public mutating func jumpRequested(_ toNewest: Int) -> Bool {
        defer { jumps = toNewest }
        guard let jumps else { return false }
        return jumps != toNewest
    }

    /// Where a reader stands after the space under the rows changed by
    /// `grown` (the keyboard, a notice, a taller card), or nil to stay. A
    /// reader following is kept at the bottom by the next layout pass. A
    /// reader in history keeps their distance from the bottom, as the rows
    /// they were reading are lifted with the composer rather than covered;
    /// not under a finger, which the rows stay with.
    public static func offset(
        afterInsetGrew grown: CGFloat, at offset: CGFloat, top: CGFloat, bottom: CGFloat,
        following: Bool, touched: Bool
    ) -> CGFloat? {
        guard !following, grown != 0, !touched else { return nil }
        return max(top, min(offset + grown, bottom))
    }

    /// Whether the oldest rows coming into view ask for an older page: the
    /// reader in history has scrolled up to them, or the whole chat fits
    /// and older rows would show above it. A follower of a longer chat sees
    /// them only on the way to the bottom, which is not reaching the top.
    public static func asksOlder(nearOldest: Bool, following: Bool, fits: Bool) -> Bool {
        nearOldest && (!following || fits)
    }
}
