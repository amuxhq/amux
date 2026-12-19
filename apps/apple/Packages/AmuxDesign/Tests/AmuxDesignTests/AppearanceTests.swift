import UIKit
import XCTest
@testable import AmuxDesign

final class AppearanceTests: XCTestCase {
    func testEveryAppearanceResolvesAUserInterfaceStyle() {
        XCTAssertEqual(Appearance.allCases.map(\.rawValue), ["light", "dark"])
        XCTAssertEqual(Appearance.light.uiInterfaceStyle, .light)
        XCTAssertEqual(Appearance.dark.uiInterfaceStyle, .dark)
    }
}
