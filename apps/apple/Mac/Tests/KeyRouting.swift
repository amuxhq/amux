import AmuxAppCore
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// Where the keyboard's keys go in the window: down from the sidebar's
/// search into the agents and on down the list, a line break in a message,
/// and what a paste takes. Keys are handed to the app's window, which is
/// never put on a display, as AppKit would hand them on.
@MainActor
final class KeyRouting: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    // MARK: - The agents list

    /// Down from the search goes into what it found and leaves the keys
    /// with the list: the chat it opens leaves its message alone, so the
    /// next arrow goes on down the list. The search holds the folder the
    /// three agents share, so it finds them all.
    func testTheArrowsGoOnDownTheListThroughTheChatsTheyOpen() async throws {
        let desk = try await LiveDesk(steps: #"{"text": {"chunks": ["Ready."]}}, "turn_end""#)
        self.desk = desk
        for _ in 1...3 { try await desk.idle(try await desk.startAgent()) }
        desk.send(.openPage(.newAgent))
        let window = try await desk.window(size: CGSize(width: 1100, height: 700))
        let list = try XCTUnwrap(desk.mirror.shared.pages.fleet)
        desk.type("work", into: .agentSearch(list.profile), given: list.search)
        try await until("the search shows its words") {
            views(under: window.contentView).contains { ($0 as? NSTextField)?.stringValue == "work" }
        }
        desk.doing.press(desk.mirror.frame.menu.find)
        try await until("the sidebar's search has the keys") { self.searching(window) }

        send(window, Self.down)
        let first = try await desk.value("down from the search opens an agent") { desk.mirror.frame.chat }
        try await settle()
        XCTAssertFalse(typing(window), "the message it opened left the keys alone")
        send(window, Self.down)
        let second = try await desk.value("the next arrow moves on down the list") {
            desk.mirror.frame.chat.flatMap { $0 == first ? nil : $0 }
        }
        try await settle()
        XCTAssertFalse(typing(window), "and this one's message left them too")
        send(window, Self.down)
        try await until("and on") { desk.mirror.frame.chat.map { $0 != first && $0 != second } ?? false }
    }

    // MARK: - The message

    /// Shift-Return and Option-Return break the line at the caret, Return
    /// alone sends; a line break under the last line shown takes the field
    /// with it, and the message sent leaves the field.
    func testALineBreakStaysInTheMessageAndReturnSendsIt() async throws {
        let answer = #"{"text": {"chunks": ["Ready."]}}, "turn_end""#
        let desk = try await LiveDesk(steps: [answer, answer, answer].joined(separator: ", "))
        self.desk = desk
        let chat = try await desk.startAgent()
        let window = try await desk.window(size: CGSize(width: 1100, height: 700))
        try await desk.idle(chat)
        // The person clicks into the message.
        let field = try await desk.value("the message field") {
            views(under: window.contentView).lazy.compactMap { $0 as? NSTextView }.first { $0.isEditable }
        }
        XCTAssertTrue(window.makeFirstResponder(field))
        func words() -> String? { chat.parts.composer.field?.words.text }

        for character in ["a", "b"] { send(window, Self.typed(character)) }
        send(window, Self.left)
        send(window, Self.return.with(.shift))
        try await until("a line broken at the caret") { words() == "a\nb" }
        send(window, Self.return.with(.option))
        try await until("and another") { words() == "a\n\nb" }
        send(window, Self.return)
        try await until("Return alone sends") { words() == "" }
        XCTAssertEqual(field.string, "", "a message sent leaves the field")
        try await desk.idle(chat)

        for _ in 0..<30 {
            send(window, Self.return.with(.shift))
            try await Task.sleep(for: .milliseconds(20))
        }
        try await until("thirty lines") { words()?.count == 30 }
        try await settle()
        let scroll = try XCTUnwrap(field.enclosingScrollView)
        XCTAssertGreaterThan(field.frame.height, scroll.contentSize.height, "more lines than the field shows")
        let caret = field.firstRect(forCharacterRange: field.selectedRange(), actualRange: nil)
        let shown = window.convertToScreen(scroll.convert(scroll.bounds, to: nil))
        XCTAssertGreaterThanOrEqual(caret.minY, shown.minY - 1)
        XCTAssertLessThanOrEqual(caret.maxY, shown.maxY + 1)
        XCTAssertEqual(field.visibleRect.maxY, field.frame.height, accuracy: 1, "scrolled to its end")
        for character in ["a", "b"] { send(window, Self.typed(character)) }
        send(window, Self.return)
        try await until("sent") { words() == "" }
        try await settle()
        XCTAssertEqual(field.string, "", "a message sent leaves the field")
        XCTAssertEqual(scroll.contentView.bounds.origin.y, 0)
    }

    // MARK: - A paste

    func testWhatPasteTakes() throws {
        let board = NSPasteboard(name: NSPasteboard.Name("amux-test-\(UUID().uuidString)"))
        board.clearContents()
        defer { board.releaseGlobally() }
        let png = try XCTUnwrap(
            NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: 2, pixelsHigh: 2, bitsPerSample: 8, samplesPerPixel: 4,
                hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
            )?.representation(using: .png, properties: [:]))
        board.setData(png, forType: .png)
        XCTAssertEqual(Pasted.on(board), .image(png), "a screenshot")
        board.clearContents()
        let file = URL(filePath: "/tmp/notes.txt")
        board.writeObjects([file as NSURL])
        XCTAssertEqual(Pasted.on(board), .files([file]), "a file copied in the Finder")
        board.clearContents()
        board.setString("caption", forType: .string)
        board.setData(png, forType: .png)
        XCTAssertEqual(Pasted.on(board), .words("caption"), "words copied with an image are words")
        board.clearContents()
        XCTAssertNil(Pasted.on(board))
    }

    // MARK: - Keys

    /// Whether a field takes what is typed.
    private func typing(_ window: NSWindow) -> Bool {
        (window.firstResponder as? NSTextView)?.isEditable == true
    }

    /// Whether the sidebar's search has the keys: its field editor, at work
    /// on its words.
    private func searching(_ window: NSWindow) -> Bool {
        guard let editor = window.firstResponder as? NSTextView, editor.isFieldEditor else { return false }
        return (editor.delegate as? NSTextField)?.stringValue == "work"
    }

    private struct Key {
        let characters: String
        let code: UInt16
        var modifiers: NSEvent.ModifierFlags = []

        func with(_ more: NSEvent.ModifierFlags) -> Key {
            Key(characters: characters, code: code, modifiers: modifiers.union(more))
        }

        func event(_ window: NSWindow) -> NSEvent {
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: modifiers,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)!
        }
    }

    private static let `return` = Key(characters: "\r", code: 36)
    private static let down = Key(characters: "\u{F701}", code: 125, modifiers: [.function, .numericPad])
    private static let left = Key(characters: "\u{F702}", code: 123, modifiers: [.function, .numericPad])

    private static func typed(_ character: String) -> Key {
        Key(characters: character, code: ["a": 0, "b": 11][character] ?? 0)
    }

    private func send(_ window: NSWindow, _ key: Key) {
        window.sendEvent(key.event(window))
    }

    /// Lets focus moving reach a view's shortcuts, which takes several
    /// passes of the main loop.
    private func settle() async throws {
        try await Task.sleep(for: .milliseconds(300))
    }
}
