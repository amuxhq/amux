import AmuxValues
import Foundation

/// A fleet card's three lines, as every client draws them: where the agent
/// works (its repository, its device too when the fleet is on more
/// than one, a pin when pinned) with the mark of its status at the right;
/// its name; then the agent's own words for where it stands, with its
/// provider's mark at the right. No time is said: what is new reads bright,
/// and the order says the rest.
///
/// The Mac's sidebar and the phone's home draw the same face in their own
/// type and colours, and Android words it the same way, so an agent reads
/// alike wherever it is listed. Which words the third line takes is the
/// runtime's choice (`FleetRow.secondLine`); this only words it.
public struct FleetCardFace: Equatable, Sendable {
    /// The glyph a status carries, which each client draws alone, in its own
    /// icons, with the status's word kept for the screen reader.
    public enum Mark: Equatable, Sendable {
        case needsYou
        case working
        /// Finished, not seen yet, and with nothing left running.
        case done
        case failed
        case offline
        /// Words wait in its message box that were never sent.
        case draft
    }

    /// What a run of words is coloured as.
    public enum Tone: Equatable, Sendable {
        /// Asking the person: the one loud colour, on the status alone.
        case you
        /// At work.
        case working
        /// Finished and not seen yet.
        case done
        case failure
        case caution
        /// Secondary words.
        case quiet
        /// The quietest words.
        case faint
    }

    public struct Status: Equatable, Sendable {
        public let mark: Mark
        public let word: String
        public let tone: Tone
    }

    /// The first line's words: where the agent works, "amux", or "amux ·
    /// build-box" when the list names devices (`FleetCard.placeAndDevice`).
    public let place: String
    public let pinned: Bool
    /// Nil for an agent at rest with nothing new and nothing half written to
    /// it, and for one that finished with something of its left running.
    public let status: Status?
    public let name: String
    /// Every agent but one that needs the person or stopped with something
    /// they have not seen.
    public let dimmed: Bool
    /// The agent's own words: what it asks (or a subagent of its asks), the
    /// step it is on, why it failed, else what it last said. Nil when it
    /// has said nothing yet, and the card goes without the line.
    public let words: (text: String, tone: Tone)?
    /// Its provider, for the mark at the end of the third line: none for a
    /// subagent its parent's provider runs, which the parent's row names.
    public let provider: (id: String, name: String)?

    public init(row: FleetRow, now: Date) {
        let card = row.card
        place = card.placeAndDevice
        pinned = row.pinned
        name = row.name
        status = Self.status(row)
        dimmed = row.state != .needsYou && !card.unseen
        words = Self.words(row, now: now)
        provider = row.native ? nil : (card.provider, card.providerName)
    }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.place == rhs.place && lhs.pinned == rhs.pinned
            && lhs.status == rhs.status && lhs.name == rhs.name && lhs.dimmed == rhs.dimmed
            && lhs.words?.text == rhs.words?.text && lhs.words?.tone == rhs.words?.tone
            && lhs.provider?.id == rhs.provider?.id && lhs.provider?.name == rhs.provider?.name
    }

    private static func status(_ row: FleetRow) -> Status? {
        switch row.state {
        case .needsYou:
            return Status(mark: .needsYou, word: String(localized: "Needs you"), tone: .you)
        case .working:
            return Status(mark: .working, word: String(localized: "Working"), tone: .working)
        case .starting:
            return Status(mark: .working, word: String(localized: "Starting"), tone: .working)
        case .exited(.failed):
            return Status(mark: .failed, word: String(localized: "Failed"), tone: .failure)
        case .hostOffline, .hostAway:
            return Status(mark: .offline, word: String(localized: "Offline"), tone: .faint)
        default:
            if row.card.done {
                return Status(mark: .done, word: String(localized: "Done"), tone: .done)
            }
            return row.card.draft
                ? Status(mark: .draft, word: String(localized: "Unsent message"), tone: .faint) : nil
        }
    }

    /// The third line: a close held until the device is back, else the
    /// runtime's second line in words.
    private static func words(_ row: FleetRow, now: Date) -> (text: String, tone: Tone)? {
        if row.card.closeHeld {
            return (String(localized: "Settle held · sends when \(row.hostName) is back"), .caution)
        }
        if let line = FleetWords.secondLine(row.secondLine, provider: row.card.providerName, now: now) {
            return (line, .quiet)
        }
        // A kind this build cannot read says so; the status says the rest.
        if row.state == .unsupported {
            return (row.state.word(machine: PlaceNames.host(row.hostName)), .quiet)
        }
        return nil
    }
}
