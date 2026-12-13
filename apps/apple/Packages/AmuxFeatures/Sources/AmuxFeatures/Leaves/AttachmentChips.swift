import AmuxCore
import AmuxValues
import AmuxWords
import UIKit

/// How an attachment standing in a line of words is drawn: in faces made
/// from the words' own, so it grows with them, and in the inks around it.
/// Inks are the design's own colours, which resolve against the light or
/// dark of the view they are drawn in.
struct ChipStyle: @unchecked Sendable {
    let words: UIFont
    let name: UIFont
    let detail: UIFont
    let ink: UIColor
    let muted: UIColor
    let faint: UIColor
    let fill: UIColor
    let border: UIColor
    /// What stands where a picture is until it is read.
    let waiting: UIColor

    init(words: UIFont, ink: UIColor, muted: UIColor, faint: UIColor, fill: UIColor, border: UIColor, waiting: UIColor) {
        self.words = words
        // A step under the words, so a chip stands in their line without
        // making it taller.
        name = words.withSize((words.pointSize * 0.82).rounded())
        detail = words.withSize((words.pointSize * 0.74).rounded())
        self.ink = ink
        self.muted = muted
        self.faint = faint
        self.fill = fill
        self.border = border
        self.waiting = waiting
    }
}

/// An attachment standing in a line of words, where it was put: its icon or
/// a small picture of it, its name and what it measures. The composer and a
/// sent message draw the same chip, so a message reads the same before and
/// after it goes; in the composer it has an ✕.
///
/// A text attachment rather than a view, so the text system lays it out
/// among the words, the caret steps over it as one character, and undo,
/// copying and selection treat it as the one thing it is.
final class IOSAttachmentChip: NSTextAttachment, @unchecked Sendable {
    let view: AttachmentView
    /// What the chip stands for in a draft; nil in a message already sent.
    let drafted: DraftAttachment?
    /// How far under the line's baseline it reaches.
    let below: CGFloat
    private let height: CGFloat
    private let style: ChipStyle
    private let bytes: @MainActor (BlobRef) -> Data?
    private let name: NSAttributedString
    private let detail: NSAttributedString
    /// How wide it stands with its whole name, measured once: the text
    /// system asks for the chip's size each time it lays out its line.
    private let natural: CGFloat
    private let detailWidth: CGFloat

