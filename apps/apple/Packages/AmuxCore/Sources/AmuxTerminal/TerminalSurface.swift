import AmuxValues
import Foundation

/// The terminals of an open chat's workspace as an app's page reads and
/// drives them: the one on screen, the list to switch among, and what the
/// person does to them. The chat model is one; a storybook's is still.
@MainActor
public protocol TerminalSurface: AnyObject {
    /// The open terminal; nil while it opens, or with none open.
    var terminal: TerminalScreen? { get }
    /// The workspace's terminals.
    var terminals: TerminalListView? { get }
    /// Why the terminal could not be opened.
    var terminalProblem: String? { get }
    /// What was typed last was dropped, the terminal being out of reach.
    var terminalUnsent: Bool { get }

    /// The last screen of a terminal opened here before, or the open one's;
    /// nil for one not opened yet.
    func terminalScreen(_ id: String) -> TerminalScreen?
    /// Opens terminal `id`, or with none the one used last, or a new one,
    /// `cols` by `rows`. Answers which opening this is, to leave it by;
    /// `opened` hears which terminal it found or made, even once another is
    /// asked for or it is left.
    @discardableResult
    func openTerminal(
        _ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool, opened: @escaping @MainActor (String) -> Void
    ) -> Int
    /// Leaves the terminal `opening` opened, unless another was opened
    /// since: the page of one can go after the next one's has come.
    func leaveTerminal(_ opening: Int)
    func endTerminal(_ id: String)
    func renameTerminal(_ id: String, to name: String)
    /// Puts a command, rows or the screen in the composer as an attachment.
    func sendToChat(_ of: TerminalCaptureOf)

    func pressTerminal(_ press: TerminalKeyPress)
    /// A key of the row above a phone's keyboard.
    func terminalRowKey(_ key: TerminalRowKey)
    /// The key row's ⌃: arms it for the next key, or `double` locks it.
    func terminalControl(double: Bool)
    func pasteTerminal(_ text: String)
    /// A click on the screen: in the command being typed it moves the
    /// cursor there, and answers true.
    func tapTerminal(line: UInt32, column: UInt32) -> Bool
    func wheelTerminal(up: Bool, line: UInt32, column: UInt32)
    func focusTerminal(_ focused: Bool)
    func resizeTerminal(cols: Int, rows: Int)
    /// "Use this window": the terminal takes this view's size again.
    func raiseTerminal()
    func terminalAppearance(dark: Bool)
    /// The text of a selection or of a command's output, history not read
    /// yet included; nil when it could not be read, which it says itself.
    func copyTerminal(_ of: TerminalCopyOf) async -> String?
    /// How far ← and → move the cursor in the command being typed; nil when
    /// the shell does not say it is taking one.
    func terminalCursorRoom() -> TerminalCursorRoom?
    func terminalWord(at point: TerminalPoint) -> TerminalSelection?
}

extension TerminalSurface {
    @discardableResult
    public func openTerminal(_ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool) -> Int {
        openTerminal(id, new: new, cols: cols, rows: rows, dark: dark, opened: { _ in })
    }
}
