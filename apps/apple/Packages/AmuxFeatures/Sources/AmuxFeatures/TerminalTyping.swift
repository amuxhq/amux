import AmuxAppCore
import UIKit

/// What the keyboard types a drawn terminal through: it has the keyboard and
/// gives on what is typed. Nothing of it shows.
///
/// The line being edited is the shell's, so all the text system knows of here
/// is what an input method is composing.
final class TerminalTyping: UIView, UITextInput {
    var press: (TerminalKeyPress) -> Void = { _ in }
    var focusChanged: (Bool) -> Void = { _ in }
    var pastes: () -> Void = {}

    private var composing = ""
    private var caret = 0
    private var floated: CGFloat = 0
    weak var inputDelegate: (any UITextInputDelegate)?
    lazy var tokenizer: any UITextInputTokenizer = UITextInputStringTokenizer(textInput: self)
    var markedTextStyle: [NSAttributedString.Key: Any]?

    // MARK: - The keyboard

    override var canBecomeFirstResponder: Bool { true }

    @discardableResult
    override func becomeFirstResponder() -> Bool {
        let had = isFirstResponder
        let took = super.becomeFirstResponder()
        if took && !had { focusChanged(true) }
        return took
    }

    @discardableResult
    override func resignFirstResponder() -> Bool {
        let had = isFirstResponder
        let left = super.resignFirstResponder()
        if left && had {
            composing = ""
            focusChanged(false)
        }
        return left
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        action == #selector(paste(_:))
            ? UIPasteboard.general.hasStrings : super.canPerformAction(action, withSender: sender)
    }

    /// Asked for by a hardware keyboard's Command-V.
    override func paste(_ sender: Any?) { pastes() }

    private func press(named key: TerminalNamedKey) {
        press(.named(key: key, shift: false, control: false, alt: false, command: false))
    }

    /// A hardware keyboard's keys that type nothing, as key commands so a held
    /// one repeats.
    override var keyCommands: [UIKeyCommand]? { Self.commands }

    private static let named: [(String, TerminalNamedKey)] = [
        (UIKeyCommand.inputUpArrow, .up), (UIKeyCommand.inputDownArrow, .down), (UIKeyCommand.inputLeftArrow, .left),
        (UIKeyCommand.inputRightArrow, .right), (UIKeyCommand.inputEscape, .escape), ("\t", .tab),
        (UIKeyCommand.inputHome, .home), (UIKeyCommand.inputEnd, .end), (UIKeyCommand.inputPageUp, .pageUp),
        (UIKeyCommand.inputPageDown, .pageDown), (UIKeyCommand.inputDelete, .delete),
        (UIKeyCommand.f1, .f1), (UIKeyCommand.f2, .f2), (UIKeyCommand.f3, .f3), (UIKeyCommand.f4, .f4),
        (UIKeyCommand.f5, .f5), (UIKeyCommand.f6, .f6), (UIKeyCommand.f7, .f7), (UIKeyCommand.f8, .f8),
        (UIKeyCommand.f9, .f9), (UIKeyCommand.f10, .f10), (UIKeyCommand.f11, .f11), (UIKeyCommand.f12, .f12),
        ("\u{8}", .backspace),
    ]

    private static let commands: [UIKeyCommand] = {
        func command(_ input: String, _ flags: UIKeyModifierFlags) -> UIKeyCommand {
            let command = UIKeyCommand(input: input, modifierFlags: flags, action: #selector(keyed(_:)))
            command.wantsPriorityOverSystemBehavior = true
            return command
        }
        let held: [UIKeyModifierFlags] = [[], .shift, .control, .alternate, [.shift, .control], [.shift, .alternate]]
        return named.dropLast().flatMap { key in held.map { command(key.0, $0) } }
            + [command("\u{8}", .alternate)]
            + "abcdefghijklmnopqrstuvwxyz[]\\/ ".flatMap {
                [command(String($0), .control), command(String($0), [.control, .alternate])]
            }
    }()

    @objc private func keyed(_ command: UIKeyCommand) {
        guard let input = command.input else { return }
        let flags = command.modifierFlags
        let (shift, control, alt) = (flags.contains(.shift), flags.contains(.control), flags.contains(.alternate))
        if let key = Self.named.first(where: { $0.0 == input })?.1 {
            press(.named(key: key, shift: shift, control: control, alt: alt, command: false))
        } else {
            press(.chord(character: input, shift: shift, control: control, alt: alt, command: false))
        }
    }

    // A shell's words are not prose.
    var autocapitalizationType: UITextAutocapitalizationType { get { .none } set {} }
    var autocorrectionType: UITextAutocorrectionType { get { .no } set {} }
    var spellCheckingType: UITextSpellCheckingType { get { .no } set {} }
    var smartQuotesType: UITextSmartQuotesType { get { .no } set {} }
    var smartDashesType: UITextSmartDashesType { get { .no } set {} }
    var smartInsertDeleteType: UITextSmartInsertDeleteType { get { .no } set {} }
    var inlinePredictionType: UITextInlinePredictionType { get { .no } set {} }
    var writingToolsBehavior: UIWritingToolsBehavior { get { .none } set {} }

    // MARK: - Typing

    /// There is always something to delete, as far as a keyboard knows.
    var hasText: Bool { true }

    func insertText(_ text: String) {
        composing = ""
        caret = 0
        switch text {
        case "\n", "\r": press(named: .enter)
        case "\t": press(named: .tab)
        default: press(.text(text: text))
        }
    }

    func deleteBackward() {
        if composing.isEmpty { return press(named: .backspace) }
        composing.removeLast()
        caret = length
    }

    func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        composing = markedText ?? ""
        caret = min(length, selectedRange.location + selectedRange.length)
    }

