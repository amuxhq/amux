import Foundation

/// How a machine's name and a directory are written, so an agent is placed
/// the same way wherever it is named.
public enum PlaceNames {
    /// The machine's name without the `.local` a Mac appends to it on its own
    /// network. The suffix is the same on every machine, so it tells machines
    /// apart not at all and costs a quarter of the line.
    public static func host(_ name: String) -> String {
        let suffix = ".local"
        guard name.count > suffix.count, name.lowercased().hasSuffix(suffix) else { return name }
        return String(name.dropLast(suffix.count))
    }

    /// The directory with only its home written as `~` —
    /// `/Users/ada/source/amux` is `~/source/amux` — for where a path is read
    /// whole, as when choosing one.
    public static func path(_ path: String) -> String {
        guard let (root, parts) = homed(path) else { return path }
        return parts.isEmpty ? "~" : root + parts.joined(separator: "/")
    }

    /// The path's components after its root, the root being `~/` when the
    /// path is under a home.
    private static func homed(_ path: String) -> (root: String, parts: [String])? {
        var parts = path.split(separator: "/", omittingEmptySubsequences: true).map(String.init)
        guard !parts.isEmpty else { return nil }
        var root = path.hasPrefix("/") ? "/" : ""
        // A home directory is recognised by where the platforms put them. The
        // phone cannot ask the machine what its home is, and these are the
        // places a home is on every machine amux runs on. A Mac's
        // /Users/Shared sits beside the homes but is nobody's.
        if path.hasPrefix("/"), parts.count >= 2, ["Users", "home"].contains(parts[0]),
           !(parts[0] == "Users" && parts[1] == "Shared") {
            parts.removeFirst(2)
            root = "~/"
        } else if path.hasPrefix("/"), parts.first == "root" {
            parts.removeFirst()
            root = "~/"
        } else if parts.first == "~" {
            parts.removeFirst()
            root = "~/"
        }
        return (root, parts)
    }
}
