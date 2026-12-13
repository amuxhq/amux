import AmuxValues
import Foundation

#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

#if canImport(UIKit) || canImport(AppKit)

/// How a client draws a message's attachments among its words: as the chips
/// its composer draws, so a message reads the same before and after it goes,
/// and a picture as itself.
@MainActor
public struct MessageAttachments {
    /// Whether a picture or a video is drawn as itself. One too large to
    /// read down, or that the client cannot read, stands as its chip.
    public var drawn: (BlobRef) -> Bool
    /// An attachment's chip, standing in a line of words set in `attributes`.
    public var chip: (AttachmentView, _ attributes: [NSAttributedString.Key: Any]) -> NSAttributedString
    /// A picture small in a line of words set in `attributes`, its middle on
    /// the middle of their lowercase.
    public var picture: (BlobRef, _ attributes: [NSAttributedString.Key: Any]) -> NSAttributedString

    public init(
        drawn: @escaping (BlobRef) -> Bool,
        chip: @escaping (AttachmentView, [NSAttributedString.Key: Any]) -> NSAttributedString,
        picture: @escaping (BlobRef, [NSAttributedString.Key: Any]) -> NSAttributedString
    ) {
        self.drawn = drawn
        self.chip = chip
        self.picture = picture
    }
}

/// What a message is drawn as, top to bottom. Every Apple client breaks a
/// message into these the same way, so a message reads alike on each.
@MainActor
public enum MessagePiece {
    /// Words with the attachments sent among them as chips in the line.
    case words(NSAttributedString)
    /// Markdown that stands as a block of its own: code, a table, a quote.
    case block(ProseBlock)
    /// A long paste, where it was pasted.
    case paste(String)
    /// A terminal's output, as a card where it was put.
    case terminal(TerminalCard)
    /// Pictures and videos that end their line, at a size to be seen, where they were
    /// put.
    case pictures([BlobRef])

    /// A message's parts as it was written: its attachments stay where they
    /// were put among the words.
    ///
    /// Each run of words between two attachments arrives parsed on its own,
    /// so the spaces and line breaks at its ends, which markdown drops, are
    /// put back from the words as written.
    ///
    /// Pictures stand at their places too. Where words go on after one on
    /// the same line, it is a thumbnail in the line, and so are the rest of
    /// the message's, so that a sentence about two of them reads on and
    /// neither is drawn larger than the other.
    public static func pieces(
        of parts: [ProsePart], theme: NativeProseTheme, attachments: MessageAttachments
    ) -> [MessagePiece] {
        func drawn(_ part: ProsePart) -> BlobRef? {
            guard case .attachment(let view) = part, let blob = view.pictured, attachments.drawn(blob) else { return nil }
            return blob
        }
        let inLine = parts.indices.contains { drawn(parts[$0]) != nil && goesOn(after: $0, in: parts, past: { drawn($0) != nil }) }
        var pieces: [MessagePiece] = []
        var line = NSMutableAttributedString()
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = theme.lineSpacing
        let plain: [NSAttributedString.Key: Any] = [
            .font: theme.bodyFont, .foregroundColor: theme.ink, .paragraphStyle: paragraph,
        ]
        func flush() {
            let trimmed = line.trimmed
            if trimmed.length > 0 { pieces.append(.words(trimmed)) }
            line = NSMutableAttributedString()
        }
        for part in parts {
            switch part {
            case .attachment(.text(_, _, let text)):
                flush()
                pieces.append(.paste(text))
            case .attachment(.terminal(let card)):
                flush()
                pieces.append(.terminal(card))
            case .attachment where drawn(part) != nil:
                guard let blob = drawn(part) else { break }
                if inLine {
                    line.append(attachments.picture(blob, plain))
                    break
                }
                flush()
                if case .pictures(let before) = pieces.last {
                    pieces[pieces.count - 1] = .pictures(before + [blob])
                } else {
                    pieces.append(.pictures([blob]))
                }
            case .attachment(let view):
                line.append(attachments.chip(view, plain))
            case .text(let markdown):
                let edges = markdown.source.edges
                line.append(NSAttributedString(string: edges.before, attributes: plain))
                for segment in NativeProseSegment.partition(markdown.blocks, streaming: false) {
                    switch segment {
                    case .richText(let blocks): line.append(NativeText.richText(blocks, theme: theme).text)
                    case .quote(let inner): flush(); pieces.append(.block(.quote(blocks: inner)))
                    case .code(let language, let text, _):
                        flush()
                        pieces.append(.block(.code(language: language ?? "", code: text, closed: true)))
                    case .table(let alignments, let header, let rows):
                        flush()
                        pieces.append(.block(.table(alignments: alignments, header: header, rows: rows)))
                    case .rule: flush(); pieces.append(.block(.rule))
                    }
                }
                line.append(NSAttributedString(string: edges.after, attributes: plain))
            }
        }
        flush()
        return pieces
    }

    /// Whether words, or a chip, stand after the part at `index` on its own
    /// line, going `past` the pictures beside it.
    private static func goesOn(after index: Int, in parts: [ProsePart], past: (ProsePart) -> Bool) -> Bool {
        for part in parts[(index + 1)...] where !past(part) {
            switch part {
            case .attachment(.text), .attachment(.terminal): return false
            case .attachment: return true
            case .text(let markdown):
                guard let first = markdown.source.first(where: { !$0.isWhitespace || $0.isNewline }) else { continue }
                return !first.isNewline
            }
        }
        return false
    }

    // MARK: - A long paste

    /// How much of a paste a sent message shows until it is opened: this
    /// many lines, and no more of one long line than fills about as many.
    public nonisolated static let pasteLines = 8
    public nonisolated static let pasteCharacters = 900

    /// The start of a paste as a message shows it, and whether anything was
    /// left out.
    public nonisolated static func cut(_ paste: String) -> (text: String, whole: Bool) {
        let body = paste.hasSuffix("\n") ? String(paste.dropLast()) : paste
        let first = body.split(separator: "\n", maxSplits: pasteLines, omittingEmptySubsequences: false)
            .prefix(pasteLines).joined(separator: "\n")
        guard first.count <= pasteCharacters else { return (first.prefix(pasteCharacters) + "…", false) }
        return (first, first.count == body.count)
    }
}

extension String {
    /// The spaces and line breaks the words start and end with; all of it
    /// once, when there is nothing else.
    fileprivate var edges: (before: String, after: String) {
        let before = String(prefix(while: \.isWhitespace))
        guard before.count < count else { return (before, "") }
        return (before, String(reversed().prefix(while: \.isWhitespace).reversed()))
    }
}

extension NSAttributedString {
    fileprivate var trimmed: NSAttributedString {
        let text = string as NSString
        let kept = CharacterSet.whitespacesAndNewlines.inverted
        let first = text.rangeOfCharacter(from: kept)
        guard first.location != NSNotFound else { return NSAttributedString() }
        let last = text.rangeOfCharacter(from: kept, options: .backwards)
        return attributedSubstring(from: NSRange(location: first.location, length: NSMaxRange(last) - first.location))
    }
}

#endif
