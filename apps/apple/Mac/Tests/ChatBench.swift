import AmuxCore
import AmuxMacScreens
import AmuxValues
import AppKit
import SwiftUI
import XCTest

/// One run of the Mac's chat benchmarks (docs/PERFORMANCE.md, "The chat
/// benchmarks"): the app's own model attached to a served host that already
/// holds a long chat, a short one and one still streaming, its window drawn
/// past the edge of every display. `testnet journey bench-mac` builds the
/// host, runs this once per run in a process of its own so every run's first
/// opens are cold, and gathers what it writes.
///
/// In order: a cold open of the long chat and of the short one, warm opens of
/// each from a third chat, switches back and forth between the two, the
/// newest folded turns of the long chat opened, the long chat paged back,
/// and thirty seconds of streaming into the live chat while the reader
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
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    func testTheChatBenchmarks() async throws {
        let environment = ProcessInfo.processInfo.environment
        guard let out = environment["AMUX_BENCH_MAC"].map({ URL(filePath: $0) }) else {
            throw XCTSkip("run through `just bench-mac`, which serves the chats this measures")
        }
        let repeats = Int(environment["AMUX_BENCH_SAMPLES"] ?? "") ?? 5
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

        let model = AppModel()
        await model.start()
        try await until("the served chats in the fleet", within: 120) {
            ["long", "short", "stream"].allSatisfy { name in
                model.stores?.fleet.rows.contains { $0.name == name } ?? false
            }
        }
        let agent = { (name: String) throws -> AgentKey in
            try XCTUnwrap(model.stores?.fleet.rows.first { $0.name == name }?.id)
        }
        let (long, short, stream) = (try agent("long"), try agent("short"), try agent("stream"))
        model.setup?.close()
        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1280, height: 860))
        defer { stage.close() }
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        stage.window.appearance = NSAppearance(named: .aqua)
        stage.window.orderBack(nil)
        defer { stage.window.orderOut(nil) }
        let meter = MainThreadMeter()
        try await Task.sleep(for: .milliseconds(800))
        try await quiet(meter)

        // 1. Opening: each chat cold, then warm from the third chat.
        try await open(long, "cold long", model, meter)
        try await open(short, "cold short", model, meter)
        for _ in 0..<repeats {
            try await visit(stream, model, meter)
            try await open(long, "warm long", model, meter)
            try await visit(stream, model, meter)
            try await open(short, "warm short", model, meter)
        }

        // 2. Switching between the two, both ways.
        for _ in 0..<repeats {
            try await open(long, "to long", model, meter, case: "switch")
            try await open(short, "to short", model, meter, case: "switch")
        }

        // 5. The long chat's newest folded turns, opened one at a time.
        try await visit(long, model, meter)
        try await openFoldedTurns(model, meter, count: repeats)

        // 4. Back through the long chat's history.
        try await visit(long, model, meter)
        try await scrollBack(stage, model, meter, pages: 20)

        // 3. Streaming into the live turn while the reader follows.
        try await visit(stream, model, meter)
        try await streaming(model, meter, cue: out)

        let data = try JSONEncoder().encode(reduced())
        try data.write(to: out.appending(path: "samples.json"))
        try await photograph(stage, to: out.appending(path: "stream.png"))
    }

    // MARK: - Cases

    /// Opens `agent`'s chat and measures it to its first drawn frame with
    /// rows, the longest stretch until the main thread went quiet, and the
    /// bytes read from the host over the same time.
    private func open(
        _ agent: AgentKey, _ variant: String, _ model: AppModel, _ meter: MainThreadMeter,
        case name: String = "open"
    ) async throws {
        try await quiet(meter)
        let bytes = Bridge.bytesReceived
        let drawn = FirstFrame {
            model.chat?.frame?.agent == agent && model.chat?.ids.isEmpty == false
                && (model.feed?.documentView?.subviews.isEmpty == false)
        }
        meter.start()
        let began = MainThreadMeter.now
        model.openChat(agent)
        try await until("\(variant) drawn", within: 120) { drawn.at != nil }
        try await quiet(meter)
        let span = meter.stop()
        drawn.stop()
        let first = (drawn.at ?? began) - began
        add(name, variant, "first frame", "ms", first * 1000)
        add(name, variant, "longest stretch", "ms", span.longest * 1000)
        add(name, variant, "settled", "ms", span.settled * 1000)
        if name == "open" {
            add(name, variant, "bytes received", "KB", Double(Bridge.bytesReceived - bytes) / 1024)
        }
    }

    /// Goes to a chat without measuring, as the step before a measured one.
    private func visit(_ agent: AgentKey, _ model: AppModel, _ meter: MainThreadMeter) async throws {
        model.openChat(agent)
        try await until("the chat shown", within: 120) {
            model.chat?.frame?.agent == agent && model.chat?.ids.isEmpty == false
        }
        try await quiet(meter)
    }

    /// Opens the newest finished turns that are folded, one at a time, and
    /// measures each to the first frame drawn with its work; each is folded
    /// again before the next.
    private func openFoldedTurns(_ model: AppModel, _ meter: MainThreadMeter, count: Int) async throws {
        let chat = try XCTUnwrap(model.chat)
        var opened: [String] = []
        for _ in 0..<count {
            let place = chat.ids.reversed().lazy.compactMap { chat.row($0)?.turn }
                .first { place in
                    if case .prompt(let worked) = place.part { return worked != nil && !place.open && !opened.contains(place.end) }
                    return false
                }
            guard let place else { break }
            opened.append(place.end)
            try await quiet(meter)
            let drawn = FirstFrame {
                chat.ids.contains { id in
                    guard let turn = chat.row(id)?.turn else { return false }
                    return turn.end == place.end && turn.part == .work && turn.open
                }
            }
            meter.start()
            let began = MainThreadMeter.now
            chat.toggleTurn(place)
            try await until("the turn's work drawn", within: 60) { drawn.at != nil }
            try await quiet(meter)
            let span = meter.stop()
            drawn.stop()
            add("expand", "folded turn, long", "rows drawn", "ms", ((drawn.at ?? began) - began) * 1000)
            add("expand", "folded turn, long", "longest stretch", "ms", span.longest * 1000)
            if let shut = chat.ids.compactMap({ chat.row($0)?.turn }).first(where: { $0.end == place.end }) {
                chat.toggleTurn(shut)
            }
            try await quiet(meter)
        }
        add("expand", "folded turn, long", "opened", "count", Double(opened.count))
    }

    /// From the newest row up, a page at a time: the reader's wheel takes
    /// the feed to the top, and each page is timed from there to the first
    /// frame drawn with its rows, until `pages` have landed or the chat's
    /// start is reached.
    private func scrollBack(_ stage: Stage, _ model: AppModel, _ meter: MainThreadMeter, pages: Int) async throws {
        let chat = try XCTUnwrap(model.chat)
        let scroll = try XCTUnwrap(model.feed, "no feed on screen")
        var perPage: [Double] = []
        var longest: Double = 0
        var landed = 0
        while landed < pages, chat.frame?.hasOlder == true {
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
        }
        add("scroll", "long, up to 20 pages", "pages", "count", Double(landed))
        add("scroll", "long, up to 20 pages", "per page", "ms", median(perPage))
        add("scroll", "long, up to 20 pages", "slowest page", "ms", perPage.max() ?? 0)
        add("scroll", "long, up to 20 pages", "longest stretch", "ms", longest * 1000)
        add("scroll", "long, up to 20 pages", "reached the start", "count", chat.frame?.hasOlder == true ? 0 : 1)
    }

    /// Thirty seconds of arrivals into the live chat, the reader at the
    /// bottom. The driver opens the stretch's gate when the cue file
    /// appears, so the meter is already running when the first item lands.
    private func streaming(_ model: AppModel, _ meter: MainThreadMeter, cue out: URL) async throws {
        let chat = try XCTUnwrap(model.chat)
        chat.jumpToNewest()
        try await quiet(meter)
        let memory = Footprint.megabytes()
        let bytes = Bridge.bytesReceived
        let revision = chat.revision
        meter.start()
        let began = MainThreadMeter.now
        try Data().write(to: out.appending(path: "cue-stream"))
        try await Task.sleep(for: .seconds(30))
        let span = meter.stop()
        let seconds = MainThreadMeter.now - began
        let variant = "live turn, 30 s"
        add("stream", variant, "busy", "ms/s", span.busy / seconds * 1000)
        add("stream", variant, "frames over budget", "count", Double(span.over))
        add("stream", variant, "longest stretch", "ms", span.longest * 1000)
        add("stream", variant, "memory growth", "MB", Footprint.megabytes() - memory)
        add("stream", variant, "bytes received", "KB", Double(Bridge.bytesReceived - bytes) / 1024)
        add("stream", variant, "revisions", "count", Double(chat.revision - revision))
        XCTAssertTrue(chat.following, "the reader stayed at the bottom")
    }

    // MARK: - Samples

    private func add(_ name: String, _ variant: String, _ metric: String, _ unit: String, _ value: Double) {
        samples.append(BenchSample(case: name, variant: variant, metric: metric, unit: unit, value: value))
    }

    /// A run's samples, each metric taken several times in the run reduced
    /// to its median.
    private func reduced() -> [BenchSample] {
        var order: [String] = []
        var grouped: [String: [BenchSample]] = [:]
        for sample in samples {
            let key = "\(sample.case)|\(sample.variant)|\(sample.metric)"
            if grouped[key] == nil { order.append(key) }
            grouped[key, default: []].append(sample)
        }
        return order.map { key in
            let all = grouped[key]!
            var one = all[0]
            one.value = median(all.map(\.value))
            return one
        }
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
        throw Waited(what: "the main thread going quiet")
    }

    private func until(_ what: String, within seconds: TimeInterval = 30, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !check() {
            if Date() > deadline { throw Waited(what: what) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private struct Waited: LocalizedError {
        let what: String
        var errorDescription: String? { "never saw \(what)" }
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

/// One number, as the driver gathers them across runs.
struct BenchSample: Codable {
    let `case`: String
    let variant: String
    let metric: String
    let unit: String
    var value: Double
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
