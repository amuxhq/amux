import AmuxAppCore
import AmuxBridge
import AmuxMacScreens
import AmuxMirror
import AmuxValues
import AppKit
import SwiftUI
import XCTest

/// One run of the Mac's chat benchmarks (docs/PERFORMANCE.md, "The chat
/// benchmarks"): the app's own core attached to a served host that already
/// holds the benchmark chats (a long one, a short one, and a copy of the long
/// one the driver streams a turn into), its window drawn past the edge of
/// every display. `testnet journey bench-mac` builds the
/// host, runs this once per run in a process of its own so every run's first
/// opens are cold, and gathers what it writes.
///
/// In order: a cold open of the long chat and of the short one, warm opens of
/// each from the third chat, switches back and forth between the two, the
/// newest folded turns of the long chat opened, the long chat paged back,
/// and thirty seconds of streaming into the third chat while the reader
/// follows the bottom. Each number is the main thread's, read from its run
/// loop: when the chat's first frame with its rows was drawn (the end of the
/// run loop pass whose Core Animation commit carried them), the longest the
/// main thread was away from its run loop, and the bytes the app read from
/// the host meanwhile.
///
/// `AMUX_BENCH_MAC` names the folder the run writes `samples.json` to;
/// without it the test is skipped. `AMUX_BENCH_SAMPLES` sets how many warm
/// opens, switches and folded turns are taken in a run (5).
@MainActor
final class ChatBench: XCTestCase {
    private var samples: [BenchSample] = []

    override func setUp() async throws {
        let visible = ProcessInfo.processInfo.environment["AMUX_BENCH_VISIBLE"] == "1"
        NSApplication.shared.setActivationPolicy(visible ? .regular : .accessory)
    }

    func testTheChatBenchmarks() async throws {
        let environment = ProcessInfo.processInfo.environment
        guard let out = environment["AMUX_BENCH_MAC"].map({ URL(filePath: $0) }) else {
            throw XCTSkip("run through `just bench-mac`, which serves the chats this measures")
        }
        let repeats = Int(environment["AMUX_BENCH_SAMPLES"] ?? "") ?? 5
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

        let app = MacApp()
        await app.start()
        let mirror = try XCTUnwrap(app.mirror, "amux was not reached")
        try await until("the served chats in the list", within: 120) {
            ["long", "short", "stream"].allSatisfy { name in
                mirror.shared.agents.contains { $0.row.card.name == name }
            }
        }
        let agent = { (name: String) throws -> AgentRow in
            try XCTUnwrap(mirror.shared.agents.first { $0.row.card.name == name })
        }
        let (long, short, stream) = (try agent("long"), try agent("short"), try agent("stream"))
        app.doing.send(.openPage(.fleet))
        let model = Opened(app: app)
        let visible = environment["AMUX_BENCH_VISIBLE"] == "1"
        let stage = Stage(
            DeskWindow(app: app).environment(\.desk, app.doing), size: CGSize(width: 1280, height: 860))
        defer { stage.close() }
        stage.window.appearance = NSAppearance(named: .aqua)
        if visible {
            stage.window.center()
            stage.window.makeKeyAndOrderFront(nil)
            NSApplication.shared.activate()
        } else {
            stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
            stage.window.orderBack(nil)
        }
        defer { stage.window.orderOut(nil) }
        let meter = MainThreadMeter()
        try await Task.sleep(for: .milliseconds(800))
        try await quiet(meter)

        // 0. Cold non-chat pages: Usage, Devices, New Agent.
        try await openPage(
            "open cold usage", meter: meter,
            trigger: { app.doing.send(.openPage(.usage)) },
            ready: { mirror.frame.rail == .usage && mirror.shared.pages.usage?.loading == false })
        try await openPage(
            "open cold devices", meter: meter,
            trigger: { app.doing.send(.openPage(.devices)) },
            ready: { mirror.frame.rail == .devices && mirror.shared.pages.devices != nil })
        try await openPage(
            "open cold new agent", meter: meter,
            trigger: { app.doing.send(.openPage(.newAgent)) },
            ready: { mirror.frame.rail == .agents && mirror.frame.chat == nil && mirror.shared.pages.newAgent != nil })

        // 1. Opening: each chat cold, then warm from the third chat.
        try await open(long, "open cold long", model, meter, recordFootprint: true)
        try await open(short, "open cold short", model, meter)
        for _ in 0..<repeats {
            try await visit(stream, model, meter)
            try await open(long, "open warm long", model, meter)
            try await visit(stream, model, meter)
            try await open(short, "open warm short", model, meter)
        }

        // 2. Switching between the two, both ways.
        for _ in 0..<repeats {
            try await open(long, "switch short to long", model, meter, bytes: false)
            try await open(short, "switch long to short", model, meter, bytes: false)
        }

        // 2b. Clicking around across all top-level pages (warm).
        try await visit(long, model, meter)
        for _ in 0..<repeats {
            try await openPage(
                "page chat to usage", meter: meter,
                trigger: { app.doing.send(.openPage(.usage)) },
                ready: { mirror.frame.rail == .usage && mirror.shared.pages.usage?.loading == false })
            try await openPage(
                "page usage to devices", meter: meter,
                trigger: { app.doing.send(.openPage(.devices)) },
                ready: { mirror.frame.rail == .devices && mirror.shared.pages.devices != nil })
            try await openPage(
                "page devices to new agent", meter: meter,
                trigger: { app.doing.send(.openPage(.newAgent)) },
                ready: { mirror.frame.rail == .agents && mirror.frame.chat == nil && mirror.shared.pages.newAgent != nil })
            try await open(long, "page new agent to chat", model, meter, bytes: false)
        }

        // 5. The long chat's newest folded turns, opened one at a time.
        try await visit(long, model, meter)
        try await openFoldedTurns(model, meter, count: repeats)

        // 4. Back through the long chat's history.
        try await visit(long, model, meter)
        try await scrollBack(stage, model, meter, pages: 20)

        // Idle: five seconds with the long chat open at rest.
        try await visit(long, model, meter)
        try await idleOpen(meter, seconds: 5)

        // 3. Streaming into the third chat while the reader follows.
        try await visit(stream, model, meter)
        try await streaming(model, meter, cue: out)

        let data = try JSONEncoder().encode(samples)
        try data.write(to: out.appending(path: "samples.json"))
        try await photograph(stage, to: out.appending(path: "stream.png"))
    }

