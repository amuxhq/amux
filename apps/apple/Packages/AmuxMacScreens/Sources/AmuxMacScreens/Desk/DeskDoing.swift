import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import SwiftUI

/// Everything the window's views can tell the core, and the bytes they can
/// ask it for. The app hands in its core's; the storybook hands in one that
/// keeps nothing.
public struct DeskDoing {
    public var send: @MainActor (DeskIntent) -> Void
    public var host: @MainActor (HostNews) -> Void
    /// A picture's or a file's bytes, once they are here.
    public var blob: @MainActor (ByteKey) -> Data?
    /// A file read, as text, code or prose, once it is here.
    public var file: @MainActor (ByteKey) -> FileText?
    /// Where files picked, pasted or dropped wait for the core to ask for
    /// their bytes.
    public var picked: PickedFiles

    public init(
        send: @escaping @MainActor (DeskIntent) -> Void = { _ in },
        host: @escaping @MainActor (HostNews) -> Void = { _ in },
        blob: @escaping @MainActor (ByteKey) -> Data? = { _ in nil },
        file: @escaping @MainActor (ByteKey) -> FileText? = { _ in nil }, picked: PickedFiles = PickedFiles()
    ) {
        self.send = send
        self.host = host
        self.blob = blob
        self.file = file
        self.picked = picked
    }

    @MainActor public func act(_ act: Act) { send(.act(act)) }

    /// Does what an offer does, while it can be done.
    @MainActor public func press(_ offer: Offer) { if let act = offer.ready { send(.act(act)) } }
    @MainActor public func press(_ offer: DeskOffer) { if let intent = offer.ready { send(intent) } }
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
        text: @escaping () -> String, bytes: @escaping () -> Data, code: @escaping () -> HighlightedCode,
        prose: @escaping () -> Markdown, scopes: @escaping () -> [CodeScope],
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

extension EnvironmentValues {
    @Entry public var desk = DeskDoing()
}

extension DeskOffer {
    /// What doing it does, while it can be done.
    public var ready: DeskIntent? {
        if case .ready(let intent) = self { intent } else { nil }
    }

    public var shown: Bool { self != .hidden }

    /// Why it cannot be done, while it cannot.
    public var why: Why? {
        if case .disabled(let why) = self { why } else { nil }
    }
}

extension Offer {
    public var shown: Bool { self != .hidden }

    public var why: Why? {
        if case .disabled(let why) = self { why } else { nil }
    }
}

extension View {
    /// Says, where the person points, why what is offered cannot be done.
    @ViewBuilder public func whyNot(_ why: Why?) -> some View {
        if let why { help(ChatWords.why(why)) } else { self }
    }
}

/// A button for something the window offers: absent while it is hidden,
/// dimmed while it cannot be done.
public struct DeskButton<Label: View>: View {
    private let offer: DeskOffer
    private let label: Label
    @Environment(\.desk) private var desk

    public init(_ offer: DeskOffer, @ViewBuilder label: () -> Label) {
        self.offer = offer
        self.label = label()
    }

    public var body: some View {
        if offer.shown {
            Button { desk.press(offer) } label: { label }
                .disabled(offer.ready == nil)
                .whyNot(offer.why)
        }
    }
}

/// The same for something a page or a chat offers.
public struct ActButton<Label: View>: View {
    private let offer: Offer
    private let label: Label
    @Environment(\.desk) private var desk

    public init(_ offer: Offer, @ViewBuilder label: () -> Label) {
        self.offer = offer
        self.label = label()
    }

    public var body: some View {
        if offer.shown {
            Button { desk.press(offer) } label: { label }
                .disabled(offer.ready == nil)
                .whyNot(offer.why)
        }
    }
}

extension DeskButton where Label == Text {
    public init(_ title: String, _ offer: DeskOffer) { self.init(offer) { Text(title) } }
}

extension ActButton where Label == Text {
    public init(_ title: String, _ offer: Offer) { self.init(offer) { Text(title) } }
}
