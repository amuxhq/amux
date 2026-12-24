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
    /// A picture the platform holds, by the source the core knows it as
    /// (for example a report's frozen screenshot).
    public var picture: @MainActor (UInt64) -> Data?
    /// Where files picked or pasted wait for the core to ask for their bytes.
    public var picked: PickedFiles
    /// Copies text to the system clipboard (when a pure view copies locally).
    public var copy: @MainActor (String) -> Void
    /// Freezes the screen and begins a report, when initiated from Help.
    public var beginReport: @MainActor () -> Void
    /// A page drawn by the core's own toolkit; none while there is no core.
    public var drawnPage: @MainActor (PhonePlace, any DrawnPageHost) -> DrawnPage?
    /// What there is to be in a sheet over everything.
    public var drawnSheet: @MainActor () -> DrawnSheetNow?

    public init(
        send: @escaping @MainActor (PhoneIntent) -> Void = { _ in },
        host: @escaping @MainActor (HostNews) -> Void = { _ in },
        blob: @escaping @MainActor (ByteKey) -> Data? = { _ in nil },
        picture: @escaping @MainActor (UInt64) -> Data? = { _ in nil },
        picked: PickedFiles = PickedFiles(),
        copy: @escaping @MainActor (String) -> Void = { _ in },
        beginReport: @escaping @MainActor () -> Void = {},
        drawnPage: @escaping @MainActor (PhonePlace, any DrawnPageHost) -> DrawnPage? = { _, _ in nil },
        drawnSheet: @escaping @MainActor () -> DrawnSheetNow? = { nil }
    ) {
        self.send = send
        self.host = host
        self.blob = blob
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

extension AmuxAppCore.Offer {
    public var shown: Bool { self != .hidden }
}

extension PhoneOfferView {
    public var shown: Bool { self != .hidden }
}
