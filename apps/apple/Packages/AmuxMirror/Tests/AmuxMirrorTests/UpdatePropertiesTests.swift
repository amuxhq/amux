import AmuxAppCore
import AmuxDeskScreens
import AmuxPhoneScreens
import Observation
import XCTest

#if os(macOS)
import AppKit
#else
import UIKit
#endif

@testable import AmuxMirror

/// Verifies that UIKit's (iOS 26) and AppKit's (macOS 26) native
/// `updateProperties()` lifecycle tracks `@Observable` reads through
/// `Parts<Whole>` (`ObservationRegistrar`) with per-part isolation.
@MainActor
final class UpdatePropertiesTests: XCTestCase {
    private struct Sample {
        var title: String
        var count: Int
    }

    #if os(macOS)
    private final class SampleView: NSView {
        let parts: Parts<Sample>
        var updates = 0
        var lastTitle = ""
        private lazy var cycle = ObservationCycle(
            onInvalidate: { [weak self] in self?.needsLayout = true },
            run: { [weak self] in self?.updateProperties() }
        )

        init(parts: Parts<Sample>) {
            self.parts = parts
            super.init(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window != nil { cycle.mount() } else { cycle.unmount() }
        }

        override func layout() {
            cycle.updateIfNeeded()
            super.layout()
        }

        func updateProperties() {
            updates += 1
            lastTitle = parts.title
        }

        func updatePropertiesIfNeeded() {
            cycle.updateIfNeeded()
        }
    }

    private final class SampleController: NSViewController {
        let parts: Parts<Sample>
        var updates = 0
        var lastTitle = ""
        private lazy var cycle = ObservationCycle(
            onInvalidate: { [weak self] in self?.viewIfLoaded?.needsLayout = true },
            run: { [weak self] in self?.updateProperties() }
        )

        init(parts: Parts<Sample>) {
            self.parts = parts
            super.init(nibName: nil, bundle: nil)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override func loadView() {
            view = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        }

        override func viewDidAppear() {
            super.viewDidAppear()
            cycle.mount()
        }

        override func viewWillLayout() {
            cycle.updateIfNeeded()
            super.viewWillLayout()
        }

        func mountForWindow() {
            cycle.mount()
        }

        func updateProperties() {
            updates += 1
            lastTitle = parts.title
        }

        func updatePropertiesIfNeeded() {
            cycle.updateIfNeeded()
        }
    }

    func testAppKitUpdatePropertiesTracksPartsWithIsolation() {
        _ = NSApplication.shared
        let parts = Parts(Sample(title: "first", count: 1))
        let view = SampleView(parts: parts)
        let controller = SampleController(parts: parts)
        controller.view.addSubview(view)
        let window = NSWindow(
            contentRect: NSRect(x: -2000, y: -2000, width: 200, height: 100),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentViewController = controller
        controller.mountForWindow()
        controller.view.layoutSubtreeIfNeeded()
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
        window.close()
    }
    #else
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
    #endif
}
