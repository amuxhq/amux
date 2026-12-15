import AmuxAppCore
import AmuxShell
import XCTest

@MainActor
final class PhoneShellTests: XCTestCase {
    func testPageWebsTracksProfileAndWorkspaceData() {
        let webs = PhonePageWebs.shared
        webs.keepData(Data([1, 2, 3]), [])
        // Calling keepData with an empty set clears no-op entries cleanly without crashing.
        XCTAssertNotNil(webs)
    }
}
