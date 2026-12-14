import AmuxCore
import AmuxShell
import Foundation
import QuartzCore
import UIKit

/// The chat benchmarks' steps on the phone (docs/PERFORMANCE.md, "The chat
/// benchmarks"), each timed inside the app as a person would feel it: from
/// the act to the end of the run loop pass whose Core Animation commit first
/// carried what it brought on screen, and the longest the main thread was
/// away from its run loop until it went quiet. `testnet journey bench-phone`
/// strings them together and keeps the numbers.
extension DoorHost {
    func bench(_ action: String, agent: String?, count: Int?, seconds: Double?) async -> DoorReply {
        guard let composition, let stores else { return .error("the app has not started") }
        let meter = BenchMeter.shared
        switch action {
        case "home":
            composition.router.openFleet()
            await meter.quiet()
            return .benchmark([:])
        case "open":
            guard let named = agent,
                  let row = stores.fleet.rows.first(where: { $0.name == named || "\($0.id)" == named })
            else { return .error("no agent named \(agent ?? "")") }
            return await open(row.id, composition: composition, stores: stores, meter: meter)
        case "switch":
            // A phone switches chats as a person does: back to home, then
            // the other chat's row. The longest stretch covers both; the
            // first frame is the opening's.
            guard let named = agent,
                  let row = stores.fleet.rows.first(where: { $0.name == named || "\($0.id)" == named })
            else { return .error("no agent named \(agent ?? "")") }
            await meter.quiet()
            meter.start()
            composition.router.openFleet()
            await meter.quiet()
            let back = meter.stop()
            guard case .benchmark(var values) = await open(
                row.id, composition: composition, stores: stores, meter: meter)
            else { return .error("the switch never drew the other chat") }
            values["longest main-thread stretch"] = max(
                values["longest main-thread stretch"] ?? 0, back.longest * 1000)
            values["bytes received"] = nil
            return .benchmark(values)
        case "expand":
            return await expand(count: count ?? 5, stores: stores, meter: meter)
        case "scroll":
            return await scroll(pages: count ?? 20, stores: stores, meter: meter)
        case "idle":
            return await idle(seconds: seconds ?? 5, meter: meter)
        case "watch":
            return await watch(seconds: seconds ?? 30, stores: stores, meter: meter)
        default:
            return .error("no bench step named \(action)")
        }
    }

    /// The chat page on show and its model.
    private func shown(_ stores: StoreBundle) -> (AgentKey, ChatModel)? {
        guard case .conversation(let agent)? = composition?.router.top,
              let model = try? stores.chat(agent)
        else { return nil }
        return (agent, model)
    }

    /// A push from home, as a person's tap on the agent's row does; measured
    /// to the first frame drawn with the page's rows.
    private func open(
        _ agent: AgentKey, composition: Composition, stores: StoreBundle, meter: BenchMeter
    ) async -> DoorReply {
        await meter.quiet()
        // What each list on show drew before the act. The page's list is
        // one drawing the chat's rows that did not before: a new list, or
        // the list a sideways move kept, handed the other chat's rows.
        let before = BenchMeter.drawing()
        let route = String(describing: composition.router.top)
        let bytes = Bridge.bytesReceived
        let drawn = FirstFrame {
            guard case .conversation(agent)? = composition.router.top,
                  let model = try? stores.chat(agent), !model.ids.isEmpty
            else { return false }
            return BenchMeter.drawing().contains { list, drawn in
                !drawn.cells.isEmpty && abs(drawn.items - model.ids.count) <= 3 && before[list] != drawn
            }
        }
        meter.start()
        let began = BenchMeter.now
        composition.router.open(.conversation(agent))
        guard await drawn.wait(seconds: 120) else {
            _ = meter.stop()
            let rows = (try? stores.chat(agent))?.ids.count ?? -1
            let lists = BenchMeter.drawing().map { list, drawn in
                "\(drawn.cells.count) cells of \(drawn.items), before "
                    + (before[list].map { "\($0.cells.count) of \($0.items)" } ?? "none")
            }
            return .error(
                "the chat never drew its rows: on show \(String(describing: composition.router.top)) "
                    + "(before \(route)), \(rows) rows held, lists \(lists)")
        }
        await meter.quiet()
        let span = meter.stop()
        return .benchmark([
            "time to drawn frame": ((drawn.at ?? began) - began) * 1000,
            "longest main-thread stretch": span.longest * 1000,
            "settled": span.settled * 1000,
            "bytes received": Double(Bridge.bytesReceived - bytes),
            "memory footprint": Footprint.megabytes(),
        ])
    }

