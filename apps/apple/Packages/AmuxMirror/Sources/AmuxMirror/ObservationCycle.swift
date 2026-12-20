import Dispatch
import Foundation
import Observation

/// Tracks `@Observable` reads made inside an `update` pass and schedules a
/// single coalesced re-run whenever any tracked property changes.
///
/// UIKit on iOS 26 provides this natively via `UIView.updateProperties()` and
/// `UIViewController.updateProperties()`. AppKit does not have an equivalent
/// lifecycle hook that works uniformly in app windows and headless test
/// runners, so Mac views and controllers drive their `updateProperties()` pass
/// through `ObservationCycle` with the same per-part isolation and coalescing.
@MainActor
public final class ObservationCycle {
    private var mounted = false
    private var dirty = true
    private var scheduled = false
    private var running = false
    private var generation: UInt64 = 0
    private let onInvalidate: () -> Void
    private let run: () -> Void

    public init(
        onInvalidate: @escaping @MainActor () -> Void = {},
        run: @escaping @MainActor () -> Void
    ) {
        self.onInvalidate = onInvalidate
        self.run = run
    }

    /// Marks the owner as attached to a window (or active) and runs an
    /// immediate update if needed.
    public func mount() {
        guard !mounted else { return }
        mounted = true
        updateIfNeeded()
    }

    /// Marks the owner as detached so pending observation callbacks become
    /// no-ops until remounted.
    public func unmount() {
        mounted = false
        scheduled = false
        generation &+= 1
        dirty = true
    }

    /// Marks state dirty and schedules a coalesced update on the next main
    /// run-loop turn.
    public func setNeedsUpdate() {
        dirty = true
        onInvalidate()
        scheduleIfNeeded()
    }

    /// Cycles asked to update during another cycle's pass.
    private static var waiting: [ObservationCycle] = []

    /// Runs the tracked `update` closure synchronously when mounted and dirty.
    ///
    /// Asked during another cycle's pass (a parent updating its child), it
    /// runs once that pass is done, still before anything is laid out:
    /// tracking started inside another adds what it read to the outer one,
    /// and the parent would then re-run on every change only the child shows.
    public func updateIfNeeded() {
        scheduled = false
        guard mounted, dirty, !running else { return }
        if Drawing.now {
            if !Self.waiting.contains(where: { $0 === self }) { Self.waiting.append(self) }
            return
        }
        track()
        while !Self.waiting.isEmpty { Self.waiting.removeFirst().updateIfNeeded() }
    }

    private func track() {
        dirty = false
        running = true
        Drawing.cycles += 1
        defer { Drawing.cycles -= 1 }
        generation &+= 1
        let token = generation
        withObservationTracking {
            self.run()
        } onChange: { [weak self] in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.handleChange(token: token)
                }
            } else {
                DispatchQueue.main.async {
                    self?.handleChange(token: token)
                }
            }
        }
        running = false
    }

    private func handleChange(token: UInt64) {
        guard mounted, token == generation else { return }
        dirty = true
        onInvalidate()
        scheduleIfNeeded()
    }

    private func scheduleIfNeeded() {
        guard mounted, dirty, !scheduled else { return }
        scheduled = true
        DispatchQueue.main.async { [weak self] in
            self?.updateIfNeeded()
        }
    }
}
