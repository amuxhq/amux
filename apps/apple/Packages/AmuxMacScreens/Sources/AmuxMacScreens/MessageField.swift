import AmuxAppCore
import AmuxMirror
import AmuxValues
import AppKit
import SwiftUI

/// The field of a message the app's core keeps (``CoreField``), drawn and
/// grown as ``DraftField`` is.
struct MessageField: NSViewRepresentable {
    let chat: ChatMirror
    let files: PickedFiles
    let bytes: (BlobRef) -> Data?
    let act: (Act) -> Void
    let placeholder: String
    let lines: ClosedRange<Int>
    let handle: DraftFieldHandle
    var active: Bool = true
    let focused: (Bool) -> Void
    let dropping: (Bool) -> Void

    func makeNSView(context: Context) -> MessageScrollView<MessageFieldView> {
        MessageScrollView(MessageFieldView(chat, files: files, bytes: bytes, act: act))
    }

    func updateNSView(_ scroll: MessageScrollView<MessageFieldView>, context: Context) {
        let view = scroll.field
        view.isEditable = active
        view.isSelectable = active
        view.focused = focused
        view.dropping = dropping
        view.placeholder = placeholder
        handle.view = view
        view.handle = handle
        if active {
            view.bind(chat)
            handle.take()
        }
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: MessageScrollView<MessageFieldView>, context: Context
    ) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        // Read here, so the field is measured again when it changes.
        _ = chat.composerStatic.field
        return CGSize(width: width, height: nsView.field.height(forWidth: width, lines: lines))
    }
}

/// The text view a ``MessageField`` is made of. Rebinds in place when the
/// chat switches so switching chats does not tear down and recreate the text
/// view.
@MainActor
final class MessageFieldView: MessageTextView {
    private var chat: ChatMirror
    private let files: PickedFiles
    private let bytes: (BlobRef) -> Data?
    private let act: (Act) -> Void
    private var field: CoreField!

    private var composer: AmuxAppCore.ComposerView { chat.composerStatic }

    init(
        _ chat: ChatMirror, files: PickedFiles, bytes: @escaping (BlobRef) -> Data?, act: @escaping (Act) -> Void
    ) {
        self.chat = chat
        self.files = files
        self.bytes = bytes
        self.act = act
        super.init()
        field = CoreField(
            self, plain: Self.plain,
            piece: { [unowned self] file in
                guard let chip = composer.chips.first(where: { $0.file == file }) else {
                    preconditionFailure("the core has a chip for every file among the words")
                }
                return FileChip(chip, bytes: bytes)
            },
            given: { [unowned self] in composer.field },
            typed: { [unowned self] words, rev in write(.typed(words: words, rev: rev)) })
        submit = { [unowned self] in _ = press(composer.keys.enter) }
        key = { [unowned self] key in
            switch key {
            case .up: press(composer.keys.up)
            case .down: press(composer.keys.down)
            case .tab: press(composer.keys.tab)
            }
        }
    }

    /// Rebinds to `chat` when switching chats or re-opening a chat mirror,
    /// then brings the displayed words and chips level with the core.
    func bind(_ next: ChatMirror) {
        if chat !== next {
            let switched = chat.id != next.id
            chat = next
            if switched { undoManager?.removeAllActions() }
            field.reset()
        }
        level()
    }

    /// Shows what the core has now, unless the field has it already.
    func level() {
        field.level()
        guard !hasMarkedText() else { return }
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            guard let shown = (value as? FileChip)?.chip,
                let chip = composer.chips.first(where: { $0.file == shown.file }), chip != shown
            else { return }
            words.addAttribute(.attachment, value: FileChip(chip, bytes: bytes), range: range)
        }
    }

    override func finish() { field.finish() }

    /// What a key does here; says whether it is not the field's own.
    private func press(_ offer: Offer) -> Bool {
        if offer == .hidden { return false }
        if let ready = offer.ready {
            act(ready)
            field.level()
        }
        return true
    }

    // The field puts the core's first words in while it is being made.
    override func changed() { field?.edited() }

    private func write(_ what: MessageAct) { act(.composer(chat.id, .write(what))) }

    // MARK: - What is put in

    /// A file goes where the caret is, over what was selected.
    private func caret() -> UInt32 {
        field.finish()
        if selectedRange().length > 0 { replace(selectedRange(), with: NSAttributedString()) }
        return field.caret
    }

    override func attach(_ urls: [URL]) {
        write(.attach(files: urls.map(files.file), at: caret()))
        field.level()
    }

    override func attach(picture png: Data) {
        let taken = Set(composer.chips.compactMap { $0.view.pictured?.name })
        let name = Self.pastedName(besides: taken)
        write(.attach(files: [files.bytes(png, name: name, mime: "image/png")], at: caret()))
        field.level()
    }

    override func attach(pasted words: String) {
        write(.attachText(text: words, at: caret()))
        field.level()
    }
}

/// A file's chip among the words of a message being written.
@MainActor
final class FileChip: AttachmentChip, FilePiece {
    let chip: Chip
    var file: FileId { chip.file }

    init(_ chip: Chip, bytes: @escaping (BlobRef) -> Data?) {
        self.chip = chip
        super.init(chip.view, removable: true, waiting: chip.attaching, bytes: bytes)
    }
}
