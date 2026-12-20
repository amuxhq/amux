import AmuxMirror
import AppKit
import Observation
import XCTest
@testable import AmuxMacScreens

@Observable
@MainActor
fileprivate final class MacPrimitiveTestState {
    var title: String
    var unrelated: Int

    init(title: String, unrelated: Int) {
        self.title = title
        self.unrelated = unrelated
    }
}

@MainActor
final class MacPrimitivesTests: XCTestCase {
    private final class ObservingSampleView: MacView {
        var reads = 0
        var lastTitle = ""
        let label = MacLabel("", size: .body)
        let box: MacPrimitiveTestState

        init(box: MacPrimitiveTestState) {
            self.box = box
            super.init(frame: .zero)
            addPinnedSubview(label, inset: 8)
        }

        override func updateProperties() {
            reads += 1
            lastTitle = box.title
            label.stringValue = box.title
        }
    }

    func testMacViewTracksPartsWithIsolationAndHasNoAmbiguousLayout() {
        _ = NSApplication.shared
        let box = MacPrimitiveTestState(title: "Alpha", unrelated: 0)
        let sample = ObservingSampleView(box: box)
        let surface = MacSurfaceView(
            fill: MacPalette.card, border: MacPalette.edge, borderWidth: 1, cornerRadius: Radius.card)
        surface.addPinnedSubview(sample, inset: 12)

        let window = NSWindow(
            contentRect: NSRect(x: -2000, y: -2000, width: 400, height: 200),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = surface
        surface.layoutSubtreeIfNeeded()

        let initialReads = sample.reads
        XCTAssertGreaterThanOrEqual(initialReads, 1)
        XCTAssertEqual(sample.lastTitle, "Alpha")
        XCTAssertTrue(surface.ambiguousLayoutDescendants().isEmpty)

        // Mutating an unread property does not re-run updateProperties.
        box.unrelated = 42
        surface.layoutSubtreeIfNeeded()
        XCTAssertEqual(sample.reads, initialReads)

        // Mutating the read property triggers exactly one updateProperties pass.
        box.title = "Beta"
        surface.layoutSubtreeIfNeeded()
        XCTAssertEqual(sample.reads, initialReads + 1)
        XCTAssertEqual(sample.lastTitle, "Beta")
        XCTAssertEqual(sample.label.stringValue, "Beta")

        window.close()
    }

    func testMacButtonFiresWeakClickAndRespectsDisabledState() {
        final class Receiver { var clicks = 0 }
        let receiver = Receiver()
        let label = MacLabel("Open")
        let button = MacButton(label: "Open", help: "Open item", content: label)
        button.onClick(owner: receiver) { $0.clicks += 1 }

        XCTAssertTrue(button.accessibilityPerformPress())
        XCTAssertEqual(receiver.clicks, 1)

        button.isEnabled = false
        XCTAssertFalse(button.accessibilityPerformPress())
        XCTAssertEqual(receiver.clicks, 1)
    }
}