    // MARK: - Cases

    /// Opens `agent`'s chat and measures it to its first drawn frame with
    /// rows, the longest stretch until the main thread went quiet, and (with
    /// `bytes`) the bytes read from the host over the same time.
    private func open(
        _ agent: AgentRow, _ name: String, _ model: Opened, _ meter: MainThreadMeter,
        bytes counted: Bool = true, recordFootprint: Bool = false
    ) async throws {
        try await quiet(meter)
        let bytes = bytesReceived()
        let drawn = FirstFrame {
            model.shows(agent) && (model.feed?.documentView?.subviews.isEmpty == false)
        }
        meter.start()
        let began = MainThreadMeter.now
        model.open(agent)
        try await until("\(name) drawn", within: 120) { drawn.at != nil }
        try await quiet(meter)
        let span = meter.stop()
        drawn.stop()
        let first = (drawn.at ?? began) - began
        add(name, "time to drawn frame", "ms", first * 1000)
        add(name, "longest main-thread stretch", "ms", span.longest * 1000)
        add(name, "settled", "ms", span.settled * 1000)
        if counted {
            add(name, "bytes received", "bytes", Double(bytesReceived() - bytes))
        }
        if recordFootprint {
            add(name, "memory footprint", "MiB", Footprint.megabytes())
        }
    }

    /// Switches to a non-chat page (Usage, Devices, New Agent) and measures
    /// time to first drawn frame with its content, longest main-thread stretch,
    /// and settled time.
    private func openPage(
        _ name: String, meter: MainThreadMeter,
        trigger: @MainActor () -> Void, ready: @escaping @MainActor () -> Bool
    ) async throws {
        try await quiet(meter)
        let bytes = bytesReceived()
        let drawn = FirstFrame(ready)
        meter.start()
        let began = MainThreadMeter.now
        trigger()
        try await until("\(name) drawn", within: 120) { drawn.at != nil }
        try await quiet(meter)
        let span = meter.stop()
        drawn.stop()
        let first = (drawn.at ?? began) - began
        add(name, "time to drawn frame", "ms", first * 1000)
        add(name, "longest main-thread stretch", "ms", span.longest * 1000)
        add(name, "settled", "ms", span.settled * 1000)
        add(name, "bytes received", "bytes", Double(bytesReceived() - bytes))
    }

    /// Goes to a chat without measuring, as the step before a measured one.
    private func visit(_ agent: AgentRow, _ model: Opened, _ meter: MainThreadMeter) async throws {
        model.open(agent)
        try await until("the chat shown", within: 120) { model.shows(agent) }
        try await quiet(meter)
    }

