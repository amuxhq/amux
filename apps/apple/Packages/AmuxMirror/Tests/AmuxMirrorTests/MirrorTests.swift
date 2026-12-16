import AmuxAppCore
import AmuxDeskScreens
import AmuxPhoneScreens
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

    /// Whatever moved on either phone platform, in whatever order, the copy
    /// ends as the screen the core ends with.
    func testAPhoneCopyBroughtLevelStepByStepIsTheWholeScreen() {
        for platform in ["iphone", "android"] {
            let (changes, end) = PhoneScreens.visit(platform)
            XCTAssertGreaterThan(changes.count, 40, platform)
            let copy = PhoneMirror(changes[0])
            for change in changes.dropFirst() {
                XCTAssertNil(change.opened, platform)
                copy.apply(change)
            }
            assertLevel(copy, with: PhoneMirror(end), platform)
        }
    }

    private func assertLevel(_ copy: PhoneMirror, with whole: PhoneMirror, _ platform: String) {
        XCTAssertEqual(copy.frame.whole, whole.frame.whole, platform)
        assertSharedLevel(copy.shared, with: whole.shared)
    }

    private func assertLevel(_ copy: DeskMirror, with whole: DeskMirror) {
        XCTAssertEqual(copy.frame.whole, whole.frame.whole)
        assertSharedLevel(copy.shared, with: whole.shared)
    }

    private func assertSharedLevel(_ copy: SharedMirror, with whole: SharedMirror) {
        XCTAssertEqual(copy.pages.whole, whole.pages.whole)
        XCTAssertEqual(copy.agents, whole.agents)
        XCTAssertEqual(Set(copy.chats.keys), Set(whole.chats.keys))
        for (id, chat) in whole.chats {
            XCTAssertEqual(copy.chats[id]?.parts.whole, chat.parts.whole)
            XCTAssertEqual(copy.chats[id]?.rows, chat.rows)
            XCTAssertEqual(copy.chats[id]?.terminal, chat.terminal)
            XCTAssertEqual(copy.chats[id]?.review, chat.review)
        }
        XCTAssertEqual(Set(copy.files.keys), Set(whole.files.keys))
        for (of, files) in whole.files {
            XCTAssertEqual(copy.files[of]?.parts.whole, files.parts.whole)
            XCTAssertEqual(copy.files[of]?.rows, files.rows)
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
