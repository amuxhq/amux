import AmuxWords
import AmuxCore
import Foundation

/// The three places the app is: the two tabs, and You, the settings sheet
/// raised over them from the account disc on the Agents list.
public enum Tab: String, Hashable, Sendable, CaseIterable, Codable {
    case agents
    case hosts
    case you

    public var title: String {
        switch self {
        case .agents: "Agents"
        case .hosts: "Devices"
        case .you: "Settings"
        }
    }

    public var symbol: AmuxIcon {
        switch self {
        case .agents: .home
        case .hosts: .devices
        case .you: .settings
        }
    }
}

/// Somewhere the app can be pushed to, and everything needed to draw it there.
///
/// A route carries what it takes to show the page and nothing that has to be
/// fetched first: an agent's page is its identity, and what the agent has said
/// arrives afterwards. That is what lets a tap push on the frame it happened
/// in rather than after a round trip to the host.
public enum Route: Hashable, Sendable {
    case conversation(AgentKey)
    /// The message to an agent, over the file or the review it is being
    /// written about: its conversation again, with the keyboard up. Going
    /// back returns to the lines that were being read.
    case message(AgentKey)
    /// The changes one agent has made, opened from its conversation or, at
    /// one of its files by its path in the repository, from that file.
    case changes(AgentKey, at: String? = nil)
    /// A terminal of one agent's workspace, over its conversation: the one
    /// named, or the one used last. The page can move on to another
    /// terminal, so a notification's `tap` is told apart from the last one's
    /// about the same terminal, and opens what it names again.
    case terminal(AgentKey, String? = nil, tap: Int = 0)
    /// A folder of one agent's, or of a device's own; an empty path is the
    /// one its files start at.
    case folder(FilesPlace, String)
    /// A file on a device, opened from its folder, from where an agent named
    /// it or from another file. `fromTop` when its path is from the top of
    /// the agent's repository, as a review's are.
    case file(FilesPlace, FileLink, fromTop: Bool = false)
    /// A page of one agent's workspace, where `localhost` means its
    /// device, or an `.html` file it named, opened from its chat.
    case browser(AgentKey, BrowserOpening)
    case host(HostId)
    /// The agents the person has closed, behind the row at the foot of
    /// the list.
    case closed
    /// What is left of the provider accounts and what the agents used; of
    /// one account, by its key, or of them all.
    case usage([UInt8]?)
    /// Subscribing, pushed onto whichever stack asked for it. The Agents list
    /// and the settings sheet both offer it, so where it was opened from is a
    /// fact about the push rather than about the screen — and it is what the
    /// back button is allowed to name.
    case paywall(Tab)

    /// Where a file the agent named opens: an `.html` file as a page, the
    /// files beside it with it, and any other as a file.
    static func opening(_ link: FileLink, of agent: AgentKey) -> Route {
        opensAsPage(link: link) ? .browser(agent, .file(link)) : .file(.agent(agent), link)
    }

    /// Where a file among the files shown opens.
    static func opening(_ link: FileLink, in place: FilesPlace) -> Route {
        switch place {
        case .agent(let agent): opening(link, of: agent)
        case .device: .file(place, link)
        }
    }

    /// The agent whose page this is, if it is one's.
    var agent: AgentKey? {
        switch self {
        case .conversation(let agent), .message(let agent), .changes(let agent, _), .terminal(let agent, _, _),
            .browser(let agent, _), .folder(.agent(let agent), _), .file(.agent(let agent), _, _):
            agent
        case .folder(.device, _), .file(.device, _, _), .host, .closed, .usage, .paywall: nil
        }
    }

    /// Which tab this page belongs under. A route opened from elsewhere takes
    /// its tab with it, so the tab bar always agrees with what is on screen.
    public var tab: Tab {
        switch self {
        case .conversation, .message, .changes, .browser, .terminal, .closed, .usage: .agents
        case .folder(.agent, _), .file(.agent, _, _): .agents
        case .host, .folder(.device, _), .file(.device, _, _): .hosts
        case .paywall(let from): from
        }
    }

    /// What this page is called where a page is named by a word: a trace of
    /// what somebody was looking at, a journey's assertion, a report.
    public var name: String {
        switch self {
        case .conversation: "conversation"
        case .message: "message"
        case .changes: "changes"
        case .terminal: "terminal"
        case .folder: "folder"
        case .file: "file"
        case .browser: "browser"
        case .host: "host"
        case .closed: "settled"
        case .usage: "usage"
        case .paywall: "paywall"
        }
    }
}

/// What a browser page opens with.
public enum BrowserOpening: Hashable, Sendable {
    /// A link from the chat that means the agent's machine.
    case link(URL)
    /// A link opened as it is written, its host sent to the agent's device.
    case asWritten(URL)
    /// An `.html` file the agent named, read from its device.
    case file(FileLink)
}

/// Pairing with one machine, raised as a sheet over whichever tab asked.
public enum Pairing: Hashable, Sendable, Identifiable {
    /// Asking one device on the list.
    case device(HostId)
    /// A pairing invitation that arrived as a link, waiting for the person to
    /// say yes. Arriving pairs with nobody.
    case link(PairingInvitation)

    public var id: Self { self }

    /// What the sheet is called where a screen is named by a word.
    public var name: String { "pair" }
}
