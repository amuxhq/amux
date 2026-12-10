import AmuxCore
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import XCTest

/// How opening, switching and scrolling a long chat feel on the Mac, timed
/// against a daemon of the test's own: a cold open of a long chat, a cold
/// open of a short one, a warm switch back, and a scroll up through history
/// across the pages it loads.
///
/// The long chat is played by the fake ACP agent: turns of thinking, dozens
/// of tool steps with output, narration, and an answer with headings,
/// lists and code blocks, a few hundred items more than a chat opens with.
/// It is built through one app model, which then stops, so the model that
/// is measured opens each chat as a launch would. The window is drawn past
/// the edge of every display.
///
/// Every number is the main thread's, read from its run loop: how long it
/// took to settle (the last stretch of work before it went quiet), the
/// longest it was held without coming back to the run loop (what a person
/// sees as a hang, and past a second or so as the spinning cursor), and the
/// frames a scroll missed. It runs only when `AMUX_MAC_PERF` names a folder,
/// where its report lands:
///
///     AMUX_MAC_PERF=/tmp/mac-perf xcrun xctest -XCTest AmuxMacTests.ChatPerf <bundle>
///
/// `AMUX_MAC_PERF_SAMPLES` sets how many warm switches each way (3),
/// `AMUX_MAC_PERF_NO_SCROLL` leaves out the scroll, which suits a profile of
/// switching, and `AMUX_MAC_PERF_PHOTOS` photographs every step of the
/// scroll and counts the frames in which the feed shows a dark band, as a
/// row flashing black would (slow, so its timings are not the walk's).
/// `AMUX_MAC_PERF_KEEP` keeps the scratch daemon, `AMUX_MAC_PERF_TRACE`
/// says what the walk waits on.
@MainActor
final class ChatPerf: XCTestCase {
    private var daemon: ScratchDaemon?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        if ProcessInfo.processInfo.environment["AMUX_MAC_PERF_KEEP"] == nil { daemon?.stop() }
        daemon = nil
    }

    /// Turns in the long chat, and the work each does before its answer.
    static let turns = 8
    static let stepsPerTurn = 12

    func testOpeningSwitchingAndScrollingALongChat() async throws {
        guard let out = ProcessInfo.processInfo.environment["AMUX_MAC_PERF"] else {
            throw XCTSkip("set AMUX_MAC_PERF to a folder to measure chats on the Mac")
        }
        let samples = Int(ProcessInfo.processInfo.environment["AMUX_MAC_PERF_SAMPLES"] ?? "") ?? 3
        let scripts = try Self.scripts()
        let daemon = try ScratchDaemon(
            extra: """
                [agents.long]
                name = "Long"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(scripts.long.path)" }

                [agents.short]
                name = "Short"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(scripts.short.path)" }

                """)
        self.daemon = daemon
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        defer { unsetenv("AMUX_CONFIG") }

        // The chats, written through one model that then goes.
        let (long, short) = try await build(turns: Self.turns)

        let model = AppModel()
        await model.start()
        try await until("the fleet") { model.stores?.fleet.loaded == true && model.row(long) != nil }
        model.setup?.close()
        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1280, height: 860))
        defer { stage.close() }
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        stage.window.appearance = NSAppearance(named: .aqua)
        stage.window.orderBack(nil)
        defer { stage.window.orderOut(nil) }
        try await Task.sleep(for: .milliseconds(800))

        var report = Report()
        let meter = MainThreadMeter()

        // A cold open of each: no session held for either.
        report.add(try await measure("cold open, long chat", meter) {
            model.openChat(long)
        } settled: { model.chat?.frame?.agent == long && model.chat?.ids.isEmpty == false })
        report.add(try await measure("cold open, short chat", meter) {
            model.openChat(short)
        } settled: { model.chat?.frame?.agent == short && model.chat?.ids.isEmpty == false })

        // Back and forth between two chats whose sessions are held.
        for at in 0..<samples {
            report.add(try await measure("warm switch to long chat", meter, sample: at) {
                model.openChat(long)
            } settled: { model.chat?.frame?.agent == long })
            report.add(try await measure("warm switch to short chat", meter, sample: at) {
                model.openChat(short)
            } settled: { model.chat?.frame?.agent == short })
        }

        // Up through the long chat's history, across the pages it loads.
        model.openChat(long)
        try await until("the long chat") { model.chat?.frame?.agent == long }
        try await quiet(meter)
        if ProcessInfo.processInfo.environment["AMUX_MAC_PERF_NO_SCROLL"] == nil {
            report.add(try await scrollUp(stage, model: model, meter: meter))
        }

        print(report.text)
        let folder = URL(filePath: out)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try report.text.write(to: folder.appending(path: "report.md"), atomically: true, encoding: .utf8)
        try await photograph(stage, to: folder.appending(path: "scrolled.png"))
    }

    // MARK: - The chats

    /// Starts both agents and plays the long one's turns to their ends.
    private func build(turns: Int) async throws -> (long: AgentKey, short: AgentKey) {
        let builder = AppModel()
        await builder.start()
        try await until("setting up") { builder.setup?.step != nil }
        while builder.setup?.step != nil { builder.setup?.later() }
        builder.setup?.close()
        // No window: nothing draws these chats, so nothing takes the reader
        // out of the newest rows while the turns play.
        let stores = try XCTUnwrap(builder.stores)
        try await until("this Mac lists both agents") {
            let offered = stores.hosts.local?.providers.map(\.provider) ?? []
            return offered.contains("long") && offered.contains("short")
        }
        let long = try await start("long", saying: "Turn 1", in: builder)
        try await turnEnded(builder, turn: 1)
        for turn in 2...turns {
            let chat = try XCTUnwrap(builder.chat)
            chat.message = Draft(words: "Turn \(turn)", attachments: [])
            try await until("turn \(turn) sent") { chat.model.send() != nil }
            try await turnEnded(builder, turn: turn)
        }
        let short = try await start("short", saying: "Turn 1", in: builder)
        try await turnEnded(builder, turn: 1)
        builder.runtime?.stop()
        return (long, short)
    }

    private func start(_ provider: String, saying prompt: String, in model: AppModel) async throws -> AgentKey {
        let folder = try XCTUnwrap(daemon).home.appending(path: "src/amux")
        let stores = try XCTUnwrap(model.stores)
        model.newAgent()
        let starting = try XCTUnwrap(model.starting)
        try await until("New Agent lists \(provider)") { starting.agents.contains { $0.provider == provider } }
        starting.choose(provider: provider)
        starting.choose(directory: folder.path)
        try await until("what \(provider) offers") { starting.offer == .offered }
        starting.message = Draft(words: prompt, attachments: [])
        let before = stores.newAgent.created
        XCTAssertNotNil(stores.startAgent(first: starting.message, files: starting.files))
        try await until("\(provider) started") { stores.newAgent.created.map { $0 != before } ?? false }
        let agent = try XCTUnwrap(stores.newAgent.created)
        model.started(agent)
        try await until("its chat") { model.chat?.frame?.agent == agent }
        return agent
    }

    /// The turn's answer is in and the agent is at rest.
    private func turnEnded(_ model: AppModel, turn: Int) async throws {
        defer {
            if let chat = model.chat, ProcessInfo.processInfo.environment["AMUX_MAC_PERF_TRACE"] != nil {
                let last = chat.ids.suffix(4).map { id in chat.row(id).map { "\($0.kind)".prefix(60) } ?? "nil" }
                print("turn \(turn): \(chat.ids.count) ids, caught up \(chat.frame?.caughtUp ?? false), activity \(String(describing: chat.frame?.composer.activity).prefix(80)), notice \(chat.notice ?? "-"), draft \(chat.message.words), queue \(chat.frame?.queue.count ?? -1), underway \(chat.frame?.underway.count ?? -1), phase \(String(describing: chat.frame?.phase)), last \(last)")
            }
        }
        let commits = Signposts.count(.transcriptCommit)
        defer {
            if let chat = model.chat, ProcessInfo.processInfo.environment["AMUX_MAC_PERF_TRACE"] != nil {
                let source = chat.model.source
                let held: [String]
                if case .reload(let keys)? = source.opening().keys { held = keys } else { held = [] }
                let last = source.rows(for: Array(held.suffix(3))).map { "\($0.kind)".prefix(50) }
                print("  commits \(Signposts.count(.transcriptCommit) - commits); runtime holds \(held.count), last \(last)")
                print("  daemon dir \(self.daemon?.dir.path ?? "-")")
            }
        }
        try await until("turn \(turn)'s end", within: 60) {
            guard let chat = model.chat, chat.frame?.composer.activity == nil, chat.frame?.caughtUp == true
            else { return false }
            return chat.ids.suffix(8).contains { id in
                if case .prose(let text, _, _)? = chat.row(id)?.kind {
                    return ChatWords.text(of: text).contains("Turn \(turn) is done")
                }
                return false
            }
        }
    }

    /// The long agent's script, a turn per prompt, and the short one's.
    private static func scripts() throws -> (long: URL, short: URL) {
        let dir = try ScratchDaemon.directory()
        let long = dir.appending(path: "long.json")
        let short = dir.appending(path: "short.json")
        var steps: [Any] = []
        for turn in 1...turns { steps += self.turn(turn) }
        let script: [String: Any] = ["steps": steps]
        try JSONSerialization.data(withJSONObject: script, options: [.sortedKeys]).write(to: long)
        let brief: [String: Any] = [
            "steps": [
                ["text": ["chunks": ["Looking at the folder first."]]],
                ["call": ["kind": "read", "title": "Read README.md", "locations": ["README.md"],
                          "outcome": ["output": "# amux\n\nA fleet of agents."]]],
                ["text": ["chunks": ["Turn 1 is done: the folder holds one README."]]],
                "turn_end",
            ]
        ]
        try JSONSerialization.data(withJSONObject: brief, options: [.sortedKeys]).write(to: short)
        return (long, short)
    }

    /// One turn: thinking, then rounds of reads, a search and a command
    /// with output, each round narrated, an edit, and an answer in
    /// markdown with code blocks.
    private static func turn(_ turn: Int) -> [Any] {
        var steps: [Any] = [["thinking": ["text": "Turn \(turn): planning which modules to read before changing the batch commit."]]]
        steps.append(["text": ["chunks": ["Reading the runtime first: the batch is committed in `crates/node/src/runtime.rs` before the fan-out."]]])
        for step in 1...stepsPerTurn {
            for file in 0..<2 {
                steps.append(["call": [
                    "kind": "read", "title": "Read src/module_\(step)_\(file).rs",
                    "locations": ["src/module_\(step)_\(file).rs"],
                    "outcome": ["output": (1...30).map { "fn item_\(turn)_\(step)_\($0)() {}" }.joined(separator: "\n")],
                ]])
            }
            steps.append(["call": [
                "kind": "search", "title": "Search needle_\(step)", "input": ["pattern": "needle_\(step)"],
                "outcome": ["output": "src/lib.rs:\(step): let needle_\(step) = \(turn);"],
            ]])
            steps.append(["call": [
                "kind": "execute", "title": "cargo test -p crate_\(step)",
                "input": ["command": "cargo test -p crate_\(step)"],
                "outcome": ["output": (1...24).map { "test case_\(turn)_\(step)_\($0) ... ok" }.joined(separator: "\n")],
            ]])
            steps.append(["text": ["chunks": [
                "Step \(step) of turn \(turn): the **cursor** advanced past the frame, so `needle_\(step)` holds; next the journal's boundary."
            ]]])
        }
        steps.append(["call": [
            "kind": "edit", "title": "Edit src/runtime.rs", "locations": ["src/runtime.rs"],
            "diff": ["path": "src/runtime.rs", "old_text": "let value = \(turn);\n", "new_text": "let value = \(turn + 1);\n"],
        ]])
        steps.append(["text": ["chunks": [answer(turn)]]])
        steps.append(["text": ["chunks": ["Turn \(turn) is done: the change is in and every test passes."]]])
        steps.append("turn_end")
        return steps
    }

    private static func answer(_ turn: Int) -> String {
        let code = { (name: String) in
            (1...24).map { "    let \(name)_\($0) = journal.read(cursor + \($0))?;" }.joined(separator: "\n")
        }
        return """
            ## What changed in turn \(turn)

            The batch is now committed **before** the fan-out, so a subscriber never sees a revision the store lacks. Three things hold:

            - the journal ends at a whole frame
            - the cursor advanced past it
            - the boundary was written once

            ```rust
            fn commit(journal: &Journal, cursor: u64) -> Result<()> {
            \(code("frame"))
                Ok(())
            }
            ```

            The read side follows the same order:

            ```rust
            fn replay(journal: &Journal, cursor: u64) -> Result<()> {
            \(code("entry"))
                Ok(())
            }
            ```

            | Check | Before | After |
            | --- | --- | --- |
            | ingest | 23 µs | 21 µs |
            | fan-out | 9 ms | 6 ms |
            """
    }

    // MARK: - Measuring

    /// One case: what `act` cost the main thread until the chat drew.
    private func measure(
        _ name: String, _ meter: MainThreadMeter, sample: Int = 0, act: () -> Void,
        settled: () -> Bool
    ) async throws -> Measured {
        try await quiet(meter)
        Intervals.reset()
        meter.start()
        let began = Date()
        act()
        let acted = Date()
        try await until(name, within: 60, settled)
        // Settled once the main thread has done no real work for a while.
        try await quiet(meter)
        let span = meter.stop()
        return Measured(
            name: name, sample: sample, act: acted.timeIntervalSince(began), span: span,
            tallies: Intervals.tallies)
    }

    /// Waits until the main thread has gone a third of a second without a
    /// stretch of work longer than a few milliseconds.
    private func quiet(_ meter: MainThreadMeter) async throws {
        let deadline = Date().addingTimeInterval(30)
        while Date() < deadline {
            try await Task.sleep(for: .milliseconds(50))
            if meter.quietFor >= 0.35 { return }
        }
        throw Waited(what: "the main thread going quiet")
    }

    /// From the newest row up through the history, a step a frame, until no
    /// older rows are left and the top is reached, or the steps run out.
    private func scrollUp(_ stage: Stage, model: AppModel, meter: MainThreadMeter) async throws -> Measured {
        let chat = try XCTUnwrap(model.chat)
        let scroll = try XCTUnwrap(Self.feed(in: stage.window.contentView), "no scrolling feed")
        let startRows = chat.ids.count
        Intervals.reset()
        meter.start()
        let began = Date()
        var steps = 0
        var pages = 0
        var fetching = false
        var stuck = 0
        var held = startRows
        var dark = 0
        while steps < 1500 {
            let clip = scroll.contentView
            let y = clip.bounds.origin.y
            let top = -scroll.contentInsets.top
            if y <= top + 1 && chat.frame?.hasOlder != true && chat.olderNotice == nil { break }
            var next = max(top, y - 120)
            // At the top with older rows still to come and none asked for:
            // a reader scrolls down a little and up again to have them.
            if y <= top + 1 && chat.olderNotice == nil && !fetching {
                stuck += 1
                next = top + 400
            }
            // As the person's wheel: a move the list makes itself says
            // nothing about where the reader is, so it would not leave the
            // bottom.
            ReaderWheel.scroll(scroll, up: y - next)
            if ProcessInfo.processInfo.environment["AMUX_MAC_PERF_PHOTOS"] != nil {
                dark += Self.darkBands(in: stage.window, over: scroll)
            }
            try await Task.sleep(for: .milliseconds(16))
            steps += 1
            fetching = chat.olderNotice != nil
            if chat.ids.count > held {
                pages += 1
                held = chat.ids.count
            }
        }
        try await quiet(meter)
        let span = meter.stop()
        var measured = Measured(
            name: "scroll up to the top", sample: 0, act: 0, span: span, tallies: Intervals.tallies)
        measured.note =
            "\(steps) steps of 120 pt in \(String(format: "%.1f", Date().timeIntervalSince(began))) s, "
            + "\(pages) pages, \(startRows) → \(chat.ids.count) rows, stuck at the top \(stuck) times"
        if ProcessInfo.processInfo.environment["AMUX_MAC_PERF_PHOTOS"] != nil {
            measured.note += ", \(dark) frames with a dark band"
        }
        return measured
    }

    /// Photographs the window and says whether the feed shows a dark band
    /// (a run of near-black pixels across at least 200 points), which on a
    /// light window no row draws: what a row flashing black would show.
    private static func darkBands(in window: NSWindow, over scroll: NSScrollView) -> Int {
        let photograph = unsafeBitCast(
            dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"),
            to: (@convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?).self)
        guard let image = photograph(.null, 1 << 3, UInt32(window.windowNumber), 1 << 0 | 1 << 3)?
            .takeRetainedValue(),
            let data = image.dataProvider?.data, let bytes = CFDataGetBytePtr(data)
        else { return 0 }
        let scale = CGFloat(image.width) / window.frame.width
        let inWindow = scroll.convert(scroll.bounds, to: nil)
        let x0 = Int(inWindow.minX * scale), x1 = Int(inWindow.maxX * scale)
        let y0 = Int((window.frame.height - inWindow.maxY) * scale), y1 = Int((window.frame.height - inWindow.minY) * scale)
        let run = Int(200 * scale)
        let stride = image.bytesPerRow, step = image.bitsPerPixel / 8
        for y in max(0, y0)..<min(image.height, y1) {
            var length = 0
            for x in max(0, x0)..<min(image.width, x1) {
                let p = bytes + y * stride + x * step
                if Int(p[0]) + Int(p[1]) + Int(p[2]) < 90 { length += 1 } else { length = 0 }
                if length >= run { return 1 }
            }
        }
        return 0
    }

    /// The tallest scrolling view under `view`: the chat's feed.
    static func feed(in view: NSView?) -> NSScrollView? {
        guard let view else { return nil }
        var found: [NSScrollView] = []
        func walk(_ view: NSView) {
            if let scroll = view as? NSScrollView, scroll.hasVerticalScroller || scroll.documentView != nil {
                found.append(scroll)
            }
            view.subviews.forEach(walk)
        }
        walk(view)
        return found.max { ($0.documentView?.frame.height ?? 0) < ($1.documentView?.frame.height ?? 0) }
    }

    private func photograph(_ stage: Stage, to file: URL) async throws {
        let window = stage.window
        let photograph = unsafeBitCast(
            dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"),
            to: (@convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?).self)
        guard let image = photograph(.null, 1 << 3, UInt32(window.windowNumber), 1 << 0 | 1 << 3)?
            .takeRetainedValue()
        else { return }
        try NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: file)
    }

    private func until(_ what: String, within seconds: TimeInterval = 30, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        if ProcessInfo.processInfo.environment["AMUX_MAC_PERF_TRACE"] != nil { print("waiting for \(what)") }
        while !check() {
            if Date() > deadline { throw Waited(what: what) }
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    private struct Waited: LocalizedError {
        let what: String
        var errorDescription: String? { "never saw \(what)" }
    }
}

/// The main thread's run loop, watched: each pass from waking to waiting
/// again is a stretch of work the main thread did without coming back.
@MainActor
final class MainThreadMeter {
    /// Each stretch of work since `start`: when it began, how long it ran.
    private(set) var stretches: [(at: TimeInterval, seconds: TimeInterval)] = []
    private var allBusy: TimeInterval = 0
    private var cpuStart: TimeInterval = 0
    private var woke: TimeInterval?
    private var lastWork: TimeInterval = 0
    private var began: TimeInterval = 0
    private var observer: CFRunLoopObserver?
    /// Shorter stretches are the run loop's own housekeeping and the
    /// test's polling, not counted toward `quietFor` / `settled`.
    static let work: TimeInterval = 0.004

    init() {
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.afterWaiting.rawValue | CFRunLoopActivity.beforeWaiting.rawValue, true, 0
        ) { [weak self] _, activity in
            MainActor.assumeIsolated { self?.observe(activity) }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
        lastWork = Self.now
    }

    static var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    static func threadCpuSeconds() -> TimeInterval {
        var info = thread_basic_info()
        var count = mach_msg_type_number_t(
            MemoryLayout<thread_basic_info_data_t>.size / MemoryLayout<integer_t>.size)
        let read = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                thread_info(mach_thread_self(), thread_flavor_t(THREAD_BASIC_INFO), $0, &count)
            }
        }
        guard read == KERN_SUCCESS else { return 0 }
        let user = Double(info.user_time.seconds) + Double(info.user_time.microseconds) / 1e6
        let system = Double(info.system_time.seconds) + Double(info.system_time.microseconds) / 1e6
        return user + system
    }

    private func observe(_ activity: CFRunLoopActivity) {
        let now = Self.now
        if activity == .afterWaiting {
            woke = now
        } else if let woke {
            let seconds = now - woke
            allBusy += seconds
            if seconds >= Self.work {
                lastWork = now
                stretches.append((woke - began, seconds))
            }
            self.woke = nil
        }
    }

    /// How long since the main thread last did real work.
    var quietFor: TimeInterval { Self.now - lastWork }

    func start() {
        stretches = []
        allBusy = 0
        cpuStart = Self.threadCpuSeconds()
        began = Self.now
    }

    func stop() -> Span {
        let stretches = self.stretches
        let settled = stretches.last.map { $0.at + $0.seconds } ?? 0
        let cpu = max(0, Self.threadCpuSeconds() - cpuStart)
        return Span(
            settled: settled, longest: stretches.map(\.seconds).max() ?? 0,
            busy: stretches.reduce(0) { $0 + $1.seconds },
            allBusy: allBusy,
            cpuSeconds: cpu,
            missed: stretches.reduce(0) { $0 + max(0, $1.seconds - 1.0 / 60) },
            hitches: stretches.filter { $0.seconds > 0.05 }.count,
            over: stretches.filter { $0.seconds > 1.0 / 60 }.count)
    }

    struct Span {
        /// From the act to the end of the last stretch of work.
        var settled: TimeInterval
        /// The longest the main thread was away from its run loop.
        var longest: TimeInterval
        /// Work stretches >= 4 ms together.
        var busy: TimeInterval
        /// Every run-loop pass summed without the 4 ms floor.
        var allBusy: TimeInterval
        /// True main-thread user+system CPU seconds (`THREAD_BASIC_INFO`).
        var cpuSeconds: TimeInterval
        /// Frame time missed: each stretch's time past one 60 Hz frame.
        var missed: TimeInterval
        /// Stretches longer than 50 ms.
        var hitches: Int
        /// Stretches longer than one 60 Hz frame: each held back at least
        /// one frame.
        var over: Int
    }
}

