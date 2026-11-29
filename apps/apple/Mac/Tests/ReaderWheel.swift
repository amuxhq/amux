import AppKit
import CoreGraphics

/// The person's wheel, handed to a scroll view in this process: the scroll
/// view takes it as it takes one from the window, so the feed counts the
/// move as the reader's. Nothing is posted to the system.
@MainActor
enum ReaderWheel {
    /// Scrolls `scroll` by `points` toward older rows (up), or toward newer
    /// ones when negative.
    ///
    /// AppKit's scroll view acts on a wheel event only while the
    /// application's event loop runs, which a test process does not start;
    /// the tick is handed over from inside one, run for just that long.
    static func scroll(_ scroll: NSScrollView, up points: CGFloat) {
        guard
            let cg = CGEvent(
                scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(points.rounded()),
                wheel2: 0, wheel3: 0)
        else { return }
        cg.timestamp = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        guard let made = NSEvent(cgEvent: cg) else { return }
        nonisolated(unsafe) let event = made
        let app = NSApplication.shared
        nonisolated(unsafe) let scroll = scroll
        let tick = Timer(timeInterval: 0, repeats: false) { _ in
            MainActor.assumeIsolated {
                scroll.scrollWheel(with: event)
                app.stop(nil)
                // The loop looks at its stop only after an event.
                if let wake = NSEvent.otherEvent(
                    with: .applicationDefined, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0,
                    context: nil, subtype: 0, data1: 0, data2: 0)
                {
                    app.postEvent(wake, atStart: false)
                }
            }
        }
        RunLoop.main.add(tick, forMode: .common)
        app.run()
    }
}
