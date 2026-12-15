import AmuxAppCore
import AmuxDeskScreens
import Observation
import XCTest

@testable import AmuxMirror

/// The copy of the screen against the core that made it.
@MainActor
final class MirrorTests: XCTestCase {
    /// Whatever moved, in whatever order, the copy ends as the screen the
    /// core ends with.
    func testACopyBroughtLevelStepByStepIsTheWholeScreen() {
        let (changes, end) = DeskScreens.visit()
        XCTAssertGreaterThan(changes.count, 40)
        let copy = DeskMirror(changes[0])
        for change in changes.dropFirst() {
            XCTAssertNil(change.opened)
            copy.apply(change)
        }
        XCTAssertGreaterThan(copy.chat?.rows.count ?? 0, 20)
        assertLevel(copy, with: DeskMirror(end))
    }

    /// A key typed draws the composer again and leaves the feed alone.
    func testOnlyWhatReadAPartThatMovedIsDrawnAgain() throws {
        let copy = DeskScreens.window("composer-written")
        let chat = try XCTUnwrap(copy.chat)
        let drawn = Drawn()
        withObservationTracking { _ = chat.parts.feed } onChange: { drawn.feed = true }
        withObservationTracking { _ = chat.rows } onChange: { drawn.rows = true }
        withObservationTracking { _ = chat.parts.composer } onChange: { drawn.composer = true }
        var composer = chat.parts.composer
        composer.blank.toggle()
        copy.shared.apply([.chat(chat.id, .composer(composer))])
        XCTAssertTrue(drawn.composer)
        XCTAssertFalse(drawn.feed)
        XCTAssertFalse(drawn.rows)
        XCTAssertEqual(chat.parts.composer, composer)
    }

    private final class Drawn: @unchecked Sendable {
        var feed = false, rows = false, composer = false
    }

    private func assertLevel(_ copy: DeskMirror, with whole: DeskMirror) {
        XCTAssertEqual(copy.frame.whole, whole.frame.whole)
        XCTAssertEqual(copy.shared.pages.whole, whole.shared.pages.whole)
        XCTAssertEqual(copy.shared.agents, whole.shared.agents)
        XCTAssertEqual(Set(copy.shared.chats.keys), Set(whole.shared.chats.keys))
        for (id, chat) in whole.shared.chats {
            XCTAssertEqual(copy.shared.chats[id]?.parts.whole, chat.parts.whole)
            XCTAssertEqual(copy.shared.chats[id]?.rows, chat.rows)
            XCTAssertEqual(copy.shared.chats[id]?.terminal, chat.terminal)
            XCTAssertEqual(copy.shared.chats[id]?.review, chat.review)
        }
        XCTAssertEqual(Set(copy.shared.files.keys), Set(whole.shared.files.keys))
        for (of, files) in whole.shared.files {
            XCTAssertEqual(copy.shared.files[of]?.parts.whole, files.parts.whole)
            XCTAssertEqual(copy.shared.files[of]?.rows, files.rows)
        }
    }

    /// Applying phone frame parts updates only the moved part and isolates observation.
    func testPhoneMirrorAppliesFramePartsAndIsolatesObservation() {
        let initialFrame = PhoneFrame(
            tab: .agents,
            tabs: [],
            stack: [],
            back: .hidden,
            sheet: nil,
            offers: PhoneOffers(newAgent: .hidden, settings: .hidden, accounts: .hidden),
            waiting: nil,
            notMade: nil,
            gone: nil,
            keys: nil,
            offer: false
        )
        let pages = DeskScreens.window("composer-written").shared.pages.whole
        let first = PhoneChanges(
            opened: PhoneOpened(frame: initialFrame, pages: pages),
            frame: [],
            shared: [],
            effects: []
        )
        let mirror = PhoneMirror(first)
        XCTAssertEqual(mirror.frame.whole, initialFrame)

        let moved = PhoneDrawn()
        withObservationTracking { _ = mirror.frame.tab } onChange: { moved.tab = true }
        withObservationTracking { _ = mirror.frame.stack } onChange: { moved.stack = true }
        withObservationTracking { _ = mirror.frame.offer } onChange: { moved.offer = true }

        mirror.apply(PhoneChanges(
            opened: nil,
            frame: [
                .tab(.devices),
                .accountOffer(true),
                .waiting("hello"),
            ],
            shared: [],
            effects: []
        ))
        XCTAssertTrue(moved.tab)
        XCTAssertTrue(moved.offer)
        XCTAssertFalse(moved.stack)
        XCTAssertEqual(mirror.frame.tab, .devices)
        XCTAssertEqual(mirror.frame.offer, true)
        XCTAssertEqual(mirror.frame.waiting, "hello")
    }

    private final class PhoneDrawn: @unchecked Sendable {
        var tab = false, stack = false, offer = false
    }
}
