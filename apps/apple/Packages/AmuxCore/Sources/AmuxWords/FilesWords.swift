import AmuxValues
import Foundation

/// What both Apple apps say around a device's files.
public enum FilesWords {
    public static let files = String(localized: "Files")
    public static let search = String(localized: "Search files and text")
    public static let filter = String(localized: "Filter these folders")
    public static let changed = String(localized: "Changed by this agent")
    public static let lately = String(localized: "Opened lately")
    public static let inFiles = String(localized: "In files")
    public static let nothing = String(localized: "Nothing matches.")
    public static let addToMessage = String(localized: "Add to Message")
    public static let loading = String(localized: "Loading…")
    public static let refresh = String(localized: "Refresh")
    public static let browse = String(localized: "Browse Files")
    public static let newAgentHere = String(localized: "New Agent Here")
    public static let copy = String(localized: "Copy")
    public static let showInReview = String(localized: "Show in Review")
    public static let showSource = String(localized: "Show source")
    public static let showReading = String(localized: "Show formatted")

    /// What a search field over a look says: names and text are found in a
    /// repository, and elsewhere the rows listed are narrowed.
    public static func search(repository: Bool) -> String { repository ? search : filter }

    /// "Search files and text in amux".
    public static func search(in name: String) -> String {
        String(localized: "Search files and text in \(name)")
    }

    /// "Use “scratch”": takes the folder looked in for a new agent.
    public static func use(_ folder: String) -> String {
        String(localized: "Use “\(folder)”")
    }

    /// "Browse build-box…": into a device's folders from its home.
    public static func browse(_ device: String) -> String {
        String(localized: "Browse \(device)…")
    }

    /// "Line 48", "Lines 48–52".
    public static func lines(_ picked: ClosedRange<Int>) -> String {
        ChatWords.reviewLines(start: UInt32(picked.lowerBound), end: UInt32(picked.upperBound))
    }

    /// "62", or "60+" where only so many are counted.
    public static func count(_ total: UInt32, more: Bool) -> String {
        more ? String(localized: "\(total)+") : total.formatted()
    }

    /// "5 more in this file".
    public static func moreFound(_ count: UInt32) -> String {
        count == 1 ? String(localized: "1 more line") : String(localized: "\(count) more lines")
    }

    /// Why what was asked for can't be shown, said where it would have been.
    /// `device` is the machine it is on.
    public static func problem(_ problem: FilesProblem, on device: String, folder: Bool) -> String {
        switch problem {
        case .offline: String(localized: "\(device) is offline.")
        case .gone: folder ? String(localized: "This folder is gone.") : String(localized: "This file is gone.")
        case .notAllowed:
            folder
                ? String(localized: "amux can’t read this folder on \(device).")
                : String(localized: "amux can’t read this file on \(device).")
        case .ask: String(localized: "Allow amux on \(device)")
        case .notAFile: String(localized: "This is not a file.")
        case .notAFolder: String(localized: "This is not a folder.")
        case .failed(let reason): reason
        }
    }

    /// Over the file as it was last read, when reading it again failed.
    public static func notReadAgain(_ why: FilesProblem, on device: String) -> String {
        String(localized: "Couldn’t read it again. \(problem(why, on: device, folder: false))")
    }

    /// More about a problem, when there is something to do about it.
    public static func detail(_ problem: FilesProblem) -> String? {
        switch problem {
        case .ask: String(localized: "macOS is asking on that Mac’s own screen.")
        default: nil
        }
    }

    /// A line of a list that says something of the folder above it: nil for
    /// one that names something.
    public static func about(_ row: FolderRowOf, on device: String) -> String? {
        switch row {
        case .empty: String(localized: "Empty")
        case .cut: String(localized: "There is more here than is listed.")
        case .problem(let problem): Self.problem(problem, on: device, folder: true)
        case .file, .folder, .other, .loading: nil
        }
    }

    /// Said over a file too long to read whole.
    public static func cut(_ page: FilePage) -> String {
        String(localized: "Only the start of this \(size(page.size)) file is shown.")
    }

    /// Said in place of a file there is no drawing of.
    public static func notShown(_ page: FilePage) -> String {
        String(localized: "There is no preview of this file (\(size(page.size))).")
    }

    private static func size(_ bytes: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
    }
}

extension LinesChanged {
    /// Both are zero for a binary file, which has no lines to count.
    public var isCounted: Bool { added > 0 || removed > 0 }
}
