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

    /// A code block offers Copy whether or not it names its language, above
    /// the code that scrolls under it.
    func testACodeBlockOffersCopyWhereATapFindsIt() throws {
        for language in ["rust", ""] {
            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 400))
            let long = String(repeating: "cargo test --workspace ", count: 6)
            let row = row(
                Markdown(source: long, blocks: [.code(language: language, code: long, closed: true)]))
            window.rootViewController = UIHostingController(rootView: NativeRowPreview(row: row))
            window.isHidden = false
            window.layoutIfNeeded()
            let copy = try XCTUnwrap(
                Self.views(under: window).compactMap { $0 as? UIButton }.first { $0.accessibilityLabel == "Copy Code" })
            let middle = copy.convert(CGPoint(x: copy.bounds.midX, y: copy.bounds.midY), to: window)
            XCTAssertTrue(window.hitTest(middle, with: nil) === copy, "a tap on Copy reaches the code under it")
            window.isHidden = true
        }
    }

    private static func views(under root: UIView) -> [UIView] { [root] + root.subviews.flatMap(views) }

    /// How tall the native prose cell stands in its first layout, before any task runs.
    private func firstHeight(of markdown: Markdown) -> CGFloat {
        let host = UIHostingController(rootView: NativeRowPreview(row: row(markdown)))
        host.view.frame = CGRect(x: 0, y: 0, width: 320, height: 0)
        host.view.layoutIfNeeded()
        return host.sizeThatFits(in: CGSize(width: 320, height: CGFloat.greatestFiniteMagnitude)).height
    }

    private func row(_ markdown: Markdown) -> Row {
        Row(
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
    }
}
