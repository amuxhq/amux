import Foundation
import XCTest

/// A person's hand on the running app, for watching how a page feels under it.
///
/// The app's door acts inside the app, which no gesture of the system's sees:
/// going back by a swipe, the keyboard dragged away, a flick caught. These are
/// touches the system delivers. Whoever drives says what to do in files of a
/// directory both can see, named in `AMUX_HAND_DIRECTORY`: `step-N.json` holds
/// moves, `step-N.done` says they were made, and `end` ends it.
///
/// Places are in points of the screen. A move is one of
/// `{"tap": [x, y]}`, `{"twice": [x, y]}`, `{"pinch": scale}` around the
/// middle of the screen, `{"notice": seconds it is waited
/// for}`, which taps the banner of a notification,
/// `{"hold": [x, y], "for": s}`, `{"type": "words"}`, `{"key": "up", "with":
/// ["control"]}` for a key of a hardware keyboard, `{"wait": s}` and
/// `{"drag": [x, y, x, y], "speed": points a second, "rest": seconds held at
/// the end, "after": seconds held before}`.
final class HandTests: XCTestCase {
    func testFollowTheHand() throws {
        // Nobody says what it is to do.
        guard let path = ProcessInfo.processInfo.environment["AMUX_HAND_DIRECTORY"] else { return }
        let directory = URL(fileURLWithPath: path, isDirectory: true)
        let app = XCUIApplication(bundleIdentifier: "sh.amux.app")
        let files = FileManager.default
        try Data().write(to: directory.appendingPathComponent("ready"))
        var number = 0
        while !files.fileExists(atPath: directory.appendingPathComponent("end").path) {
            let step = directory.appendingPathComponent("step-\(number).json")
            guard files.fileExists(atPath: step.path) else {
                Thread.sleep(forTimeInterval: 0.02)
                continue
            }
            let moves = try JSONSerialization.jsonObject(with: Data(contentsOf: step))
            for move in moves as? [[String: Any]] ?? [] { make(move, in: app) }
            try Data().write(to: directory.appendingPathComponent("step-\(number).done"))
            number += 1
        }
    }

    /// `.return` types nothing in the simulator.
    private static let keys: [String: XCUIKeyboardKey] = [
        "up": .upArrow, "down": .downArrow, "left": .leftArrow, "right": .rightArrow, "escape": .escape,
        "tab": .tab, "return": .init(rawValue: "\n"), "delete": .delete, "home": .home, "end": .end,
    ]
    private static let modifiers: [String: XCUIElement.KeyModifierFlags] = [
        "command": .command, "control": .control, "option": .option, "shift": .shift,
    ]

    private func make(_ move: [String: Any], in app: XCUIApplication) {
        let numbers = { (name: String) in (move[name] as? [NSNumber])?.map(\.doubleValue) }
        let number = { (name: String) in (move[name] as? NSNumber)?.doubleValue }
        let place = { (x: Double, y: Double) in
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y))
        }
        if let at = numbers("tap") {
            place(at[0], at[1]).tap()
        } else if let at = numbers("twice") {
            place(at[0], at[1]).doubleTap()
        } else if let scale = number("pinch") {
            app.pinch(withScale: scale, velocity: scale > 1 ? 1 : -1)
        } else if let wait = number("notice") {
            let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
            let banner = system.descendants(matching: .any)["NotificationShortLookView"].firstMatch
            if banner.waitForExistence(timeout: wait) { banner.tap() }
        } else if let at = numbers("hold") {
            place(at[0], at[1]).press(forDuration: number("for") ?? 0.6)
        } else if let words = move["type"] as? String {
            app.typeText(words)
        } else if let key = move["key"] as? String {
            let with = (move["with"] as? [String] ?? []).compactMap { Self.modifiers[$0] }
            app.typeKey(Self.keys[key]?.rawValue ?? key, modifierFlags: XCUIElement.KeyModifierFlags(with))
        } else if let wait = number("wait") {
            Thread.sleep(forTimeInterval: wait)
        } else if let way = numbers("drag") {
            place(way[0], way[1]).press(
                forDuration: number("after") ?? 0, thenDragTo: place(way[2], way[3]),
                withVelocity: XCUIGestureVelocity(number("speed") ?? 1000),
                thenHoldForDuration: number("rest") ?? 0)
        }
    }
}
