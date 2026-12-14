import AmuxFixtures
import AmuxValues
import AmuxWords
import UIKit
import XCTest

@testable import AmuxFeatures

/// The phone's side of the Mac's test of the same name: the view a reply
/// streams into stands, at every moment, as one drawn from nothing would.
@MainActor
final class StreamedProseTests: XCTestCase {
    func testAStreamingReplyIsDrawnAsAFreshOneIs() {
        var replies = StreamedReplies(seed: 3)
        let theme = IOSFeedTheme.of(design: .app, dynamicTypeSize: .large)
        let held = IOSProseBlockListView()
        for (index, moment) in replies.moments(replies: 24, widths: 280...400).enumerated() {
            if moment.reused { held.prepareForReuse() }
            let fresh = IOSProseBlockListView()
            for view in [held, fresh] {
                view.configure(
                    blocks: moment.blocks, streaming: true, muted: false, highlighting: .plain, theme: theme)
                view.frame = CGRect(
                    x: 0, y: 0, width: moment.width, height: view.preferredHeight(forWidth: moment.width))
                view.setNeedsLayout()
                view.layoutIfNeeded()
            }
            let (drawn, expected) = (Self.drawn(held), Self.drawn(fresh))
            guard drawn == expected else {
                return XCTFail("moment \(index): \(StreamedReplies.difference(drawn, expected)) in \(moment.blocks)")
            }
        }
    }

    /// Every view of ours under `root`, where it stands and what it says.
    private static func drawn(_ root: UIView) -> [String] {
        var out: [String] = []
        func walk(_ view: UIView) {
            for child in view.subviews {
                if Bundle(for: type(of: child)) == Bundle(for: IOSProseBlockListView.self) {
                    let frame = child.convert(child.bounds, to: root).integral
                    out.append("\(type(of: child)) \(frame) \((child as? IOSSelectableTextView)?.storage.string ?? "")")
                }
                walk(child)
            }
        }
        walk(root)
        return out.sorted()
    }
}
