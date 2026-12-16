import AppKit
import SwiftUI
import XCTest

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
            missed: stretches.reduce(0) { $0 + max(0, $1.seconds - 1.0 / 120) },
            hitches: stretches.filter { $0.seconds > 0.05 }.count,
            over: stretches.filter { $0.seconds > 1.0 / 120 }.count)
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
