import AmuxCore
import AmuxTerminal
import AmuxValues
import AppKit
import XCTest

/// A terminal in the Mac app, on a daemon of the test's own: opened from an
/// agent's chat into the tool window, typed in with the keyboard, its failed
/// command sent to the chat and read by the agent, the same shell still
/// there after the daemon restarts under a running command, a server's
/// address opened from it as a page, and ended by closing its tab at the
/// prompt.
///
/// The app's window is drawn but never put on screen. With
/// `AMUX_MAC_CAPTURES` naming a folder, what it drew is kept there as PNG
/// files for a person to look at.
@MainActor
final class TerminalWalk: XCTestCase {
    private var daemon: ScratchDaemon?
    private var model: AppModel?

    override func setUp() async throws {
        let capturing = ProcessInfo.processInfo.environment["AMUX_MAC_CAPTURES"] != nil
        NSApplication.shared.setActivationPolicy(capturing ? .accessory : .prohibited)
    }

    override func tearDown() async throws {
        model = nil
        guard let daemon else { return }
        daemon.stop()
        // A terminal outlives its daemon on purpose, so a walk that failed
        // would leave its shell running.
        ScratchDaemon.run(URL(filePath: "/usr/bin/pkill"), ["-f", daemon.dir.path], environment: [:])
        self.daemon = nil
    }

