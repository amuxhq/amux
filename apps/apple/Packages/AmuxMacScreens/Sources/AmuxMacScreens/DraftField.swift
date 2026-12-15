import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// A message being written, to an agent or for one not started yet.
@MainActor
public protocol DraftSurface: AnyObject {
    /// The words, each attachment at its place among them.
    var message: Draft { get set }
    /// Takes a file or a picture to go with the message, for the field to
    /// place; nil when it is refused, which the screen says.
    func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment?
    /// An attachment's bytes, once they are here.
    func bytes(of blob: BlobRef) -> Data?
}

/// The composer's field: words with their attachments standing among them
/// as chips, where each was put, its markdown shown as it will read. It
/// grows with what it holds up to `lines`, then scrolls, keeping the caret
/// in view.
///
/// An AppKit text view: SwiftUI's editor takes no views among its words,
/// tells nobody where a file was dropped, and does not follow its own caret
/// when a line break is put in for it.
struct DraftField: NSViewRepresentable {
    let surface: any DraftSurface
    /// The message as it was when the composer last drew, so the field is
    /// updated and measured again when it changes.
    let message: Draft
    let placeholder: String
    let lines: ClosedRange<Int>
    let handle: DraftFieldHandle
    let submit: () -> Void
    let key: (DraftKey) -> Bool
    /// Takes a folder dropped on the field; says whether it did.
    let dropFolder: (URL) -> Bool
    /// The field gained or lost the keys.
    let focused: (Bool) -> Void
    /// Files are being dragged over the field, or no longer are.
    let dropping: (Bool) -> Void

    func makeNSView(context: Context) -> MessageScrollView<DraftTextView> { MessageScrollView(DraftTextView()) }

    func updateNSView(_ scroll: MessageScrollView<DraftTextView>, context: Context) {
        let view = scroll.field
        view.submit = submit
        view.key = key
        view.dropFolder = dropFolder
        view.focused = focused
        view.dropping = dropping
        view.placeholder = placeholder
        handle.view = view
        view.handle = handle
        view.show(surface)
        handle.take()
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: MessageScrollView<DraftTextView>, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        return CGSize(width: width, height: nsView.field.height(forWidth: width, lines: lines))
    }
}

/// The text view a ``DraftField`` is made of.
@MainActor
final class DraftTextView: MessageTextView {
    private weak var surface: (any DraftSurface)?
    /// The message as the field last wrote it or read it: one that differs
    /// was changed from outside (sent, quoted into, an attachment refused).
    private var known = Draft(parts: [])
    /// What the field was last copied or cut to, so a chip pasted back is
    /// the attachment and not its name.
    private static var copied: Copied?

    private struct Copied {
        let board: NSPasteboard.Name
        let change: Int
        let text: NSAttributedString
        weak var from: (any DraftSurface)?
    }

    // MARK: - The message

    /// Shows the surface's message, unless it is the one the field wrote.
    func show(_ surface: any DraftSurface) {
        let other = self.surface !== surface
        self.surface = surface
        let message = surface.message
        guard other || message != known else { return }
        known = message
        let text = NSMutableAttributedString()
        for part in message.parts {
            switch part {
            case .text(let words): text.append(NSAttributedString(string: words, attributes: Self.plain))
            case .attachment(let attachment): text.append(chip(attachment))
            }
        }
        forgetUndo()
        words.setAttributedString(text)
        restyle()
        setSelectedRange(NSRange(location: words.length, length: 0))
        resized()
    }

