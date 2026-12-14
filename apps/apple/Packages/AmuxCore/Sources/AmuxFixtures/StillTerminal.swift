import AmuxTerminal
import AmuxValues
import Observation

/// A terminal standing still for an app's storybook: one screen, with the
/// workspace's list around it. Scrolling and selecting work; nothing typed
/// goes anywhere.
@MainActor
@Observable
public final class StillTerminal: TerminalSurface {
    public let terminal: TerminalScreen?
    public let terminals: TerminalListView?
    public let terminalProblem: String?
    public let terminalUnsent = false

    public init(_ delta: TerminalDelta?, problem: String? = nil) {
        terminal = delta.map { TerminalScreen($0) }
        terminals = TerminalStills.list
        terminalProblem = problem
    }

    public func terminalScreen(_ id: String) -> TerminalScreen? { terminal }
    public func openTerminal(
        _ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool, opened: @escaping @MainActor (String) -> Void
    ) -> Int { 0 }
    public func leaveTerminal(_ opening: Int) {}
    public func endTerminal(_ id: String) {}
    public func renameTerminal(_ id: String, to name: String) {}
    public func sendToChat(_ of: TerminalCaptureOf) {}
    public func pressTerminal(_ press: TerminalKeyPress) {}
    public func terminalRowKey(_ key: TerminalRowKey) {}
    public func terminalControl(double: Bool) {}
    public func pasteTerminal(_ text: String) {}
    public func tapTerminal(line: UInt32, column: UInt32) -> Bool { false }
    public func wheelTerminal(up: Bool, line: UInt32, column: UInt32) {}
    public func focusTerminal(_ focused: Bool) {}
    public func resizeTerminal(cols: Int, rows: Int) {}
    public func raiseTerminal() {}
    public func terminalAppearance(dark: Bool) {}
    public func copyTerminal(_ of: TerminalCopyOf) async -> String? { nil }
    public func terminalCursorRoom() -> TerminalCursorRoom? { nil }
    public func terminalWord(at point: TerminalPoint) -> TerminalSelection? { nil }
}
