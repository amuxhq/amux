import AmuxValues
import Foundation
import Observation

/// One look through a device's files, read off the device: an agent's
/// folder with its changes marked, or the device's own from its home.
///
/// Nothing here answers with what it found. A folder, a search or a changed
/// file arrives in a `FilesDelta`, which the source's owner hands to
/// ``FilesModel/apply(_:)``; only a file read or saved is answered.
@MainActor
public protocol FilesSource: AnyObject {
    /// Lists the folder the look starts at.
    func begin()
    /// Opens the folder at `path` in the tree, or closes it.
    func toggle(_ path: String)
    /// Shows the folder at `path` in the tree, with those around it open.
    func look(_ path: String)
    /// Shows the folder at `path` on a page of its own; an empty path is
    /// the folder the look starts at.
    func browse(_ path: String)
    /// Reads the folders, the changes and the files' names again.
    func refresh() async
    /// Searches for `words`, from the folder at `path` when a page of one
    /// is searched; nil closes the search.
    func search(_ words: String?, from path: String?)
    /// Shows every line found in the file at `path`.
    func showAllFound(_ path: String)
    /// Reads the file `link` names, from the folder the look starts at; or
    /// `fromTop` of the agent's repository, as a review names its files.
    func read(_ link: FileLink, fromTop: Bool) async -> FileAnswer
    /// Writes the whole file at `path` to `destination` on this device.
    /// Answers why not, or nil once it is there.
    func save(_ path: String, to destination: URL) async -> FilesProblem?
    /// Offers folders for a new agent: what `words` match or lead to, or
    /// with none those in `inside`.
    func choose(_ words: String, inside: String?)
    func stopChoosing()
}

/// What reading a file came to.
public enum FileAnswer: Sendable {
    case page(FilePage)
    case problem(FilesProblem)
}

/// What a screen draws of one look through a device's files, and what the
/// person does in it.
///
/// Every part is drawn as the shared view hands it over: rows, matches and
/// marks are worked out there, so the same folder reads alike on every
/// client.
@MainActor
@Observable
public final class FilesModel {
    /// The tree of folders; nil until the device has answered.
    public private(set) var tree: FileTree?
    /// Folders on pages of their own, by the path each was asked for as.
    public private(set) var folders: [String: FolderPage] = [:]
    public private(set) var found: FilesFound?
    /// Which lines of a file the agent changed, by the file's path.
    public private(set) var marks: [String: FileMarks] = [:]
    public private(set) var choices: FolderChoices?
    /// The folders are being read again because the person asked.
    public private(set) var refreshing = false

    @ObservationIgnored public let source: FilesSource
    @ObservationIgnored private var begun = false

    public init(source: FilesSource) {
        self.source = source
    }

    public func apply(_ delta: FilesDelta) {
        if let tree = delta.tree { self.tree = tree }
        for folder in delta.folders { folders[folder.asked] = folder }
        if let found = delta.found { self.found = found }
        for mark in delta.marks { marks[mark.path] = mark }
        if let choices = delta.choices { self.choices = choices }
    }

    /// Lists the folder the look starts at, the first time it is shown.
    public func begin() {
        guard !begun else { return }
        begun = true
        source.begin()
    }

    public func toggle(_ path: String) { source.toggle(path) }

    public func look(_ path: String) {
        begun = true
        source.look(path)
    }

    public func browse(_ path: String) { source.browse(path) }

    /// Whether the folder at `path`, which the tree or a page lists, is in
    /// a repository: nil where neither does.
    public func isInRepository(_ path: String) -> Bool? {
        if let page = folders.values.first(where: { $0.path == path }) { return page.repository }
        let lists = [(tree?.repository == true, tree?.rows ?? [])] + folders.values.map { ($0.repository, $0.rows) }
        guard let (inside, rows) = lists.first(where: { $0.1.contains { $0.path == path } }) else { return nil }
        return inside || rows.contains { row in
            row.repository && (path == row.path || path.hasPrefix(row.path + "/") || path.hasPrefix(row.path + "\\"))
        }
    }

    public func refresh() async {
        guard !refreshing else { return }
        refreshing = true
        await source.refresh()
        refreshing = false
    }

    /// Searches for `words`, or closes the search, whose results go with it:
    /// the next search starts with nothing of this one's on screen.
    public func search(_ words: String?, from path: String? = nil) {
        if words == nil { found = nil }
        source.search(words, from: path)
    }

    public func showAllFound(_ path: String) { source.showAllFound(path) }

    /// A file on this device, for a page to read and show; `fromTop` of the
    /// agent's repository when a review names it.
    public func open(_ link: FileLink, fromTop: Bool = false, top: Int? = nil) -> OpenFile {
        OpenFile(link, top: top) { [source] in await source.read($0, fromTop: fromTop) }
    }

    public func save(_ path: String, to destination: URL) async -> FilesProblem? {
        await source.save(path, to: destination)
    }

    public func choose(_ words: String, inside: String? = nil) { source.choose(words, inside: inside) }

    public func stopChoosing() {
        choices = nil
        source.stopChoosing()
    }
}

extension FileMarks {
    /// How line `number` differs from what the agent started on.
    public func mark(line number: Int) -> LineMark? {
        for lines in lines {
            let start = Int(lines.start)
            if lines.count == 0 {
                if start == number { return .removedBefore }
            } else if (start..<start + Int(lines.count)).contains(number) {
                return .changed
            }
            if start > number { return nil }
        }
        return nil
    }
}

public enum LineMark: Sendable, Equatable {
    case changed
    /// The line itself is as it was; lines before it are gone.
    case removedBefore
}

extension [CodeScope] {
    /// What line `number` is in, outermost first: none between definitions.
    public func labels(at number: Int) -> [String] {
        var low = 0
        var high = count
        while low < high {
            let middle = (low + high) / 2
            if Int(self[middle].line) <= number { low = middle + 1 } else { high = middle }
        }
        return low == 0 ? [] : self[low - 1].labels
    }
}
