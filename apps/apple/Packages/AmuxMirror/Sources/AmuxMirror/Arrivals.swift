import Dispatch

/// Whether a view is being drawn from the mirror. A view reads the mirror
/// once in a pass and is told again only of changes made after it; a change
/// made while it reads is missed.
@MainActor
public enum Drawing {
    /// `ObservationCycle` passes under way.
    static var cycles = 0

    public static var now: Bool { cycles > 0 }
}

/// Changes from the core, applied in the order they came. The core answers
/// an act with every change it holds, not only the act's own; an act sent
/// while drawing (a view saying where its reader is) would otherwise land
/// its answer in the middle of the drawing. Such an answer is held for the
/// next turn of the main thread. The Mac's passes run through
/// `ObservationCycle`, which says when it is drawing.
@MainActor
public final class Arrivals<Changes> {
    private var held: [Changes] = []
    private var due: [Changes] = []
    private var applying = false
    private let apply: @MainActor (Changes) -> Void

    public init(_ apply: @escaping @MainActor (Changes) -> Void) {
        self.apply = apply
    }

    /// What the core answered an act with.
    public func answered(_ changes: Changes) {
        guard Drawing.now else { return take(changes) }
        held.append(changes)
        if held.count == 1 {
            DispatchQueue.main.async { self.release() }
        }
    }

    /// What the core handed over on its own.
    public func take(_ changes: Changes) {
        due.append(contentsOf: held)
        held.removeAll()
        due.append(changes)
        applyDue()
    }

    private func release() {
        due.append(contentsOf: held)
        held.removeAll()
        applyDue()
    }

    /// Applying changes runs their effects, and an effect can answer the
    /// core at once: that answer is newer, so it waits behind the rest.
    private func applyDue() {
        guard !applying else { return }
        applying = true
        defer { applying = false }
        while !due.isEmpty { apply(due.removeFirst()) }
    }
}