    /// The field's text as the message it is.
    private var written: Draft {
        var parts: [DraftPart] = []
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            if let drafted = (value as? AttachmentChip)?.drafted {
                parts.append(.attachment(drafted))
            } else {
                let said = (words.string as NSString).substring(with: range).filter { $0 != "\u{FFFC}" }
                guard !said.isEmpty else { return }
                if case .text(let before) = parts.last {
                    parts[parts.count - 1] = .text(before + said)
                } else {
                    parts.append(.text(said))
                }
            }
        }
        return Draft(parts: parts)
    }

    override func changed() {
        known = written
        surface?.message = known
    }

    private func chip(_ attachment: DraftAttachment) -> NSAttributedString {
        AttachmentChip(attachment.view, drafted: attachment, removable: true) { [weak surface] in surface?.bytes(of: $0) }
            .text(Self.plain)
    }

    /// Puts attachments over the selection, parted by spaces from each other
    /// and from the words beside them, the caret after them.
    private func place(_ attachments: [DraftAttachment]) {
        guard !attachments.isEmpty else { return }
        let range = selectedRange()
        let space = NSAttributedString(string: " ", attributes: Self.plain)
        let text = NSMutableAttributedString()
        if range.location > 0, !isSpace(at: range.location - 1) { text.append(space) }
        for (index, attachment) in attachments.enumerated() {
            if index > 0 { text.append(space) }
            text.append(chip(attachment))
        }
        let before = NSMaxRange(range)
        let spaced = before < words.length && isSpace(at: before)
        if !spaced { text.append(space) }
        replace(range, with: text)
        if spaced { setSelectedRange(NSRange(location: selectedRange().location + 1, length: 0)) }
    }

    private func isSpace(at index: Int) -> Bool {
        guard let scalar = Unicode.Scalar((words.string as NSString).character(at: index)) else { return false }
        return scalar.properties.isWhitespace
    }

    /// Each is read from disk now.
    override func attach(_ files: [URL]) {
        guard let surface else { return }
        place(files.compactMap { url in
            // Mapped: one too large is refused by its size, unread.
            guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { return nil }
            let type = UTType(filenameExtension: url.pathExtension)
            return surface.take(
                data, name: url.lastPathComponent, mime: type?.preferredMIMEType ?? "application/octet-stream",
                image: type?.conforms(to: .image) ?? false)
        })
    }

    // MARK: - Pasting, dropping and copying

    /// Chips copied here are put back as the attachments they are.
    override func take(_ board: NSPasteboard) -> Bool {
        guard let surface else { return false }
        if let copied = Self.copied, copied.board == board.name, copied.change == board.changeCount {
            replace(selectedRange(), with: own(copied, for: surface))
            return true
        }
        return super.take(board)
    }

    override func attach(picture png: Data) {
        let taken = Set((written.attachments ?? []).compactMap(\.blob?.name))
        place([surface?.take(png, name: Self.pastedName(besides: taken), mime: "image/png", image: true)].compactMap { $0 })
    }

    override func attach(pasted words: String) {
        place([.text(name: String(localized: "Pasted text"), text: words)])
    }

    /// What was copied, its chips made this field's. A file copied from
    /// another agent's message is on that agent's host, so it is attached
    /// again here; one whose bytes are gone is left as its name.
    private func own(_ copied: Copied, for surface: any DraftSurface) -> NSAttributedString {
        let out = NSMutableAttributedString()
        copied.text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: copied.text.length)) { value, range, _ in
            let run = copied.text.attributedSubstring(from: range)
            guard let drafted = (value as? AttachmentChip)?.drafted else {
                out.append(NSAttributedString(string: run.string, attributes: Self.plain))
                return
            }
            guard let blob = drafted.blob, copied.from !== surface else {
                out.append(chip(drafted))
                return
            }
            let image = if case .image = drafted { true } else { false }
            if let data = copied.from?.bytes(of: blob),
                let taken = surface.take(data, name: blob.name, mime: blob.mime, image: image)
            {
                out.append(chip(taken))
            } else {
                out.append(NSAttributedString(string: run.wordsWithChips, attributes: Self.plain))
            }
        }
        return out
    }

    override func writeSelection(to board: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        let text = words.attributedSubstring(from: selectedRange())
        guard super.writeSelection(to: board, types: types) else { return false }
        Self.copied = Copied(board: board.name, change: board.changeCount, text: text, from: surface)
        return true
    }
}