    /// - Parameter bytes: the attachment's bytes, once they are here.
    @MainActor
    init(_ view: AttachmentView, drafted: DraftAttachment? = nil, style: ChipStyle, bytes: @escaping @MainActor (BlobRef) -> Data?) {
        self.view = view
        self.drafted = drafted
        self.style = style
        self.bytes = bytes
        // The words' own line, from the bottom of its descenders to the top
        // of its ascenders: a line with a chip stands as tall as one without.
        height = ceil(style.words.ascender - style.words.descender)
        below = ceil(-style.words.descender)
        let parts = ChatWords.chipParts(view)
        let middle = NSMutableParagraphStyle()
        middle.lineBreakMode = .byTruncatingMiddle
        // A name with a line break in it still stands on one line.
        name = NSAttributedString(
            string: parts.name.split(whereSeparator: \.isNewline).joined(separator: " "),
            attributes: [.font: style.name, .foregroundColor: style.ink, .paragraphStyle: middle])
        detail = NSAttributedString(string: parts.detail, attributes: [.font: style.detail, .foregroundColor: style.faint])
        detailWidth = detail.length == 0 ? 0 : ceil(detail.size().width) + 5
        let lead = height + 1
        natural = lead + ceil(name.size().width) + detailWidth + (drafted != nil ? height : 8)
        super.init(data: nil, ofType: nil)
        accessibilityLabel = ChatWords.chip(view)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not kept in an archive") }

    /// Whether a tap on it, in a message already sent, shows what it names.
    var opens: Bool {
        guard drafted == nil else { return false }
        switch view {
        case .image, .video, .file, .sentReview: return true
        case .text, .page, .terminal, .empty: return false
        }
    }

    /// The chip as a run of text set in `attributes`.
    func text(_ attributes: [NSAttributedString.Key: Any]) -> NSAttributedString {
        let out = NSMutableAttributedString(attachment: self)
        out.addAttributes(attributes, range: NSRange(location: 0, length: out.length))
        return out
    }

    override func attachmentBounds(
        for textContainer: NSTextContainer?, proposedLineFragment lineFrag: CGRect, glyphPosition position: CGPoint,
        characterIndex charIndex: Int
    ) -> CGRect {
        let room = max(60, lineFrag.width - 2 * (textContainer?.lineFragmentPadding ?? 0))
        return CGRect(x: 0, y: -below, width: min(natural, room), height: height)
    }

    /// The ✕'s part of a chip drawn in `box`.
    func cross(in box: CGRect) -> CGRect {
        CGRect(x: box.maxX - height, y: box.minY, width: height, height: box.height)
    }

    override func image(
        forBounds imageBounds: CGRect, textContainer: NSTextContainer?, characterIndex charIndex: Int
    ) -> UIImage? {
        // The text system draws on the main thread, and asks for no image
        // anywhere else.
        let redraw = Redraw(textContainer?.layoutManager, at: charIndex)
        nonisolated(unsafe) let chip = self
        return MainActor.assumeIsolated { chip.draw(imageBounds.size, ready: redraw.callAsFunction) }
    }

    @MainActor
    private func draw(_ size: CGSize, ready: @escaping @MainActor () -> Void) -> UIImage {
        let traits = UITraitCollection.current
        let format = UIGraphicsImageRendererFormat.preferred()
        format.scale = traits.displayScale > 0 ? traits.displayScale : 3
        format.opaque = false
        var picture: CGImage?
        if let blob = view.pictured { picture = Thumbnail.picture(blob, bytes: bytes, ready: ready) }
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in
            traits.performAsCurrent {
                let frame = CGRect(origin: .zero, size: size)
                let shape = UIBezierPath(roundedRect: frame.insetBy(dx: 0.5, dy: 0.5), cornerRadius: 6)
                style.fill.setFill()
                shape.fill()
                style.border.setStroke()
                shape.lineWidth = 1
                shape.stroke()
                let well = CGRect(x: 0, y: 0, width: height, height: height)
                if let picture {
                    let side = height - 6
                    let box = CGRect(x: 3, y: 3, width: side, height: side)
                    ChipDrawing.fill(box, with: picture, radius: 3)
                } else {
                    ChipDrawing.symbol(ChatWords.chipGlyph(view), size: min(13, height * 0.55), in: well, tint: style.muted)
                }
                let trail = drafted != nil ? height : 8
                let words = CGRect(
                    x: height + 1, y: 0, width: max(0, size.width - height - 1 - trail - detailWidth), height: size.height)
                ChipDrawing.words(name, font: style.name, in: words, capsOf: style.name)
                if detail.length > 0 {
                    ChipDrawing.words(
                        detail, font: style.detail,
                        in: CGRect(x: words.maxX + 5, y: 0, width: detailWidth - 5, height: size.height), capsOf: style.name)
                }
                if drafted != nil {
                    ChipDrawing.symbol(.x, size: min(10, height * 0.42), in: cross(in: frame), tint: style.muted)
                }
            }
        }
    }
}

/// A picture standing in a line of a message sent, large enough to tell
/// what it shows, its middle on the middle of the words' lowercase.
final class IOSPictureAttachment: NSTextAttachment, @unchecked Sendable {
    let blob: BlobRef
    let below: CGFloat
    private let size: CGSize
    private let style: ChipStyle
    private let bytes: @MainActor (BlobRef) -> Data?
    /// The space between it and the words beside it.
    private static let margin: CGFloat = 2

