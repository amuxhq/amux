import CoreGraphics

/// A feed's items stacked by their measured heights, one column, each
/// starting where the last ended; the arithmetic every Apple client's chat
/// list places its rows by.
///
/// An item stands at an estimate until it is measured, and is measured
/// when it first comes near the reader, so a page landing above them is
/// placed from estimates and measured as they scroll up to it. A height is
/// forgotten when what its item draws changes, and every height when the
/// width does. The frames are kept in order, so the items around a place
/// are found by searching: a list is laid out on every frame of a scroll,
/// and a chat in history holds as many rows as were paged in.
public struct FeedStack<Item: Hashable> {
    /// How tall an unmeasured item stands.
    public let estimate: CGFloat
    /// How far beyond the rect in view items are measured ahead of the
    /// reader, so a scroll meets measured items.
    public let margin: CGFloat

    public private(set) var items: [Item] = []
    private var places: [Item: Int] = [:]
    private var heights: [Item: CGFloat] = [:]
    /// In item order, from the top of the stack.
    public private(set) var frames: [CGRect] = []
    /// How tall the whole stack stands.
    public private(set) var height: CGFloat = 0
    /// A height was forgotten since the items were stacked.
    private var stale = false
    private var width: CGFloat = 0
    /// How many times every frame was built again, which tests count: a
    /// chat in history holds as many rows as were paged in.
    private(set) var stackings = 0

    public init(estimate: CGFloat, margin: CGFloat) {
        self.estimate = estimate
        self.margin = margin
    }

    /// Takes a new sequence and stacks it at once: a list asks for the new
    /// frames before any layout pass would.
    public mutating func set(_ items: [Item], width: CGFloat) {
        self.items = items
        places = Dictionary(uniqueKeysWithValues: items.enumerated().map { ($1, $0) })
        stack(width: width)
    }

    public mutating func forget(_ item: Item) {
        heights[item] = nil
        stale = true
    }

    public mutating func forgetAll() {
        heights = [:]
        stale = true
    }

    public func measured(_ item: Item) -> Bool { heights[item] != nil }

    /// Where an item stands now, whatever has been measured so far.
    public func frame(of item: Item) -> CGRect? {
        places[item].map { frames[$0] }
    }

    public func index(of item: Item) -> Int? { places[item] }

    /// Stacks the items again if a height was forgotten or the width
    /// changed; otherwise they stand where they stood.
    public mutating func stackIfStale(width: CGFloat) {
        if stale || self.width != width { stack(width: width) }
    }

    public mutating func stack(width: CGFloat) {
        stackings += 1
        stale = false
        self.width = width
        frames.removeAll(keepingCapacity: true)
        var y: CGFloat = 0
        for item in items {
            let h = heights[item] ?? estimate
            frames.append(CGRect(x: 0, y: y, width: width, height: h))
            y += h
        }
        height = y
    }

    /// Measures the one item near a rect with no height yet that is
    /// nearest it, and says whether there was one. Only a list's layout
    /// pass calls this, with the move that answers it in the same pass:
    /// heights changing at any other moment change under the reader with
    /// nothing to answer them.
    ///
    /// One at a time, the caller keeping its place between calls, because
    /// the items near a rect are found from where they stand: at the
    /// estimate, far more stand near than fit once measured, and measuring
    /// them all at once measures rows that end up nowhere near. Within the
    /// rect the order is `upward` from its bottom (a list keeping its
    /// newest row at the bottom) or down from its top (a list holding the
    /// row the reader reads).
    ///
    /// The measured item's frame takes its height and the items below it
    /// move by the difference, so the stack stands measured at once:
    /// building every frame again after each measurement costs a lookup
    /// per item held, many times over when a resize leaves a screen of
    /// rows deep in history to measure.
    public mutating func measure(around rect: CGRect, upward: Bool, by measure: (Item) -> CGFloat?) -> Bool {
        let near = rect.insetBy(dx: 0, dy: -margin)
        func distance(_ index: Int) -> CGFloat {
            let frame = frames[index]
            return max(0, rect.minY - frame.maxY, frame.minY - rect.maxY)
        }
        let unmeasured = indices(meeting: near)
            .filter { heights[items[$0]] == nil }
            .sorted { a, b in
                let (near, far) = (distance(a), distance(b))
                if near != far { return near < far }
                return upward ? a > b : a < b
            }
        for index in unmeasured {
            let item = items[index]
            if let h = measure(item) {
                heights[item] = h
                if !stale { move(below: index, toHeight: h) }
                return true
            }
        }
        return false
    }

