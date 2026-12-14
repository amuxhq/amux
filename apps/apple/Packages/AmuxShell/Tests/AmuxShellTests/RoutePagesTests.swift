import AmuxCore
import AmuxFeatures
import SwiftUI
import UIKit
import XCTest

@testable import AmuxShell

/// Every route the shell can push opens a page with something on it. A
/// host's row once pushed a placeholder that drew only the word "host",
/// with no working way back.
@MainActor
final class RoutePagesTests: XCTestCase {
    private let machine = HostId(UUID(uuidString: "00000000-0000-0000-0000-00000000000A")!)

    /// One of every route. The switch has no default, so a new route fails
    /// to compile here until it is listed, and so tested.
    private func every() -> [Route] {
        let agent = AgentKey(host: machine, agent: UUID())
        // Subscribing is pushed from Agents here: pushed from Settings it
        // opens inside its sheet, which this test does not raise. The page
        // is the same either way.
        let routes: [Route] = [
            .conversation(agent), .message(agent), .changes(agent), .terminal(agent), .folder(.agent(agent), ""),
            .folder(.device(machine), "~"), .file(.agent(agent), FileLink(path: "src/a.rs")),
            .browser(agent, .link(URL(string: "http://localhost:5173/")!)), .host(machine),
            .paywall(.agents), .closed, .usage(nil),
        ]
        for route in routes {
            switch route {
            case .conversation, .message, .changes, .terminal, .folder, .file, .browser, .host, .paywall, .closed, .usage:
                break
            }
        }
        return routes
    }

    func testEveryPushableRouteOpensABuiltPage() async throws {
        for route in every() {
            let router = Router()
            let surfaces = SurfaceElements()
            func drawn() -> Set<String> { Set(surfaces.stacked.joined().map(\.identifier)) }
            let shell = Shell(
                router: router, accounts: AccountRegistry(), stores: StoreBundle(account: AccountId("pages")),
                signIn: SignInStore(), paywall: PaywallStore(), deletion: DeletionStore()
            ) { _ in }
            let root = shell
                .reportingIdentifiedElements()
                .environment(\.surfaceElements, surfaces)
            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
            window.rootViewController = UIHostingController(rootView: root)
            window.isHidden = false
            router.select(route.tab)
            try await Task.sleep(for: .milliseconds(300))
            let before = drawn()
            router.open(route)
            try await Task.sleep(for: .milliseconds(800))
            let opened = drawn().subtracting(before)
            XCTAssertFalse(
                opened.contains { $0.hasPrefix("page.") },
                "\(route.name) opened a placeholder page: \(opened.sorted())")
            XCTAssertFalse(opened.isEmpty, "\(route.name) opened a page with nothing on it")
            window.isHidden = true
            window.rootViewController = nil
        }
    }
}
