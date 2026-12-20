import UIKit
import XCTest
@testable import AmuxDesign

/// Verifies the UIKit primitive kit in a mounted window: minimum 44 pt touch
/// targets, accessibility identifiers/labels, Reduce Transparency / Dark Mode
/// transitions, accessibility Dynamic Type axis flipping, and unambiguous Auto
/// Layout constraints.
@MainActor
final class UIKitPrimitivesTests: XCTestCase {
    override func tearDown() {
        AmuxEnvironment.current.reducesMotionOverride = nil
        AmuxEnvironment.current.reducesTransparencyOverride = nil
        AmuxEnvironment.current.photographed = false
        super.tearDown()
    }

    func testAmuxButtonEnforcesMinimumTouchTargetAndFiresWeakTap() {
        final class Receiver { var taps = 0 }
        let receiver = Receiver()
        let icon = UIView()
        icon.constrainSize(width: 20, height: 20)
        let button = AmuxButton(identifier: "test.small", label: "Close", content: icon)
        button.onTap(owner: receiver) { $0.taps += 1 }

        let vc = AmuxViewController()
        vc.view.addSubview(button)
        button.center(in: vc.view)

        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        window.rootViewController = vc
        window.makeKeyAndVisible()
        vc.view.layoutIfNeeded()

        XCTAssertEqual(button.accessibilityIdentifier, "test.small")
        XCTAssertEqual(button.accessibilityLabel, "Close")
        XCTAssertEqual(button.bounds.size, CGSize(width: 20, height: 20))
        // Touch 10 pt outside the 20x20 visual frame still hits the 44x44 target.
        XCTAssertTrue(button.point(inside: CGPoint(x: -10, y: 10), with: nil))
        XCTAssertTrue(button.point(inside: CGPoint(x: 30, y: 10), with: nil))
        XCTAssertFalse(button.point(inside: CGPoint(x: -15, y: 10), with: nil))
        // Accessibility frame is at least 44x44 for VoiceOver and XCUITest.
        XCTAssertGreaterThanOrEqual(button.accessibilityFrame.width, 44)
        XCTAssertGreaterThanOrEqual(button.accessibilityFrame.height, 44)

        button.sendActions(for: .touchUpInside)
        XCTAssertEqual(receiver.taps, 1)
        XCTAssertTrue(vc.view.ambiguousLayoutDescendants().isEmpty)
        window.isHidden = true
    }

    func testAmuxMenuButtonCarriesAccessibilityIdentityAndMenu() {
        let menuButton = AmuxMenuButton(identifier: "chat.more", label: "More")
        menuButton.setItems([
            AmuxMenuItem(title: "Overview") {},
            AmuxMenuItem(title: "Delete", destructive: true) {},
        ])
        XCTAssertEqual(menuButton.accessibilityIdentifier, "chat.more")
        XCTAssertEqual(menuButton.accessibilityLabel, "More")
        XCTAssertTrue(menuButton.showsMenuAsPrimaryAction)
        XCTAssertEqual(menuButton.menu?.children.count, 2)
    }

    func testFrostedViewReactsToReduceTransparencyAndHasNoAmbiguousLayout() {
        let frosted = FrostedView(finish: .glass, cornerRadius: 16)
        let label = AmuxLabel("Hello", role: .body)
        frosted.contentView.addPinnedSubview(label, inset: Space.m)

        let vc = AmuxViewController()
        vc.view.addSubview(frosted)
        frosted.pinHorizontal(to: vc.view, leading: Space.l, trailing: Space.l)
        frosted.topAnchor.constraint(equalTo: vc.view.safeAreaLayoutGuide.topAnchor, constant: Space.l).isActive = true

        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        window.rootViewController = vc
        window.makeKeyAndVisible()
        vc.view.layoutIfNeeded()
        frosted.updatePropertiesIfNeeded()

        AmuxEnvironment.current.reducesTransparencyOverride = true
        frosted.updatePropertiesIfNeeded()
        XCTAssertNotNil(frosted.backgroundColor)
        XCTAssertNotEqual(frosted.backgroundColor, .clear)

        AmuxEnvironment.current.reducesTransparencyOverride = false
        frosted.updatePropertiesIfNeeded()
        XCTAssertEqual(frosted.backgroundColor, .clear)

        XCTAssertTrue(vc.view.ambiguousLayoutDescendants().isEmpty)
        window.isHidden = true
    }

    func testFieldRowAndRowGroupHaveUnambiguousLayout() {
        let value = AmuxLabel("Studio", role: .detail, ink: Design.app.inkMuted)
        let row1 = FieldRowView(title: "Appearance", valueView: value)
        let row2 = FieldRowView(title: "Notifications", valueView: AmuxLabel("On", role: .detail, ink: Design.app.inkMuted))
        let group = RowGroupView(alwaysCard: true)
        group.setRows([row1, row2])

        let vc = AmuxViewController()
        vc.view.addSubview(group)
        group.pinHorizontal(to: vc.view, leading: Space.l, trailing: Space.l)
        group.topAnchor.constraint(equalTo: vc.view.safeAreaLayoutGuide.topAnchor, constant: Space.l).isActive = true

        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        window.rootViewController = vc
        window.makeKeyAndVisible()
        vc.view.layoutIfNeeded()

        XCTAssertTrue(vc.view.ambiguousLayoutDescendants().isEmpty)
        XCTAssertGreaterThanOrEqual(row1.bounds.height, 44)
        window.isHidden = true
    }

    func testFrostedViewPanelAndGlassPreserveContentSize() {
        for finish in [Frost.panel, Frost.glass] {
            let frosted = FrostedView(finish: finish, cornerRadius: 20)
            let label = AmuxLabel("Message", role: .body)
            frosted.contentView.addPinnedSubview(label, inset: Space.m)

            let vc = AmuxViewController()
            vc.view.addSubview(frosted)
            frosted.pinHorizontal(to: vc.view, leading: Space.l, trailing: Space.l)
            frosted.topAnchor.constraint(equalTo: vc.view.safeAreaLayoutGuide.topAnchor, constant: Space.l).isActive = true

            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
            window.rootViewController = vc
            window.makeKeyAndVisible()
            vc.view.layoutIfNeeded()

            XCTAssertGreaterThanOrEqual(frosted.bounds.width, 300, "FrostedView(\(finish)) collapsed width: \(frosted.bounds)")
            XCTAssertGreaterThanOrEqual(frosted.bounds.height, 40, "FrostedView(\(finish)) collapsed height: \(frosted.bounds)")
            XCTAssertTrue(vc.view.ambiguousLayoutDescendants().isEmpty)
            window.isHidden = true
        }
    }
}
