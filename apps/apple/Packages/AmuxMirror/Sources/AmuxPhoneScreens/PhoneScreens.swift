import AmuxAppCore
import AmuxMirror
import AmuxValues
import Foundation

/// Screens the phone app's core made as this was built, each standing in a
/// state worth drawing or testing.
@MainActor
public enum PhoneScreens {
    /// A phone that has just been handed the whole of this screen.
    public static func phone(_ name: String) -> PhoneMirror {
        var bytes = reader(of: name)
        return PhoneMirror(hand(&bytes))
    }

    /// What the screen names but does not carry, as the core held it: the
    /// files it shows and its pictures' bytes.
    public static func held(_ name: String) -> Held {
        var bytes = reader(of: name + ".held")
        var held = Held()
        for _ in 0..<count(&bytes) {
            let key = ByteKey(counted(&bytes))
            held.files[key] = HeldFile(
                text: String(decoding: counted(&bytes), as: UTF8.self),
                bytes: counted(&bytes),
                code: try! FfiConverterTypeHighlightedCode.read(from: &bytes),
                prose: try! FfiConverterTypeMarkdown.read(from: &bytes),
                scopes: (0..<count(&bytes)).map { _ in try! FfiConverterTypeCodeScope.read(from: &bytes) })
        }
        for _ in 0..<count(&bytes) {
            let key = ByteKey(counted(&bytes))
            held.pictures[key] = counted(&bytes)
        }
        return held
    }

    /// Everything one long visit handed over, in order, and the whole screen
    /// it ended at (`"iphone"` or `"android"`).
    public static func visit(_ phone: String = "iphone") -> (changes: [PhoneChanges], end: PhoneChanges) {
        var bytes = reader(of: "steps-" + phone)
        return ((0..<count(&bytes)).map { _ in hand(&bytes) }, hand(&bytes))
    }

    private typealias Reader = (data: Data, offset: Data.Index)

    private static func reader(of name: String) -> Reader {
        let folder = Bundle.module.resourceURL!.appending(path: "phone-screens")
        let data = try! Data(contentsOf: folder.appending(path: name))
        return (data, data.startIndex)
    }

    private static func hand(_ bytes: inout Reader) -> PhoneChanges {
        try! FfiConverterTypePhoneChanges.read(from: &bytes)
    }

    /// Four bytes, big-endian.
    private static func count(_ bytes: inout Reader) -> Int {
        let count = bytes.data[bytes.offset..<bytes.offset + 4].reduce(0) { $0 << 8 | Int($1) }
        bytes.offset += 4
        return count
    }

    /// As many bytes as the count before them says.
    private static func counted(_ bytes: inout Reader) -> Data {
        let length = count(&bytes)
        defer { bytes.offset += length }
        return bytes.data[bytes.offset..<bytes.offset + length]
    }
}

/// What a screen names but does not carry, by the keys it names them with.
public struct Held {
    public var files: [ByteKey: HeldFile] = [:]
    public var pictures: [ByteKey: Data] = [:]
}

/// A file as the core read it.
public struct HeldFile {
    public let text: String
    public let bytes: Data
    public let code: HighlightedCode
    public let prose: Markdown
    public let scopes: [CodeScope]
}
