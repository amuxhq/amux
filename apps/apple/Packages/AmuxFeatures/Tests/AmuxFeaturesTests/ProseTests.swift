import AmuxFixtures
import AmuxValues
import SwiftUI
import UIKit
import XCTest
@testable import AmuxFeatures

/// A row's text arrives parsed, so it is drawn in its first frame rather
/// than standing as an empty slot the feed measures too short.
@MainActor
final class ProseTests: XCTestCase {
    func testProseIsDrawnInItsFirstLayout() {
        XCTAssertGreaterThan(firstHeight(of: Markdown(words: "drawn at once: \(UUID())")), 10)
        XCTAssertGreaterThan(
            firstHeight(of: MarkdownFixtures.parsed("1. Split read and write paths.\n2. Add unit tests.")), 30,
            "a list's two items stand on two lines")
    }

    /// How tall the native prose cell stands in its first layout, before any task runs.
    private func firstHeight(of markdown: Markdown) -> CGFloat {
        let row = Row(
            id: "r1",
            order: 1,
            atMs: 0,
            kind: .prose(text: [.text(markdown)], streaming: false, workingNote: false),
            run: nil,
            placement: .own,
            decision: nil,
            attention: false,
            opens: nil,
            group: nil,
            closing: nil)
        let host = UIHostingController(rootView: NativeRowPreview(row: row))
        host.view.frame = CGRect(x: 0, y: 0, width: 320, height: 0)
        host.view.layoutIfNeeded()
        return host.sizeThatFits(in: CGSize(width: 320, height: CGFloat.greatestFiniteMagnitude)).height
    }
}
