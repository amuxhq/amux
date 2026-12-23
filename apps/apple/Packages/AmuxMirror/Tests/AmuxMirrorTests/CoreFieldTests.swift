import AmuxAppCore
import XCTest

@testable import AmuxMirror

#if canImport(AppKit)
import AppKit
#else
import UIKit
#endif

/// A field and the core's words kept level while a person types, with the
/// keyboard and with an input method that composes.
@MainActor
final class CoreFieldTests: XCTestCase {
    private final class Piece: NSTextAttachment, FilePiece {
        let file: FileId
        init(_ file: FileId) {
            self.file = file
            super.init(data: nil, ofType: nil)
        }
        required init?(coder: NSCoder) { fatalError() }
    }

    private var view: NativeTextView!
    private var field: CoreField!
    /// The core's side: what it has for the field, and the edits it heard.
    private var given = GivenView(rev: 1, words: Words(text: "", files: []))
    private var heard: [Edit] = []
    /// What it heard of the caret.
    private var away: [Bool] = []
    /// What the core does with the next edit, when it is more than keep it.
    private var answer: (() -> GivenView)?

    override func setUp() async throws {
        view = NativeTextView(frame: CGRect(x: 0, y: 0, width: 300, height: 100))
        #if canImport(AppKit)
        // Laid out by TextKit 1, as the app's fields are: AppKit tells nobody
        // of an undo in a view of TextKit 2.
        _ = view.layoutManager
        #endif
        view.delegate = self
        field = CoreField(
            view, plain: [.font: view.font ?? .systemFont(ofSize: 13)], piece: { Piece($0) },
            given: { [unowned self] in given },
            typed: { [unowned self] edit in
                heard.append(edit)
                if let answer { given = answer() }
                answer = nil
            },
            caretAway: .init(known: { false }, says: { [unowned self] in away.append($0) }))
    }

    private func edit(_ text: String, at: Range<UInt32>, rev: UInt64 = 1) -> Edit {
        Edit(rev: rev, start: at.lowerBound, end: at.upperBound, words: Words(text: text, files: []))
    }

    private func give(_ text: String, files: [FileId] = [], rev: UInt64) {
        given = GivenView(rev: rev, words: Words(text: text, files: files))
        field.level()
    }

    private var text: String {
        get {
            #if canImport(AppKit)
            view.string
            #else
            view.text
            #endif
        }
    }

    private func type(_ text: String) {
        #if canImport(AppKit)
        view.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
        #else
        view.insertText(text)
        #endif
    }

    private func compose(_ text: String) {
        let end = NSRange(location: (text as NSString).length, length: 0)
        #if canImport(AppKit)
        view.setMarkedText(text, selectedRange: end, replacementRange: NSRange(location: NSNotFound, length: 0))
        #else
        view.setMarkedText(text, selectedRange: end)
        #endif
    }

    private func place(_ at: Int) {
        #if canImport(AppKit)
        view.setSelectedRange(NSRange(location: at, length: 0))
        #else
        view.selectedRange = NSRange(location: at, length: 0)
        #endif
    }

    func testEachEditIsHeardOnceWhereItWasMade() {
        type("a")
        type("b")
        XCTAssertEqual(heard, [edit("a", at: 0..<0), edit("b", at: 1..<1)])
        XCTAssertEqual(text, "ab")
    }

    func testOtherWordsReplaceThese() {
        type("draft")
        give("sent back", rev: 2)
        XCTAssertEqual(text, "sent back")
        XCTAssertEqual(field.caret, 9)
        XCTAssertEqual(heard.count, 1, "the core does not hear its own words")
        type("!")
        XCTAssertEqual(heard.last, edit("!", at: 9..<9, rev: 2))
    }

    func testTheCaretKeepsWhatStoodAfterIt() {
        give("one two", rev: 2)
        place(4)
        give("one \u{FFFC}two", files: [FileId(5)], rev: 3)
        XCTAssertEqual(field.caret, 5)
        type("x")
        XCTAssertEqual(heard.last, edit("x", at: 5..<5, rev: 3))
    }

    func testTheCaretLeavingTheEndIsSaidOnceAndSoIsItsReturn() {
        type("/comp")
        XCTAssertEqual(away, [], "typing keeps it at the end")
        place(0)
        place(2)
        XCTAssertEqual(away, [true])
        type("x")
        place(6)
        XCTAssertEqual(away, [true, false])
        place(1)
        give("", rev: 2)
        XCTAssertEqual(away, [true, false, true, false], "the core's own words leave it at their end")
    }