    /// The newest folded parts of the chat on show opened one at a time and
    /// folded again: a finished turn where the chat folds turns, otherwise a
    /// run of steps, which is all the phone folds today.
    private func expand(count: Int, stores: StoreBundle, meter: BenchMeter) async -> DoorReply {
        guard let (_, model) = shown(stores) else { return .error("no chat on show") }
        var times: [Double] = []
        var longest: Double = 0
        var opened: Set<String> = []
        var kind = "run"
        for _ in 0..<count {
            let rows = model.ids.reversed().lazy.compactMap { model.cell(for: $0).row }
            let turn = rows.lazy.compactMap { row -> TurnLine? in
                if case .turnLine(let line) = row.kind { return line }
                return nil
            }.first { !$0.open && !opened.contains("turn-line:\($0.turn)") }
            let run = rows.first { row in
                guard let run = row.run, case .folded = row.placement else { return false }
                return run.steps > 1 && !opened.contains(run.last)
            }?.run
            guard turn != nil || run != nil else { break }
            await meter.quiet()
            let drawn: FirstFrame
            let toggle: () -> Void
            let lineId = turn.map { "turn-line:\($0.turn)" }
            if let turn, let id = lineId {
                kind = "turn"
                opened.insert(id)
                // Open, and its work read: every page of it spliced in.
                drawn = FirstFrame {
                    guard case .turnLine(let line)? = model.cell(for: id).row?.kind else { return false }
                    return line.open && !line.loading
                }
                toggle = { model.toggleTurn(turn.turn, at: id) }
            } else if let run {
                opened.insert(run.last)
                // Opened, its newest step no longer draws the folded line.
                drawn = FirstFrame {
                    guard let row = model.cell(for: run.last).row else { return false }
                    if case .folded = row.placement { return false }
                    return true
                }
                toggle = { model.toggleRun(run) }
            } else { break }
            meter.start()
            let began = BenchMeter.now
            toggle()
            guard await drawn.wait(seconds: 60) else {
                _ = meter.stop()
                return .error("the folded \(kind) never opened")
            }
            await meter.quiet()
            let span = meter.stop()
            times.append(((drawn.at ?? began) - began) * 1000)
            longest = max(longest, span.longest)
            // Folded again, so the chat looks as it did for the next.
            if kind == "turn", let turn, let lineId {
                model.toggleTurn(turn.turn, at: lineId)
            } else if let run, let open = model.cell(for: run.last).row?.run {
                model.toggleRun(open)
            }
            await meter.quiet()
        }
        return .benchmark([
            "time to rows drawn": BenchMeter.median(times),
            "longest main-thread stretch": longest * 1000,
            "opened": Double(times.count),
            "folded turns": kind == "turn" ? 1 : 0,
        ])
    }

    /// The chat on show paged back from its newest rows: the list moved to
    /// its top as a reader's swipe takes it, and each page timed from there
    /// to the first frame drawn with its rows, until `pages` have landed or
    /// the start is reached.
    private func scroll(pages: Int, stores: StoreBundle, meter: BenchMeter) async -> DoorReply {
        guard let (_, model) = shown(stores) else { return .error("no chat on show") }
        guard let feed = BenchMeter.feeds().first(where: { $0.window != nil && !$0.visibleCells.isEmpty })
        else { return .error("no list on show") }
        let bytesBefore = Bridge.bytesReceived
        var times: [Double] = []
        var longest: Double = 0
        var overBudget = 0
        while times.count < pages, model.frame?.hasOlder == true {
            await meter.quiet()
            let held = model.ids.count
            let drawn = FirstFrame { model.ids.count > held }
            meter.start()
            let began = BenchMeter.now
            var moves = 0
            while drawn.at == nil, moves < 200 {
                let top = -feed.adjustedContentInset.top
                if feed.contentOffset.y > top + 1 {
                    // A person's swipe leaves the newest row; an offset set
                    // here has no finger, so the chat is told.
                    model.reading(atNewest: false)
                    feed.setContentOffset(CGPoint(x: feed.contentOffset.x, y: top), animated: false)
                }
                try? await Task.sleep(for: .milliseconds(16))
                moves += 1
            }
            let landed = await drawn.wait(seconds: 0)
            guard landed else { _ = meter.stop(); break }
            await meter.quiet()
            let span = meter.stop()
            times.append(((drawn.at ?? began) - began) * 1000)
            longest = max(longest, span.longest)
            overBudget += span.over
        }
        return .benchmark([
            "pages": Double(times.count),
            "time per page": BenchMeter.median(times),
            "slowest page": times.max() ?? 0,
            "longest main-thread stretch": longest * 1000,
            "frames over budget": Double(overBudget),
            "bytes received": Double(Bridge.bytesReceived - bytesBefore),
            "reached the start": model.frame?.hasOlder == true ? 0 : 1,
        ])
    }

    /// Five seconds with the chat on show at rest: measures idle main-thread
    /// CPU, run-loop work, and display hitches when nothing is arriving.
    private func idle(seconds: Double, meter: BenchMeter) async -> DoorReply {
        await meter.quiet()
        let frames = FrameWatch()
        meter.start()
        frames.start()
        let began = BenchMeter.now
        try? await Task.sleep(for: .seconds(seconds))
        let hitch = frames.stop()
        let span = meter.stop()
        let elapsed = max(BenchMeter.now - began, 0.001)
        return .benchmark([
            "main-thread CPU": span.cpuSeconds / elapsed * 100,
            "main-thread busy": span.allBusy / elapsed * 1000,
            "frames over budget": Double(span.over),
            "hitch time": hitch,
        ])
    }

