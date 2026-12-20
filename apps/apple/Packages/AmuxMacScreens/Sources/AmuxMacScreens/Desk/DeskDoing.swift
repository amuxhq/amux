import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import Foundation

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
        file: @escaping @MainActor (ByteKey) -> FileText? = { _ in nil },
        picked: PickedFiles = PickedFiles()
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

    /// Builds an `NSMenuItem` for an `Offer`, returning `nil` when hidden.
    @MainActor
    public func menuItem(
        _ title: String,
        offer: Offer,
        keyEquivalent: String = "",
        modifiers: NSEvent.ModifierFlags = [],
        state: NSControl.StateValue = .off
    ) -> NSMenuItem? {
        guard offer.shown else { return nil }
        return NSMenuItem(
            title: title,
            keyEquivalent: keyEquivalent,
            modifiers: modifiers,
            enabled: offer.ready != nil,
            state: state,
            toolTip: offer.why.map(ChatWords.why)
        ) { [self] in
            self.press(offer)
        }
    }

    /// Builds an `NSMenuItem` for a `DeskOffer`, returning `nil` when hidden.
    @MainActor
    public func menuItem(
        _ title: String,
        offer: DeskOffer,
        keyEquivalent: String = "",
        modifiers: NSEvent.ModifierFlags = [],
        state: NSControl.StateValue = .off
    ) -> NSMenuItem? {
        guard offer.shown else { return nil }
        return NSMenuItem(
            title: title,
            keyEquivalent: keyEquivalent,
            modifiers: modifiers,
            enabled: offer.ready != nil,
            state: state,
            toolTip: offer.why.map(ChatWords.why)
        ) { [self] in
            self.press(offer)
        }
    }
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

    /// What was asked for before is still on its way.
    public var working: Bool {
        if case .disabled(.working) = self { true } else { false }
    }
}

extension MacButton {
    /// Applies an `Offer` to this button (visibility, enabled state, tooltip, click).
    func apply(_ offer: Offer, desk: DeskDoing, defaultHelp: String? = nil) {
        isHidden = !offer.shown
        isEnabled = offer.ready != nil
        toolTip = offer.why.map(ChatWords.why) ?? defaultHelp
        onClick = { desk.press(offer) }
    }

    /// Applies a `DeskOffer` to this button (visibility, enabled state, tooltip, click).
    func apply(_ offer: DeskOffer, desk: DeskDoing, defaultHelp: String? = nil) {
        isHidden = !offer.shown
        isEnabled = offer.ready != nil
        toolTip = offer.why.map(ChatWords.why) ?? defaultHelp
        onClick = { desk.press(offer) }
    }
}
