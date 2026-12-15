import AmuxValues
import AmuxWords
import AppKit
import ImageIO

/// An attachment standing in a line of words, where it was put: its icon or
/// a small picture of it, its name and what it measures. The composer and a
/// sent message draw the same chip, so a message reads the same before and
/// after it goes; in the composer it has an ✕.
@MainActor
class AttachmentChip: NSTextAttachment {
    let view: AttachmentView
    /// What the chip stands for in a draft; nil in a message already sent.
    let drafted: DraftAttachment?
    /// Whether its ✕ takes it out of the words.
    let removable: Bool
    /// How far under the line's baseline it reaches.
    fileprivate let below: CGFloat

    /// - Parameters:
    ///   - waiting: it is still on its way to the agent, which its name in
    ///     grey says.
    ///   - bytes: the attachment's bytes, once they are here.
    init(
        _ view: AttachmentView, drafted: DraftAttachment? = nil, removable: Bool = false, waiting: Bool = false,
        bytes: @escaping (BlobRef) -> Data?
    ) {
        self.view = view
        self.drafted = drafted
        self.removable = removable
        below = ChipCell.below
        super.init(data: nil, ofType: nil)
        attachmentCell = ChipCell(view, removable: removable, waiting: waiting, bytes: bytes)
    }

    /// A picture in the line of a message sent, large enough to tell what it
    /// shows, its middle on the middle of words in `font`.
    init(picture blob: BlobRef, font: NSFont, bytes: @escaping (BlobRef) -> Data?) {
        view = .image(blob)
        drafted = nil
        removable = false
        let cell = PictureCell(blob, middle: font.xHeight / 2, bytes: bytes)
        below = cell.below
        super.init(data: nil, ofType: nil)
        attachmentCell = cell
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not kept in an archive") }

    /// The chip as a run of text, named where the pointer rests on it.
    func text(_ attributes: [NSAttributedString.Key: Any]) -> NSAttributedString {
        let out = NSMutableAttributedString(attachment: self)
        let whole = NSRange(location: 0, length: out.length)
        out.addAttributes(attributes, range: whole)
        out.addAttributes([.toolTip: tip, .cursor: opens ? NSCursor.pointingHand : .arrow], range: whole)
        return out
    }

    /// Whether a click on it, in a message already sent, shows what it names.
    var opens: Bool {
        guard !removable else { return false }
        switch view {
        case .image, .video, .file, .sentReview: return true
        case .text, .page, .terminal, .empty: return false
        }
    }

    /// A paste's first lines, which its name says nothing of; else the whole
    /// name, which the chip may have cut.
    private var tip: String {
        guard case .text(_, _, let text) = view else { return ChatWords.chip(view) }
        let lines = text.split(separator: "\n", maxSplits: 12, omittingEmptySubsequences: false)
        return lines.prefix(12).joined(separator: "\n") + (lines.count > 12 ? "\n…" : "")
    }
}

extension AttachmentView {
    /// The app's icon for the kind of attachment it is.
    var icon: AmuxIcon {
        switch self {
        case .image: .image
        case .video: .play
        case .file, .empty: .paperclip
        case .text: .fileText
        case .sentReview: .messageSquareText
        case .page: .globe
        case .terminal: .terminal
        }
    }
}

extension NSAttributedString {
    /// The words with each chip as its name in brackets: what copying them
    /// puts on the pasteboard, and what a reply quotes.
    @MainActor var wordsWithChips: String {
        let whole = NSRange(location: 0, length: length)
        var out = ""
        enumerateAttribute(.attachment, in: whole) { value, range, _ in
            if let chip = value as? AttachmentChip {
                out += "[\(ChatWords.chipParts(chip.view).name)]"
            } else {
                out += (string as NSString).substring(with: range)
            }
        }
        return NativeText.asWritten(out)
    }
}

/// Draws an ``AttachmentChip`` in the line, no taller than the words' own
/// line so a line with one stands as tall as a line without.
@MainActor
private final class ChipCell: NSTextAttachmentCell {
    nonisolated private static let height: CGFloat = 19
    nonisolated static let below: CGFloat = 4
    nonisolated private static let widest: CGFloat = 280
    private static let picture: CGFloat = 15
    private static let cross: CGFloat = 18
    private static let lead: CGFloat = 22
    private static let end: CGFloat = 7

