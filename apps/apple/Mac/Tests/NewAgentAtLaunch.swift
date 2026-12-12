import AmuxCore
import AmuxMacScreens
import AppKit
import XCTest

/// An app with no chat to come back to opens on New Agent, drawn before its
/// daemon has listed this Mac. The page takes this Mac once it is listed,
/// with its folders and agents, rather than staying as it first drew.
@MainActor
final class NewAgentAtLaunch: XCTestCase {
    func testAPageOpenedBeforeThisMacIsListedTakesItOnceItIs() async throws {
        NSApplication.shared.setActivationPolicy(.prohibited)
        let script = try ScratchDaemon.directory().appending(path: "helper.json")
        try #"{"steps": []}"#.write(to: script, atomically: true, encoding: .utf8)
        let daemon = try ScratchDaemon(
            extra: """
                [agents.helper]
                name = "Helper"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(script.path)" }

                """)
        defer { daemon.stop() }
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        defer { unsetenv("AMUX_CONFIG") }

        let model = AppModel()
        await model.start()
        // As the window's first frame asks for it, with the profile opening.
        model.prepareNewAgent()
        let page = try XCTUnwrap(model.starting)
        XCTAssertNil(page.machine, "the page is there before this Mac is listed")
        page.message = Draft(words: "Fix the build", attachments: [])

        try await until("this Mac listed") { model.stores?.hosts.local != nil }
        try await until("the page on this Mac") { page.machine == model.stores?.hosts.local?.hostId }
        try await until("its agents") { page.agents.contains { $0.provider == "helper" } }
        page.choose(provider: "helper")
        try await until("what one offers") { page.offer == .offered }
        try await until("its folders") { page.listing == .ready }
        XCTAssertTrue(model.starting === page)
        XCTAssertEqual(page.message.words, "Fix the build", "what was written stays")
        model.setup?.close()
    }

    private func until(_ what: String, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(10)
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
