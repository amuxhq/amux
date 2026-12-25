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
        case "fling":
            return await fling(seconds: seconds ?? 5)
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
        let before = BenchMeter.pages()
        let route = String(describing: mirror.frame.stack.last?.page)
        let bytes = bytesReceived()
        let targetAgent = row.row.card.agent
        let drawn = FirstFrame { [weak self] in
            guard let shown = self?.shownChat,
                  shown.mirror.parts.agent.card?.agent == targetAgent,
                  !shown.mirror.rows.isEmpty
            else { return false }
            return BenchMeter.pages().contains { !before.contains($0) && $0.contentSize.height > 0 }
        }
        meter.start()
        let began = BenchMeter.now
        phone.send(.act(openAct))
        guard await drawn.wait(seconds: 120) else {
            _ = meter.stop()
            let rows = shownChat?.mirror.rows.count ?? -1
            let lists = BenchMeter.pages().map(\.contentSize)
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

    /// A thumb on the page in front, flicked again and again: back through it
    /// for the first half of the stretch, then forth.
    private func fling(seconds: Double) async -> DoorReply {
        guard let page = DrawnPages.inFront() else { return .error("no drawn page on show") }
        let thumb = Thumb(page, seconds: seconds)
        await thumb.flicks()
        return .benchmark(["flicks": Double(thumb.flicked)])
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

    /// The drawn pages on show.
    static func pages() -> Set<UIScrollView> {
        var found: Set<UIScrollView> = []
        func walk(_ view: UIView) {
            if let page = view as? UIScrollView, String(describing: type(of: page)) == "AmuxPageScroll" {
                found.insert(page)
            }
            view.subviews.forEach(walk)
        }
        for scene in UIApplication.shared.connectedScenes {
            for window in (scene as? UIWindowScene)?.windows ?? [] { walk(window) }
        }
        return found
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

/// The toolkit's pages, by what their view answers a driver.
@MainActor
enum DrawnPages {
    static func inFront() -> UIView? {
        func last(_ view: UIView) -> UIView? {
            if view.isHidden || view.alpha == 0 { return nil }
            if let found = view.subviews.reversed().lazy.compactMap(last).first { return found }
            let shows = view.window.map { view.convert(view.bounds, to: nil).intersects($0.bounds) }
            return NSStringFromClass(type(of: view)) == "AmuxPageView" && shows == true ? view : nil
        }
        return DoorWindow.current.flatMap(last)
    }

    /// Three numbers for each frame drawn since this was last asked.
    static func frameCosts() -> [Double] {
        let asks = NSSelectorFromString("driverFrames")
        guard let pages = NSClassFromString("AmuxPageView") as? NSObject.Type, pages.responds(to: asks)
        else { return [] }
        return pages.perform(asks)?.takeUnretainedValue() as? [Double] ?? []
    }

    /// Whether the pages keep from telling a screen reader of what they draw,
    /// which they do for the driver alone.
    static func measures(_ on: Bool) {
        let asks = NSSelectorFromString("driverMeasures:")
        guard let pages = NSClassFromString("AmuxPageView"), let method = class_getClassMethod(pages, asks)
        else { return }
        typealias Measures = @convention(c) (AnyClass, Selector, Bool) -> Void
        unsafeBitCast(method_getImplementation(method), to: Measures.self)(pages, asks, on)
    }

    static func feels(_ page: UIView, _ at: CGPoint, how: Int) {
        let asks = NSSelectorFromString("driverFeels:how:")
        guard let does = page.method(for: asks) else { return }
        typealias Feels = @convention(c) (UIView, Selector, CGPoint, Int) -> Void
        unsafeBitCast(does, to: Feels.self)(page, asks, at, how)
    }
}

/// A finger that flicks a page as a person reading fast does: half the page
/// in an eighth of a second, let go, and again once it has coasted a while.
@MainActor
final class Thumb: NSObject {
    private static let drags: CFTimeInterval = 0.125
    private static let again: CFTimeInterval = 0.9

    private let page: UIView
    private let ends: CFTimeInterval
    private let turns: CFTimeInterval
    private var down: CFTimeInterval?
    private var next: CFTimeInterval
    private var back = true
    private var link: CADisplayLink?
    private var done: CheckedContinuation<Void, Never>?
    private(set) var flicked = 0

    init(_ page: UIView, seconds: Double) {
        self.page = page
        let now = CACurrentMediaTime()
        (next, turns, ends) = (now, now + seconds / 2, now + seconds)
    }

    func flicks() async {
        await withCheckedContinuation { done in
            self.done = done
            let link = CADisplayLink(target: self, selector: #selector(moves))
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 80, maximum: 120, preferred: 120)
            link.add(to: .main, forMode: .common)
            self.link = link
        }
    }

    @objc private func moves() {
        let now = CACurrentMediaTime()
        if let down {
            let gone = min((now - down) / Self.drags, 1)
            DrawnPages.feels(page, at(gone), how: gone < 1 ? 1 : 2)
            guard gone >= 1 else { return }
            (self.down, next) = (nil, down + Self.again)
            flicked += 1
        } else if now >= ends {
            link?.invalidate()
            link = nil
            done?.resume()
            done = nil
        } else if now >= next {
            back = now < turns
            down = now
            DrawnPages.feels(page, at(0), how: 0)
        }
    }

    private func at(_ gone: Double) -> CGPoint {
        let (from, to) = back ? (0.3, 0.8) : (0.75, 0.25)
        return CGPoint(x: page.bounds.midX, y: page.bounds.height * (from + (to - from) * gone))
    }
}