    private let view: AttachmentView
    private let removable: Bool
    private let bytes: (BlobRef) -> Data?
    private let name: NSAttributedString
    private let detail: NSAttributedString
    /// How wide it stands with its whole name, measured once: the text
    /// system asks for the chip's size on whatever thread lays out.
    nonisolated private let natural: CGFloat
    private let detailWidth: CGFloat

    init(_ view: AttachmentView, removable: Bool, waiting: Bool, bytes: @escaping (BlobRef) -> Data?) {
        self.view = view
        self.removable = removable
        self.bytes = bytes
        let parts = ChatWords.chipParts(view)
        let middle = NSMutableParagraphStyle()
        middle.lineBreakMode = .byTruncatingMiddle
        // A name with a line break in it still stands on one line.
        name = NSAttributedString(
            string: parts.name.split(whereSeparator: \.isNewline).joined(separator: " "),
            attributes: [
                .font: Faces.ui(.body), .foregroundColor: waiting ? Palette.nsTextTertiary : Palette.nsText,
                .paragraphStyle: middle,
            ])
        detail = NSAttributedString(
            string: parts.detail, attributes: [.font: Faces.ui(.meta), .foregroundColor: Palette.nsTextSecondary])
        detailWidth = detail.length == 0 ? 0 : ceil(detail.size().width) + 6
        natural = Self.lead + ceil(name.size().width) + detailWidth + (removable ? Self.cross : Self.end)
        super.init(textCell: "")
        setAccessibilityLabel(ChatWords.chip(view))
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError("not kept in an archive") }

    private var trail: CGFloat { removable ? Self.cross : Self.end }

    override func cellSize() -> NSSize { NSSize(width: min(natural, Self.widest), height: Self.height) }

    override func cellBaselineOffset() -> NSPoint { NSPoint(x: 0, y: -Self.below) }

    override func cellFrame(
        for textContainer: NSTextContainer, proposedLineFragment lineFrag: NSRect, glyphPosition position: NSPoint,
        characterIndex charIndex: Int
    ) -> NSRect {
        let room = max(60, textContainer.size.width - 2 * textContainer.lineFragmentPadding)
        return NSRect(x: 0, y: -Self.below, width: min(natural, Self.widest, room), height: Self.height)
    }

    override func draw(withFrame frame: NSRect, in controlView: NSView?) {
        Palette.nsChip.setFill()
        NSBezierPath(roundedRect: frame, xRadius: Radius.tag, yRadius: Radius.tag).fill()
        if let thumbnail = thumbnail(in: controlView) {
            let side = Self.picture
            let box = NSRect(x: frame.minX + 3, y: frame.minY + (frame.height - side) / 2, width: side, height: side)
            NSGraphicsContext.saveGraphicsState()
            NSBezierPath(roundedRect: box, xRadius: 3, yRadius: 3).addClip()
            thumbnail.draw(
                in: thumbnail.size.filling(box), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true,
                hints: [.interpolation: NSImageInterpolation.high.rawValue])
            NSGraphicsContext.restoreGraphicsState()
        } else {
            let box = NSRect(x: frame.minX + 5, y: frame.minY, width: 12, height: frame.height)
            Icons.draw(Icons.nsImage(view.icon, size: 12), in: box, tint: Palette.nsTextSecondary)
        }
        let words = NSRect(
            x: frame.minX + Self.lead, y: frame.minY, width: frame.width - Self.lead - trail - detailWidth, height: frame.height)
        draw(name, font: Faces.ui(.body), in: words)
        if detail.length > 0 {
            draw(
                detail, font: Faces.ui(.meta),
                in: NSRect(x: words.maxX + 6, y: frame.minY, width: detailWidth - 6, height: frame.height))
        }
        if removable {
            Icons.draw(Icons.nsImage(.x, size: 10), in: Self.cross(in: frame), tint: Palette.nsTextSecondary)
        }
    }

    /// Sits both sizes of words on one baseline, their capitals centred in
    /// the chip.
    private func draw(_ words: NSAttributedString, font: NSFont, in box: NSRect) {
        let baseline = box.midY + Faces.ui(.body).capHeight / 2
        words.draw(
            with: NSRect(x: box.minX, y: baseline - font.ascender, width: max(0, box.width), height: ceil(font.ascender - font.descender)),
            options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }

    static func cross(in frame: NSRect) -> NSRect {
        NSRect(x: frame.maxX - cross, y: frame.minY, width: cross, height: frame.height)
    }

    private func thumbnail(in controlView: NSView?) -> NSImage? {
        guard let blob = view.pictured else { return nil }
        return Thumbnails.image(blob, bytes: bytes) { [weak controlView] in
            controlView?.needsDisplay = true
        }
    }
}

/// Draws a picture standing in a line of words.
@MainActor
private final class PictureCell: NSTextAttachmentCell {
    private static let height: CGFloat = 76
    private static let widths: ClosedRange<CGFloat> = 44...150
    /// The space between it and the words beside it.
    private static let margin: CGFloat = 2

