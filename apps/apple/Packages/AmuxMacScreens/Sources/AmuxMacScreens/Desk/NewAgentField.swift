import AmuxAppCore
import AmuxMirror
import AmuxValues
import AppKit
import SwiftUI

/// The first message of an agent being started, a field the core keeps
/// (``CoreField``), drawn and grown as a chat's message field is.
struct NewAgentField: NSViewRepresentable {
    let pages: Parts<Pages>
    let desk: DeskDoing
    let placeholder: String
    let lines: ClosedRange<Int>
    let handle: DraftFieldHandle
    var active: Bool = true
    let focused: (Bool) -> Void
    let dropping: (Bool) -> Void

    func makeNSView(context: Context) -> MessageScrollView<NewAgentFieldView> {
        MessageScrollView(NewAgentFieldView(pages, desk: desk))
    }

    func updateNSView(_ scroll: MessageScrollView<NewAgentFieldView>, context: Context) {
        let view = scroll.field
        view.isEditable = active
        view.isSelectable = active
        view.focused = focused
        view.dropping = dropping
        view.placeholder = placeholder
        handle.view = view
        view.handle = handle
        if active {
            view.level()
            handle.take()
        }
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: MessageScrollView<NewAgentFieldView>, context: Context
    ) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        // Read here, so the field is measured again when it changes.
        _ = pages.newAgent?.field
        return CGSize(width: width, height: nsView.field.height(forWidth: width, lines: lines))
    }
}

/// The text view a ``NewAgentField`` is made of.
@MainActor
final class NewAgentFieldView: MessageTextView {
    private let pages: Parts<Pages>
    private let desk: DeskDoing
    private var field: CoreField!

    private var page: NewAgentView? { pages.newAgent }

    init(_ pages: Parts<Pages>, desk: DeskDoing) {
        self.pages = pages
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
