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
    private var heard: [(text: String, rev: UInt64)] = []
    /// What the core does with the next edit, when it is more than keep it.
    private var answer: ((Words) -> GivenView)?

    override func setUp() async throws {
        view = NativeTextView(frame: CGRect(x: 0, y: 0, width: 300, height: 100))
        view.delegate = self
        field = CoreField(
            view, plain: [.font: view.font ?? .systemFont(ofSize: 13)], piece: { Piece($0) },
            given: { [unowned self] in given },
            typed: { [unowned self] words, rev in
                heard.append((words.text, rev))
                given = answer?(words) ?? GivenView(rev: rev, words: words)
                answer = nil
            })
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

    func testEachEditIsHeardOnceAndWhole() {
        type("a")
        type("b")
        XCTAssertEqual(heard.map(\.text), ["a", "ab"])
        XCTAssertEqual(heard.map(\.rev), [1, 1])
        XCTAssertEqual(text, "ab")
    }

    func testOtherWordsReplaceThese() {
        type("draft")
        give("sent back", rev: 2)
        XCTAssertEqual(text, "sent back")
        XCTAssertEqual(field.caret, 9)
        XCTAssertEqual(heard.count, 1, "the core does not hear its own words")
        type("!")
        XCTAssertEqual(heard.last?.text, "sent back!")
        XCTAssertEqual(heard.last?.rev, 2)
    }

    func testTheCaretKeepsWhatStoodAfterIt() {
        give("one two", rev: 2)
        place(4)
        give("one \u{FFFC}two", files: [FileId(5)], rev: 3)
        XCTAssertEqual(field.caret, 5)
        type("x")
        XCTAssertEqual(heard.last?.text, "one \u{FFFC}xtwo")
    }

    func testFilesStandWhereTheCoreHasThem() {
        give("\u{FFFC}and \u{FFFC}", files: [FileId(1), FileId(2)], rev: 2)
        var edits: [Words] = []
        answer = { edits.append($0); return GivenView(rev: 2, words: $0) }
        type("!")
        XCTAssertEqual(edits, [Words(text: "\u{FFFC}and \u{FFFC}!", files: [1, 2])])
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
        answer = { _ in GivenView(rev: 3, words: Words(text: "\u{FFFC}ab日本", files: [FileId(1)])) }
        type("日本")
        XCTAssertEqual(heard.map(\.text), ["ab日本"])
        XCTAssertEqual(heard.map(\.rev), [1], "said to be made to the words it was made to")
        XCTAssertEqual(text, "\u{FFFC}ab日本")
        XCTAssertEqual(field.caret, 5)
    }

    func testAnInputMethodThatLetsGoIsHeard() {
        compose("にほん")
        view.unmarkText()
        XCTAssertEqual(heard.map(\.text), ["にほん"])
        XCTAssertEqual(text, "にほん")
    }

    func testWhatIsComposedIsFinishedBeforeSomethingElseIsDone() {
        compose("にほん")
        field.finish()
        XCTAssertEqual(heard.map(\.text), ["にほん"])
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
        XCTAssertEqual(heard.map(\.text), ["にほん"])
        XCTAssertEqual(heard.map(\.rev), [1])
        XCTAssertEqual(text, "にほん")
        field.finish()
        XCTAssertEqual(heard.count, 1)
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
        XCTAssertEqual(heard.last?.text, "look ")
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
}
#else
extension CoreFieldTests: UITextViewDelegate {
    func textViewDidChange(_: UITextView) { field?.edited() }
}
#endif