    /// The chat on show watched while the driver streams into it: the main
    /// thread's busy time and its stretches past a frame, the display's
    /// missed frames, and what the process grew by.
    private func watch(seconds: Double, stores: StoreBundle, meter: BenchMeter) async -> DoorReply {
        guard let (_, model) = shown(stores) else { return .error("no chat on show") }
        let frames = FrameWatch()
        let memory = Footprint.megabytes()
        let bytes = Bridge.bytesReceived
        let revision = model.revision
        meter.start()
        frames.start()
        let began = BenchMeter.now
        try? await Task.sleep(for: .seconds(seconds))
        let hitch = frames.stop()
        let span = meter.stop()
        let elapsed = max(BenchMeter.now - began, 0.001)
        let afterMemory = Footprint.megabytes()
        return .benchmark([
            "main-thread CPU": span.cpuSeconds / elapsed * 100,
            "main-thread busy": span.allBusy / elapsed * 1000,
            "frames over budget": Double(span.over),
            "longest main-thread stretch": span.longest * 1000,
            "hitch time": hitch,
            "memory growth": afterMemory - memory,
            "memory footprint": afterMemory,
            "bytes received": Double(Bridge.bytesReceived - bytes),
            "revisions": Double(model.revision - revision),
            "following": model.following ? 1 : 0,
        ])
    }
}

/// The main thread's run loop, watched: each pass from waking to waiting
/// again is a stretch of work the main thread did without coming back.
@MainActor
final class BenchMeter {
    static let shared = BenchMeter()
    /// Shorter stretches are the run loop's own housekeeping and the
    /// door's polling, not counted toward `quiet()` / `settled`.
    static let work: TimeInterval = 0.004

    private var stretches: [TimeInterval] = []
    private var ends: [TimeInterval] = []
    private var allBusy: TimeInterval = 0
    private var cpuStart: TimeInterval = 0
    private var woke: TimeInterval?
    private var lastWork: TimeInterval = 0
    private var began: TimeInterval = 0
    private var observer: CFRunLoopObserver?

    static var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    private static func threadCpuSeconds() -> TimeInterval {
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

    private init() {
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.afterWaiting.rawValue | CFRunLoopActivity.beforeWaiting.rawValue, true, 0
        ) { [weak self] _, activity in
            MainActor.assumeIsolated { self?.observe(activity) }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
        lastWork = Self.now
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
                stretches.append(seconds)
                ends.append(now - began)
            }
            self.woke = nil
        }
    }

    func start() {
        stretches = []
        ends = []
        allBusy = 0
        cpuStart = Self.threadCpuSeconds()
        began = Self.now
    }

    func stop() -> (
        settled: TimeInterval, longest: TimeInterval, busy: TimeInterval,
        allBusy: TimeInterval, cpuSeconds: TimeInterval, over: Int
    ) {
        let cpu = max(0, Self.threadCpuSeconds() - cpuStart)
        return (
            ends.last ?? 0, stretches.max() ?? 0, stretches.reduce(0, +),
            allBusy, cpu, stretches.filter { $0 > 1.0 / 120 }.count)
    }

    /// Until the main thread has gone a third of a second without a stretch
    /// of work, or thirty seconds have passed.
    func quiet() async {
        let deadline = Self.now + 30
        while Self.now < deadline {
            try? await Task.sleep(for: .milliseconds(50))
            if Self.now - lastWork >= 0.35 { return }
        }
    }

    /// Every chat list in the app's windows.
    static func feeds() -> [UICollectionView] {
        var found: [UICollectionView] = []
        func walk(_ view: UIView) {
            if let list = view as? UICollectionView, String(describing: type(of: list)) == "FeedView" {
                found.append(list)
            }
            view.subviews.forEach(walk)
        }
        for scene in UIApplication.shared.connectedScenes {
            for window in (scene as? UIWindowScene)?.windows ?? [] { walk(window) }
        }
        return found
    }

    /// What each chat list on show draws now: its cells, and how many items
    /// it holds.
    struct Drawn: Equatable {
        let cells: Set<ObjectIdentifier>
        let items: Int
    }

    static func drawing() -> [ObjectIdentifier: Drawn] {
        var drawn: [ObjectIdentifier: Drawn] = [:]
        for list in feeds() where list.window != nil {
            drawn[ObjectIdentifier(list)] = Drawn(
                cells: Set(list.visibleCells.map(ObjectIdentifier.init)),
                items: list.numberOfSections > 0 ? list.numberOfItems(inSection: 0) : 0)
        }
        return drawn
    }

    static func median(_ values: [Double]) -> Double {
        let sorted = values.sorted()
        guard !sorted.isEmpty else { return 0 }
        let middle = sorted.count / 2
        return sorted.count % 2 == 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2
    }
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
                self.at = BenchMeter.now
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
    }

    /// Whether it held within `seconds`; the watch ends either way.
    func wait(seconds: Double) async -> Bool {
        let deadline = BenchMeter.now + seconds
        while at == nil, BenchMeter.now < deadline {
            try? await Task.sleep(for: .milliseconds(5))
        }
        if let observer { CFRunLoopObserverInvalidate(observer) }
        observer = nil
        return at != nil
    }
}
