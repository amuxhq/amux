import AmuxCore
import AmuxMacScreens
import AmuxValues
import AppKit
import XCTest

/// What is written to a new agent stays written: through another agent's
/// chat, through quitting the app, and beside a start its host refuses. The
/// app's own window against a daemon of the test's own, never put on screen.
@MainActor
final class NewAgentDraftWalk: XCTestCase {
    private var daemon: ScratchDaemon?

    override func setUp() async throws { NSApplication.shared.setActivationPolicy(.prohibited) }

    override func tearDown() async throws {
        daemon?.stop()
        daemon = nil
        unsetenv("AMUX_CONFIG")
    }

    func testWhatIsWrittenStaysUntilItIsSent() async throws {
        let script = try ScratchDaemon.directory().appending(path: "helper.json")
        try #"{"steps": [{"text": {"chunks": ["Hello."]}}, "turn_end"]}"#.write(
            to: script, atomically: true, encoding: .utf8)
        let daemon = try ScratchDaemon(
            extra: """
                [agents.helper]
                name = "Helper"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(script.path)" }

                """)
        self.daemon = daemon
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        let amux = daemon.home.appending(path: "src/amux").path
        let website = daemon.home.appending(path: "src/website").path

        let (model, stage) = try await app()
        let page = try XCTUnwrap(model.starting)
        let mac = try XCTUnwrap(page.machine)
        try await until("New Agent lists Helper") { page.agents.contains { $0.provider == "helper" } }
        page.choose(provider: "helper")
        page.choose(directory: amux, on: mac)
        page.newWorktree = false
        page.message = Draft(words: "Say hello", attachments: [])
        page.start()
        let agent = try XCTUnwrap(model.place.agent, "its chat opens at the press")
        XCTAssertTrue(model.starting === page)
        XCTAssertTrue(page.message.isBlank, "the page is empty for the next one")
        XCTAssertEqual(page.directory, amux, "on the same folder")
        XCTAssertEqual(page.provider, "helper", "with the same agent")
        try await until("the agent listed") { model.row(agent) != nil }

        // Begun, then left for another agent's chat and come back to.
        model.newAgent()
        XCTAssertNil(model.place.agent)
        let file = try XCTUnwrap(page.take(Data("a log".utf8), name: "run.log", mime: "text/plain", image: false))
        page.message = Draft(parts: [.text("Read "), .attachment(file), .text(" and say why")])
        page.choose(directory: website, on: mac)
        model.openChat(agent)
        model.place.goBack { model.row($0) != nil }
        XCTAssertNil(model.place.agent, "Back leads to the page")
        XCTAssertEqual(model.starting?.message.parts.count, 3)

        // Quit, and opened again.
        let written = page.message
        stage.close()
        model.keepDraft()
        let (again, window) = try await app()
        defer { window.close() }
        let kept = try XCTUnwrap(again.starting)
        XCTAssertEqual(kept.message, written)
        XCTAssertEqual(kept.directory, website)
        XCTAssertEqual(kept.machine, mac)
        XCTAssertEqual(kept.provider, "helper")
        XCTAssertEqual(file.blob.flatMap(kept.bytes), Data("a log".utf8), "with the file's bytes")

        // Sent where its host refuses it, with another begun meanwhile.
        let nowhere = daemon.home.appending(path: "src/nowhere").path
        try await until("its agents again") { kept.ready }
        kept.choose(directory: nowhere, on: mac)
        kept.start()
        again.newAgent()
        kept.message = Draft(words: "Another thing", attachments: [])
        kept.choose(directory: amux, on: mac)
        try await until("told of the refusal") { again.note?.contains("Could not start the agent") == true }
        XCTAssertEqual(kept.message.words, "Another thing", "what is being written stands")
        XCTAssertNil(kept.failure, "with nothing said against it")
        kept.message = Draft(parts: [])
        again.newAgent()
        XCTAssertEqual(kept.message, written, "then the refused one is back")
        XCTAssertEqual(kept.directory, nowhere)
        XCTAssertNotNil(kept.failure, "with why")

        // Nothing written, nothing kept.
        kept.message = Draft(parts: [])
        again.keepDraft()
        let drafts = daemon.dir.appending(path: "mac-new-agent").path
        let left = try FileManager.default.subpathsOfDirectory(atPath: drafts)
        XCTAssertEqual(left, [])
    }

    /// The app attached, past setting up, its window drawn.
    private func app() async throws -> (AppModel, Stage) {
        let model = AppModel()
        await model.start()
        try await until("setting up") { model.setup != nil && model.stores?.hosts.local != nil }
        while model.setup?.step != nil { model.setup?.later() }
        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1100, height: 720))
        try await until("the page on this Mac") { model.starting?.machine == model.localHost }
        return (model, stage)
    }

    private func until(_ what: String, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(20)
        while !check() {
            if Date() > deadline { throw Waited(what: what) }
            try await Task.sleep(for: .milliseconds(50))
        }
    }

    private struct Waited: LocalizedError {
        let what: String
        var errorDescription: String? { "never saw \(what)" }
    }
}
