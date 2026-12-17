import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import AmuxValues
import AppKit
import SwiftUI
import XCTest

/// The Mac app as it runs, on a daemon of the test's own: its core past
/// setting up, its window drawn into a window never put on screen, and
/// agents started as a person starts them, from New Agent.
///
/// Its agents are the fake ACP agent the checkout builds, configured as a
/// person adds one (`helper`), each playing `steps` from the start: every
/// message it is sent plays them up to the next `turn_end`.
@MainActor
final class LiveDesk {
    let daemon: ScratchDaemon
    let app: MacApp
    let mirror: DeskMirror
    /// Where its agents work: a folder of the scratch home, in no
    /// repository.
    let folder: URL
    private var windows: [NSWindow] = []

    /// `steps` is the fake's script, a JSON array's contents; its words
    /// stream a chunk every `chunkMs`. Setting up is put off unless it is
    /// what is `settingUp`.
    init(steps: String = "", chunkMs: Int = 0, experiments: [String] = [], settingUp: Bool = false) async throws {
        let script = try ScratchDaemon.directory().appending(path: "helper.json")
        try "{\"chunk_ms\": \(chunkMs), \"steps\": [\(steps)]}".write(to: script, atomically: true, encoding: .utf8)
        daemon = try ScratchDaemon(
            extra: """
                [experiments]
                enabled = [\(experiments.map { "\"\($0)\"" }.joined(separator: ", "))]

                [agents.helper]
                name = "Helper"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(script.path)" }

                """)
        folder = daemon.home.appending(path: "work")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // A shell of the scratch home's, should a terminal start one: its
        // own prompt, and no first-run question.
        try "PS1='%1~ %# '\n".write(to: daemon.home.appending(path: ".zshrc"), atomically: true, encoding: .utf8)
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        app = MacApp()
        await app.start()
        guard let mirror = app.mirror else {
            daemon.stop()
            throw NeverSaw("amux reached: \(app.phase)")
        }
        self.mirror = mirror
        if !settingUp { try await pastSetup() }
    }

    var doing: DeskDoing { app.doing }
    var pages: Parts<Pages> { mirror.shared.pages }

    /// Ends the core, the windows and the daemon.
    func stop() {
        for window in windows {
            window.contentView = nil
            window.orderOut(nil)
            window.close()
        }
        windows = []
        app.desk?.stop()
        daemon.stop()
        // A terminal outlives its daemon on purpose, so a test that failed
        // would leave its shell running.
        ScratchDaemon.run(URL(filePath: "/usr/bin/pkill"), ["-f", daemon.dir.path], environment: [:])
        unsetenv("AMUX_CONFIG")
    }

    /// The app's own window, drawn past the edge of every display and
    /// behind everything, where it takes keys and clicks as the app's does.
    func window(
        size: CGSize = CGSize(width: 1280, height: 800),
        style: NSWindow.StyleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
    ) async throws -> NSWindow {
        let window = OffDisplayWindow(
            contentRect: CGRect(origin: .zero, size: size), styleMask: style, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .aqua)
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        XCTAssertEqual(window.frame.origin.x, -20000, "the window stays past the edge of every display")
        window.contentView = NSHostingView(
            rootView: DeskWindow(app: app).autocorrectionDisabled().environment(\.desk, app.doing))
        window.orderBack(nil)
        windows.append(window)
        try await Task.sleep(for: .milliseconds(500))
        return window
    }

    // MARK: - Doing as a person does

    func send(_ intent: DeskIntent) { doing.send(intent) }
    func act(_ act: Act) { doing.act(act) }

    /// Every step of setting up put off, or gone on from where it cannot be.
    private func pastSetup() async throws {
        // `pages.setup` appears as soon as profiles load, with `step == nil`
        // until the daemon delivers onboarding; wait for the first step so we
        // do not exit before setup opens and blocks New Agent.
        try await until("setting up begins", within: 60) { pages.setup?.step != nil }
        let deadline = Date().addingTimeInterval(60)
        while let step = pages.setup?.step {
            guard Date() < deadline else { throw NeverSaw("setting up done; it stands at \(step.step)") }
            if let act = step.later.ready ?? step.next.ready {
                doing.act(act)
                try await until("the next step", within: 30) { pages.setup?.step != step }
            } else {
                try await until("an offer on \(step.step)", within: 30) {
                    pages.setup?.step != step
                        || pages.setup?.step?.later.ready != nil
                        || pages.setup?.step?.next.ready != nil
                }
            }
        }
    }