    /// Gives one item's frame a new height and moves every item below it
    /// by the difference.
    private mutating func move(below index: Int, toHeight h: CGFloat) {
        let delta = h - frames[index].height
        guard delta != 0 else { return }
        frames[index].size.height = h
        for below in frames.indices.dropFirst(index + 1) { frames[below].origin.y += delta }
        height += delta
    }

    /// The first item whose end is at or below a height.
    public func firstIndex(endingAtOrBelow y: CGFloat) -> Int {
        var low = 0
        var high = frames.count
        while low < high {
            let middle = (low + high) / 2
            if frames[middle].maxY >= y { high = middle } else { low = middle + 1 }
        }
        return low
    }

    /// The items that meet a rect, in order.
    public func indices(meeting rect: CGRect) -> [Int] {
        var found: [Int] = []
        var index = firstIndex(endingAtOrBelow: rect.minY)
        while index < frames.count, frames[index].minY <= rect.maxY {
            if frames[index].intersects(rect) { found.append(index) }
            index += 1
        }
        return found
    }

    /// The first item standing between two heights for which `holds` is
    /// true; an item drawn at no height is not one a reader can be looking
    /// at.
    public func first(
        endingBelow top: CGFloat, startingAbove bottom: CGFloat, where holds: (Item) -> Bool
    ) -> (Item, CGRect)? {
        for index in firstIndex(endingAtOrBelow: top)..<frames.count {
            let frame = frames[index]
            guard frame.minY < bottom else { return nil }
            if frame.height > 0, frame.maxY > top, holds(items[index]) {
                return (items[index], frame)
            }
        }
        return nil
    }

    // MARK: - Holding the reader's place

    /// The item at the top of the reader's view and how far below the top
    /// of the view it starts, in the stack's space.
    public struct Place {
        public let item: Item
        public let below: CGFloat

        public init(item: Item, below: CGFloat) {
            self.item = item
            self.below = below
        }
    }

    /// The first item in view that `holds` (the one crossing the top of
    /// the view, or the first below it), to be put back where it is on
    /// screen once the items around it move.
    ///
    /// - Parameters:
    ///   - offset: the top of the view's bounds, in the stack's space.
    ///   - top: where the reader's view starts, under any inset over the
    ///     list.
    ///   - bottom: where the view ends.
    public func hold(offset: CGFloat, top: CGFloat, bottom: CGFloat, where holds: (Item) -> Bool) -> Place? {
        guard let (item, frame) = first(endingBelow: top, startingAbove: bottom, where: holds)
        else { return nil }
        return Place(item: item, below: frame.minY - offset)
    }

    /// A given item's place on screen, to be put back there once the items
    /// around it move: the row the reader just acted on, held rather than
    /// whichever row is at the top. Nil when it is not in view.
    public func hold(_ item: Item, offset: CGFloat, top: CGFloat, bottom: CGFloat) -> Place? {
        guard let frame = frame(of: item), frame.maxY > top, frame.minY < bottom else { return nil }
        return Place(item: item, below: frame.minY - offset)
    }

    /// The offset that puts a held item back where it was on screen, or
    /// nil when it stands there still or is gone.
    public func restoring(_ place: Place, at offset: CGFloat) -> CGFloat? {
        guard let placed = frame(of: place.item) else { return nil }
        let target = placed.minY - place.below
        guard abs(offset - target) > 0.5 else { return nil }
        return target
    }
}