    private let blob: BlobRef
    private let bytes: (BlobRef) -> Data?
    nonisolated private let size: NSSize
    nonisolated let below: CGFloat

    init(_ blob: BlobRef, middle: CGFloat, bytes: @escaping (BlobRef) -> Data?) {
        self.blob = blob
        self.bytes = bytes
        var width = Self.height * 1.5
        if case .sized(let shape) = Thumbnails.shape(blob, bytes: bytes) {
            width = (Self.height * shape.width / shape.height).rounded()
        }
        size = NSSize(
            width: min(max(width, Self.widths.lowerBound), Self.widths.upperBound) + 2 * Self.margin, height: Self.height)
        below = Self.height / 2 - middle
        super.init(textCell: "")
        setAccessibilityLabel(ChatWords.chip(.image(blob)))
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError("not kept in an archive") }

    override func cellSize() -> NSSize { size }

    override func cellBaselineOffset() -> NSPoint { NSPoint(x: 0, y: -below) }

    override func draw(withFrame frame: NSRect, in controlView: NSView?) {
        Thumbnails.draw(
            blob, in: frame.insetBy(dx: Self.margin, dy: 0), radius: Radius.tag, bytes: bytes
        ) { [weak controlView] in controlView?.needsDisplay = true }
    }
}

extension NSLayoutManager {
    /// The chip at `point`, in the text container's own coordinates, with
    /// the character it stands at and whether the point is on its ✕.
    @MainActor
    func chip(at point: NSPoint, in container: NSTextContainer) -> (chip: AttachmentChip, at: Int, cross: Bool)? {
        guard let storage = textStorage, numberOfGlyphs > 0 else { return nil }
        let glyph = glyphIndex(for: point, in: container)
        let at = characterIndexForGlyph(at: glyph)
        guard at < storage.length,
            let chip = storage.attribute(.attachment, at: at, effectiveRange: nil) as? AttachmentChip
        else { return nil }
        // The chip's own box: the glyph's bounds take in the whole line's
        // height, and the space under it.
        let size = attachmentSize(forGlyphAt: glyph)
        let line = lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        let origin = location(forGlyphAt: glyph)
        let box = NSRect(
            x: line.minX + origin.x, y: line.minY + origin.y + chip.below - size.height, width: size.width, height: size.height)
        guard box.insetBy(dx: 0, dy: -2).contains(point) else { return nil }
        return (chip, at, chip.removable && ChipCell.cross(in: box).contains(NSPoint(x: point.x, y: box.midY)))
    }
}

extension NSSize {
    /// Where this size is drawn to fill `box`, its middle in the box's.
    func filling(_ box: NSRect) -> NSRect {
        guard width > 0, height > 0 else { return box }
        let scale = max(box.width / width, box.height / height)
        let (w, h) = (width * scale, height * scale)
        return NSRect(x: box.midX - w / 2, y: box.midY - h / 2, width: w, height: h)
    }
}

/// Attached pictures, each read down once, off the main thread, to the
/// largest size the Mac draws one at, and kept while there is room: the
/// composer's chip, the message on its way and the message sent draw the
/// one picture, so a message that moves from one to the next, or is laid
/// out again, never shows the placeholder over a picture already read.
@MainActor
enum Thumbnails {
    /// A larger picture stays a chip: reading it down costs more than
    /// glancing at it is worth.
    static let limit: UInt64 = 16 * 1024 * 1024
    /// The longest side read down to: a message's own picture at its
    /// largest, 420 points, on a Retina display.
    nonisolated static let pixels = 840
    /// How many bytes of read pictures are kept.
    private static let room = 96 * 1024 * 1024

    /// Read pictures by hash, the least lately drawn first out. Not an
    /// `NSCache`, which may let a picture go between two draws of it.
    private static var made: [[UInt8]: (image: NSImage, cost: Int)] = [:]
    private static var order: [[UInt8]] = []
    private static var held = 0
    private static var waiting: [[UInt8]: [() -> Void]] = [:]
    /// Not pictures this Mac can read.
    private static var unreadable: Set<[UInt8]> = []

