import AmuxAppCore
import AmuxMirror
import AmuxValues
import AppKit

/// The text view a message is written in, bound to the app's core
/// (``CoreField``) and `MacEnvironment.current.keys`. Rebinds in place when
/// the chat switches so switching chats does not tear down and recreate the
/// text view.
@MainActor
final class MessageFieldView: MessageTextView, SurfaceActiveAware {
    private var chat: ChatMirror
    private let files: PickedFiles
    private let bytes: (BlobRef) -> Data?
    private let act: (Act) -> Void
    private var field: CoreField!
    private var mountedTarget: KeysTarget?
    private weak var mountedKeys: FocusFollower<KeysTarget>?
    private var isSurfaceActive = true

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
            typed: { [unowned self] edit in write(.typed(edit)) },
            caretAway: .init(
                known: { [unowned self] in composer.caretAway },
                says: { [unowned self] away in act(.composer(chat.id, .caretAway(away))) }))
        submit = { [unowned self] in _ = press(composer.keys.enter) }
        key = { [unowned self] key in
            switch key {
            case .up: press(composer.keys.up)
            case .down: press(composer.keys.down)
            case .tab: press(composer.keys.tab)
            case .escape: press(composer.keys.escape)
            }
        }
    }

    isolated deinit {
        unmountKeys()
    }

    /// Rebinds to `chat` when switching chats or re-opening a chat mirror,
    /// then brings the displayed words and chips level with the core.
    func bind(_ next: ChatMirror) {
        let switched = chat.id != next.id
        if chat !== next {
            field.finish()
            chat = next
            if switched { undoManager?.removeAllActions() }
            field.reset()
        }
        syncKeysMount()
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

    func setSurfaceActive(_ active: Bool) {
        guard isSurfaceActive != active else { return }
        isSurfaceActive = active
        isEditable = active
        if active {
            syncKeysMount()
        } else {
            unmountKeys()
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil && isSurfaceActive {
            syncKeysMount()
        } else {
            unmountKeys()
        }
    }

    override func becomeFirstResponder() -> Bool {
        let took = super.becomeFirstResponder()
        if took {
            let target = KeysTarget.field(.message(chat.id))
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    MacEnvironment.current.keys?.took(target)
                }
            }
        }
        return took
    }

    override func resignFirstResponder() -> Bool {
        let gave = super.resignFirstResponder()
        if gave {
            let target = KeysTarget.field(.message(chat.id))
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    MacEnvironment.current.keys?.lost(target)
                }
            }
        }
        return gave
    }

    private func syncKeysMount() {
        guard window != nil, isSurfaceActive else {
            unmountKeys()
            return
        }
        let target = KeysTarget.field(.message(chat.id))
        let keys = MacEnvironment.current.keys
        if mountedTarget == target, mountedKeys === keys { return }
        unmountKeys()
        guard let keys else { return }
        mountedTarget = target
        mountedKeys = keys
        keys.mount(target) { [weak self] in
            guard let self else { return false }
            self.handle?.focus()
            return self.window?.firstResponder === self
        }
    }

    private func unmountKeys() {
        if let mountedTarget {
            mountedKeys?.unmount(mountedTarget)
        }
        mountedTarget = nil
        mountedKeys = nil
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

    override func setSelectedRanges(
        _ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting: Bool
    ) {
        super.setSelectedRanges(ranges, affinity: affinity, stillSelecting: stillSelecting)
        field?.selected()
    }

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
