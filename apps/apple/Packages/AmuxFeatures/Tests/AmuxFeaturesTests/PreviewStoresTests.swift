import Foundation
import XCTest

@testable import AmuxFeatures

/// Previews' web data is the app's, shared by every account signed in, so
/// each account removes only the stores it made.
@MainActor
final class PreviewStoresTests: XCTestCase {
    private let workspace = "6f1d2c4e-8a3b-5c7d-9e0f-1a2b3c4d5e6f"

    override func setUp() {
        for account in ["a", "b"] { UserDefaults.standard.removeObject(forKey: "previews.stores.\(account)") }
    }

    func testTheSameWorkspaceInTwoAccountsKeepsTwoStores() {
        let a = PreviewStores.identifier(account: "a", workspace: workspace)
        let b = PreviewStores.identifier(account: "b", workspace: workspace)
        XCTAssertNotEqual(a, b)
        XCTAssertEqual(a, PreviewStores.identifier(account: "a", workspace: workspace), "the name is stable")
    }

    func testOneAccountsPruneLeavesAnothersStores() async {
        let a = PreviewStores.made(account: "a", workspace: workspace)
        let b = PreviewStores.made(account: "b", workspace: workspace)
        await PreviewStores.prune(keeping: [], account: "a")
        XCTAssertEqual(UserDefaults.standard.stringArray(forKey: "previews.stores.a"), [])
        XCTAssertEqual(UserDefaults.standard.stringArray(forKey: "previews.stores.b"), [b.uuidString])
        XCTAssertNotEqual(a, b)
    }

    func testAPruneKeepsTheWorkspacesTheFleetStillHas() async {
        let kept = PreviewStores.made(account: "a", workspace: workspace)
        _ = PreviewStores.made(account: "a", workspace: "gone")
        await PreviewStores.prune(keeping: [workspace], account: "a")
        XCTAssertEqual(UserDefaults.standard.stringArray(forKey: "previews.stores.a"), [kept.uuidString])
    }
}
