import AmuxAppCore
import AmuxBridge
import AmuxDesk
import AmuxMacScreens
import AmuxMirror
import AmuxValues
import AppKit
import XCTest

/// What a key costs the main thread in the composer drawn from the app's
/// core, while the agent's answer streams into the long chat it is written
/// under, every row of which is held (docs/PERFORMANCE.md, "The chat
/// benchmarks"). Run by `testnet journey bench-mac` beside ``ChatBench``,
/// and skipped without the folder it writes `samples.json` to.
///
/// The window is never put on screen: the field is typed into as the text
/// system types, and what that changed is drawn at once.
@MainActor
final class TypingBench: XCTestCase {
    /// Keeps what the core keeps for as long as the run, and does nothing
    /// else the core asks.
    private final class Still: DeskPlatform {
        weak var desk: Desk?
        private var kept: [String: Data] = [:]

        func run(_ effect: Effect) {
            switch effect {
            case .keep(let name, let bytes): kept[name] = bytes
            case .readKept(let name):
                // The first effects come before the desk is there to answer.
                DispatchQueue.main.async { [self] in desk?.kept(name, kept[name]) }
            default: break
            }
        }
    }

    /// Between two keys: a fast typist's pace.
    private static let pace: Duration = .milliseconds(80)

    func testTypingWhileTheAgentAnswers() async throws {
        let environment = ProcessInfo.processInfo.environment
        guard let out = environment["AMUX_BENCH_MAC"].map({ URL(filePath: $0) }) else {
            throw XCTSkip("run through `just bench-mac`, which serves the chats this measures")
        }
        let platform = Still()
        let desk = Desk(
            try deskStart(config: AttachConfig(config: environment["AMUX_CONFIG"]), openedForAsk: false), platform: platform)
        platform.desk = desk
        defer { desk.stop() }
        var sent: [Double] = []
        let act: (Act) -> Void = { act in
            let began = MainThreadMeter.now
            desk.send(.act(act))
            sent.append((MainThreadMeter.now - began) * 1000)
        }

        desk.send(.openPage(.fleet))
        try await until("the served chats in the list") { desk.mirror.shared.agents.contains { $0.row.card.name == "stream" } }
        let agent = try XCTUnwrap(desk.mirror.shared.agents.first { $0.row.card.name == "stream" })
        act(try XCTUnwrap(agent.menu.open.ready))
        try await until("the chat with its rows") { desk.mirror.chat?.rows.isEmpty == false }
        let chat = try XCTUnwrap(desk.mirror.chat)

        // Read all of it, then go back to following the newest row: the most
        // a person holds while an answer streams.
        act(.feed(chat.id, .reading(newest: false, at: nil)))
        try await until("the chat's first turn", within: 120) {
            if "\(chat.rows.first.map(String.init(describing:)) ?? "")".contains("Turn 1. ") { return true }
            act(.feed(chat.id, .older))
            return false
        }
        act(.feed(chat.id, .toNewest))

        let composer = ChatComposerView(
            chat,
            desk: DeskDoing(
                send: { if case .act(let one) = $0 { act(one) } }, blob: { desk.blob($0) }))
        composer.frame = NSRect(x: 0, y: 0, width: 720, height: 300)
        let window = NSWindow(
            contentRect: composer.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = composer
        composer.layoutSubtreeIfNeeded()
        let field = try XCTUnwrap(composer.firstTextView())
        // The first words draw the field anew, which happens once a message.
        field.insertText("so ", replacementRange: NSRange(location: NSNotFound, length: 0))
        composer.layoutSubtreeIfNeeded()

        // Following the newest row, the core holds only the rows near it,
        // so the answer shows as the last row changing, not as more rows.
        let last = chat.rows.last
        sent = []
        var keys: [Double] = [], drawn: [Double] = []
        var typed = "so "
        let meter = MainThreadMeter()
        meter.start()
        try Data().write(to: out.appending(path: "cue-stream"))
        let began = ContinuousClock.now
        while began.duration(to: .now) < .seconds(30) {
            try await Task.sleep(for: Self.pace)
            let key = keys.count % 6 == 5 ? " " : "a"
            typed += key
            let at = MainThreadMeter.now
            field.insertText(key, replacementRange: NSRange(location: NSNotFound, length: 0))
            let heard = MainThreadMeter.now
            composer.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            keys.append((heard - at) * 1000)
            drawn.append((MainThreadMeter.now - at) * 1000)
        }
        let span = meter.stop()
        // What an earlier run left unsent comes back ahead of what this one
        // types, as a message left in a chat does.
        XCTAssertTrue(field.string.hasSuffix(typed), field.string)
        XCTAssertEqual(chat.parts.composer.field?.words.text, field.string)
        XCTAssertNotEqual(chat.rows.last, last, "the answer streamed meanwhile")

        let name = "type into a stream"
        var samples = [
            BenchSample(case: name, metric: "rows held", unit: "count", value: Double(chat.rows.count)),
            BenchSample(case: name, metric: "keys", unit: "count", value: Double(keys.count)),
            BenchSample(
                case: name, metric: "longest main-thread stretch", unit: "ms", value: span.longest * 1000),
        ]
        for (what, times) in [
            ("core and copy of the screen", sent), ("a key, told to the core", keys), ("a key, drawn", drawn),
        ] {
            let sorted = times.sorted()
            for (which, value) in [
                ("median", sorted[sorted.count / 2]), ("99th", sorted[sorted.count * 99 / 100]),
                ("longest", sorted[sorted.count - 1]),
            ] {
                samples.append(BenchSample(case: name, metric: "\(what), \(which)", unit: "ms", value: value))
            }
        }
        try JSONEncoder().encode(samples).write(to: out.appending(path: "samples.json"))
    }

    private func until(_ what: String, within seconds: TimeInterval = 60, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !check() {
            if Date() > deadline { throw NeverSaw(what) }
            try await Task.sleep(for: .milliseconds(20))
        }
    }
}

extension NSView {
    fileprivate func firstTextView() -> NSTextView? {
        self as? NSTextView ?? subviews.lazy.compactMap { $0.firstTextView() }.first
    }
}
