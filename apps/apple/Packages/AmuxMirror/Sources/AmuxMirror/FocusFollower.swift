/// Moves the keys to where the core wants them.
///
/// The core asks by number. Each request is carried out once, as soon as
/// what it names is on screen, and never again: a view drawn afresh does not
/// take the keys back from where the person has put them since. Where the
/// keys really are is the toolkit's to say, so the views report it here.
@MainActor
public final class FocusFollower<Target: Hashable & Sendable> {
    /// Takes the keys, or says it cannot yet.
    public typealias Take = @MainActor () -> Bool

    /// Hears where the keys are each time they move, and that they are
    /// nowhere the core knows of, with the request that moved them; none
    /// when the person did.
    private let moved: (Target?, UInt64?) -> Void
    private var mounted: [Target: Take] = [:]
    private var request: UInt64?
    private var wanted: Target?
    private var holder: Target?

    public init(moved: @escaping (Target?, UInt64?) -> Void) {
        self.moved = moved
    }

    /// What the core wants now. Told again with the same number, it does
    /// nothing.
    public func follow(_ target: Target?, request: UInt64) {
        guard request != self.request else { return }
        self.request = request
        wanted = target
        carryOut()
    }

    /// A view that can hold the keys is in a window.
    public func mount(_ target: Target, take: @escaping Take) {
        mounted[target] = take
        carryOut()
    }

    public func unmount(_ target: Target) {
        mounted[target] = nil
        lost(target)
    }

    /// The view has the keys. Whatever was still wanted is not: the person
    /// clicked here since.
    public func took(_ target: Target) {
        wanted = nil
        hold(target, asked: nil)
    }

    public func lost(_ target: Target) {
        if holder == target { hold(nil, asked: nil) }
    }

    private func carryOut() {
        guard let target = wanted, let take = mounted[target], take() else { return }
        wanted = nil
        holder = target
        moved(target, request)
    }

    private func hold(_ target: Target?, asked: UInt64?) {
        guard holder != target else { return }
        holder = target
        moved(target, asked)
    }
}
