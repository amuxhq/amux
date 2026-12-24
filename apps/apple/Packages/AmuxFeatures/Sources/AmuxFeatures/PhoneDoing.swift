import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation

/// Everything the phone's views can tell the core, and the bytes they can ask
/// it for. The app hands in its core's; tests and previews hand in one that
/// keeps nothing or records what was sent.
public struct PhoneDoing {
    public var send: @MainActor (PhoneIntent) -> Void
    public var host: @MainActor (HostNews) -> Void
    /// A picture's or a file's bytes, once they are here.
    public var blob: @MainActor (ByteKey) -> Data?
    /// A file read, as text, code or prose, once it is here.
    public var file: @MainActor (ByteKey) -> FileText?
    /// A picture the platform holds, by the source the core knows it as
    /// (for example a report's frozen screenshot).
    public var picture: @MainActor (UInt64) -> Data?
    /// Where files picked or pasted wait for the core to ask for their bytes.
    public var picked: PickedFiles
    /// Copies text to the system clipboard (when a pure view copies locally).
    public var copy: @MainActor (String) -> Void
    /// Freezes the screen and begins a report, when initiated from Help.
    public var beginReport: @MainActor () -> Void
    /// A page drawn by the core's own toolkit; none where it is this
    /// package's to draw.
    public var drawnPage: @MainActor (PhonePlace, any DrawnPageHost) -> DrawnPage?
    /// What the core's toolkit has to be in a sheet over everything. The outer
    /// is none where the sheets are this package's.
    public var drawnSheet: @MainActor () -> DrawnSheetNow??

    public init(
        send: @escaping @MainActor (PhoneIntent) -> Void = { _ in },
        host: @escaping @MainActor (HostNews) -> Void = { _ in },
        blob: @escaping @MainActor (ByteKey) -> Data? = { _ in nil },
        file: @escaping @MainActor (ByteKey) -> FileText? = { _ in nil },
        picture: @escaping @MainActor (UInt64) -> Data? = { _ in nil },
        picked: PickedFiles = PickedFiles(),
        copy: @escaping @MainActor (String) -> Void = { _ in },
        beginReport: @escaping @MainActor () -> Void = {},
        drawnPage: @escaping @MainActor (PhonePlace, any DrawnPageHost) -> DrawnPage? = { _, _ in nil },
        drawnSheet: @escaping @MainActor () -> DrawnSheetNow?? = { nil }
    ) {
        self.send = send
        self.host = host
        self.blob = blob
        self.file = file
        self.picture = picture
        self.picked = picked
        self.copy = copy
        self.beginReport = beginReport
        self.drawnPage = drawnPage
        self.drawnSheet = drawnSheet
    }

    @MainActor public func act(_ act: Act) { send(.act(act)) }

    /// Does what an offer does, while it can be done.
    @MainActor public func press(_ offer: AmuxAppCore.Offer) { if let act = offer.ready { send(.act(act)) } }
    @MainActor public func press(_ offer: PhoneOfferView) { if let intent = offer.intent { send(intent) } }
}

/// A file's content as the core reads it, worked out only when asked for:
/// code is highlighted and prose parsed on the first look.
public struct FileText {
    public var text: () -> String
    public var bytes: () -> Data
    public var code: () -> HighlightedCode
    public var prose: () -> Markdown
    public var scopes: () -> [CodeScope]
    /// Where its text holds some words. It reads the whole file, so it is
    /// asked off the main thread.
    public var find: @Sendable (String) -> FoundInFile

    public init(
        text: @escaping () -> String,
        bytes: @escaping () -> Data,
        code: @escaping () -> HighlightedCode,
        prose: @escaping () -> Markdown,
        scopes: @escaping () -> [CodeScope],
        find: @escaping @Sendable (String) -> FoundInFile = { _ in FoundInFile(places: [], count: 0) }
    ) {
        self.text = text
        self.bytes = bytes
        self.code = code
        self.prose = prose
        self.scopes = scopes
        self.find = find
    }
}

extension AmuxAppCore.Offer {
    public var shown: Bool { self != .hidden }

    public var why: Why? {
        if case .disabled(let why) = self { why } else { nil }
    }

    public var working: Bool {
        if case .disabled(.working) = self { true } else { false }
    }
}

extension PhoneOfferView {
    public var shown: Bool { self != .hidden }
}
