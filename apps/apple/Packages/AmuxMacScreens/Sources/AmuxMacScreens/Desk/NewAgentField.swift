import AmuxAppCore
import AmuxMirror
import AmuxValues
import AppKit

/// The first message of an agent being started, embedding `MessageTextView` +
/// `AmuxMirror.CoreField` directly in a native AppKit view wired to
/// `MacEnvironment.current.keys`.
@MainActor
final class NewAgentFieldView: MacView {
    let textView: NewAgentTextView
    let scrollView: MessageScrollView<NewAgentTextView>
    let handle: DraftFieldHandle

    var placeholder: String {
        get { textView.placeholder }
        set { textView.placeholder = newValue }
    }

    var dropFolder: (URL) -> Bool {
        get { textView.dropFolder }
        set { textView.dropFolder = newValue }
    }

    var onFocusChanged: (Bool) -> Void {
        get { textView.focused }
        set { textView.focused = newValue }
    }

    var onDroppingChanged: (Bool) -> Void {
        get { textView.dropping }
        set { textView.dropping = newValue }
    }

    var onHeightChanged: (@MainActor () -> Void)? {
        get { scrollView.onHeightChanged }
        set { scrollView.onHeightChanged = newValue }
    }

    init(
        pages: Parts<Pages>,
        profile: ByteKey,
        desk: DeskDoing,
        placeholder: String = "Ask anything",
        lines: ClosedRange<Int> = 2...12,
        handle: DraftFieldHandle = DraftFieldHandle()
    ) {
        self.handle = handle
        self.textView = NewAgentTextView(pages, profile: profile, desk: desk)
        self.scrollView = MessageScrollView(textView, lines: lines)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        textView.placeholder = placeholder
        handle.view = textView
        textView.handle = handle

        addPinnedSubview(scrollView)
        level()
    }

    func update(profile: ByteKey) {
        textView.bind(profile: profile)
        level()
        handle.take()
    }

    func level() {
        textView.level()
        scrollView.updateHeight()
    }

    func finish() {
        textView.finish()
    }
}

/// The text view a ``NewAgentFieldView`` is made of.
@MainActor
final class NewAgentTextView: MessageTextView, SurfaceActiveAware {
    private let pages: Parts<Pages>
    private let desk: DeskDoing
    private var profile: ByteKey
    private var field: CoreField!
    private var mountedTarget: KeysTarget?
    private weak var mountedKeys: FocusFollower<KeysTarget>?
    private var isSurfaceActive = true

    private var page: NewAgentView? { pages.newAgent }

    init(_ pages: Parts<Pages>, profile: ByteKey, desk: DeskDoing) {
        self.pages = pages
        self.profile = profile
        self.desk = desk
        super.init()
        field = CoreField(
            self, plain: Self.plain,
            piece: { [unowned self] file in
                guard let chip = page?.chips.first(where: { $0.file == file }) else {
                    preconditionFailure("the core has a chip for every file among the words")
                }
                return FileChip(chip, bytes: { [desk] in desk.blob($0.hash) })
            },
            given: { [unowned self] in page?.field },
            typed: { [unowned self] words, rev in write(.typed(words: words, rev: rev)) })
        submit = { [unowned self] in if let enter = page?.enter { _ = press(enter) } }
        key = { [unowned self] key in
            switch key {
            // Tab steps through the permissions that still ask, as in a chat.
            case .tab: page.map { press($0.step) } ?? false
            case .up, .down: false
            }
        }
    }

    isolated deinit {
        unmountKeys()
    }

    func bind(profile next: ByteKey) {
        if next != profile {
            field.finish()
            profile = next
            undoManager?.removeAllActions()
            field.reset()
        }
        syncKeysMount()
    }

    /// Shows what the core has now, unless the field has it already.
    func level() {
        field.level()
        guard !hasMarkedText(), let page else { return }
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            guard let shown = (value as? FileChip)?.chip,
                let chip = page.chips.first(where: { $0.file == shown.file }), chip != shown
            else { return }
            words.addAttribute(.attachment, value: FileChip(chip, bytes: { [desk] in desk.blob($0.hash) }), range: range)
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
            let target = KeysTarget.field(.newAgent(profile))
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
            let target = KeysTarget.field(.newAgent(profile))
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
        let target = KeysTarget.field(.newAgent(profile))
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
            field.finish()
            desk.act(ready)
            field.level()
        }
        return true
    }

    // The field puts the core's first words in while it is being made.
    override func changed() { field?.edited() }

    private func write(_ what: MessageAct) {
        guard let page else { return }
        desk.act(.newAgent(page.profile, .write(what)))
    }

    // MARK: - What is put in

    /// A file goes where the caret is, over what was selected.
    private func caret() -> UInt32 {
        field.finish()
        if selectedRange().length > 0 { replace(selectedRange(), with: NSAttributedString()) }
        return field.caret
    }

    override func attach(_ urls: [URL]) {
        write(.attach(files: urls.map(desk.picked.file), at: caret()))
        field.level()
    }

    override func attach(picture png: Data) {
        let taken = Set(page?.chips.compactMap { $0.view.pictured?.name } ?? [])
        let name = Self.pastedName(besides: taken)
        write(.attach(files: [desk.picked.bytes(png, name: name, mime: "image/png")], at: caret()))
        field.level()
    }

    override func attach(pasted words: String) {
        write(.attachText(text: words, at: caret()))
        field.level()
    }
}
