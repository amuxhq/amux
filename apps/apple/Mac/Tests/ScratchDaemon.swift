import Foundation
import XCTest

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
