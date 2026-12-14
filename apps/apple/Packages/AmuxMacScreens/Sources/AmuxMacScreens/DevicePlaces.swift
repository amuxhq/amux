import AmuxValues
import AmuxWords
import Foundation

/// A device an agent can be started on, and the folders it offers.
public struct DevicePlaces: Equatable, Sendable {
    public var host: HostView
    /// The folders its person chose as repositories.
    public var repositories: [Directory]
    /// Where agents on it worked lately.
    public var recent: [Directory]
    /// Where Claude Code and Codex ran on it lately, outside amux.
    public var history: [Directory]

    public init(
        host: HostView, repositories: [Directory] = [], recent: [Directory] = [],
        history: [Directory] = []
    ) {
        self.host = host
        self.repositories = repositories
        self.recent = recent
        self.history = history
    }

    var folders: [Directory] { repositories + recent + history }
    var online: Bool { host.reach.online }

    /// "This Mac", or the device's name.
    var name: String { host.local ? "This Mac" : PlaceNames.host(host.name) }
    /// The same within a sentence.
    var spoken: String { host.local ? "this Mac" : PlaceNames.host(host.name) }
}

extension HostView {
    /// Whether agents run on it: a phone only follows them.
    public var runsAgents: Bool { platform != .ios && platform != .android }
}

extension PlaceNames {
    /// A path's last part, whichever way its device writes one.
    static func leaf(_ path: String) -> String {
        path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? path
    }
}