    func unmarkText() {
        if !composing.isEmpty { insertText(composing) }
    }

    /// Holding the space bar moves the shell's cursor, a column at a time.
    func beginFloatingCursor(at point: CGPoint) { floated = point.x }

    func updateFloatingCursor(at point: CGPoint) {
        let column: CGFloat = 9
        while abs(point.x - floated) >= column {
            let on = point.x > floated
            press(named: on ? .right : .left)
            floated += on ? column : -column
        }
    }

    func endFloatingCursor() {}

    // MARK: - What is being composed

    private final class Position: UITextPosition {
        let at: Int
        init(_ at: Int) { self.at = at }
    }

    private final class Span: UITextRange {
        let (from, to): (Int, Int)
        init(_ from: Int, _ to: Int) { (self.from, self.to) = (from, to) }
        override var start: UITextPosition { Position(from) }
        override var end: UITextPosition { Position(to) }
        override var isEmpty: Bool { from == to }
    }

    private var length: Int { composing.utf16.count }

    var markedTextRange: UITextRange? { composing.isEmpty ? nil : Span(0, length) }
    var selectedTextRange: UITextRange? {
        get { Span(caret, caret) }
        set {}
    }

    func text(in range: UITextRange) -> String? {
        guard let range = range as? Span else { return nil }
        let units = Array(composing.utf16)
        let (from, to) = (max(0, min(units.count, range.from)), max(0, min(units.count, range.to)))
        return from < to ? String(decoding: units[from..<to], as: UTF16.self) : ""
    }

    func replace(_ range: UITextRange, withText text: String) { insertText(text) }

    var beginningOfDocument: UITextPosition { Position(0) }
    var endOfDocument: UITextPosition { Position(length) }

    func textRange(from: UITextPosition, to: UITextPosition) -> UITextRange? {
        guard let from = from as? Position, let to = to as? Position else { return nil }
        return Span(min(from.at, to.at), max(from.at, to.at))
    }

    func position(from position: UITextPosition, offset: Int) -> UITextPosition? {
        guard let at = (position as? Position)?.at, (0...length).contains(at + offset) else { return nil }
        return Position(at + offset)
    }

    func position(from position: UITextPosition, in direction: UITextLayoutDirection, offset: Int) -> UITextPosition? {
        self.position(from: position, offset: direction == .left || direction == .up ? -offset : offset)
    }

    func compare(_ position: UITextPosition, to other: UITextPosition) -> ComparisonResult {
        let (one, two) = ((position as? Position)?.at ?? 0, (other as? Position)?.at ?? 0)
        return one == two ? .orderedSame : one < two ? .orderedAscending : .orderedDescending
    }

    func offset(from: UITextPosition, to: UITextPosition) -> Int {
        ((to as? Position)?.at ?? 0) - ((from as? Position)?.at ?? 0)
    }

    func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection) -> UITextPosition? {
        direction == .left || direction == .up ? range.start : range.end
    }

    func characterRange(byExtending position: UITextPosition, in direction: UITextLayoutDirection) -> UITextRange? {
        let at = (position as? Position)?.at ?? 0
        return direction == .left || direction == .up ? Span(0, at) : Span(at, length)
    }

    func baseWritingDirection(
        for position: UITextPosition, in direction: UITextStorageDirection
    ) -> NSWritingDirection { .leftToRight }
    func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}

    func caretRect(for position: UITextPosition) -> CGRect { bounds }
    func firstRect(for range: UITextRange) -> CGRect { bounds }
    func selectionRects(for range: UITextRange) -> [UITextSelectionRect] { [] }
    func closestPosition(to point: CGPoint) -> UITextPosition? { Position(caret) }
    func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? { range.start }
    func characterRange(at point: CGPoint) -> UITextRange? { nil }
}
