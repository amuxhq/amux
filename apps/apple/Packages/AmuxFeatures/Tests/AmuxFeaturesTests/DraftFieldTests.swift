import AmuxCore
import AmuxValues
import AmuxWords
import UIKit
import XCTest
@testable import AmuxFeatures

/// The composer's field: chips among the words where they were put, each
/// one undone on its own, and the caret kept in view as the field grows.
@MainActor
final class DraftFieldTests: XCTestCase {
    /// A message held in memory, as a new agent's first message is.
    private final class Box: DraftSurface {
        var message = Draft(parts: [])
        var files: [[UInt8]: Data] = [:]

        func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? {
            let blob = BlobRef(naming: data, name: name, mime: mime)
            files[blob.hash] = data
            return image ? .image(blob) : .file(blob)
        }

        func pastesAsAttachment(_ words: String) -> Bool { words.split(separator: "\n").count > 10 }
        func bytes(of blob: BlobRef) -> Data? { files[blob.hash] }
    }

    private func field(_ box: Box, words: String, width: CGFloat = 320) -> DraftTextView {
        box.message = Draft(parts: [.text(words)])
        let view = DraftTextView()
        view.frame = CGRect(x: 0, y: 0, width: width, height: 200)
        view.show(box)
        return view
    }

    /// Ends the event the edits so far were made in: the undo manager puts
    /// what one event registered into one step.
    private func nextEvent() {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
    }

    func testAFilePutInGoesWhereTheCaretIsAndStaysThere() throws {
        let box = Box()
        let view = field(box, words: "Look now")
        view.selectedRange = NSRange(location: 5, length: 0)
        let file = try XCTUnwrap(box.take(Data("log".utf8), name: "run.log", mime: "text/plain", image: false))

        view.place([file])

        XCTAssertEqual(box.message.parts, [.text("Look "), .attachment(file), .text(" now")])
        XCTAssertEqual(box.message.text, "Look \u{FFFC} now")
        XCTAssertEqual(view.selectedRange, NSRange(location: 7, length: 0), "the caret after the chip and its space")
    }

    func testAPictureAttachedWhileTheFieldIsAwayGoesAfterEverything() throws {
        let box = Box()
        box.message = Draft(parts: [.text("Look")])
        DraftFieldHandle().attach(Data("png".utf8), name: "a.png", mime: "image/png", image: true, to: box)
        XCTAssertEqual(box.message.text, "Look \u{FFFC}")
        XCTAssertEqual(box.message.attachments?.count, 1)
    }

    func testPuttingInAChipAndTakingItOutAreEachAStepOfTheirOwn() throws {
        let box = Box()
        let view = field(box, words: "Look now")
        view.selectedRange = NSRange(location: 5, length: 0)
        let file = try XCTUnwrap(box.take(Data("log".utf8), name: "run.log", mime: "text/plain", image: false))
        view.place([file])
        nextEvent()
        let placed = box.message
        view.remove(at: 5)
        nextEvent()
        XCTAssertEqual(box.message.text, "Look  now")

        view.undoManager?.undo()
        XCTAssertEqual(box.message, placed, "undo puts the chip back, and only the chip")
        view.undoManager?.undo()
        XCTAssertEqual(box.message, Draft(parts: [.text("Look now")]), "a second undo takes it out again")
        view.undoManager?.redo()
        XCTAssertEqual(box.message, placed)
    }

    func testALongPasteStandsAsOneChipAtTheCaret() {
        let box = Box()
        let view = field(box, words: "Why?")
        view.pasteboard = UIPasteboard.withUniqueName()
        let log = (1...12).map { "line \($0)" }.joined(separator: "\n")
        view.pasteboard.string = log
        view.selectedRange = NSRange(location: 0, length: 0)

        view.paste(nil)

        XCTAssertEqual(box.message.parts, [.attachment(.text(name: "Pasted text", text: log)), .text(" Why?")])
        UIPasteboard.remove(withName: view.pasteboard.name)
    }

    func testAChipCopiedAndPastedBackIsTheAttachmentNotItsName() throws {
        let box = Box()
        let view = field(box, words: "a b")
        view.pasteboard = UIPasteboard.withUniqueName()
        view.selectedRange = NSRange(location: 2, length: 0)
        let file = try XCTUnwrap(box.take(Data("x".utf8), name: "x.txt", mime: "text/plain", image: false))
        view.place([file])
        view.selectedRange = NSRange(location: 2, length: 1)
        view.copy(nil)
        XCTAssertEqual(view.pasteboard.string, "[x.txt]", "elsewhere it reads as its name")
        view.selectedRange = NSRange(location: view.text.utf16.count, length: 0)

        view.paste(nil)

        XCTAssertEqual(box.message.attachments, [file, file])
        UIPasteboard.remove(withName: view.pasteboard.name)
    }

    func testTheCaretStaysInViewAsTheFieldGrowsToItsMostAndScrolls() {
        let box = Box()
        let view = field(box, words: "")
        let lines = 1...4
        view.frame.size.height = view.height(forWidth: 320, lines: lines)
        view.layoutIfNeeded()
        let short = view.frame.height

        // Words from outside the field, as dictation or a reply puts them:
        // the caret goes after them.
        box.message = Draft(parts: [.text((1...20).map { "line \($0)" }.joined(separator: "\n"))])
        view.show(box)
        view.frame.size.height = view.height(forWidth: 320, lines: lines)
        view.layoutIfNeeded()

        XCTAssertGreaterThan(view.frame.height, short, "the field grew with its words")
        XCTAssertGreaterThan(view.contentOffset.y, 0, "past its most lines the field scrolls")
        XCTAssertTrue(view.caretShows, "the caret, at the end, is in view")
    }

    func testANewAgentsFirstMessageHoldsItsFilesUntilItGoes() throws {
        let first = NewAgentMessage()
        first.message = Draft(parts: [.text("Look at")])
        let png = Data("png".utf8)
        DraftFieldHandle().attach(png, name: "a.png", mime: "image/png", image: true, to: first)

        let picture = try XCTUnwrap(first.message.attachments?.first)
        XCTAssertEqual(first.message.parts, [.text("Look at "), .attachment(picture)])
        XCTAssertEqual(picture.blob.flatMap(first.bytes(of:)), png, "held here until the agent exists")
        XCTAssertNil(first.refusal)
    }

    /// The paste's Show All is drawn small; a thumb a little off it still
    /// finds it rather than the words.
    func testAPastesShowAllIsWhereAFingerFindsIt() throws {
        let log = (1...14).map { "line \($0)" }.joined(separator: "\n")
        let paste = IOSPasteView(
            log, expanded: false, toggle: {},
            theme: IOSFeedTheme.of(design: .app, dynamicTypeSize: .large))
        paste.frame = CGRect(origin: .zero, size: paste.size(within: 300))
        paste.layoutIfNeeded()
        let button = try XCTUnwrap(paste.button)
        XCTAssertEqual(paste.title, "Show all 14 lines")
        XCTAssertTrue(paste.bounds.contains(button.frame), "inside the well, where its taps arrive: \(button.frame) in \(paste.bounds)")
        let below = CGPoint(x: button.frame.midX, y: button.frame.maxY + 6)
        XCTAssertTrue(paste.hitTest(CGPoint(x: button.frame.midX, y: button.frame.midY), with: nil) === button, "on it")
        XCTAssertTrue(paste.hitTest(below, with: nil) === button, "a little under it")
        XCTAssertEqual(button.actions(forTarget: paste, forControlEvent: .touchUpInside)?.isEmpty, false, "a tap toggles it")
    }
}
