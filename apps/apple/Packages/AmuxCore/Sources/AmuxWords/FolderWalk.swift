import AmuxValues
import Foundation
import Observation

/// Choosing a folder on one device for a new agent: by words that find the
/// ones used there, by a path completed as it is typed, or by walking from
/// home. The shared look answers each with the folders to offer.
@MainActor
@Observable
public final class FolderWalk {
    @ObservationIgnored private let files: FilesModel
    /// What is typed: words to find a folder by, or the start of a path.
    public var words = "" {
        didSet { if words != oldValue { ask() } }
    }
    /// The folder walked to; nil before walking.
    public private(set) var inside: String?

    public init(_ files: FilesModel) {
        self.files = files
    }

    /// What to offer now; nil until the device's folders are known.
    public var choices: FolderChoices? { files.choices }

    public func begin() { ask() }

    /// Ends it: the next time, folders are listed as they are then.
    public func end() { files.stopChoosing() }

    /// Looks in a folder. With a path or words typed the field goes there,
    /// so it still says where the folders listed are.
    public func open(_ folder: FolderChoice) {
        if words.trimmingCharacters(in: .whitespaces).isEmpty {
            inside = folder.path
            ask()
        } else {
            words = folder.shown + (folder.shown.contains("\\") ? "\\" : "/")
        }
    }

    /// Starts walking, from the device's home.
    public func browse() {
        inside = "~"
        words = ""
        ask()
    }

    /// Back to the folder above, and from home to the folders used.
    public func up() {
        inside = choices?.above
        ask()
    }

    /// Straight to a folder above, by its path.
    public func walk(to path: String) {
        inside = path
        ask()
    }

    private func ask() { files.choose(words, inside: inside) }
}

extension FolderChoices {
    /// The folders offered, in the order they are listed.
    public var all: [FolderChoice] { folders + recent }
}

extension FolderChoice {
    /// A folder agents were started in, as its device lists it.
    public init(_ directory: Directory, shown: String) {
        self.init(
            path: directory.path, shown: shown, name: [FoundRun(text: directory.name, lit: false)], takes: true,
            inRepository: directory.repository != nil, mark: directory.repository)
    }

    public var plainName: String { name.map(\.text).joined() }
}
