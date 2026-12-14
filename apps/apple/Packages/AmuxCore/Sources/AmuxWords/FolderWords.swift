import Foundation

/// What both Apple apps say while a new agent's folder is chosen.
public enum FolderWords {
    public static let repositories = String(localized: "Repositories")
    public static let recent = String(localized: "Recent")
    public static let home = String(localized: "Home")
    public static let noFolders = String(localized: "No folders here.")
    public static let unmatched = String(localized: "No folder you’ve used matches. Type its path, or browse.")

    /// "Folders in ~/src", over what completes a path.
    public static func inside(_ folder: String) -> String { String(localized: "Folders in \(folder)") }

    /// "Used on build-box", over what words found.
    public static func used(on device: String) -> String { String(localized: "Used on \(device)") }

    public static func missing(_ path: String, on device: String) -> String {
        String(localized: "\(device) has no folder called \(path).")
    }

    /// Whether what is typed is the start of a path rather than words to
    /// search by.
    public static func isPath(_ words: String) -> Bool {
        words.hasPrefix("/") || words.hasPrefix("~") || words.hasPrefix("\\")
            || words.prefixMatch(of: /[A-Za-z]:/) != nil
    }
}