struct Measured {
    let name: String
    let sample: Int
    /// How long the act itself held the main thread before returning.
    let act: TimeInterval
    let span: MainThreadMeter.Span
    let tallies: [Intervals.Name: Intervals.Tally]
    var note = ""
}

struct Report {
    private(set) var measured: [Measured] = []

    mutating func add(_ one: Measured) { measured.append(one) }

    private static func ms(_ seconds: TimeInterval) -> String { String(format: "%.0f", seconds * 1000) }

    /// One line per case, the median over its samples, then each sample.
    var text: String {
        var lines = [
            "| case | settled ms | longest ms | busy ms | missed ms | >50 ms | act ms | cell reads (main ms) | row reads | deltas (ms) | open ms |",
            "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
        ]
        var names: [String] = []
        for one in measured where !names.contains(one.name) { names.append(one.name) }
        for name in names {
            let all = measured.filter { $0.name == name }
            let median = { (key: (Measured) -> Double) -> Double in
                let sorted = all.map(key).sorted()
                return sorted[sorted.count / 2]
            }
            let mid = all.sorted { $0.span.settled < $1.span.settled }[all.count / 2]
            let cells = mid.tallies[.cellRead]
            let rows = mid.tallies[.rowsRead]
            let deltas = mid.tallies[.deltaApply]
            let open = mid.tallies[.chatOpen]
            lines.append(
                "| \(name)\(all.count > 1 ? " (median of \(all.count))" : "") | \(Self.ms(median { $0.span.settled })) | "
                    + "\(Self.ms(median { $0.span.longest })) | \(Self.ms(median { $0.span.busy })) | "
                    + "\(Self.ms(median { $0.span.missed })) | \(mid.span.hitches) | \(Self.ms(median { $0.act })) | "
                    + "\(cells?.count ?? 0) (\(Self.ms(cells?.secondsOnMain ?? 0))) | \(rows?.count ?? 0) | "
                    + "\(deltas?.count ?? 0) (\(Self.ms(deltas?.seconds ?? 0))) | \(Self.ms(open?.seconds ?? 0)) |")
            if !mid.note.isEmpty { lines.append("|  ↳ \(mid.note) | | | | | | | | | | |") }
        }
        return lines.joined(separator: "\n") + "\n"
    }
}
