import AmuxAppCore
import Observation
import UIKit
import XCTest

@testable import AmuxMirror

/// Verifies that UIKit's native `updateProperties()` lifecycle (iOS 26)
/// tracks `@Observable` reads through `Parts<Whole>`
/// (`ObservationRegistrar`) with per-part isolation.
@MainActor
final class UpdatePropertiesTests: XCTestCase {
    private struct Sample {
        var title: String
        var count: Int
    }

    private final class SampleView: UIView {
        let parts: Parts<Sample>
        var updates = 0
        var lastTitle = ""

        init(parts: Parts<Sample>) {
            self.parts = parts
            super.init(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override func updateProperties() {
            super.updateProperties()
            updates += 1
            lastTitle = parts.title
        }
    }

    private final class SampleController: UIViewController {
        let parts: Parts<Sample>
        var updates = 0
        var lastTitle = ""

        init(parts: Parts<Sample>) {
            self.parts = parts
            super.init(nibName: nil, bundle: nil)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override func updateProperties() {
            super.updateProperties()
            updates += 1
            lastTitle = parts.title
        }
    }

    func testUIKitUpdatePropertiesTracksPartsWithIsolation() {
        let parts = Parts(Sample(title: "first", count: 1))
        let view = SampleView(parts: parts)
        let controller = SampleController(parts: parts)
        controller.loadViewIfNeeded()
        controller.view.addSubview(view)
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        window.rootViewController = controller
        window.makeKeyAndVisible()
        controller.updatePropertiesIfNeeded()
        view.updatePropertiesIfNeeded()

        let initialViewUpdates = view.updates
        let initialControllerUpdates = controller.updates
        XCTAssertGreaterThanOrEqual(initialViewUpdates, 1)
        XCTAssertGreaterThanOrEqual(initialControllerUpdates, 1)
        XCTAssertEqual(view.lastTitle, "first")
        XCTAssertEqual(controller.lastTitle, "first")

        // Mutating an unread part (`count`) must NOT invalidate either view or controller.
        parts.set(\.count, 2)
        controller.updatePropertiesIfNeeded()
        view.updatePropertiesIfNeeded()
        XCTAssertEqual(view.updates, initialViewUpdates)
        XCTAssertEqual(controller.updates, initialControllerUpdates)

        // Mutating the read part (`title`) MUST invalidate both.
        parts.set(\.title, "second")
        controller.updatePropertiesIfNeeded()
        view.updatePropertiesIfNeeded()
        XCTAssertEqual(view.updates, initialViewUpdates + 1)
        XCTAssertEqual(controller.updates, initialControllerUpdates + 1)
        XCTAssertEqual(view.lastTitle, "second")
        XCTAssertEqual(controller.lastTitle, "second")
        window.isHidden = true
    }
}
