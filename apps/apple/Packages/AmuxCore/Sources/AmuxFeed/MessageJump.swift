/// Where the list should go: one of the person's messages. Each has a
/// number of its own, so asking for the same message twice goes twice.
public struct MessageJump: Equatable, Sendable {
    public let order: UInt64
    public let row: String
    public let number: Int

    public init(order: UInt64, row: String, number: Int) {
        self.order = order
        self.row = row
        self.number = number
    }
}
