import AmuxAppCore
import AmuxValues
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// A heading on the card beside a chat folds its section at a click and
/// opens it at the next, however often. The fold once showed for the first
/// two clicks only, while every click after them was kept and not drawn.
///
/// The card is a live chat's, given a list of tasks; each click's fold is
/// answered as the core answers it, with the card that has the section
/// folded or open. The clicks are events handed to a window past the edge
/// of every display: nothing reaches the window server's pointer.
@MainActor
final class ChatCardClicks: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    /// The card as the core last handed it over, and what folding it asks.
    @Observable
    final class Held {
        var card: CardView
        var folds = 0
        init(_ card: CardView) { self.card = card }
    }

    func testAHeadingFoldsItsSectionAtEveryClick() async throws {
        let desk = try await LiveDesk(steps: #"{"text": {"chunks": ["Ready."]}}, "turn_end""#)
        self.desk = desk
        let chat = try await desk.startAgent()
        try await desk.idle(chat)
        var card = try await desk.value("the chat's card") { chat.parts.card }
        let fold = Act.card(chat.id, .fold(.tasks))
        card.tasks = TasksView(
            done: 1, total: 2, current: "",
            entries: [TaskLine(subject: "One", mark: .done), TaskLine(subject: "Two", mark: .todo)])
        let tasks = SectionLine(section: .tasks, count: 1, folded: false, urgent: nil, fold: .ready(fold))
        card.sections = []
        let held = Held(card)
        let doing = DeskDoing(send: { intent in
            guard case .act(fold) = intent else { return }
            held.folds += 1
            held.card.sections[0].folded.toggle()
        })

        var height: CGFloat = 0
        let view = Card(held: held, chat: chat.id)
            .environment(\.desk, doing)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            .frame(width: 320, height: 500, alignment: .top)
        let window = OffDisplayWindow(
            contentRect: CGRect(x: 0, y: 0, width: 320, height: 500), styleMask: [.borderless], backing: .buffered,
            defer: false)
        window.isReleasedWhenClosed = false
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        window.contentView = NSHostingView(rootView: view)
        window.orderBack(nil)
        defer {
            window.contentView = nil
            window.orderOut(nil)
            window.close()
        }
        try await Task.sleep(for: .milliseconds(300))
        // The card without sections ends where the heading's rule begins:
        // past it, the rule, then half the heading's height.
        let heading = NSPoint(x: 160, y: 500 - (height - 4 + 9 + 13))
        held.card.sections = [tasks]
        try await Task.sleep(for: .milliseconds(300))
        let open = height

        for click in 1...6 {
            try await AmuxMacTests.click(window, at: heading)
            XCTAssertEqual(held.folds, click, "click \(click) asked to fold")
            if click.isMultiple(of: 2) {
                XCTAssertEqual(height, open, "open after click \(click)")
            } else {
                XCTAssertLessThan(height, open, "folded after click \(click)")
            }
        }
    }

    private struct Card: View {
        let held: Held
        let chat: ChatId

        var body: some View { ChatCardView(chat: chat, card: held.card) }
    }
}
