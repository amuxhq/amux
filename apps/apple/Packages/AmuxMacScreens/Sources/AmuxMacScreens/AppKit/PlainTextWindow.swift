import AppKit

/// A window whose one-line fields take text as typed. Addresses, paths,
/// names and commands go into these fields, and the system field editor's
/// smart quotes, dashes, replacements and corrections would quietly change
/// them.
public final class PlainTextWindow: NSWindow {
    private lazy var plainEditor: NSTextView = {
        let editor = NSTextView()
        editor.isFieldEditor = true
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticDashSubstitutionEnabled = false
        editor.isAutomaticTextReplacementEnabled = false
        editor.isAutomaticSpellingCorrectionEnabled = false
        editor.isContinuousSpellCheckingEnabled = false
        editor.inlinePredictionType = .no
        return editor
    }()

    public override func fieldEditor(_ createFlag: Bool, for object: Any?) -> NSText? {
        guard object is NSTextField else { return super.fieldEditor(createFlag, for: object) }
        return plainEditor
    }
}
