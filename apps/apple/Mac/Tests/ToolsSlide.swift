import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// The chat slides over as the tools open beside it, or the sidebar goes,
/// and back: its messages and its reply box move as one, and the messages'
/// lines break once, for the width they end at. The messages once took a
/// column of their own at every width on the way, so they ran ahead of the
/// reply box, broke their lines for widths nobody chose, and snapped back.
///
/// The app's window on a daemon of the test's own. The clicks are events
/// handed to the window, which sits past the edge of every display: nothing
/// reaches the window server's pointer.
@MainActor
final class ToolsSlide: XCTestCase {
    private var desk: LiveDesk?

    private struct Sample {
        /// The messages' column, in the window.
        let rows: CGRect
        /// The reply box's text, in the window.
        let reply: CGRect
    }

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testTheMessagesAndTheReplyBoxSlideAsOne() async throws {
        let answer = (1...6).map { "Paragraph \($0) says what was found in the folder and why it matters. " }
        let desk = try await LiveDesk(steps: #"{"text": {"chunks": \#(json(answer))}}, "turn_end""#)
        self.desk = desk
        let chat = try await desk.startAgent(saying: "Look around")
        try await desk.idle(chat)

        // A wide window, a laptop's and the size the window first opens at.
        let sizes = [CGSize(width: 1512, height: 900), CGSize(width: 1280, height: 800), CGSize(width: 1100, height: 720)]
        for size in sizes {
            let window = try await desk.window(size: size)
            try await until("the chat's rows drawn") { (try? self.sample(window)) != nil }
            let close = try XCTUnwrap(window.standardWindowButton(.closeButton))
            let line = close.convert(close.bounds, to: nil).midY
            let tools = NSPoint(x: size.width - Metrics.gap - 4 - 14, y: line)
            let sidebar = NSPoint(x: Metrics.windowButtons + 14, y: line)
            for (step, button) in [
                ("tools open", tools), ("tools close", tools), ("sidebar hides", sidebar), ("sidebar shows", sidebar),
            ] {
                let samples = try await slide(window, pressing: button)
                let first = samples[0], last = samples[samples.count - 1]
                XCTAssertNotEqual(first.rows, last.rows, "\(size), \(step): nothing slid")
                // The messages and the reply box are each put on whole
                // pixels, so their distance is out by up to a pixel in any
                // frame, the first included.
                let pixel = 1 / window.backingScaleFactor
                for now in samples {
                    XCTAssertEqual(
                        now.reply.minX - now.rows.minX, first.reply.minX - first.rows.minX, accuracy: 2 * pixel,
                        "\(size), \(step): the messages and the reply box part")
                }
                let widths = samples.map { $0.rows.width.rounded() }
                let changes = zip(widths, widths.dropFirst()).count { $0 != $1 }
                XCTAssertLessThanOrEqual(changes, 1, "\(size), \(step): the lines break more than once: \(widths)")
            }
            window.contentView = nil
            window.orderOut(nil)
        }
    }

    /// Where everything stands before a press and after each change until
    /// the window is at rest.
    private func slide(_ window: NSWindow, pressing button: NSPoint) async throws -> [Sample] {
        let start = ProcessInfo.processInfo.systemUptime
        var samples = [try sample(window)]
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: button, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
                pressure: type == .leftMouseDown ? 1 : 0)))
        }
        while ProcessInfo.processInfo.systemUptime - start < 0.8 {
            try await Task.sleep(for: .milliseconds(2))
            let now = try sample(window)
            let last = samples[samples.count - 1]
            if now.rows != last.rows || now.reply != last.reply { samples.append(now) }
        }
        return samples
    }

    private func sample(_ window: NSWindow) throws -> Sample {
        let all = views(under: window.contentView)
        let feed = try XCTUnwrap(all.compactMap { $0 as? ChatFeedView }.first { !$0.isHidden && $0.window != nil })
        let row = try XCTUnwrap(feed.documentView?.subviews.first { !$0.isHidden })
        let reply = try XCTUnwrap(all.compactMap { $0 as? NSTextView }.first { $0.isEditable })
        return Sample(rows: row.convert(row.bounds, to: nil), reply: reply.convert(reply.bounds, to: nil))
    }
}

/// `words` as a JSON array of strings, for a fake's script.
func json(_ words: [String]) -> String {
    String(decoding: try! JSONSerialization.data(withJSONObject: words), as: UTF8.self)
}
