import AmuxCore
import AmuxValues
import AppKit
import CoreImage
import SwiftUI
import XCTest

/// Setting up a Mac, walked through the app's own model against a daemon of
/// its own. The storybook is where the screens are looked at.
///
/// The screens are drawn into windows that are never put on screen, and the
/// test runner may not become the active app, so a run shows nothing on the
/// desktop and takes no input from it. The phone is the one thing not real:
/// its pairing reaches the model as the daemon would report it.
@MainActor
final class SetupWalk: XCTestCase {
    private var daemon: ScratchDaemon?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.prohibited)
    }

    override func tearDown() async throws {
        daemon?.stop()
        daemon = nil
    }

    func testEveryStepOfSettingUpDrawsAndWalksToTheMainWindow() async throws {
        let daemon = try ScratchDaemon()
        self.daemon = daemon
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        defer { unsetenv("AMUX_CONFIG") }

        let notices = PostedNotices()
        let model = AppModel(notices: notices)
        await model.start()
        XCTAssertEqual(model.phase, .attached)
        try await until("setting up opens at Welcome") {
            model.setup?.step == .welcome && model.settings != nil
        }
        let setup = try XCTUnwrap(model.setup)
        XCTAssertNotNil(model.settings?.startAtLogin, "a supervised install can start at login")

        // The app's own window, up for the whole walk: Welcome, then the
        // pairing screen, which has the daemon make a code as it appears,
        // drawn as a QR code that reads back as the daemon's link.
        let stage = Stage(AppWindow(model: model))
        defer { stage.close() }
        _ = try await drawn(stage)
        setup.confirmWelcome()
        try await until("pairing after Welcome") { setup.step == .pairPhone }
        try await until("the code") { setup.content?.code?.link != nil }
        let pair = try await drawn(stage)
        XCTAssertEqual(qr(in: pair), setup.content?.code?.link, "the code on screen is the daemon's link")

        let phone = PairingDevice(hostId: Array(repeating: 7, count: 16), name: "Jordan’s iPhone", platform: .ios)
        XCTAssertEqual(notices.permission, 0)
        setup.phonePaired(phone, introducing: [])
        XCTAssertEqual(notices.permission, 1, "with a phone paired, a device can ask while nobody looks")
        XCTAssertEqual(setup.step, .pairPhone, "the screen says who paired until the person goes on")
        XCTAssertNil(setup.content?.code, "and its code is put away")
        setup.actions.confirmPaired()
        XCTAssertEqual(setup.step, .keepReachable, "pairing ends on keeping it connected")
        XCTAssertTrue(setup.choices.startAtLogin && setup.choices.keepAwake, "both are on until the person answers")

        // Later on each, which keeps every setting as it is: nothing here
        // writes a login item.
        setup.later()
        XCTAssertEqual(setup.step, .signIn)
        XCTAssertEqual(setup.also, phone, "the phone just paired, signed out, is offered the account")
        setup.offersMoved([
            SignInOfferView(
                hostId: phone.hostId, hostName: phone.name, email: "jordan@example.com",
                accountName: "Jordan")
        ])
        setup.offersMoved([])

        setup.later()
        XCTAssertEqual(setup.step, .repositories)
        try await until("the suggestions") { setup.choices.repositories.count == 2 }
        XCTAssertEqual(
            setup.choices.repositories.map { URL(filePath: $0.path).lastPathComponent }, ["website", "amux"],
            "where the chats with Claude Code and Codex ran, newest first")

        // Picked through a link, a folder already listed is the same one.
        let website = try XCTUnwrap(setup.choices.repositories.first)
        let link = daemon.dir.appending(path: "linked")
        try FileManager.default.createSymbolicLink(
            at: link, withDestinationURL: URL(filePath: website.path))
        setup.choices.repositories[0].ticked = false
        setup.add(link)
        XCTAssertEqual(setup.choices.repositories.count, 2)
        XCTAssertEqual(setup.choices.repositories.first?.ticked, true)

        setup.later()
        XCTAssertNil(setup.step, "the first agent is home's card, never a screen")

        // Everything skipped is offered again on the main window.
        try await until("the last skip kept") {
            setup.state?.steps.contains { $0.step == .repositories && $0.state == .skipped } ?? false
        }
        // No phone really paired, so the daemon still counts pairing as
        // needed beside the three skipped; Welcome was answered.
        XCTAssertEqual(
            setup.toFinish, 4,
            "\(setup.state?.steps.map { "\($0.step):\($0.state)" } ?? [])")
        setup.finishSettingUp()
        XCTAssertEqual(setup.step, .pairPhone, "finishing starts at the first step skipped")
        setup.later()
        while setup.step != nil { setup.later() }

        // Set up and signed in but for the phone, paired later: nothing
        // answered before is asked again, and the phone is offered the
        // account. The steps are the daemon's as it would serve them then,
        // walked in one go so its own do not come between.
        var settled = try XCTUnwrap(setup.state)
        for at in settled.steps.indices {
            settled.steps[at].state = settled.steps[at].step == .pairPhone ? .skipped : .done
        }
        settled.open = [.pairPhone]
        setup.stepsMoved(settled)
        setup.finishSettingUp()
        XCTAssertEqual(setup.step, .pairPhone)
        setup.phonePaired(phone, introducing: [])
        setup.actions.confirmPaired()
        XCTAssertEqual(setup.step, .signIn, "keeping it connected is not asked again")
        XCTAssertNotNil(setup.content?.offering, "the phone is offered this Mac's account")
        setup.later()
        XCTAssertNil(setup.step, "and nothing else is left")
        setup.close()
        XCTAssertFalse(
            FileManager.default.fileExists(atPath: daemon.home.appending(path: "Library/LaunchAgents").path),
            "setting up wrote no login item")
    }

    // MARK: - Drawing

    /// What `stage` shows, once what the view loads as it appears has landed.
    private func drawn(_ stage: Stage) async throws -> NSBitmapImageRep {
        stage.window.appearance = NSAppearance(named: .darkAqua)
        try await Task.sleep(for: .milliseconds(400))
        let host = stage.host
        host.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        return rep
    }

    private func qr(in rep: NSBitmapImageRep) -> String? {
        guard let image = rep.cgImage else { return nil }
        let detector = CIDetector(
            ofType: CIDetectorTypeQRCode, context: nil,
            options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])
        return detector?.features(in: CIImage(cgImage: image))
            .compactMap { ($0 as? CIQRCodeFeature)?.messageString }.first
    }

    private func until(_ what: String, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(30)
        while !check() {
            if Date() > deadline { throw NeverSaw(what) }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}

/// A supervised amux of the checkout's own build, on an installation and a
/// home of its own, so nothing it does reaches the person's: discovery is
/// off, updates are manual, and a login item, should one be written, lands
/// in the scratch home. Its Claude and Codex are the fakes, each with a chat
/// its person had in a repository of the home, for the repositories step to
/// suggest.
final class ScratchDaemon {
    let dir: URL
    let home: URL
    let config: URL

    /// The checkout the tests read: the one their runner names
    /// (AMUX_SOURCE_ROOT, as build/apple/xctest.py sets it), else the one
    /// this file was compiled from.
    static var repository: URL {
        if let given = ProcessInfo.processInfo.environment["AMUX_SOURCE_ROOT"] {
            return URL(filePath: given)
        }
        return URL(filePath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
    }

    /// The checkout's amux and fakes: the directory the runner names
    /// (TESTNET_BINARIES, as the Rust tests find theirs), else Cargo's.
    static var binaries: URL {
        if let given = ProcessInfo.processInfo.environment["TESTNET_BINARIES"] {
            return URL(filePath: given)
        }
        return repository.appending(path: "target/debug")
    }

    static var amux: URL { binaries.appending(path: "amux") }

    static func directory() throws -> URL {
        let dir = URL(filePath: NSTemporaryDirectory())
            .appending(path: "amux-mac-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.resolvingSymlinksInPath()
    }

    /// The fake ACP agent the checkout builds, which a test configures as
    /// the agents a person adds.
    static var fakeAcp: URL { binaries.appending(path: "fake-acp") }

    /// A daemon whose config ends with `extra`.
    init(extra: String = "") throws {
        dir = try Self.directory()
        home = dir.appending(path: "home")
        config = dir.appending(path: "config.toml")
        try seedChats()
        let settings = """
            host_name = "Jordan’s MacBook Pro"
            root = "\(dir.appending(path: "data").path)"
            supervisor = true
            updates = "manual"
            keep_awake = false
            telemetry = false

            """ + extra
        try settings.write(to: config, atomically: true, encoding: .utf8)
        let started = Self.run(Self.amux, ["server", "start"], environment: environment)
        XCTAssertTrue(started.contains("Started"), started)
    }

    private var environment: [String: String] {
        let path = ProcessInfo.processInfo.environment["PATH"] ?? "/usr/bin:/bin"
        return [
            "HOME": home.path, "AMUX_CONFIG": config.path, "AMUX_TEST_DISCOVERY_MODE": "disabled",
            "PATH": "\(dir.appending(path: "bin").path):\(path)",
            "CLAUDE_CONFIG_DIR": home.appending(path: ".claude").path,
            "CODEX_HOME": home.appending(path: ".codex").path,
            "AMUX_FAKE_SCRIPT": script.path,
        ]
    }

    /// What the stand-in Claude and Codex play: nothing said, and the chat
    /// Codex already has.
    private var script: URL { dir.appending(path: "script.json") }

    /// Runs an amux command against it.
    func run(_ arguments: [String]) { Self.run(Self.amux, arguments, environment: environment) }

    func stop() {
        Self.run(Self.amux, ["server", "stop"], environment: environment)
    }

    /// Stops the daemon and starts it again, as an update does.
    func restart() {
        stop()
        Self.run(Self.amux, ["server", "start"], environment: environment)
    }

    /// Two repositories in the home, and a chat in each: Codex's two days
    /// ago, which its stand-in lists, and Claude's yesterday, a transcript.
    private func seedChats() throws {
        let files = FileManager.default
        let bin = dir.appending(path: "bin")
        try files.createDirectory(at: bin, withIntermediateDirectories: true)
        for name in ["claude", "codex"] {
            try files.createSymbolicLink(
                at: bin.appending(path: name),
                withDestinationURL: Self.binaries.appending(path: "fake-\(name)"))
        }
        let amux = home.appending(path: "src/amux")
        let website = home.appending(path: "src/website")
        let project = home.appending(path: ".claude/projects/-src-website")
        for folder in [
            amux.appending(path: ".git"), website.appending(path: ".git"), project,
        ] {
            try files.createDirectory(at: folder, withIntermediateDirectories: true)
        }
        let day = 86_400.0
        let played: [String: Any] = [
            "chats": [
                [
                    "session": "codex-chat", "folder": amux.path, "title": "Name the branch",
                    "last_used_at_ms": Int((Date().timeIntervalSince1970 - 2 * day) * 1000),
                    "turns": [["Name the branch", "quiet-harbor"]],
                ]
            ]
        ]
        try JSONSerialization.data(withJSONObject: played).write(to: script)
        let transcript = project.appending(path: "0f4b1c52-6d9e-4a37-9c1b-2f6f0a7d1e33.jsonl")
        let said = [
            #"{"type":"user","uuid":"u1","cwd":"\#(website.path)","entrypoint":"cli","isSidechain":false,"timestamp":"2026-12-01T10:00:00.000Z","message":{"role":"user","content":"Name the page"}}"#,
            #"{"type":"assistant","uuid":"a1","cwd":"\#(website.path)","isSidechain":false,"timestamp":"2026-12-01T10:00:01.000Z","message":{"id":"m1","content":[{"type":"text","text":"Landing"}]}}"#,
        ]
        try (said.joined(separator: "\n") + "\n").write(
            to: transcript, atomically: true, encoding: .utf8)
        try files.setAttributes(
            [.modificationDate: Date().addingTimeInterval(-day)], ofItemAtPath: transcript.path)
    }

    /// Runs an amux command to its end with `environment` over the test's
    /// own, answering what it printed.
    @discardableResult
    static func run(_ binary: URL, _ arguments: [String], environment: [String: String]) -> String {
        let process = Process()
        process.executableURL = binary
        process.arguments = arguments
        var merged = ProcessInfo.processInfo.environment
        merged["AMUX_LOG"] = nil
        merged["AMUX_CONFIG"] = nil
        merged.merge(environment) { _, given in given }
        process.environment = merged
        // A file rather than a pipe: the daemon a start leaves running holds
        // what it inherited open, so a pipe would never end.
        let log = URL(filePath: NSTemporaryDirectory()).appending(path: "amux-run-\(UUID().uuidString)")
        FileManager.default.createFile(atPath: log.path, contents: nil)
        defer { try? FileManager.default.removeItem(at: log) }
        guard let output = try? FileHandle(forWritingTo: log) else { return "no log" }
        process.standardOutput = output
        process.standardError = output
        do {
            try process.run()
        } catch {
            return "could not run \(binary.path): \(error)"
        }
        process.waitUntilExit()
        try? output.close()
        return (try? String(contentsOf: log, encoding: .utf8)) ?? ""
    }
}

/// A window that is never ordered front, holding one view for as long as the
/// test keeps it, as the app's window holds its content: the view's screens
/// appear and disappear only as what it shows changes, never per drawing.
@MainActor
final class Stage {
    let window: NSWindow
    let host: NSView

    init(_ view: some View, size: CGSize = CGSize(width: 900, height: 640)) {
        let host = NSHostingView(
            rootView: view
                .frame(width: size.width, height: size.height)
                .background(Color(nsColor: .windowBackgroundColor)))
        host.frame = CGRect(origin: .zero, size: size)
        window = OffDisplayWindow(contentRect: host.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        self.host = host
    }

    func close() {
        window.contentView = nil
        window.close()
    }

    /// With `AMUX_MAC_CAPTURES` set, keeps a photograph of the window as it
    /// stands there under `name`. Drawing a view into a bitmap leaves a
    /// scrolling list and the glass blank, so the window is put past the
    /// edge of every display, behind everything, and the window server
    /// photographs it, as the storybook's captures are taken.
    func keep(_ name: String) async throws {
        guard let out = ProcessInfo.processInfo.environment["AMUX_MAC_CAPTURES"] else { return }
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        XCTAssertEqual(window.frame.origin.x, -20000, "the window stays past the edge of every display")
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        try await Task.sleep(for: .milliseconds(1200))
        let photograph = unsafeBitCast(
            dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"),
            to: (@convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?).self)
        let includingWindow: UInt32 = 1 << 3
        let framing: UInt32 = 1 << 0 | 1 << 3
        let image = try XCTUnwrap(
            photograph(.null, includingWindow, UInt32(window.windowNumber), framing)?.takeRetainedValue())
        let folder = URL(filePath: out)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try XCTUnwrap(NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]))
            .write(to: folder.appending(path: "\(name).png"))
    }
}

/// A window AppKit leaves where it is put: a titled window is otherwise
/// pulled back onto a display when it is ordered in, and a test's window,
/// photographed past the edge of every display, must never appear on one.
final class OffDisplayWindow: NSWindow {
    override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }
}
