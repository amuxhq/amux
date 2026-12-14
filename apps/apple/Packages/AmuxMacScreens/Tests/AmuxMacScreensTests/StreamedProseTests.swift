import AmuxFixtures
import AmuxValues
import AmuxWords
import AppKit
import XCTest

@testable import AmuxMacScreens

/// A reply is drawn in one view as it streams in, and the view keeps what it
/// can from one moment to the next. What it keeps must never crash it or
/// show: at every moment it stands as a view drawn from nothing would.
@MainActor
final class StreamedProseTests: XCTestCase {
    func testAStreamingReplyIsDrawnAsAFreshOneIs() {
        var replies = StreamedReplies(seed: 3)
        let held = MacProseBlockListView()
        for (index, moment) in replies.moments(replies: 24, widths: 260...760).enumerated() {
            if moment.reused { held.prepareForReuse() }
            let fresh = MacProseBlockListView()
            for view in [held, fresh] {
                view.frame = CGRect(x: 0, y: 0, width: moment.width, height: 400)
                view.configure(blocks: moment.blocks, streaming: true, quiet: false, highlighting: .plain)
                view.layoutSubtreeIfNeeded()
            }
            let (drawn, expected) = (Self.drawn(held), Self.drawn(fresh))
            guard drawn == expected else {
                return XCTFail("moment \(index): \(StreamedReplies.difference(drawn, expected)) in \(moment.blocks)")
            }
        }
    }

    /// Every view of ours under `root`, where it stands and what it says.
    private static func drawn(_ root: NSView) -> [String] {
        var out: [String] = []
        func walk(_ view: NSView) {
            for child in view.subviews {
                if Bundle(for: type(of: child)) == Bundle(for: MacProseBlockListView.self) {
                    let frame = child.convert(child.bounds, to: root).integral
                    out.append("\(type(of: child)) \(frame) \((child as? NSTextView)?.string ?? "")")
                }
                walk(child)
            }
        }
        walk(root)
        return out.sorted()
    }
}
