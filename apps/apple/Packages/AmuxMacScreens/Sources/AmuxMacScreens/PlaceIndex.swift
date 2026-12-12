import AmuxValues
import AmuxWords
import Foundation

/// Whether a host has listed its directories.
public enum ListingState: Equatable, Sendable {
    case none
    case asking
    case ready
    case unavailable
}

/// A device an agent can be started on, and the folders it offers.
public struct DevicePlaces: Equatable, Sendable {
    public var host: HostView
    public var listing: ListingState
    /// The folders its person chose as repositories.
    public var repositories: [Directory]
    /// Where agents on it worked lately.
    public var recent: [Directory]
    /// Where Claude Code and Codex ran on it lately, outside amux.
    public var history: [Directory]

    public init(
        host: HostView, listing: ListingState = .ready, repositories: [Directory] = [], recent: [Directory] = [],
        history: [Directory] = []
    ) {
        self.host = host
        self.listing = listing
        self.repositories = repositories
        self.recent = recent
        self.history = history
    }

    var folders: [Directory] { repositories + recent + history }
    var online: Bool { HostWords.online(host) }

    /// "This Mac", or the device's name.
    var name: String { host.local ? "This Mac" : PlaceNames.host(host.name) }
    /// The same within a sentence.
    var spoken: String { host.local ? "this Mac" : PlaceNames.host(host.name) }
}

extension HostView {
    /// Whether agents run on it: a phone only follows them.
    public var runsAgents: Bool { platform != .ios && platform != .android }
}

/// The folders of every device as the place picker lists them: the ones
/// agents started in lately wherever they are, one device's own, or what a
/// search finds on all of them.
struct PlaceIndex {
    struct Row: Equatable, Identifiable {
        let host: [UInt8]
        let directory: Directory
        /// A path the person typed that the device does not list.
        var typed = false
        /// Its device can be reached, so an agent can start there.
        let online: Bool
        var id: String { "\(host):\(typed):\(directory.path)" }
    }

    struct Section: Equatable, Identifiable {
        let id: String
        /// Nil where the rows need no heading.
        let title: String?
        let rows: [Row]
    }

    let devices: [DevicePlaces]

    /// Where agents started lately on every device in reach, newest first.
    var recent: [Row] {
        devices.filter(\.online).flatMap { device in
            (device.repositories + device.recent).filter { $0.lastUsedMs != nil }.map { row($0, on: device) }
        }
        .sorted { ($0.directory.lastUsedMs ?? 0) > ($1.directory.lastUsedMs ?? 0) }
    }

    /// One device's folders, as it groups them.
    func sections(of host: [UInt8]) -> [Section] {
        guard let device = devices.first(where: { $0.host.hostId == host }) else { return [] }
        return [
            ("Repositories", device.repositories), ("Recent", device.recent),
            ("From Claude Code and Codex", device.history),
        ]
        .filter { !$0.1.isEmpty }
        .map { title, folders in Section(id: title, title: title, rows: folders.map { row($0, on: device) }) }
    }

    /// What `words` find on each device, the nearest match first, and for a
    /// path no device lists, using it as typed. A device with nothing to
    /// show is left out.
    func found(_ words: String) -> [Section] {
        devices.compactMap { device in
            let rows = matches(words, on: device)
            guard !rows.isEmpty else { return nil }
            return Section(id: "\(device.host.hostId)", title: devices.count > 1 ? device.name : nil, rows: rows)
        }
    }

    func matches(_ words: String, on device: DevicePlaces) -> [Row] {
        let wanted = words.trimmingCharacters(in: .whitespaces)
        guard !wanted.isEmpty else { return [] }
        let listed = device.folders.enumerated()
            .compactMap { at, folder in rank(folder, wanted.lowercased()).map { (rank: $0, at: at, folder: folder) } }
            .sorted { ($0.rank, $0.at) < ($1.rank, $1.at) }
        var rows = listed.map { row($0.folder, on: device) }
        if listed.first?.rank != 0, device.online, Self.isPath(wanted, on: device.host) {
            let path = Directory(path: wanted, name: PlaceNames.leaf(wanted), repository: nil)
            rows.append(Row(host: device.host.hostId, directory: path, typed: true, online: true))
        }
        return rows
    }

    /// How near a folder is to what was typed: its path, its name, the
    /// start of its name, within its name, within its path.
    private func rank(_ folder: Directory, _ wanted: String) -> Int? {
        let name = folder.name.lowercased()
        let paths = [folder.path.lowercased(), PlaceNames.path(folder.path).lowercased()]
        if paths.contains(wanted) { return 0 }
        if name == wanted { return 1 }
        if name.hasPrefix(wanted) { return 2 }
        if name.contains(wanted) { return 3 }
        return paths.contains { $0.contains(wanted) } ? 4 : nil
    }

    /// Whether the words are a path the device could hold: from its root or
    /// the person's home, or on a Windows drive or share.
    static func isPath(_ words: String, on host: HostView) -> Bool {
        if words == "~" || words.hasPrefix("~/") || words.hasPrefix("~\\") { return true }
        if host.platform == .windows {
            return words.hasPrefix("\\\\") || words.prefixMatch(of: /[A-Za-z]:[\\\/]/) != nil
        }
        return words.hasPrefix("/")
    }

    private func row(_ folder: Directory, on device: DevicePlaces) -> Row {
        Row(host: device.host.hostId, directory: folder, online: device.online)
    }
}

extension PlaceNames {
    /// A path's last part, whichever way its device writes one.
    static func leaf(_ path: String) -> String {
        path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? path
    }
}
