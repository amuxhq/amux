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
}
