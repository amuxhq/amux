import AmuxValues
import Foundation

/// A fleet card's three lines, as every client draws them: where the agent
/// works (its repository, a pin when pinned) with its status or else its
/// age at the right; its name; then what it is doing or asking while it is
/// live, else its branch and device, with its provider's mark at the right.
///
/// The Mac's sidebar and the phone's home draw the same face in their own
/// type and colours, and Android words it the same way, so an agent reads
/// alike wherever it is listed.
public struct FleetCardFace: Equatable, Sendable {
    /// The glyph a status carries, which each client draws in its own icons.
    public enum Mark: Equatable, Sendable {
        case needsYou
        case failed
        case offline
    }

    /// What a run of words is coloured as.
    public enum Tone: Equatable, Sendable {
        /// Asking the person: the one loud colour.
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
    public let pinned: Bool
    /// The status the age gives way to; nil for an agent at rest.
    public let status: Status?
    public let name: String
    /// An agent at rest reads quieter than one at work or waiting.
    public let dimmed: Bool
    /// What the agent is doing or asking, in place of where it works.
    public let doing: (text: String, tone: Tone)?
    /// "fix-scroll · build-box": its branch and device, or its folder.
    public let place: String
    /// What the agent last said or is doing, whichever line the card shows:
    /// for a tooltip or a reader who hears the card rather than sees it.
    public let said: String
    /// Its provider, for the mark at the end of the third line: none for a
    /// subagent its parent's provider runs, which the parent's row names.
    public let provider: (id: String, name: String)?

    /// `hostShown` leaves the device out of the place where it goes without
    /// saying: one device in the list, or a page of the device's own.
    public init(row: FleetRow, now: Date, hostShown: Bool = false) {
        let card = row.card
        let state = row.state
        repository = card.repository.map(\.name).flatMap { $0.isEmpty ? nil : $0 } ?? Self.folder(row)
        pinned = row.pinned
        name = row.name
        let status = Self.status(row)
        self.status = status
        dimmed = !row.speaksForAMember && {
            switch state {
            case .settled, .idle, .exited(.ended), .exited(.finished): return true
            default: return false
            }
        }()
        var parts: [String] = []
        if let branch = card.branch, !branch.isEmpty { parts.append(branch) }
        if !hostShown { parts.append(PlaceNames.host(row.hostName)) }
        if parts.isEmpty { parts.append(PlaceNames.path(row.workingDirectory)) }
        place = parts.joined(separator: " · ")
        doing = Self.doing(row, now: now)
        said = Self.said(row, now: now).text
        provider = row.native ? nil : (card.provider, card.providerName)
    }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.repository == rhs.repository && lhs.pinned == rhs.pinned && lhs.status == rhs.status
            && lhs.name == rhs.name && lhs.dimmed == rhs.dimmed && lhs.doing?.text == rhs.doing?.text
            && lhs.doing?.tone == rhs.doing?.tone && lhs.place == rhs.place && lhs.said == rhs.said
            && lhs.provider?.id == rhs.provider?.id && lhs.provider?.name == rhs.provider?.name
    }

    /// The folder's own name, which is how a person knows a repository;
    /// the device's when there is no folder.
    public static func folder(_ row: FleetRow) -> String {
        let folder = (row.workingDirectory as NSString).lastPathComponent
        return folder.isEmpty ? row.hostName : folder
    }

    private static func status(_ row: FleetRow) -> Status? {
        if row.speaksForAMember || row.state == .needsYou {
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

    /// The words the third line takes in place of the place, if any: a
    /// close held until the device is back, an ask (its own or a member's),
    /// why it stopped, the step at work, or that its device is out of reach.
    private static func doing(_ row: FleetRow, now: Date) -> (text: String, tone: Tone)? {
        if row.card.closeHeld {
            return (String(localized: "Settle held · sends when \(row.hostName) is back"), .caution)
        }
        if let loud = row.loud,
            let line = FleetWords.secondLine(loud.secondLine, provider: row.card.providerName, now: now),
            line.ink == .ask
        {
            return ("\(loud.name): \(line.text)", .you)
        }
        switch row.state {
        case .needsYou:
            let said = Self.said(row, now: now)
            return (said.text, said.tone == .you ? .you : .quiet)
        case .exited(.failed), .working, .starting, .hostOffline, .hostAway, .unsupported:
            return (Self.said(row, now: now).text, .quiet)
        default:
            return nil
        }
    }

    /// What the row would say on its third line, as every client words it.
    private static func said(_ row: FleetRow, now: Date) -> (text: String, tone: Tone) {
        if let loud = row.loud,
            let line = FleetWords.secondLine(loud.secondLine, provider: row.card.providerName, now: now)
        {
            return ("\(loud.name): \(line.text)", tone(line.ink))
        }
        if let line = FleetWords.secondLine(
            row.secondLine, provider: row.card.providerName, now: now, backgroundJobs: row.card.backgroundJobs)
        {
            return (line.text, tone(line.ink))
        }
        let host = PlaceNames.host(row.hostName)
        let word = row.state.word(machine: host)
        return (row.state.namesTheHost ? word : "\(word) · \(host)", .quiet)
    }

    private static func tone(_ ink: FleetWords.Ink) -> Tone {
        switch ink {
        case .ask: .you
        case .quiet: .quiet
        case .warning: .caution
        case .error: .failure
        }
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
    /// A family's head at work, which is not news until it stops: a list
    /// leaves it out unless the person shows the agents at work. Never a
    /// pinned head, which stays where the person put it, nor one speaking
    /// for a member waiting on the person.
    public var atWork: Bool {
        guard depth == 0, !pinned, !speaksForAMember else { return false }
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