    @MainActor
    init(_ blob: BlobRef, style: ChipStyle, bytes: @escaping @MainActor (BlobRef) -> Data?) {
        self.blob = blob
        self.style = style
        self.bytes = bytes
        // Some three lines of words tall, and as wide as its shape says,
        // within reason: a sliver is still a thing to tap, and a panorama
        // does not push the words off the line.
        let height = (style.words.lineHeight * 3.3).rounded()
        var width = height * 1.5
        if case .sized(let shape) = Thumbnail.shape(blob, bytes: bytes) {
            width = (height * shape.width / shape.height).rounded()
        }
        size = CGSize(width: min(max(width, height * 0.6), height * 2) + 2 * Self.margin, height: height)
        below = (height / 2 - style.words.xHeight / 2).rounded()
        super.init(data: nil, ofType: nil)
        accessibilityLabel = ChatWords.chip(.image(blob))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not kept in an archive") }

    func text(_ attributes: [NSAttributedString.Key: Any]) -> NSAttributedString {
        let out = NSMutableAttributedString(attachment: self)
        out.addAttributes(attributes, range: NSRange(location: 0, length: out.length))
        return out
    }

    override func attachmentBounds(
        for textContainer: NSTextContainer?, proposedLineFragment lineFrag: CGRect, glyphPosition position: CGPoint,
        characterIndex charIndex: Int
    ) -> CGRect {
        CGRect(x: 0, y: -below, width: size.width, height: size.height)
    }

    override func image(
        forBounds imageBounds: CGRect, textContainer: NSTextContainer?, characterIndex charIndex: Int
    ) -> UIImage? {
        let redraw = Redraw(textContainer?.layoutManager, at: charIndex)
        nonisolated(unsafe) let picture = self
        return MainActor.assumeIsolated { picture.draw(imageBounds.size, ready: redraw.callAsFunction) }
    }

    @MainActor
    private func draw(_ size: CGSize, ready: @escaping @MainActor () -> Void) -> UIImage {
        let traits = UITraitCollection.current
        let format = UIGraphicsImageRendererFormat.preferred()
        format.scale = traits.displayScale > 0 ? traits.displayScale : 3
        format.opaque = false
        let picture = Thumbnail.picture(blob, bytes: bytes, ready: ready)
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in
            traits.performAsCurrent {
                let box = CGRect(origin: .zero, size: size).insetBy(dx: Self.margin, dy: 0)
                ChipDrawing.picture(picture, of: blob, in: box, radius: 6, style: style)
            }
        }
    }
}

/// Draws an attachment's character again once its picture is read.
private final class Redraw: @unchecked Sendable {
    private weak var manager: NSLayoutManager?
    private let at: Int

    init(_ manager: NSLayoutManager?, at: Int) {
        self.manager = manager
        self.at = at
    }

    @MainActor func callAsFunction() {
        manager?.invalidateDisplay(forCharacterRange: NSRange(location: at, length: 1))
    }
}

/// What the chips and pictures share of their drawing.
@MainActor
enum ChipDrawing {
    /// Draws `image` to fill `box`, its middle on the box's, clipped round.
    static func fill(_ box: CGRect, with image: CGImage, radius: CGFloat) {
        guard let context = UIGraphicsGetCurrentContext() else { return }
        context.saveGState()
        UIBezierPath(roundedRect: box, cornerRadius: radius).addClip()
        let (w, h) = (CGFloat(image.width), CGFloat(image.height))
        let scale = max(box.width / max(w, 1), box.height / max(h, 1))
        let drawn = CGRect(x: box.midX - w * scale / 2, y: box.midY - h * scale / 2, width: w * scale, height: h * scale)
        UIImage(cgImage: image).draw(in: drawn)
        context.restoreGState()
    }

