import AmuxAppCore

#if canImport(AppKit)
import AppKit

public typealias NativeTextView = NSTextView
#else
import UIKit

public typealias NativeTextView = UITextView
#endif

/// Something standing for a file among the words of a field.
@MainActor
public protocol FilePiece: NSTextAttachment {
    var file: FileId { get }
}

/// Holds a native text view and the core's words level.
///
/// The text view owns what is being written: its caret, selection, undo and
/// whatever an input method is composing. Each edit is handed to the core
/// whole. The core hands words back only under a new number, and only then
/// do they replace what the view holds.
///
/// Nothing crosses in either direction while an input method composes: half
/// a word is nobody's words yet, and replacing the text would throw it away.
/// Once it is committed the edit goes with the number of the words it was
/// made to, so the core can make it to the newer ones, which come back at
/// once.
@MainActor
public final class CoreField {
    private unowned let view: NativeTextView
    private let plain: [NSAttributedString.Key: Any]
    private let piece: (FileId) -> any FilePiece
    /// What the core has for the field now.
    private let given: () -> GivenView?
    /// Hands the core an edit: the whole of the words, and the number of
    /// those they were made from.
    private let typed: (Words, UInt64) -> Void
    /// The number of the words the view was last given.
    private var rev: UInt64?
    private var putting = false
    /// Counts edits forwarded to `typed`, so `finish()` can flush uncommitted
    /// text when `view.commit()` does not fire the toolkit's change delegate
    /// (as on iOS `UITextView.unmarkText()`) without double-sending on macOS.
    private var editCount = 0

    /// The view tells it of every change to its text with ``edited()``.
    public init(
        _ view: NativeTextView, plain: [NSAttributedString.Key: Any],
        piece: @escaping (FileId) -> any FilePiece,
        given: @escaping () -> GivenView?, typed: @escaping (Words, UInt64) -> Void
    ) {
        self.view = view
        self.plain = plain
        self.piece = piece
        self.given = given
        self.typed = typed
        level()
    }

    /// The view's text changed, or an input method has done with it.
    public func edited() {
        guard !view.composing, !putting, let rev else { return }
        editCount &+= 1
        typed(words, rev)
        level()
    }

    /// Ends what an input method is composing, as the person leaving the
    /// field does. Done before anything else of the same turn, so a message
    /// sent has its last word.
    public func finish() {
        guard view.composing else { return }
        let before = editCount
        view.commit()
        if editCount == before { edited() }
    }

    /// Takes the core's words if they are others than the view was given.
    public func level() {
        guard !view.composing, let given = given(), given.rev != rev else { return }
        rev = given.rev
        put(given.words)
    }

    /// Rebinds to another field's words, dropping the previous revision so the
    /// new field's words always load even if both share a revision number.
    public func reset() {
        finish()
        rev = nil
        level()
    }

    /// Where the caret is, as the core counts places.
    public var caret: UInt32 { UInt32(view.selection.location) }

    // MARK: - The text

    private var words: Words {
        let text = view.words
        var files: [FileId] = []
        text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: text.length)) { value, _, _ in
            if let piece = value as? any FilePiece { files.append(piece.file) }
        }
        return Words(text: text.string, files: files)
    }

    private func put(_ words: Words) {
        let text = NSMutableAttributedString()
        var files = words.files.makeIterator()
        let runs = words.text.split(separator: "\u{FFFC}", omittingEmptySubsequences: false)
        for (at, run) in runs.enumerated() {
            if at > 0, let file = files.next() {
                let mark = NSMutableAttributedString(attachment: piece(file))
                mark.addAttributes(plain, range: NSRange(location: 0, length: mark.length))
                text.append(mark)
            }
            text.append(NSAttributedString(string: String(run), attributes: plain))
        }
        let caret = caret(in: text.string as NSString)
        putting = true
        view.replace(with: text)
        putting = false
        view.selection = NSRange(location: caret, length: 0)
    }

    /// Where the caret goes in other words: before what stood after it, as
    /// when something is put in there or ahead of everything, else at the
    /// end.
    private func caret(in now: NSString) -> Int {
        let was = view.words.string as NSString
        let after = was.substring(from: NSMaxRange(view.selection))
        return now.hasSuffix(after) ? now.length - (after as NSString).length : now.length
    }
}

// What the two toolkits call the same things.
#if canImport(AppKit)
extension NSTextView {
    fileprivate var composing: Bool { hasMarkedText() }
    fileprivate var words: NSTextStorage { textStorage! }
    fileprivate var selection: NSRange {
        get { selectedRange() }
        set { setSelectedRange(newValue) }
    }

    fileprivate func commit() {
        unmarkText()
        inputContext?.discardMarkedText()
    }

    /// Undone by one ⌘Z of its own, as if it had been typed. What went with
    /// a message is not brought back that way.
    fileprivate func replace(with text: NSAttributedString) {
        guard text.length > 0 else {
            words.setAttributedString(text)
            undoManager?.removeAllActions()
            didChangeText()
            return
        }
        let whole = NSRange(location: 0, length: words.length)
        breakUndoCoalescing()
        guard shouldChangeText(in: whole, replacementString: text.string) else { return }
        words.replaceCharacters(in: whole, with: text)
        didChangeText()
        breakUndoCoalescing()
    }
}
#else
extension UITextView {
    fileprivate var composing: Bool { markedTextRange != nil }
    fileprivate var words: NSTextStorage { textStorage }
    fileprivate var selection: NSRange {
        get { selectedRange }
        set { selectedRange = newValue }
    }

    fileprivate func commit() { unmarkText() }

    /// UIKit keeps no undo of a text put in whole.
    fileprivate func replace(with text: NSAttributedString) { attributedText = text }
}
#endif
