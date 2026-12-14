import AmuxCore
import AmuxTerminal
import AmuxValues
import AppKit
import XCTest

@testable import AmuxMacScreens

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
        let (model, daemon, folder) = try await attached(
            experiments: ["terminals", "workspaces", "tunnels"],
            saying: ["The folder is ready.", "The second case fails: it exits with 3."])
        try #"printf 'case one \033[32mok\033[0m\ncase two \033[31mFAILED\033[0m\n'; exit 3"#
            .write(to: folder.appending(path: "check.sh"), atomically: true, encoding: .utf8)
        defer { unsetenv("AMUX_CONFIG") }
        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1280, height: 760))
        defer { stage.close() }
        try await start("helper", in: folder, model)

        // Opened, it is a shell in the agent's folder, with the keyboard.
        let chat = try XCTUnwrap(model.chat).model
        try await until("the device offers terminals") { chat.terminals?.offered == true }
        model.openTerminal()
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
        model.place.select(try XCTUnwrap(model.place.tabs.first(where: \.isTerminal)))
        try await until("the terminal with the page's request") {
            self.grid(in: stage) != nil && chat.terminal?.text.contains("\"GET / HTTP/1.1\" 200") == true
        }
        chat.pressTerminal(.chord(character: "c", shift: false, control: true, alt: false, command: false))

        // Closed at its prompt, it ends, from behind another tab as well.
        try await until("the prompt") { chat.terminal?.header?.item.state == .prompt }
        model.place.show(.review)
        try await until("the review over the terminal") { chat.terminal == nil }
        model.closeTerminal(try XCTUnwrap(model.chat?.terminalTabs.keys.first))
        try await until("no terminals left") { chat.terminals?.terminals.isEmpty == true }
        XCTAssertEqual(model.place.tabs.filter(\.isTerminal), [])
    }

    /// A tab is left as it stands when another tab or another chat shows,
    /// and is there at once, so, come back to: the review scrolled and with
    /// its comment half written, each terminal with its own screen. The
    /// review takes the agent's newer files once they are loaded, and a tab
    /// closed behind the others ends its terminal.
    func testTabsStayAsTheyWereLeftBehindOtherTabsAndChats() async throws {
        let (model, _, folder) = try await attached(
            experiments: ["terminals"], saying: ["The folder is ready."])
        defer { unsetenv("AMUX_CONFIG") }
        let lines = (1...200).map { "let value\($0) = \($0)" }
        let source = folder.appending(path: "values.swift")
        try lines.joined(separator: "\n").write(to: source, atomically: true, encoding: .utf8)
        let git = ["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-C", folder.path]
        let binary = URL(filePath: "/usr/bin/git")
        ScratchDaemon.run(binary, git + ["init", "-q", "-b", "main"], environment: [:])
        ScratchDaemon.run(binary, git + ["commit", "-q", "--allow-empty", "-m", "Begin"], environment: [:])
        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1280, height: 760))
        defer { stage.close() }
        try await start("helper", in: folder, model)
        let agent = try XCTUnwrap(model.place.agent)
        let chat = try XCTUnwrap(model.chat)
        try await until("the device offers terminals") { chat.model.terminals?.offered == true }

        // The review, read halfway down with a comment begun.
        model.place.show(.review)
        try await until("the file's lines") { (chat.reviewPage?.page.rows.count ?? 0) > 200 }
        let page = try XCTUnwrap(chat.reviewPage)
        let scroll = page.reading.feed
        try await until("the review laid out") { (scroll.documentView?.frame.height ?? 0) > 3000 }
        scroll.contentView.scroll(to: NSPoint(x: 0, y: 1500))
        scroll.reflectScrolledClipView(scroll.contentView)
        let row = try XCTUnwrap(page.page.rows.firstIndex { if case .line(let line) = $0.of { line.newLine == 95 } else { false } })
        page.select(row)
        page.writing = true
        page.words = "Why ninety"
        try await Task.sleep(for: .milliseconds(300))
        let read = scroll.documentVisibleRect.minY
        XCTAssertGreaterThan(read, 1000)
        try await stage.keep("mac-tabs-review")

        func reviewIsAsItWasLeft(_ when: String) {
            XCTAssertTrue(chat.reviewPage === page, when)
            XCTAssertNotNil(page.page.header, when)
            XCTAssertTrue(scroll.window === stage.window, "\(when): the same rows on screen")
            XCTAssertEqual(scroll.documentVisibleRect.minY, read, accuracy: 1, when)
            XCTAssertTrue(page.writing, when)
            XCTAssertEqual(page.words, "Why ninety", when)
        }

        // Two terminals, a tab each, with their own screens.
        var tabs: [UUID] = []
        for (at, word) in ["first", "second"].enumerated() {
            model.openTerminal()
            guard case .terminal(let tab)? = model.place.tab else { return XCTFail("no terminal's tab") }
            tabs.append(tab)
            try await until("the \(word) prompt") {
                chat.terminalItems[tab]?.state == .prompt && chat.model.terminal?.text.contains("amux %") == true
                    && self.grid(in: stage) != nil
            }
            XCTAssertEqual(chat.model.terminals?.terminals.count, at + 1)
            try press("echo \(word)-$((6*7))\r", in: stage)
            try await until("the \(word) answer") { chat.model.terminal?.text.contains("\(word)-42") == true }
        }
        XCTAssertEqual(model.place.tabs, [.review, .terminal(tabs[0]), .terminal(tabs[1])])
        let terminals = try tabs.map { try XCTUnwrap(chat.terminalTabs[$0]?.terminal) }
        XCTAssertNotEqual(terminals[0], terminals[1])
        try await stage.keep("mac-tabs-terminals")

        model.place.select(.terminal(tabs[0]))
        try await settle()
        XCTAssertTrue(chat.model.terminalScreen(terminals[0])?.text.contains("first-42") == true)
        try await stage.keep("mac-tabs-first-terminal-at-once")
        try await until("the first terminal again") {
            chat.model.terminal?.header?.id == terminals[0] && self.grid(in: stage) != nil
        }
        XCTAssertFalse(chat.model.terminal?.text.contains("second-42") == true)

        model.place.select(.review)
        try await settle()
        reviewIsAsItWasLeft("behind a terminal")
        let writing = try XCTUnwrap(stage.window.firstResponder as? NSTextView,
            "the comment has the keyboard, not \(String(describing: stage.window.firstResponder))")
        XCTAssertEqual(writing.selectedRange(), NSRange(location: 10, length: 0), "to go on at its end")
        try await stage.keep("mac-tabs-review-again")

        // Another chat, its tools shut, and back.
        try await start("helper", in: folder, model)
        let other = try XCTUnwrap(model.place.agent)
        XCTAssertNotEqual(other, agent)
        XCTAssertFalse(model.place.showsTools)
        model.place.agent = agent
        try await settle()
        XCTAssertTrue(model.chat === chat)
        XCTAssertEqual(model.place.tab, .review)
        reviewIsAsItWasLeft("behind another chat")

        // The agent changes a file. Under the comment the page only says so;
        // with none begun, what replaces it is already loaded.
        let before = page.page.header?.snapshot
        try (["// Values."] + lines).joined(separator: "\n").write(to: source, atomically: true, encoding: .utf8)
        model.place.select(.terminal(tabs[0]))
        try await settle()
        model.place.select(.review)
        try await Task.sleep(for: .milliseconds(1500))
        reviewIsAsItWasLeft("with the agent's change waiting")
        XCTAssertEqual(page.page.header?.snapshot, before)
        page.clearSelection()
        model.place.select(.terminal(tabs[0]))
        try await settle()
        model.place.select(.review)
        try await until("the agent's change", each: .milliseconds(2)) {
            XCTAssertGreaterThan(page.page.rows.count, 200, "its lines never leave the page")
            return page.page.header?.snapshot != before
        }
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertGreaterThan(scroll.documentVisibleRect.minY, 1000, "still halfway down")

        // Closed behind the review, the first terminal ends; the second,
        // closed at work, runs on and can be opened again.
        model.closeTerminal(tabs[0])
        try await until("one terminal left") { chat.model.terminals?.terminals.map(\.id) == [terminals[1]] }
        model.place.select(.terminal(tabs[1]))
        try await until("the second terminal again") {
            chat.model.terminal?.header?.id == terminals[1] && self.grid(in: stage) != nil
        }
        try press("sleep 600\r", in: stage)
        try await until("the command running") { chat.terminalItems[tabs[1]]?.state == .running }
        model.closeTerminal(tabs[1])
        try await until("nobody viewing it") { chat.untabbedTerminals.first?.views == 0 }
        XCTAssertEqual(chat.untabbedTerminals.map(\.id), terminals.suffix(1))
        model.place.show(.newTab)
        try await stage.keep("mac-tabs-new-tab")
        model.openTerminal(terminals[1])
        try await until("the command again") { chat.model.terminal?.header?.item.command == "sleep 600" }

        // Settled and left, the agent has no tabs.
        await model.act(.close, on: agent)
        model.place.agent = other
        try await until("its tabs gone") { model.place.tabs(of: agent).isEmpty }
        XCTAssertNil(chat.reviewPage)
        XCTAssertTrue(chat.terminalTabs.isEmpty)
    }

    /// An agent's files, off its device: the folders and what it changed in
    /// them, a file found by its text and read at the line, and where that
    /// is put into the message.
    func testAnAgentsFilesAreListedSearchedAndRead() async throws {
        let (model, _, folder) = try await attached(experiments: [], saying: ["The folder is ready."])
        defer { unsetenv("AMUX_CONFIG") }
        let source = folder.appending(path: "relay/src/link.rs")
        try FileManager.default.createDirectory(
            at: source.deletingLastPathComponent(), withIntermediateDirectories: true)
        let lines = (1...80).map { "fn step_\($0)() {}" }
        try lines.joined(separator: "\n").write(to: source, atomically: true, encoding: .utf8)
        let git = ["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-C", folder.path]
        let binary = URL(filePath: "/usr/bin/git")
        ScratchDaemon.run(binary, git + ["init", "-q", "-b", "main"], environment: [:])
        ScratchDaemon.run(binary, git + ["add", "."], environment: [:])
        ScratchDaemon.run(binary, git + ["commit", "-q", "-m", "Begin"], environment: [:])
        try (lines.prefix(60) + ["fn settled() {}"] + lines.suffix(20)).joined(separator: "\n")
            .write(to: source, atomically: true, encoding: .utf8)
        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1280, height: 760))
        defer { stage.close() }
        try await start("helper", in: folder, model)
        let chat = try XCTUnwrap(model.chat)

        model.openFiles()
        guard case .files(let id)? = model.place.tab else { return XCTFail("no tab of files") }
        let tab = try XCTUnwrap(chat.filesTabs[id])
        func row(_ name: String) -> FolderRow? { tab.model.tree?.rows.first { $0.name == name } }
        // A folder that holds only another is one row with it, and is named
        // as the device names it: the scratch one is behind a link.
        try await until("the folders") { row("relay/src") != nil }
        tab.look(try XCTUnwrap(row("relay/src")).path)
        try await until("what the agent changed") { row("link.rs")?.changed?.added == 1 }
        try await stage.keep("mac-files-folders")

        tab.words = "settled"
        tab.model.search("settled")
        try await until("the line found") { tab.model.found?.text.first?.lines.first?.line == 61 }
        model.openFile(FileLink(path: source.path, line: 61, lastLine: nil))
        try await until("the file") { tab.file?.page != nil }
        XCTAssertEqual(tab.file?.picked, 61...61)
        XCTAssertEqual(model.place.tabs, [.files(id)], "in the tab there was")
        try await settle()
        try await stage.keep("mac-files-file")

        let page = try XCTUnwrap(tab.file?.page)
        XCTAssertEqual(page.crumbs.last?.name, "link.rs")
        model.addToMessage(page, 61...61)
        XCTAssertEqual(chat.message.words.hasSuffix("relay/src/link.rs:61 "), true, chat.message.words)
    }

    /// Lets what was just asked for be drawn, and nothing more.
    private func settle() async throws { try await Task.sleep(for: .milliseconds(50)) }

    /// An app on a daemon with `experiments` on, whose agent answers with
    /// each of `words` in turn, and a folder for it to work in.
    private func attached(
        experiments: [String], saying words: [String]
    ) async throws -> (AppModel, ScratchDaemon, URL) {
        let script = try ScratchDaemon.directory().appending(path: "helper.json")
        let steps = words.map { #"{"text": {"chunks": ["\#($0)"]}}, "turn_end""# }.joined(separator: ",")
        try "{\"steps\": [\(steps)]}".write(to: script, atomically: true, encoding: .utf8)
        let daemon = try ScratchDaemon(
            extra: """
                [experiments]
                enabled = [\(experiments.map { "\"\($0)\"" }.joined(separator: ", "))]

                [agents.helper]
                name = "Helper"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(script.path)" }

                """)
        self.daemon = daemon
        // Its own prompt, not the person's, and no first-run question.
        try "PS1='%1~ %# '\n".write(to: daemon.home.appending(path: ".zshrc"), atomically: true, encoding: .utf8)
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        let model = AppModel()
        self.model = model
        await model.start()
        XCTAssertEqual(model.phase, .attached)
        try await until("setting up") { model.setup?.step != nil }
        while model.setup?.step != nil { model.setup?.later() }
        model.setup?.close()
        return (model, daemon, daemon.home.appending(path: "src/amux"))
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

    private func until(
        _ what: String, each pause: Duration = .milliseconds(50), _ check: () -> Bool
    ) async throws {
        let deadline = Date().addingTimeInterval(30)
        while !check() {
            if Date() > deadline {
                // Said here as well as thrown: XCTest reports what SwiftUI
                // throws as the stage closes in place of a test's own error.
                XCTFail("never saw \(what); the terminal:\n\(model?.chat?.model.terminal?.text ?? "none")")
                throw Waited(what: what)
            }
            try await Task.sleep(for: pause)
        }
    }

    private struct Waited: LocalizedError {
        let what: String
        var errorDescription: String? { "never saw \(what)" }
    }
}
