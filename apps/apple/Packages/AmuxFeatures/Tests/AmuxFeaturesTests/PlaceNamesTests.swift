import AmuxWords
import XCTest
@testable import AmuxFeatures

/// One way of writing where an agent runs, for every line that has room for
/// only one.
final class PlaceNamesTests: XCTestCase {
    func testTheLocalSuffixIsDropped() {
        XCTAssertEqual(PlaceNames.host("Adas-MacBook-Pro.local"), "Adas-MacBook-Pro")
        XCTAssertEqual(PlaceNames.host("studio.LOCAL"), "studio")
        XCTAssertEqual(PlaceNames.host("studio"), "studio")
        XCTAssertEqual(PlaceNames.host(".local"), ".local")
    }
}