    /// Starts a Helper in ``folder`` from New Agent, saying `prompt`, and
    /// has its chat on screen. In a repository it works in the folder
    /// itself rather than a workspace of its own.
    @discardableResult
    func startAgent(saying prompt: String = "Begin", inRepository: Bool = false) async throws -> ChatMirror {
        let was = mirror.chat?.id
        send(.openPage(.newAgent))
        let here = try await value("New Agent on this Mac") {
            pages.newAgent?.devices.first(where: \.here)
        }
        let profile = try XCTUnwrap(pages.newAgent?.profile)
        act(.newAgent(profile, .inFolder(device: here.device, path: folder.path, inRepository: inRepository)))
        let helper = try await value("New Agent offering Helper") {
            pages.newAgent?.agents.first { $0.agent == "helper" }
        }
        if !helper.chosen { doing.press(helper.pick) }
        try await until("Helper picked") { pages.newAgent?.agents.first { $0.agent == "helper" }?.chosen == true }
        if inRepository {
            try await until("a workspace offered") { pages.newAgent?.newWorkspace != nil }
            act(.newAgent(profile, .newWorkspace(false)))
            try await until("no workspace of its own") { pages.newAgent?.newWorkspace == false }
        }
        type(prompt, into: .newAgent(profile), given: try XCTUnwrap(pages.newAgent?.field))
        let start = try await value("the start offered") { pages.newAgent?.start.ready }
        act(start)
        let chat = try await value("its chat") { mirror.chat.flatMap { $0.id == was ? nil : $0 } }
        try await until("Helper listed") {
            mirror.shared.agents.contains { $0.row.card.agent == chat.id.agent }
        }
        return chat
    }

    /// Sends `words` to the chat's agent, as typed into its message and sent.
    func say(_ words: String, in chat: ChatMirror) async throws {
        type(words, into: .message(chat.id), given: try XCTUnwrap(chat.parts.composer.field))
        let send = try await value("send offered") { chat.parts.composer.send.ready }
        act(send)
    }

    /// The agent's turn ended and it waits for the next message.
    func idle(_ chat: ChatMirror, within seconds: TimeInterval = 30) async throws {
        try await until("the agent idle", within: seconds) { chat.parts.agent.card?.state == .idle }
    }

    /// The whole of a field's words replaced with `text`, as the field
    /// hands an edit to the core.
    func type(_ text: String, into field: FieldId, given: GivenView) {
        act(fieldTyped(field: field, words: Words(text: text, files: []), rev: given.rev))
    }

    /// What `find` finds, once it finds something.
    func value<T>(_ what: String, within seconds: TimeInterval = 30, _ find: () -> T?) async throws -> T {
        let deadline = Date().addingTimeInterval(seconds)
        while true {
            if let found = find() { return found }
            if Date() > deadline { throw NeverSaw(what) }
            try await Task.sleep(for: .milliseconds(20))
        }
    }
}

/// Until `check` holds.
@MainActor
func until(_ what: String, within seconds: TimeInterval = 30, _ check: () -> Bool) async throws {
    let deadline = Date().addingTimeInterval(seconds)
    while !check() {
        if Date() > deadline { throw NeverSaw(what) }
        try await Task.sleep(for: .milliseconds(20))
    }
}

/// Every view under `view`, itself first.
@MainActor
func views(under view: NSView?) -> [NSView] {
    guard let view else { return [] }
    return [view] + view.subviews.flatMap(views(under:))
}

/// A press and a release at `point`, in the window's coordinates, handed to
/// the window as AppKit hands it a click.
@MainActor
func click(_ window: NSWindow, at point: NSPoint) async throws {
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        window.sendEvent(
            try XCTUnwrap(
                NSEvent.mouseEvent(
                    with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
                    pressure: type == .leftMouseDown ? 1 : 0)))
        try await Task.sleep(for: .milliseconds(50))
    }
    try await Task.sleep(for: .milliseconds(100))
}
