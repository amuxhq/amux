import AmuxCore
import AmuxFeatures
import AmuxShell
import AmuxWords
import SwiftUI
import UIKit
import XCTest
@testable import Amux

/// A file read in the whole app: lines named in the agent's message, and
/// the way back to them.
@MainActor
final class FilesFlowTests: XCTestCase {
    private var window: UIWindow?
    private let surfaces = SurfaceElements()

    override func tearDown() async throws {
        window?.isHidden = true
        window?.rootViewController = nil
        window = nil
    }

    private func show(_ app: StoryApp) async throws -> UIWindow {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = UIHostingController(
            rootView: app.reportingIdentifiedElements().environment(\.surfaceElements, surfaces))
        window.makeKeyAndVisible()
        self.window = window
        try await AccessibilityReading.on(self)
        return window
    }

    private func until<T>(_ what: String, _ find: () -> T?) async throws -> T {
        for _ in 0..<100 {
            if let found = find() { return found }
            try await Task.sleep(for: .milliseconds(50))
        }
        return try XCTUnwrap(find(), what)
    }

    private func views(_ root: UIView) -> [UIView] { [root] + root.subviews.flatMap(views) }

    private func lines(in window: UIWindow) -> UITextView? {
        views(window).compactMap { $0 as? UITextView }.first { $0.accessibilityIdentifier == "file.lines" && $0.window != nil }
    }

    private func control(_ identifier: String, in window: UIWindow, saying label: String) -> NSObject? {
        guard
            let declared = surfaces.stacked.joined().first(where: { $0.identifier == identifier && $0.label == label })
        else { return nil }
        return VisibleTree.element(
            at: CGPoint(x: declared.frame.midX, y: declared.frame.midY), in: window, saying: label)
    }

    private func navigation(_ controller: UIViewController?) -> UINavigationController? {
        guard let controller else { return nil }
        if let found = controller as? UINavigationController { return found }
        return controller.children.lazy.compactMap { self.navigation($0) }.first
    }

    func testLinesNamedInAMessageAreComeBackTo() async throws {
        let window = try await show(StoryApp(chatOpen: true, opening: { agent in
            [.folder(.agent(agent), ""), .file(.agent(agent), FileLink(path: StillReview.link, line: 35, lastLine: 37))]
        }))
        let lines = try await until("the file") { self.lines(in: window).flatMap { $0.contentOffset.y > 0 ? $0 : nil } }
        let place = lines.contentOffset.y
        let add = try await until("the chat to take a message") {
            control("file.add", in: window, saying: "Add to Message")
        }
        XCTAssertTrue(add.accessibilityActivate())

        let message = try await until("the message being written") {
            views(window).compactMap { $0 as? UITextView }.first { $0.isFirstResponder }
        }
        let reference = fileReference(path: StillReview.link, first: 35, last: 37)
        XCTAssertEqual(message.text, reference + " ")
        XCTAssertEqual(message.selectedRange.location, (message.text as NSString).length, "written on from its end")

        navigation(window.rootViewController)?.popViewController(animated: false)
        let back = try await until("the file again") { self.lines(in: window).flatMap { $0.isFirstResponder ? nil : $0 } }
        XCTAssertEqual(back.contentOffset.y, place, accuracy: 1)
        XCTAssertNil(control("file.add", in: window, saying: "Add to Message"), "what was picked is in the message")
    }
}
