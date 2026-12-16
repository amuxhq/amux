import AmuxAppCore
import AmuxMirror
import AppKit
import XCTest

/// A terminal in the Mac app, on a daemon of the test's own: opened from an
/// agent's chat into the tool window with the keyboard, typed in key by
/// key, what its shell printed and how its commands ended shown, and a
/// command running stopped with Control-C.
///
/// The app's window is drawn past the edge of every display; the keys are
/// handed to the terminal's grid as the window hands them on.
@MainActor
final class TerminalWalk: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testATerminalIsOpenedTypedInAndStoppedFromTheKeyboard() async throws {
        let desk = try await LiveDesk(
            steps: #"{"text": {"chunks": ["The folder is ready."]}}, "turn_end""#, experiments: ["terminals"])
        self.desk = desk
        try #"printf 'case one \033[32mok\033[0m\ncase two \033[31mFAILED\033[0m\n'; exit 3"#
            .write(to: desk.folder.appending(path: "check.sh"), atomically: true, encoding: .utf8)
        let chat = try await desk.startAgent(saying: "Get the folder ready")
        let window = try await desk.window(size: CGSize(width: 1280, height: 760))
        try await desk.idle(chat)

        // Opened, it is a shell in the agent's folder, with the keyboard.
        let terminal = try await desk.value("the device offers terminals") { desk.mirror.frame.menu.terminal.ready }
        desk.send(terminal)
        try await until("a prompt in the agent's folder") { self.text(chat).contains("work %") }
        try await until("the terminal has the keyboard") { self.grid(in: window) != nil }

        try press("sh ./check.sh\r", in: window)
        try await until("the failed check") { self.mark("sh ./check.sh", in: chat)?.exitCode == 3 }
        XCTAssertTrue(text(chat).contains("case two FAILED"), text(chat))

        try press("sleep 600\r", in: window)
        try await until("the command running") { self.mark("sleep 600", in: chat) != nil }
        XCTAssertNil(mark("sleep 600", in: chat)?.exitCode)
        let grid = try XCTUnwrap(self.grid(in: window))
        grid.keyDown(
            with: try XCTUnwrap(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: [.control],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                    characters: "\u{3}", charactersIgnoringModifiers: "c", isARepeat: false, keyCode: 8)))
        try await until("Control-C stops it") { self.mark("sleep 600", in: chat)?.exitCode != nil }
    }

    /// What the terminal on screen shows, a line a row.
    private func text(_ chat: ChatMirror) -> String {
        chat.terminal.map { $0.spans.map(\.text).joined() }.joined(separator: "\n")
    }

    private func mark(_ command: String, in chat: ChatMirror) -> TerminalMarkView? {
        chat.terminal.lazy.compactMap(\.mark).first { $0.command == command }
    }

    /// The pane's grid, once it has the window's keyboard.
    private func grid(in window: NSWindow) -> NSView? {
        guard let first = window.firstResponder as? NSView else { return nil }
        return "\(type(of: first))" == "TerminalGridView" ? first : nil
    }

    private func press(_ text: String, in window: NSWindow) throws {
        let grid = try XCTUnwrap(self.grid(in: window))
        for character in text {
            let typed = String(character)
            let event = try XCTUnwrap(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                    context: nil, characters: typed, charactersIgnoringModifiers: typed, isARepeat: false,
                    keyCode: character == "\r" ? 36 : 0))
            grid.keyDown(with: event)
        }
    }
}
