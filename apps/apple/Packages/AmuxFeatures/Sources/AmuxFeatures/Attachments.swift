import AmuxAppCore
import AmuxValues
import AmuxWords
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
    public var openRound: @MainActor (SentReviewRef, String) -> Void

    public init(
        bytes: @escaping @MainActor (BlobRef) -> Data?,
        failed: @escaping @MainActor (BlobRef) -> Bool = { _ in false },
        open: @escaping @MainActor (BlobRef) -> Void = { _ in },
        openRound: @escaping @MainActor (SentReviewRef, String) -> Void = { _, _ in }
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

    /// Makes the picture ahead of its first drawing.
    public static func prepare(_ data: Data, hash: [UInt8]) -> Bool {
        make(data, hash: hash) != nil
    }

    /// Pictures being read now, with who waits for each.
    @MainActor private static var waiting: [[UInt8]: [@MainActor () -> Void]] = [:]
    /// Bytes no picture could be read from.
    @MainActor private static var unreadable: Set<[UInt8]> = []
    @MainActor private static var shapes: [[UInt8]: Shape] = [:]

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

    /// Whether a picture's bytes were read and held no picture.
    @MainActor
    static func failed(_ blob: BlobRef) -> Bool { unreadable.contains(blob.hash) }

    enum Shape: Equatable {
        /// Its bytes are not here yet.
        case waiting
        /// Its size in pixels, as it stands upright.
        case sized(CGSize)
        /// Too large to read down, or no picture this phone can read.
        case unreadable
    }

    /// The picture's shape, read from the start of its bytes without
    /// decoding it, so it takes its own room before it is drawn.
    @MainActor
    static func shape(_ blob: BlobRef, bytes: (BlobRef) -> Data?) -> Shape {
        if blob.size > sizeLimit { return .unreadable }
        if let shape = shapes[blob.hash] { return shape }
        guard let data = bytes(blob) else { return .waiting }
        let shape: Shape
        if blob.isVideo {
            headers[blob.hash] = VideoHeader(data)
            shape = headers[blob.hash].map { .sized($0.size) } ?? .unreadable
        } else {
            shape = Self.shape(of: data)
        }
        shapes[blob.hash] = shape
        return shape
    }

    @MainActor private static var headers: [[UInt8]: VideoHeader] = [:]

    /// What a video's file said of it, once its shape was read.
    @MainActor
    static func header(_ blob: BlobRef) -> VideoHeader? { headers[blob.hash] }

    private static func shape(of data: Data) -> Shape {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let found = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = found[kCGImagePropertyPixelWidth] as? CGFloat,
              let height = found[kCGImagePropertyPixelHeight] as? CGFloat, width > 0, height > 0
        else { return .unreadable }
        // The four orientations past these lie on their side.
        let turned = (found[kCGImagePropertyOrientation] as? UInt32 ?? 1) > 4
        return .sized(turned ? CGSize(width: height, height: width) : CGSize(width: width, height: height))
    }
}
