import AmuxAppCore
import AmuxMirror
import Foundation

/// Screens the desktop app's core made as this was built, each standing in a
/// state worth drawing or testing.
@MainActor
public enum DeskScreens {
    /// A window that has just been handed the whole of this screen.
    public static func window(_ name: String) -> DeskMirror {
        var bytes = reader(of: name)
        return DeskMirror(hand(&bytes))
    }

    /// Everything one long visit handed over, in order, and the whole screen
    /// it ended at.
    public static func visit() -> (changes: [DeskChanges], end: DeskChanges) {
        var bytes = reader(of: "steps")
        let count = bytes.data.prefix(4).reduce(0) { $0 << 8 | Int($1) }
        bytes.offset += 4
        return ((0..<count).map { _ in hand(&bytes) }, hand(&bytes))
    }

    private typealias Reader = (data: Data, offset: Data.Index)

    private static func reader(of name: String) -> Reader {
        let folder = Bundle.module.resourceURL!.appending(path: "desk-screens")
        return (try! Data(contentsOf: folder.appending(path: name)), 0)
    }

    private static func hand(_ bytes: inout Reader) -> DeskChanges {
        try! FfiConverterTypeDeskChanges.read(from: &bytes)
    }
}
