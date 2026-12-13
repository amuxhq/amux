import AmuxDesign
import SwiftUI
import UIKit
import XCTest

@testable import AmuxShell

/// What a person sees of the stack: the pages asked for are the ones on it,
/// and going back says so.
@MainActor
final class PageStackTests: XCTestCase {
    @Observable
    final class Place {
        var tab = "agents"
        var path: [String] = []
        var photographedPages: Set<String> = []
    }

    private struct Page: View {
        @Environment(\.photographed) private var photographed
        let name: String
        let place: Place

        var body: some View {
            Text(name).onAppear { if photographed { place.photographedPages.insert(name) } }
        }
    }

    private struct Host: View {
        @Bindable var place: Place

        var body: some View {
            PageStack(
                place: place.tab, title: place.tab, path: $place.path, root: Text("tabs"),
                content: { Page(name: $0, place: place) }
            )
            .environment(\.photographed, true)
        }
    }

    private let place = Place()
    private var window: UIWindow!

    override func setUp() async throws {
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: Host(place: place))
        window.isHidden = false
        try await until { self.stack?.viewControllers.count == 1 }
    }

    override func tearDown() async throws {
        window.isHidden = true
        window = nil
    }

    private var stack: UINavigationController? {
        func find(_ controller: UIViewController?) -> UINavigationController? {
            guard let controller else { return nil }
            if let stack = controller as? UINavigationController { return stack }
            return controller.children.lazy.compactMap(find).first
        }
        return find(window.rootViewController)
    }

    private func until(_ holds: @escaping @MainActor () -> Bool, line: UInt = #line) async throws {
        for _ in 0..<500 {
            if holds() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("never came to hold", line: line)
    }

    /// The stack has come to rest on `count` pages over the tabs.
    private func rests(on count: Int, line: UInt = #line) async throws {
        try await until({
            self.stack?.viewControllers.count == count + 1 && self.stack?.transitionCoordinator == nil
        }, line: line)
    }

    /// The title bar of the page on top.
    private var bar: UINavigationController? {
        stack?.topViewController?.children.first as? UINavigationController
    }

    func testAPageBringsItsOwnTitleBar() async throws {
        place.path = ["chat"]
        try await rests(on: 1)
        XCTAssertEqual(stack?.navigationBar.isHidden, true)
        XCTAssertEqual(bar?.navigationBar.isHidden, false)
    }

    func testTheBackButtonIsNamedAfterTheTabOnScreen() async throws {
        place.tab = "hosts"
        place.path = ["laptop"]
        try await rests(on: 1)
        XCTAssertEqual(bar?.navigationBar.backItem?.title, "hosts")
    }

    func testAPagesBackButtonLeavesThePage() async throws {
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        bar?.popViewController(animated: true)
        try await rests(on: 1)
        XCTAssertEqual(place.path, ["chat"])
    }

    func testGoingBackIsWrittenToThePath() async throws {
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        stack?.popViewController(animated: true)
        try await until { self.place.path == ["chat"] }
        stack?.popToRootViewController(animated: false)
        try await until { self.place.path == [] }
    }

    func testAPageAskedForWhileAnotherArrivesFollowsIt() async throws {
        place.path = ["chat"]
        try await until { self.stack?.transitionCoordinator != nil }
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        XCTAssertEqual(place.path, ["chat", "changes"])
    }

    func testAPageStaysTheSameOneUnderAnother() async throws {
        place.path = ["chat"]
        try await rests(on: 1)
        let chat = stack?.topViewController
        place.path = ["chat", "changes"]
        try await rests(on: 2)
        place.path = ["chat"]
        try await rests(on: 1)
        XCTAssertIdentical(stack?.topViewController, chat)
    }

    func testAnotherTabsPagesReplaceTheseAtOnce() async throws {
        place.path = ["chat"]
        try await rests(on: 1)
        place.tab = "hosts"
        place.path = ["laptop", "pairing"]
        try await until { self.stack?.viewControllers.count == 3 }
        XCTAssertNil(stack?.transitionCoordinator)
        XCTAssertEqual(place.path, ["laptop", "pairing"])
    }

    func testAPageHasTheEnvironmentAroundTheStack() async throws {
        place.path = ["chat"]
        try await until { self.place.photographedPages == ["chat"] }
    }
}
