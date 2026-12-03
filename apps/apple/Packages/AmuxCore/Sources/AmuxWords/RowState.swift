import AmuxValues

/// How the Apple clients word a fleet row's state. The state itself comes
/// on the card (`FleetCard.state`), decided once in the shared view layer
/// from the agent's attention, how it ended, how it was filed, whether
/// this build reads its kind and whether its host can be reached, so every
/// client draws the same one.
///
/// A row draws one mark that asks for the person, the accent dot, for the
/// one state that waits on them; everything else is said in words on the
/// third line, where `Idle` and `Finished · 4 files · +118 −40` already
/// were. A word is more precise than a glyph and needs no vocabulary learnt
/// first.
extension RowState {
    /// The word the third line opens with, `machine` being the agent's
    /// host as a place name. A row that needs you says so in the accent:
    /// the inventory carries the phase, not what the ask is about. A
    /// one-shot agent that ended after its turn finished rather than
    /// exited.
    public func word(machine: String) -> String {
        switch self {
        case .needsYou: "Needs you"
        case .working: "Working"
        case .starting: "Starting"
        case .hostOffline: "\(machine) offline"
        case .hostAway: "\(machine) away"
        case .unsupported: "Unknown agent"
        case .exited(.finished): "Finished"
        // Nobody stopped one that failed: it ended, and the second line
        // says why.
        case .exited(.failed): "Ended"
        case .exited: "Stopped"
        case .settled: "Settled"
        case .idle: "Idle"
        }
    }

    /// What follows the word, where it says more than the place. Why an
    /// agent exited is the row's second line, not this.
    public var elaboration: String? {
        switch self {
        case .unsupported: "update amux to open it"
        case .hostAway: "not live"
        default: nil
        }
    }

    /// Whether the word already names the machine.
    public var namesTheHost: Bool {
        switch self {
        case .hostOffline, .hostAway: true
        default: false
        }
    }

    public var needsYou: Bool { self == .needsYou }

    /// The same, as VoiceOver says it.
    public func spoken(machine: String) -> String? {
        switch self {
        case .needsYou: "Needs you"
        case .working: "Working"
        case .starting: "Starting"
        case .hostOffline: "\(machine) is offline"
        case .hostAway: "\(machine) is away, not live"
        case .unsupported: "Unknown agent, update amux to open it"
        case .exited(.finished): "Finished"
        // The second line says it, with why.
        case .exited(.failed): nil
        case .exited: "Stopped"
        case .settled: "Settled"
        case .idle: "Idle"
        }
    }

    /// What a driver reads the row's state as.
    public var name: String {
        switch self {
        case .needsYou: "needs-you"
        case .working: "working"
        case .starting: "starting"
        case .hostOffline: "host-offline"
        case .hostAway: "host-away"
        case .unsupported: "unsupported"
        case .exited: "exited"
        case .settled: "settled"
        case .idle: "idle"
        }
    }
}
