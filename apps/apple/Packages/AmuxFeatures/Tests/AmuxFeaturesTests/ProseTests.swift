import AmuxDesign
import AmuxValues
import AmuxWords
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
        let theme = IOSFeedTheme.of(design: .app, contentSizeCategory: .large)
        for language in ["rust", ""] {
            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 400))
            let vc = UIViewController()
            let long = String(repeating: "cargo test --workspace ", count: 6)
            let blocks: [ProseBlock] = [.code(language: language, code: long, closed: true)]
            let list = IOSProseBlockListView()
            list.configure(
                blocks: blocks, streaming: false, muted: false,
                highlighting: .plain, theme: theme)
            let height = list.preferredHeight(forWidth: 358)
            list.frame = CGRect(x: 16, y: 16, width: 358, height: max(height, 44))
            vc.view.addSubview(list)
            window.rootViewController = vc
            window.isHidden = false
            window.layoutIfNeeded()
            list.layoutIfNeeded()
            let copy = try XCTUnwrap(
                Self.views(under: window).compactMap { $0 as? UIButton }.first { $0.accessibilityLabel == "Copy Code" })
            let middle = copy.convert(CGPoint(x: copy.bounds.midX, y: copy.bounds.midY), to: window)
            XCTAssertTrue(window.hitTest(middle, with: nil) === copy, "a tap on Copy reaches the code under it")
            window.isHidden = true
        }
    }

    private static func views(under root: UIView) -> [UIView] { [root] + root.subviews.flatMap(views) }

    /// How tall the native prose block list stands in its first layout, before any task runs.
    private func firstHeight(of markdown: Markdown) -> CGFloat {
        let theme = IOSFeedTheme.of(design: .app, contentSizeCategory: .large)
        let list = IOSProseBlockListView()
        list.configure(
            blocks: markdown.blocks, streaming: false, muted: false,
            highlighting: .plain, theme: theme)
        return list.preferredHeight(forWidth: 320)
    }
}