    /// Opens the newest finished turns that are folded, one at a time, and
    /// measures each to the first frame drawn with all its work; each is
    /// folded again before the next.
    private func openFoldedTurns(_ model: Opened, _ meter: MainThreadMeter, count: Int) async throws {
        let chat = try XCTUnwrap(model.chat)
        var opened: [UInt64] = []
        func line(_ id: String) -> TurnLine? {
            if case .turnLine(let line)? = chat.row(id)?.kind { return line }
            return nil
        }
        for _ in 0..<count {
            guard let folded = chat.ids.reversed().lazy.compactMap(line)
                .first(where: { !$0.open && !opened.contains($0.turn) })
            else { break }
            opened.append(folded.turn)
            let id = "turn-line:\(folded.turn)"
            try await quiet(meter)
            // Open, and every page of its work spliced in under it.
            let drawn = FirstFrame { line(id).map { $0.open && !$0.loading } ?? false }
            meter.start()
            let began = MainThreadMeter.now
            chat.toggleTurn(folded.turn, at: id)
            try await until("the turn's work drawn", within: 60) { drawn.at != nil }
            try await quiet(meter)
            let span = meter.stop()
            drawn.stop()
            add("open folded long", "time to rows drawn", "ms", ((drawn.at ?? began) - began) * 1000)
            add("open folded long", "longest main-thread stretch", "ms", span.longest * 1000)
            if let shut = line(id) { chat.toggleTurn(shut.turn, at: id) }
            try await quiet(meter)
        }
        add("open folded long", "opened", "count", Double(opened.count))
    }

    /// From the newest row up, a page at a time: the reader's wheel takes
    /// the feed to the top, and each page is timed from there to the first
    /// frame drawn with its rows, until `pages` have landed or the chat's
    /// start is reached.
    private func scrollBack(_ stage: Stage, _ model: Opened, _ meter: MainThreadMeter, pages: Int) async throws {
        let chat = try XCTUnwrap(model.chat)
        let scroll = try XCTUnwrap(model.feed, "no feed on screen")
        let bytesBefore = bytesReceived()
        var perPage: [Double] = []
        var longest: Double = 0
        var overBudget = 0
        var landed = 0
        while landed < pages {
            try await quiet(meter)
            let held = chat.ids.count
            let drawn = FirstFrame { chat.ids.count > held }
            meter.start()
            let began = MainThreadMeter.now
            // A reader's flick up: wheel ticks until the top is in view.
            var ticks = 0
            while drawn.at == nil, ticks < 400 {
                let clip = scroll.contentView
                let top = -scroll.contentInsets.top
                let y = clip.bounds.origin.y
                if y > top + 1 { ReaderWheel.scroll(scroll, up: min(2000, y - top)) }
                try await Task.sleep(for: .milliseconds(16))
                ticks += 1
            }
            guard drawn.at != nil else { break }
            try await quiet(meter)
            let span = meter.stop()
            drawn.stop()
            landed += 1
            perPage.append(((drawn.at ?? began) - began) * 1000)
            longest = max(longest, span.longest)
            overBudget += span.over
        }
        let name = "scroll back long"
        add(name, "pages", "count", Double(landed))
        add(name, "time per page", "ms", median(perPage))
        add(name, "slowest page", "ms", perPage.max() ?? 0)
        add(name, "longest main-thread stretch", "ms", longest * 1000)
        add(name, "frames over budget", "count", Double(overBudget))
        add(name, "bytes received", "bytes", Double(bytesReceived() - bytesBefore))
        add(name, "reached the start", "count", landed < pages ? 1 : 0)
    }

    /// Five seconds with the long chat open at rest: measures idle main-thread
    /// CPU and run-loop work when nothing is arriving.
    private func idleOpen(_ meter: MainThreadMeter, seconds: Double) async throws {
        try await quiet(meter)
        meter.start()
        let began = MainThreadMeter.now
        try await Task.sleep(for: .seconds(seconds))
        let span = meter.stop()
        let elapsed = max(MainThreadMeter.now - began, 0.001)
        let name = "idle open long"
        add(name, "main-thread CPU", "%", span.cpuSeconds / elapsed * 100)
        add(name, "main-thread busy", "ms/s", span.allBusy / elapsed * 1000)
        add(name, "frames over budget", "count", Double(span.over))
    }