    func testATerminalIsOpenedTypedInSentToTheChatAndOutlivesTheDaemon() async throws {
        let script = try ScratchDaemon.directory().appending(path: "helper.json")
        try #"""
        {"steps": [
            {"text": {"chunks": ["The folder is ready."]}}, "turn_end",
            {"text": {"chunks": ["The second case fails: it exits with 3."]}}, "turn_end"
        ]}
        """#.write(to: script, atomically: true, encoding: .utf8)
        let daemon = try ScratchDaemon(
            extra: """
                [experiments]
                enabled = ["terminals", "workspaces", "tunnels"]

                [agents.helper]
                name = "Helper"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(script.path)" }

                """)
        self.daemon = daemon
        let folder = daemon.home.appending(path: "src/amux")
        try #"printf 'case one \033[32mok\033[0m\ncase two \033[31mFAILED\033[0m\n'; exit 3"#
            .write(to: folder.appending(path: "check.sh"), atomically: true, encoding: .utf8)
        // Its own prompt, not the person's, and no first-run question.
        try "PS1='%1~ %# '\n".write(to: daemon.home.appending(path: ".zshrc"), atomically: true, encoding: .utf8)
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        defer { unsetenv("AMUX_CONFIG") }

        let model = AppModel()
        self.model = model
        await model.start()
        XCTAssertEqual(model.phase, .attached)
        try await until("setting up") { model.setup?.step != nil }
        while model.setup?.step != nil { model.setup?.later() }
        model.setup?.close()
        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1280, height: 760))
        defer { stage.close() }
        try await start("helper", in: folder, model)

        // Opened, it is a shell in the agent's folder, with the keyboard.
        let chat = try XCTUnwrap(model.chat).model
        try await until("the device offers terminals") { chat.terminals?.offered == true }
        model.place.show(.terminal)
        try await until("a prompt in the agent's folder") {
            chat.terminal?.header?.item.state == .prompt && chat.terminal?.text.contains("amux %") == true
        }
        try await until("the terminal has the keyboard") { self.grid(in: stage) != nil }

        try press("sh ./check.sh\r", in: stage)
        try await until("the failed check") { self.mark("sh ./check.sh", in: chat)?.exitCode == 3 }
        try await stage.keep("mac-terminal-failed")

        // Sent to the chat, it waits in the composer; sent on, the agent
        // answers it.
        let mark = try XCTUnwrap(self.mark("sh ./check.sh", in: chat))
        chat.sendToChat(.command(row: mark.row))
        try await until("the command in the composer") {
            chat.composed.parts.contains { if case .attachment(.terminal) = $0 { true } else { false } }
        }
        try await stage.keep("mac-terminal-in-composer")
        _ = chat.send()
        try await until("the agent's answer") {
            chat.ids.contains { id in
                if case .prose(let text, _, _)? = chat.cell(for: id).row?.kind {
                    return "\(text)".contains("The second case fails")
                }
                return false
            }
        }
        try await stage.keep("mac-terminal-sent")

        // The daemon restarts under a running command: the shell, its screen
        // and the command are still there.
        let id = chat.terminal?.header?.id
        try press("sleep 6; echo still $((40+2))\r", in: stage)
        try await until("the command running") { chat.terminal?.header?.item.state == .running }
        daemon.restart()
        try await until("the command's end, after the restart") {
            chat.terminal?.header?.connected == true && chat.terminal?.text.contains("still 42") == true
        }
        XCTAssertEqual(chat.terminal?.header?.id, id)
        XCTAssertTrue(chat.terminal?.text.contains("case two FAILED") == true, chat.terminal?.text ?? "")
        try await stage.keep("mac-terminal-after-restart")

        // A server's address opens its page in a browser tab beside the
        // terminal's.
        try await until("the prompt") { chat.terminal?.header?.item.state == .prompt }
        try "<!doctype html><title>Served from the terminal</title><h1>Hello</h1>\n"
            .write(to: folder.appending(path: "index.html"), atomically: true, encoding: .utf8)
        // Not `python3 -m http.server`: that asks DNS for its address's name
        // before it says it, which can take longer than the wait below.
        try #"""
        import http.server, socketserver
        server = socketserver.TCPServer(("127.0.0.1", 41877), http.server.SimpleHTTPRequestHandler)
        print("Serving on http://127.0.0.1:41877/", flush=True)
        server.serve_forever()
        """#
        .write(to: folder.appending(path: "serve.py"), atomically: true, encoding: .utf8)
        try press("python3 serve.py\r", in: stage)
        try await until("the server's address") {
            chat.terminal?.links.contains { $0.target == "http://127.0.0.1:41877/" } == true
        }
        let open = try XCTUnwrap(
            grid(in: stage)?.accessibilityCustomActions()?.first { $0.name == "Open “http://127.0.0.1:41877/”" })
        XCTAssertEqual(open.handler?(), true)
        try await until("the served page") { model.browserTitles.values.contains("Served from the terminal") }
        XCTAssertEqual(model.place.tabs.count, 2)
        try await stage.keep("mac-terminal-preview")
        model.place.select(.terminal)
        try await until("the terminal with the page's request") {
            self.grid(in: stage) != nil && chat.terminal?.text.contains("\"GET / HTTP/1.1\" 200") == true
        }
        chat.pressTerminal(.chord(character: "c", shift: false, control: true, alt: false, command: false))

        // Closed at its prompt, it ends, from behind another tab as well.
        try await until("the prompt") { chat.terminal?.header?.item.state == .prompt }
        model.place.show(.review)
        try await until("the review over the terminal") { chat.terminal == nil }
        chat.closeTerminal()
        model.place.close(.terminal)
        try await until("no terminals left") { chat.terminals?.terminals.isEmpty == true }
    }

    private func mark(_ command: String, in chat: ChatModel) -> TerminalMarkView? {
        chat.terminal?.lines.lazy.compactMap(\.mark).first { $0.command == command }
    }

    /// The pane's grid, once it has the window's keyboard.
    private func grid(in stage: Stage) -> NSView? {
        guard let first = stage.window.firstResponder as? NSView else { return nil }
        return "\(type(of: first))" == "TerminalGridView" ? first : nil
    }

    private func press(_ text: String, in stage: Stage) throws {
        let grid = try XCTUnwrap(self.grid(in: stage))
        for character in text {
            let typed = String(character)
            let event = try XCTUnwrap(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: stage.window.windowNumber,
                    context: nil, characters: typed, charactersIgnoringModifiers: typed, isARepeat: false,
                    keyCode: character == "\r" ? 36 : 0))
            grid.keyDown(with: event)
        }
    }

    private func start(_ provider: String, in folder: URL, _ model: AppModel) async throws {
        model.newAgent()
        let starting = try XCTUnwrap(model.starting)
        try await until("New Agent lists \(provider)") { starting.agents.contains { $0.provider == provider } }
        starting.choose(provider: provider)
        starting.choose(directory: folder.path, on: try XCTUnwrap(starting.machine))
        try await until("what \(provider) offers") { starting.offer == .offered }
        starting.message = Draft(words: "Get the folder ready", attachments: [])
        starting.start()
        let agent = try XCTUnwrap(model.place.agent)
        try await until("\(provider) started") { model.row(agent) != nil }
    }

    private func until(_ what: String, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(30)
        while !check() {
            if Date() > deadline {
                // Said here as well as thrown: XCTest reports what SwiftUI
                // throws as the stage closes in place of a test's own error.
                XCTFail("never saw \(what); the terminal:\n\(model?.chat?.model.terminal?.text ?? "none")")
                throw Waited(what: what)
            }
            try await Task.sleep(for: .milliseconds(50))
        }
    }

    private struct Waited: LocalizedError {
        let what: String
        var errorDescription: String? { "never saw \(what)" }
    }
}
