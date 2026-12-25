import UIKit
import XCTest
@testable import Amux

/// What the debug door acts on when a driver taps or scrolls: only what a
/// person looking at the screen could reach.
@MainActor
final class DoorTargetTests: XCTestCase {
    private var window: UIWindow!

    override func setUp() async throws {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow()
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        window.rootViewController = UIViewController()
        window.isHidden = false
    }

    override func tearDown() async throws {
        window.isHidden = true
        window = nil
    }

    private var root: UIView { window.rootViewController!.view }

    /// An element that is not a view of its own: an accessibility element
    /// hanging off the view that draws it, as drawn text and canvases are.
    @discardableResult
    private func element(_ label: String, _ frame: CGRect, in screen: UIView) -> NSObject {
        let element = UIAccessibilityElement(accessibilityContainer: screen)
        element.accessibilityLabel = label
        element.accessibilityFrame = window.convert(frame, to: nil)
        screen.accessibilityElements = (screen.accessibilityElements ?? []) + [element]
        return element
    }

    private func screen(hidden: Bool = false) -> UIView {
        let screen = UIView(frame: root.bounds)
        screen.backgroundColor = .systemBackground
        screen.isHidden = hidden
        root.addSubview(screen)
        return screen
    }

    private var heard: [String] { DoorHeard.all(in: window).map(\.said.name) }

    /// A hidden tab keeps its elements where they were drawn, and a list some
    /// rows past its edge: neither is on show.
    func testWhatIsNotOnShowIsNotReported() {
        element("Sign In", CGRect(x: 150, y: 280, width: 90, height: 44), in: screen(hidden: true))
        let fleet = screen()
        element("worker-2, needs you", CGRect(x: 0, y: 260, width: 390, height: 80), in: fleet)
        element("worker-9", CGRect(x: 0, y: 900, width: 390, height: 80), in: fleet)

        XCTAssertEqual(heard, ["worker-2, needs you"])
    }

    /// What is said of an element goes the way VoiceOver hears it: as a
    /// switch, as the one picked, as off.
    func testAnElementIsReportedAsItIsHeard() throws {
        let page = screen()
        let on = element("Share Usage", CGRect(x: 0, y: 100, width: 390, height: 44), in: page)
        on.accessibilityTraits = [.button, .toggleButton]
        on.accessibilityValue = "1"
        let off = element("Send", CGRect(x: 0, y: 200, width: 44, height: 44), in: page)
        off.accessibilityTraits = [.button, .notEnabled]

        let said = DoorHeard.all(in: window).map(\.said)
        XCTAssertEqual(said.map(\.role), ["switch", "button"])
        XCTAssertEqual(said.map(\.selected), [true, false])
        XCTAssertEqual(said.map(\.enabled), [true, false])
        XCTAssertNil(said[0].value)
    }

    /// VoiceOver reads an element whole and nothing inside it, so words
    /// drawn in one are not on show to a journey either. Words that can be
    /// selected are, though the text view holding them is no element itself.
    func testOnlyWhatVoiceOverReachesIsReported() async throws {
        try await AccessibilityReading.on(self)
        let chat = screen()
        let row = UIView(frame: CGRect(x: 0, y: 100, width: 390, height: 100))
        row.isAccessibilityElement = true
        row.accessibilityLabel = "Plan proposed"
        let inside = UILabel(frame: row.bounds)
        inside.text = "Delete the old journal."
        row.addSubview(inside)
        chat.addSubview(row)
        let words = UITextView(frame: CGRect(x: 0, y: 300, width: 390, height: 60))
        words.isEditable = false
        words.text = "The plan is done."
        chat.addSubview(words)

        XCTAssertEqual(heard, ["Plan proposed", "The plan is done."])
    }

    /// A long card docked over the chat scrolls, not the chat behind it. One
    /// with nothing more to show leaves the chat to scroll, and what is on a
    /// hidden screen never does.
    func testAScrollMovesWhatIsInFront() {
        final class Pages: UIAccessibilityElement {
            var left = 0
            override func accessibilityScroll(_: UIAccessibilityScrollDirection) -> Bool {
                left -= 1
                return left >= 0
            }
        }
        func pages(_ left: Int, in screen: UIView) -> Pages {
            let pages = Pages(accessibilityContainer: screen)
            pages.isAccessibilityElement = false
            pages.left = left
            screen.accessibilityElements = (screen.accessibilityElements ?? []) + [pages]
            return pages
        }
        let chat = screen()
        let feed = pages(5, in: chat)
        let card = pages(1, in: chat)
        let other = pages(5, in: screen(hidden: true))

        XCTAssertTrue(DoorHeard.turn(.down, in: window))
        XCTAssertEqual([card.left, feed.left, other.left], [0, 5, 5])
        XCTAssertTrue(DoorHeard.turn(.down, in: window))
        XCTAssertEqual([feed.left, other.left], [4, 5])
    }
}