    /// Thirty seconds of arrivals into the streaming chat, the reader at the
    /// bottom. The driver sends the streaming turn when the cue file
    /// appears, so the meter is already running when the first item lands.
    private func streaming(_ model: Opened, _ meter: MainThreadMeter, cue out: URL) async throws {
        let chat = try XCTUnwrap(model.chat)
        chat.jumpToNewest()
        try await quiet(meter)
        let memory = Footprint.megabytes()
        let bytes = bytesReceived()
        let revision = chat.revision
        meter.start()
        let began = MainThreadMeter.now
        try Data().write(to: out.appending(path: "cue-stream"))
        try await Task.sleep(for: .seconds(30))
        let span = meter.stop()
        let seconds = max(MainThreadMeter.now - began, 0.001)
        let afterMemory = Footprint.megabytes()
        let name = "stream into long"
        add(name, "main-thread CPU", "%", span.cpuSeconds / seconds * 100)
        add(name, "main-thread busy", "ms/s", span.allBusy / seconds * 1000)
        add(name, "frames over budget", "count", Double(span.over))
        add(name, "longest main-thread stretch", "ms", span.longest * 1000)
        add(name, "memory growth", "MiB", afterMemory - memory)
        add(name, "memory footprint", "MiB", afterMemory)
        add(name, "bytes received", "bytes", Double(bytesReceived() - bytes))
        add(name, "revisions", "count", Double(chat.revision - revision))
        XCTAssertTrue(chat.following, "the reader stayed at the bottom")
    }

    // MARK: - Samples

    private func add(_ name: String, _ metric: String, _ unit: String, _ value: Double) {
        samples.append(BenchSample(case: name, metric: metric, unit: unit, value: value))
    }

    // MARK: - Waiting

    /// Until the main thread has gone a third of a second without a stretch
    /// of work.
    private func quiet(_ meter: MainThreadMeter) async throws {
        let deadline = Date().addingTimeInterval(30)
        while Date() < deadline {
            try await Task.sleep(for: .milliseconds(50))
            if meter.quietFor >= 0.35 { return }
        }
        throw NeverSaw("the main thread going quiet")
    }

    private func until(_ what: String, within seconds: TimeInterval = 30, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !check() {
            if Date() > deadline { throw NeverSaw(what) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private func photograph(_ stage: Stage, to file: URL) async throws {
        let photograph = unsafeBitCast(
            dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"),
            to: (@convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?).self)
        guard let image = photograph(.null, 1 << 3, UInt32(stage.window.windowNumber), 1 << 0 | 1 << 3)?
            .takeRetainedValue()
        else { return }
        try NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: file)
    }
}

/// The chat the window shows, as the benchmark reaches it: opened as the
/// person opens one from its row, read through the chat the feed draws.
@MainActor
private struct Opened {
    let app: MacApp

    func open(_ agent: AgentRow) { app.doing.press(agent.menu.open) }

    /// Its chat is in the middle with rows.
    func shows(_ agent: AgentRow) -> Bool {
        guard let chat = app.mirror?.chat else { return false }
        return chat.id.agent == agent.row.card.agent && !chat.rows.isEmpty
    }

    var chat: CoreChat? { app.mirror?.chat.map { app.feeds.kept($0, desk: app.doing).chat } }
    var feed: ChatFeedView? { app.mirror?.chat.map { app.feeds.kept($0, desk: app.doing).feed } }
}

/// One number, as the driver gathers them across runs; the driver takes
/// the median of a metric measured several times in a run.
struct BenchSample: Codable {
    let `case`: String
    let metric: String
    let unit: String
    let value: Double
}

private func median(_ values: [Double]) -> Double {
    let sorted = values.sorted()
    guard !sorted.isEmpty else { return 0 }
    let middle = sorted.count / 2
    return sorted.count % 2 == 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2
}

/// When something first held at the end of a run loop pass: the observer
/// runs after Core Animation's commit in the same pass, so the first pass
/// it sees `check` hold in is the frame that drew it.
@MainActor
final class FirstFrame {
    private(set) var at: TimeInterval?
    private var observer: CFRunLoopObserver?

    init(_ check: @escaping @MainActor () -> Bool) {
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.beforeWaiting.rawValue, true, CFIndex.max
        ) { [weak self] _, _ in
            MainActor.assumeIsolated {
                guard let self, self.at == nil, check() else { return }
                self.at = MainThreadMeter.now
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
    }

    func stop() {
        if let observer { CFRunLoopObserverInvalidate(observer) }
        observer = nil
    }
}

/// What the process is holding, as the system accounts for it.
enum Footprint {
    static func megabytes() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(
            MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let read = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        guard read == KERN_SUCCESS else { return 0 }
        return Double(info.phys_footprint) / 1_048_576
    }
}
