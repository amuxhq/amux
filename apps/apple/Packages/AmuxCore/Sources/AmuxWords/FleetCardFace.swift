import AmuxValues
import Foundation

/// A fleet card's three lines, as every client draws them: where the agent
/// works (its repository, its device too when the list holds agents from
/// more than one, a pin when pinned) with its status or else its age at the
/// right; its name; then the agent's own words for where it stands, with
/// its provider's mark at the right.
///
/// The Mac's sidebar and the phone's home draw the same face in their own
/// type and colours, and Android words it the same way, so an agent reads
/// alike wherever it is listed. Which words the third line takes is the
/// runtime's choice (`FleetRow.secondLine`); this only words it.
public struct FleetCardFace: Equatable, Sendable {
    /// The glyph a status carries, which each client draws in its own icons.
    public enum Mark: Equatable, Sendable {
        case needsYou
        case failed
        case offline
    }

    /// What a run of words is coloured as.
    public enum Tone: Equatable, Sendable {
        /// Asking the person: the one loud colour, on the status alone.
        case you
        /// At work.
        case working
        case failure
        case caution
        /// Secondary words.
        case quiet
        /// The quietest words.
        case faint
    }

    public struct Status: Equatable, Sendable {
        public let mark: Mark?
        public let word: String
        public let tone: Tone
        /// When the state began, for a status that counts up from it
        /// ("Working 4m"); nil for one that says the word alone.
        public let since: Int64?

        /// The words at `now`.
        public func text(at now: Date) -> String {
            guard let since else { return word }
            return "\(word) \(FleetCardFace.since(since, at: now))"
        }
    }

    /// The repository's name, else the folder's, else the device's.
    public let repository: String
    /// The device it runs on, when the list names devices.
    public let device: String?
    public let pinned: Bool
    /// The status the age gives way to; nil for an agent at rest.
    public let status: Status?
    public let name: String
    /// An agent at rest reads quieter than one at work or waiting.
    public let dimmed: Bool
    /// The agent's own words: what it asks (or a subagent of its asks), the
    /// step it is on, why it failed, else what it last said. Nil when it
    /// has said nothing yet, and the card goes without the line.
    public let words: (text: String, tone: Tone)?
    /// Its provider, for the mark at the end of the third line: none for a
    /// subagent its parent's provider runs, which the parent's row names.
    public let provider: (id: String, name: String)?

    /// The first line's words: "amux", or "amux · build-box" when the list
    /// names devices.
    public var place: String {
        guard let device else { return repository }
        return "\(repository) · \(device)"
    }

    /// `namesDevice` adds the device to the first line: the list holds
    /// agents from more than one (`FleetView.namesDevices`) and is not a
    /// page of one device's own.
    public init(row: FleetRow, now: Date, namesDevice: Bool = false) {
        let card = row.card
        let state = row.state
        repository = card.repository.map(\.name).flatMap { $0.isEmpty ? nil : $0 } ?? Self.folder(row)
        device = namesDevice ? PlaceNames.host(row.hostName) : nil
        pinned = row.pinned
        name = row.name
        status = Self.status(row)
        dimmed = !row.memberAsks && {
            switch state {
            case .settled, .idle, .exited(.ended), .exited(.finished): return true
            default: return false
            }
        }()
        words = Self.words(row, now: now)
        provider = row.native ? nil : (card.provider, card.providerName)
    }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.repository == rhs.repository && lhs.device == rhs.device && lhs.pinned == rhs.pinned
            && lhs.status == rhs.status && lhs.name == rhs.name && lhs.dimmed == rhs.dimmed
            && lhs.words?.text == rhs.words?.text && lhs.words?.tone == rhs.words?.tone
            && lhs.provider?.id == rhs.provider?.id && lhs.provider?.name == rhs.provider?.name
    }

    /// The folder's own name, which is how a person knows a repository;
    /// the device's when there is no folder.
    public static func folder(_ row: FleetRow) -> String {
        let folder = (row.workingDirectory as NSString).lastPathComponent
        return folder.isEmpty ? row.hostName : folder
    }

    private static func status(_ row: FleetRow) -> Status? {
        if row.memberAsks || row.state == .needsYou {
            return Status(mark: .needsYou, word: String(localized: "Needs you"), tone: .you, since: nil)
        }
        switch row.state {
        case .working:
            return Status(
                mark: nil, word: String(localized: "Working"), tone: .working,
                since: row.card.phaseSinceMs > 0 ? row.card.phaseSinceMs : nil)
        case .starting:
            return Status(mark: nil, word: String(localized: "Starting"), tone: .working, since: nil)
        case .exited(.failed):
            return Status(mark: .failed, word: String(localized: "Failed"), tone: .failure, since: nil)
        case .hostOffline, .hostAway:
            return Status(mark: .offline, word: String(localized: "Offline"), tone: .faint, since: nil)
        default:
            return nil
        }
    }

    /// The third line: a close held until the device is back, else the
    /// runtime's second line in words.
    private static func words(_ row: FleetRow, now: Date) -> (text: String, tone: Tone)? {
        if row.card.closeHeld {
            return (String(localized: "Settle held · sends when \(row.hostName) is back"), .caution)
        }
        if let line = FleetWords.secondLine(row.secondLine, provider: row.card.providerName, now: now) {
            return (line.text, .quiet)
        }
        // A kind this build cannot read says so; the status says the rest.
        if row.state == .unsupported {
            return (row.state.word(machine: PlaceNames.host(row.hostName)), .quiet)
        }
        return nil
    }

    /// How long since `ms`, in the card's short form: "21s", "4m", "1h".
    public static func since(_ ms: Int64, at date: Date) -> String {
        let seconds = max(0, Int(date.timeIntervalSince1970) - Int(ms / 1000))
        if seconds < 60 { return "\(seconds)s" }
        if seconds < 3600 { return "\(seconds / 60)m" }
        return "\(seconds / 3600)h"
    }
}

extension FleetRow {
    /// An agent at work, which is not news until it stops: a list leaves
    /// it out unless the person shows the agents at work. Never a pinned
    /// one, which stays where the person put it, nor one speaking for a
    /// subagent waiting on the person.
    public var atWork: Bool {
        guard !pinned, !memberAsks else { return false }
        switch state {
        case .working, .starting: return true
        default: return false
        }
    }

    /// Whether a list leaves this row out: at work while the person has not
    /// asked to see the agents at work, unless a search is showing
    /// everything it finds, or it is the agent open now, whose row stays
    /// for the way back to it.
    public func hiddenAtWork(showing: Bool, searching: Bool, open: AgentKey?) -> Bool {
        !showing && !searching && atWork && card.agent != open
    }
}