    /// The picture filling `box`, or the box marked as a picture until it
    /// is read. A video has its play button on either.
    static func picture(_ image: CGImage?, of blob: BlobRef, in box: CGRect, radius: CGFloat, style: ChipStyle, glyph: AmuxIcon = .image) {
        let shape = UIBezierPath(roundedRect: box, cornerRadius: radius)
        style.waiting.setFill()
        shape.fill()
        if let image {
            fill(box, with: image, radius: radius)
        }
        if blob.isVideo, glyph == .image, let context = UIGraphicsGetCurrentContext() {
            VideoStill.mark(box, in: context, length: Thumbnail.header(blob)?.clock)
        } else if image == nil {
            symbol(glyph, size: min(20, box.height * 0.3), in: box, tint: style.faint)
        }
        style.border.setStroke()
        let edge = UIBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), cornerRadius: max(0, radius - 0.5))
        edge.lineWidth = 1
        edge.stroke()
    }

    static func symbol(_ icon: AmuxIcon, size: CGFloat, in box: CGRect, tint: UIColor) {
        let image = icon.uiImage(size: (size * 1.3).rounded()).withTintColor(tint, renderingMode: .alwaysOriginal)
        let s = image.size
        image.draw(in: CGRect(x: box.midX - s.width / 2, y: box.midY - s.height / 2, width: s.width, height: s.height))
    }

    /// Sets words of either size on one baseline, the capitals of
    /// `capsOf` centred in the box.
    static func words(_ words: NSAttributedString, font: UIFont, in box: CGRect, capsOf caps: UIFont) {
        let baseline = box.midY + caps.capHeight / 2
        words.draw(
            with: CGRect(x: box.minX, y: baseline - font.ascender, width: max(0, box.width), height: ceil(font.ascender - font.descender)),
            options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], context: nil)
    }
}

extension NSLayoutManager {
    /// The chip at `point`, in the text container's own coordinates, with
    /// the character it stands at and whether the point is on its ✕.
    @MainActor
    func chip(at point: CGPoint, in container: NSTextContainer) -> (chip: IOSAttachmentChip, at: Int, cross: Bool)? {
        guard let storage = textStorage, numberOfGlyphs > 0 else { return nil }
        let glyph = glyphIndex(for: point, in: container)
        let at = characterIndexForGlyph(at: glyph)
        guard at < storage.length,
            let chip = storage.attribute(.attachment, at: at, effectiveRange: nil) as? IOSAttachmentChip
        else { return nil }
        let box = attachmentBox(forGlyph: glyph, below: chip.below)
        // A thumb is wider than the chip is tall: it may land a little off.
        guard box.insetBy(dx: 0, dy: -6).contains(point) else { return nil }
        let cross = chip.cross(in: box).insetBy(dx: -6, dy: -8)
        return (chip, at, chip.drafted != nil && cross.contains(point))
    }

    /// Where the attachment at `glyph` is drawn, in the container's
    /// coordinates.
    @MainActor
    func attachmentBox(forGlyph glyph: Int, below: CGFloat) -> CGRect {
        let size = attachmentSize(forGlyphAt: glyph)
        let line = lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        let origin = location(forGlyphAt: glyph)
        return CGRect(
            x: line.minX + origin.x, y: line.minY + origin.y + below - size.height, width: size.width, height: size.height)
    }

    /// Every chip and picture laid out in `container`, with where each is
    /// drawn: what the driving door reports of a message.
    @MainActor
    func attachmentBoxes(in container: NSTextContainer) -> [(view: AttachmentView, box: CGRect)] {
        guard let storage = textStorage else { return [] }
        ensureLayout(for: container)
        var out: [(AttachmentView, CGRect)] = []
        storage.enumerateAttribute(.attachment, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            let glyph = glyphIndexForCharacter(at: range.location)
            if let chip = value as? IOSAttachmentChip {
                out.append((chip.view, attachmentBox(forGlyph: glyph, below: chip.below)))
            } else if let picture = value as? IOSPictureAttachment {
                out.append((.image(picture.blob), attachmentBox(forGlyph: glyph, below: picture.below)))
            }
        }
        return out
    }
}

extension NSAttributedString {
    /// The words with each chip as its name in brackets: what copying them
    /// puts on the pasteboard, and what a reply quotes.
    @MainActor var wordsWithChips: String {
        var out = ""
        enumerateAttribute(.attachment, in: NSRange(location: 0, length: length)) { value, range, _ in
            if let chip = value as? IOSAttachmentChip {
                out += "[\(ChatWords.chipParts(chip.view).name)]"
            } else if let picture = value as? IOSPictureAttachment {
                out += "[\(picture.blob.name)]"
            } else {
                out += (string as NSString).substring(with: range)
            }
        }
        return NativeText.asWritten(out)
    }
}
