import AmuxCore
import CoreGraphics
import Foundation
import ImageIO
import SwiftUI

/// How a drawn attachment reaches its bytes and opens. Rows sit several views
/// below the chat that holds these, so they travel in the environment.
public struct AttachmentAccess: Sendable {
    /// The bytes where this phone holds them; asking starts the fetch, and
    /// the row is drawn again when they land.
    public var bytes: @MainActor (BlobRef) -> Data?
    public var failed: @MainActor (BlobRef) -> Bool
    public var open: @MainActor (BlobRef) -> Void
    /// Opens the round a review sent into the chat closed.
    public var openRound: @MainActor (SentRound) -> Void

    public init(
        bytes: @escaping @MainActor (BlobRef) -> Data?,
        failed: @escaping @MainActor (BlobRef) -> Bool = { _ in false },
        open: @escaping @MainActor (BlobRef) -> Void = { _ in },
        openRound: @escaping @MainActor (SentRound) -> Void = { _ in }
    ) {
        self.bytes = bytes
        self.failed = failed
        self.open = open
        self.openRound = openRound
    }

    static let none = AttachmentAccess(bytes: { _ in nil })
}

extension EnvironmentValues {
    @Entry public var attachmentAccess: AttachmentAccess = .none
}

/// Decodes an image without reaching for a platform image type, once for each
/// image however often its row is drawn.
public enum Thumbnail {
    /// The largest image fetched by itself to show its picture: a bigger one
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

    /// Makes the picture ahead of its first drawing.
    public static func prepare(_ data: Data, hash: [UInt8]) -> Bool {
        make(data, hash: hash) != nil
    }

    /// The picture at once, decoding here if need be: for the composer's
    /// small chip, whose image the person just chose.
    static func image(_ blob: BlobRef, bytes: (BlobRef) -> Data?) -> Image? {
        let made = made(blob.hash) ?? bytes(blob).flatMap { make($0, hash: blob.hash)?.value }
        return made.map { Image(decorative: $0, scale: 1) }
    }
}
