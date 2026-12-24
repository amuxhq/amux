import AmuxAppCore
import AmuxCore
import AmuxValues
import AmuxWords
import CoreGraphics
import Foundation
import ImageIO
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

    init(words: UIFont, ink: UIColor, muted: UIColor, faint: UIColor, fill: UIColor, border: UIColor) {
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

/// Decodes an image without reaching for a platform image type, once for each
/// image however often its row is drawn.
enum Thumbnail {
    /// The largest image or video fetched by itself to show its picture: a bigger one
    /// waits to be opened, so a chat cannot spend someone's mobile data
    /// unasked. The terminal keeps this number too, `THUMBNAIL_SIZE_LIMIT`.
    static let sizeLimit: UInt64 = 16 * 1024 * 1024

    final class Made: @unchecked Sendable {
        let value: CGImage
        init(_ value: CGImage) { self.value = value }
    }

    nonisolated(unsafe) private static let cache = NSCache<NSData, Made>()

    private static func key(_ hash: [UInt8]) -> NSData { Data(hash) as NSData }

    static func made(_ hash: [UInt8]) -> CGImage? {
        cache.object(forKey: key(hash))?.value
    }

    static func make(_ data: Data, hash: [UInt8]) -> Made? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceThumbnailMaxPixelSize: 900,
                  kCGImageSourceCreateThumbnailWithTransform: true,
              ] as CFDictionary)
        else { return nil }
        let made = Made(image)
        cache.setObject(made, forKey: key(hash))
        return made
    }

    /// Pictures being read now, with who waits for each.
    @MainActor private static var waiting: [[UInt8]: [@MainActor () -> Void]] = [:]
    /// Bytes no picture could be read from.
    @MainActor private static var unreadable: Set<[UInt8]> = []

    /// The picture if it is read; else it is read off the main thread once
    /// its bytes are here, and `ready` is called when it is.
    @MainActor
    static func picture(
        _ blob: BlobRef, bytes: (BlobRef) -> Data?, ready: @escaping @MainActor () -> Void
    ) -> CGImage? {
        guard blob.size <= sizeLimit, !unreadable.contains(blob.hash) else { return nil }
        if let made = made(blob.hash) { return made }
        if waiting[blob.hash] != nil {
            waiting[blob.hash]?.append(ready)
            return nil
        }
        guard let data = bytes(blob) else { return nil }
        let hash = blob.hash
        waiting[hash] = [ready]
        Task {
            let made = await Task.detached(priority: .userInitiated) {
                guard blob.isVideo else { return make(data, hash: hash) != nil }
                guard let frame = await VideoStill.frame(data, of: blob, within: 900) else { return false }
                cache.setObject(Made(frame), forKey: key(hash))
                return true
            }.value
            if !made { unreadable.insert(hash) }
            waiting.removeValue(forKey: hash)?.forEach { $0() }
        }
        return nil
    }
}
