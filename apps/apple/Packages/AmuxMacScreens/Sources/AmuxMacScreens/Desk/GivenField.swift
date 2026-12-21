import AmuxAppCore
import AmuxMirror
import AmuxValues
import AppKit

/// A one-line AppKit text field whose words the core keeps (`Given`), syncing
/// edits back with `rev` and optionally participating in `KeysTarget` focus.
public final class GivenFieldView: NSTextField, NSTextFieldDelegate {
    private let fieldId: FieldId
    private let desk: DeskDoing
    private var rev: UInt64?
    private var lastGivenText = ""
    public var onSubmit: (@MainActor () -> Void)?

    init(field: FieldId, given: Given, prompt: String, size: TextSize = .body, desk: DeskDoing) {
        self.fieldId = field
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        placeholderString = prompt
        font = Faces.ui(size)
        textColor = Palette.nsText
        isBezeled = true
        bezelStyle = .roundedBezel
        delegate = self
        update(given: given)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    public func update(given: Given) {
        lastGivenText = given.words.text
        guard given.rev != rev else { return }
        rev = given.rev
        if stringValue != given.words.text {
            stringValue = given.words.text
        }
    }

    public func controlTextDidChange(_ obj: Notification) {
        guard let rev else { return }
        let now = stringValue
        guard now != lastGivenText else { return }
        lastGivenText = now
        desk.act(fieldTyped(field: fieldId, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    public func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.insertNewline(_:)), let onSubmit {
            onSubmit()
            return true
        }
        return false
    }
}