    /// The picture, if it is read; else it is read once its bytes are here
    /// and `ready` is called.
    static func image(
        _ blob: BlobRef, bytes: (BlobRef) -> Data?, ready: @escaping @MainActor () -> Void
    ) -> NSImage? {
        guard blob.size <= limit else { return nil }
        let key = blob.hash
        if let image = made[key]?.image {
            if order.last != key, let at = order.firstIndex(of: key) {
                order.remove(at: at)
                order.append(key)
            }
            return image
        }
        if unreadable.contains(key) { return nil }
        if waiting[key] != nil {
            waiting[key]?.append(ready)
            return nil
        }
        guard let data = bytes(blob) else { return nil }
        waiting[key] = [ready]
        Task {
            let read = await Task.detached(priority: .userInitiated) {
                blob.isVideo
                    ? await VideoStill.frame(data, of: blob, within: CGFloat(pixels)) : Self.read(data, within: pixels)
            }.value
            if let read {
                let image = NSImage(cgImage: read, size: NSSize(width: read.width, height: read.height))
                keep(image, cost: read.bytesPerRow * read.height, as: key)
            } else {
                unreadable.insert(key)
            }
            waiting.removeValue(forKey: key)?.forEach { $0() }
        }
        return nil
    }

    private static func keep(_ image: NSImage, cost: Int, as key: [UInt8]) {
        made[key] = (image, cost)
        order.append(key)
        held += cost
        while held > room, order.count > 1 {
            let oldest = order.removeFirst()
            held -= made.removeValue(forKey: oldest)?.cost ?? 0
        }
    }

    /// Draws the picture to fill `box`, or the box marked as a picture until
    /// its bytes are read, when `ready` is told. A video has its play button
    /// on either.
    static func draw(
        _ blob: BlobRef, in box: NSRect, radius: CGFloat, bytes: (BlobRef) -> Data?,
        ready: @escaping @MainActor @Sendable () -> Void
    ) {
        NSGraphicsContext.saveGraphicsState()
        NSBezierPath(roundedRect: box, xRadius: radius, yRadius: radius).addClip()
        Palette.nsChip.setFill()
        box.fill()
        if let thumbnail = image(blob, bytes: bytes, ready: ready) {
            thumbnail.draw(
                in: thumbnail.size.filling(box), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true,
                hints: [.interpolation: NSImageInterpolation.high.rawValue])
        }
        if blob.isVideo, let context = NSGraphicsContext.current?.cgContext {
            VideoStill.mark(box, in: context, length: headers[blob.hash]?.clock)
        } else if made[blob.hash] == nil {
            Icons.draw(Icons.nsImage(.image, size: 18), in: box, tint: Palette.nsTextTertiary)
        }
        NSGraphicsContext.restoreGraphicsState()
        Palette.nsLine.setStroke()
        NSBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: radius - 0.5, yRadius: radius - 0.5).stroke()
    }

    enum Shape: Equatable {
        /// Its bytes are not here yet.
        case waiting
        /// Its size in pixels, as it stands upright.
        case sized(CGSize)
        /// Too large to draw here, or no picture this Mac can read.
        case unreadable
    }

    private static var shapes: [[UInt8]: Shape] = [:]
    /// What each video's file said of it, read with its shape.
    private static var headers: [[UInt8]: VideoHeader] = [:]

    /// The picture's shape, read from the start of its bytes without
    /// decoding it, so it takes its own room before it is drawn.
    static func shape(_ blob: BlobRef, bytes: (BlobRef) -> Data?) -> Shape {
        if blob.size > limit { return .unreadable }
        if let shape = shapes[blob.hash] { return shape }
        guard let data = bytes(blob) else { return .waiting }
        let shape: Shape
        if blob.isVideo {
            headers[blob.hash] = VideoHeader(data)
            shape = headers[blob.hash].map { .sized($0.size) } ?? .unreadable
        } else {
            shape = Self.shape(data)
        }
        shapes[blob.hash] = shape
        return shape
    }

    private static func shape(_ data: Data) -> Shape {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
            let found = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
            let width = found[kCGImagePropertyPixelWidth] as? CGFloat,
            let height = found[kCGImagePropertyPixelHeight] as? CGFloat, width > 0, height > 0
        else { return .unreadable }
        // The four orientations past these lie on their side.
        let turned = (found[kCGImagePropertyOrientation] as? UInt32 ?? 1) > 4
        return .sized(turned ? CGSize(width: height, height: width) : CGSize(width: width, height: height))
    }

    nonisolated private static func read(_ data: Data, within pixels: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: pixels,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
}