    func testFilesStandWhereTheCoreHasThem() {
        give("\u{FFFC}and \u{FFFC}", files: [FileId(1), FileId(2)], rev: 2)
        type("!")
        XCTAssertEqual(heard, [edit("!", at: 6..<6, rev: 2)])
        place(1)
        #if canImport(AppKit)
        view.deleteBackward(nil)
        #else
        view.deleteBackward()
        #endif
        XCTAssertEqual(heard.last, edit("", at: 0..<1, rev: 2))
    }

    /// The core gets new words while an input method composes: a file was
    /// attached ahead of everything. What is being composed stays as it is,
    /// and once it is committed both are there, once each.
    func testWordsGivenWhileComposingWaitForIt() {
        type("ab")
        heard = []
        compose("に")
        compose("にほ")
        give("\u{FFFC}ab", files: [FileId(1)], rev: 2)
        XCTAssertEqual(text, "abにほ", "what is composed is not disturbed")
        compose("にほん")
        XCTAssertTrue(heard.isEmpty, "half a word is nobody's")
        answer = { GivenView(rev: 3, words: Words(text: "\u{FFFC}ab日本", files: [FileId(1)])) }
        type("日本")
        XCTAssertEqual(heard, [edit("日本", at: 2..<2)], "said to be made to the words it was made to")
        XCTAssertEqual(text, "\u{FFFC}ab日本")
        XCTAssertEqual(field.caret, 5)
    }

    func testAnInputMethodThatLetsGoIsHeard() {
        compose("にほん")
        view.unmarkText()
        XCTAssertEqual(heard, [edit("にほん", at: 0..<0)])
        XCTAssertEqual(text, "にほん")
    }

    func testWhatIsComposedIsFinishedBeforeSomethingElseIsDone() {
        compose("にほん")
        field.finish()
        XCTAssertEqual(heard, [edit("にほん", at: 0..<0)])
        XCTAssertEqual(text, "にほん")
        field.finish()
        XCTAssertEqual(heard.count, 1)
    }

    /// On iOS, `UITextView.unmarkText()` does not invoke `textViewDidChange`;
    /// `finish()` must still flush the committed text exactly once.
    func testFinishFlushesCommittedTextWithoutDelegateCallback() {
        compose("にほん")
        view.delegate = nil
        field.finish()
        XCTAssertEqual(heard, [edit("にほん", at: 0..<0)])
        XCTAssertEqual(text, "にほん")
        field.finish()
        XCTAssertEqual(heard.count, 1)
    }

    /// Swift has these two equal, and the core counts one letter in the first
    /// and two in the second.
    func testAnAccentWrittenAnotherWayIsAnEdit() throws {
        var held = GivenView(rev: 1, words: Words(text: "caf\u{E9}", files: []))
        let now = Words(text: "cafe\u{301}", files: [])
        let heard = try XCTUnwrap(held.typed(now))
        XCTAssertEqual([heard.start, heard.end], [3, 4])
        XCTAssertEqual(Array(heard.words.text.unicodeScalars), ["e", "\u{301}"])
        XCTAssertNil(held.typed(now))
        let next = held.typed(Words(text: "cafe\u{301}s", files: []))
        XCTAssertEqual(next, edit("s", at: 5..<5))
    }

    #if canImport(AppKit)
    func testWhatTheCorePutInIsUndoneByItself() {
        let undo = UndoManager()
        undoing = undo
        undo.groupsByEvent = false
        view.allowsUndo = true
        undo.beginUndoGrouping()
        type("look ")
        undo.endUndoGrouping()
        undo.beginUndoGrouping()
        give("look \u{FFFC}", files: [FileId(1)], rev: 2)
        undo.endUndoGrouping()
        undo.undo()
        XCTAssertEqual(text, "look ")
        XCTAssertEqual(heard.last, edit("", at: 5..<6, rev: 2))
        // A message sent is not brought back this way.
        give("", rev: 3)
        XCTAssertFalse(undo.canUndo)
    }

    private var undoing: UndoManager?
    func undoManager(for view: NSTextView) -> UndoManager? { undoing }
    #endif
}

#if canImport(AppKit)
extension CoreFieldTests: NSTextViewDelegate {
    func textDidChange(_: Notification) { field?.edited() }
    func textViewDidChangeSelection(_: Notification) { field?.selected() }
}
#else
extension CoreFieldTests: UITextViewDelegate {
    func textViewDidChange(_: UITextView) { field?.edited() }
    func textViewDidChangeSelection(_: UITextView) { field?.selected() }
}
#endif
