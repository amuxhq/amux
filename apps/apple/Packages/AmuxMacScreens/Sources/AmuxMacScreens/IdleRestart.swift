import Foundation

/// When the app restarts into an update it has staged: once it has been
/// behind other apps, or behind a locked screen, for a while without being
/// touched, so the window never goes and comes back under someone reading
/// it. The draft in each composer is kept by amux and the New Agent page's
/// by the app, and the new app opens on the chat this one had open, so all
/// a restart lets go of is what was half typed elsewhere, after the person
/// had moved on.
public struct IdleRestart: Sendable {
    /// How long behind and untouched before a restart.
    public static let idle: Duration = .seconds(10 * 60)

    /// The later of when the person last pressed, clicked or scrolled in
    /// the app and when it last came to the front, went behind, or had the
    /// screen locked or unlocked over it. Counting from going behind means
    /// someone who read a chat for a long while without touching it and
    /// then switched away still has the full wait.
    public private(set) var touched: ContinuousClock.Instant
    /// The app is the one in front.
    public private(set) var active: Bool
    /// The screen is locked.
    public private(set) var locked: Bool

    public init(at now: ContinuousClock.Instant, active: Bool) {
        touched = now
        self.active = active
        locked = false
    }

    /// The person pressed, clicked or scrolled in the app.
    public mutating func touch(at now: ContinuousClock.Instant) {
        touched = now
    }

    /// The app came to the front or went behind.
    public mutating func front(_ active: Bool, at now: ContinuousClock.Instant) {
        self.active = active
        touched = now
    }

    /// The screen locked or unlocked.
    public mutating func lock(_ locked: Bool, at now: ContinuousClock.Instant) {
        self.locked = locked
        touched = now
    }

    /// Whether to restart at `now`.
    public func due(at now: ContinuousClock.Instant) -> Bool {
        (!active || locked) && now - touched >= Self.idle
    }
}
