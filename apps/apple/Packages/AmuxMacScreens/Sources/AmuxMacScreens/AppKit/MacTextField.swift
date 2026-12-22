import AppKit

/// Told when a text field takes the keys.
///
/// AppKit's own `controlTextDidBeginEditing` comes with the first letter
/// typed, not when the field is clicked into or given the keys, so a field
/// that shows it has them, or says so elsewhere, cannot go by that.
@MainActor
protocol FieldFocusDelegate: NSTextFieldDelegate {
    func fieldTookFocus()
}

/// A plain text field whose delegate hears that it took the keys.
class MacTextField: NSTextField {
    override func becomeFirstResponder() -> Bool {
        let took = super.becomeFirstResponder()
        if took { reportFocus() }
        return took
    }
}

/// `MacTextField` for a secret.
final class MacSecureTextField: NSSecureTextField {
    override func becomeFirstResponder() -> Bool {
        let took = super.becomeFirstResponder()
        if took { reportFocus() }
        return took
    }
}

extension NSTextField {
    /// The window is still handing the keys over while it asks, so the
    /// delegate hears once it is done, if the field has them still.
    fileprivate func reportFocus() {
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.currentEditor() != nil else { return }
                (self.delegate as? any FieldFocusDelegate)?.fieldTookFocus()
            }
        }
    }
}

extension NSTextField {
    /// Keeps a field set larger than the body to one line. AppKit's own
    /// `usesSingleLineMode` draws Geist above that size higher than the
    /// editor does, so the placeholder sat above the caret. It also joins
    /// pasted lines, which `joinLines` does here.
    func keepToOneLine() {
        cell?.wraps = false
        cell?.isScrollable = true
    }

    /// Joins the lines of what was just pasted; call as the text changes.
    /// Edited through the editor, so undoing the paste undoes this with it.
    func joinLines() {
        guard let editor = currentEditor() as? NSTextView else { return }
        let caret = editor.selectedRange()
        var joined = false
        while true {
            let line = (editor.string as NSString).rangeOfCharacter(from: .newlines)
            guard line.location != NSNotFound else { break }
            editor.insertText(" ", replacementRange: line)
            joined = true
        }
        if joined { editor.setSelectedRange(caret) }
    }
}

extension Selector {
    /// What a field is told of a key that edits nothing.
    static let noCommand = Selector(("noop:"))
}

extension NSEvent {
    /// Command-Return edits no text, so a field hears of it as `.noCommand`.
    var isCommandReturn: Bool {
        type == .keyDown && (keyCode == 36 || keyCode == 76) && modifierFlags.contains(.command)
    }
}
