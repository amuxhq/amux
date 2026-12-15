import AmuxAppCore
import AmuxBridge
import AmuxCore
import AmuxMirror
import AmuxPhone
import AmuxValues
import Foundation
import QuartzCore
import UIKit

/// The chat benchmarks' steps on the phone (docs/PERFORMANCE.md, "The chat
/// benchmarks"), each timed inside the app as a person would feel it.
extension DoorHost {
    func bench(_ action: String, agent: String?, count: Int?, seconds: Double?) async -> DoorReply {
        guard let phone, let mirror else { return .error("the app has not started") }
        let meter = BenchMeter.shared
        switch action {
        case "home":
            goHome(phone: phone, mirror: mirror)
            await meter.quiet()
            return .benchmark([:])
        case "open":
            guard let named = agent, let row = findAgent(named) else {
                return .error("no agent named \(agent ?? "")")
            }
            return await open(row, phone: phone, mirror: mirror, meter: meter)
        case "switch":
            guard let named = agent, let row = findAgent(named) else {
                return .error("no agent named \(agent ?? "")")
            }
            await meter.quiet()
            meter.start()
            goHome(phone: phone, mirror: mirror)
            await meter.quiet()
            let back = meter.stop()
            guard case .benchmark(var values) = await open(
                row, phone: phone, mirror: mirror, meter: meter)
            else { return .error("the switch never drew the other chat") }
            values["longest main-thread stretch"] = max(
                values["longest main-thread stretch"] ?? 0, back.longest * 1000)
            values["bytes received"] = nil
            return .benchmark(values)
        case "expand":
            return await expand(count: count ?? 5, phone: phone, meter: meter)
        case "scroll":
            return await scroll(pages: count ?? 20, phone: phone, meter: meter)
        case "idle":
            return await idle(seconds: seconds ?? 5, meter: meter)
        case "watch":
            return await watch(seconds: seconds ?? 30, meter: meter)
        default:
            return .error("no bench step named \(action)")
        }
    }

    private func goHome(phone: Phone, mirror: PhoneMirror) {
        if mirror.frame.tab != .agents { phone.send(.tab(.agents)) }
        phone.send(.tab(.agents))
    }

    private func open(
        _ row: AgentRow, phone: Phone, mirror: PhoneMirror, meter: BenchMeter
    ) async -> DoorReply {
        guard let openAct = row.menu.open.ready else {
            return .error("agent \(row.row.card.name) cannot be opened")
        }
        await meter.quiet()
        let before = BenchMeter.drawing()
        let route = String(describing: mirror.frame.stack.last?.page)
        let bytes = bytesReceived()
        let targetAgent = row.row.card.agent
        let drawn = FirstFrame { [weak self] in
            guard let shown = self?.shownChat,
                  shown.mirror.parts.agent.card?.agent == targetAgent,
                  !shown.mirror.rows.isEmpty
            else { return false }
            let count = shown.mirror.rows.count
            return BenchMeter.drawing().contains { list, drawn in
                !drawn.cells.isEmpty && abs(drawn.items - count) <= 3 && before[list] != drawn
            }
        }
        meter.start()
        let began = BenchMeter.now
        phone.send(.act(openAct))
        guard await drawn.wait(seconds: 120) else {
            _ = meter.stop()
            let rows = shownChat?.mirror.rows.count ?? -1
            let lists = BenchMeter.drawing().map { list, drawn in
                "\(drawn.cells.count) cells of \(drawn.items), before "
                    + (before[list].map { "\($0.cells.count) of \($0.items)" } ?? "none")
            }
            return .error(
                "the chat never drew its rows: on show \(String(describing: mirror.frame.stack.last?.page)) "
                    + "(before \(route)), \(rows) rows held, lists \(lists)")
        }
        await meter.quiet()
        let span = meter.stop()
        return .benchmark([
            "time to drawn frame": ((drawn.at ?? began) - began) * 1000,
            "longest main-thread stretch": span.longest * 1000,
            "settled": span.settled * 1000,
            "bytes received": Double(bytesReceived() - bytes),
            "memory footprint": Footprint.megabytes(),
        ])
    }

    private func expand(count: Int, phone: Phone, meter: BenchMeter) async -> DoorReply {
        guard let (chatId, chat) = shownChat else { return .error("no chat on show") }
        var times: [Double] = []
        var longest: Double = 0
        var opened: Set<String> = []
        var kind = "run"
        for _ in 0..<count {
            let rows = chat.rows.reversed()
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
                drawn = FirstFrame {
                    guard let row = chat.rows.first(where: { $0.id == id }),
                          case .turnLine(let line) = row.kind
                    else { return false }
                    return line.open && !line.loading
                }
                toggle = { phone.send(.act(.feed(chatId, .turn(turn.turn)))) }
            } else if let run {
                opened.insert(run.last)
                drawn = FirstFrame {
                    guard let row = chat.rows.first(where: { $0.id == run.last }) else { return false }
                    if case .folded = row.placement { return false }
                    return true
                }
                toggle = { phone.send(.act(.feed(chatId, .run(run.last)))) }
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
            if kind == "turn", let turn {
                phone.send(.act(.feed(chatId, .turn(turn.turn))))
            } else if let run {
                phone.send(.act(.feed(chatId, .run(run.last))))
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

    private func scroll(pages: Int, phone: Phone, meter: BenchMeter) async -> DoorReply {
        guard let (chatId, chat) = shownChat else { return .error("no chat on show") }
        guard let feed = BenchMeter.feeds().first(where: { $0.window != nil && !$0.visibleCells.isEmpty })
        else { return .error("no list on show") }
        let bytesBefore = bytesReceived()
        var times: [Double] = []
        var longest: Double = 0
        var overBudget = 0
        while times.count < pages, chat.parts.feed.hasOlder {
            await meter.quiet()
            let held = chat.rows.count
            let drawn = FirstFrame { chat.rows.count > held }
            meter.start()
            let began = BenchMeter.now
            var moves = 0
            while drawn.at == nil, moves < 200 {
                let top = -feed.adjustedContentInset.top
                if feed.contentOffset.y > top + 1 {
                    phone.send(.act(.feed(chatId, .reading(newest: false, at: nil))))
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
            "bytes received": Double(bytesReceived() - bytesBefore),
            "reached the start": chat.parts.feed.hasOlder ? 0 : 1,
        ])
    }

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

    private func watch(seconds: Double, meter: BenchMeter) async -> DoorReply {
        guard let (_, chat) = shownChat else { return .error("no chat on show") }
        let frames = FrameWatch()
        let memory = Footprint.megabytes()
        let bytes = bytesReceived()
        let revision = chat.revision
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
            "bytes received": Double(bytesReceived() - bytes),
            "revisions": Double(chat.revision - revision),
            "following": chat.parts.feed.following ? 1 : 0,
        ])
    }
}

/// The main thread's run loop, watched: each pass from waking to waiting
/// again is a stretch of work the main thread did without coming back.
@MainActor
final class BenchMeter {
    static let shared = BenchMeter()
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

    func quiet() async {
        let deadline = Self.now + 30
        while Self.now < deadline {
            try? await Task.sleep(for: .milliseconds(50))
            if Self.now - lastWork >= 0.35 { return }
        }
    }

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
