import AmuxValues
import Foundation

#if canImport(UIKit)
import AVFoundation
import UIKit
#elseif canImport(AppKit)
import AVFoundation
import AppKit
#endif

extension BlobRef {
    /// Whether it holds a video: the shared view gives every attached video
    /// a type that says so.
    public var isVideo: Bool { mime.hasPrefix("video/") }
}

extension AttachmentView {
    /// The file drawn as itself where its bytes are here: a picture, or a
    /// video by one of its frames.
    public var pictured: BlobRef? {
        switch self {
        case .image(let blob), .video(let blob): blob
        default: nil
        }
    }
}

/// What the start of an MP4 or QuickTime file says of its picture, read
/// without opening it as a movie: a message takes its room in the pass that
/// lays it out, and asking the system for this can only be waited for.
public struct VideoHeader: Equatable, Sendable {
    /// In pixels, as it stands upright.
    public let size: CGSize
    public let seconds: Double

    /// Nil for a file of another kind, or one with no picture.
    public init?(_ data: Data) {
        let found: (CGSize, Double)? = data.withUnsafeBytes { bytes in
            guard let movie = Self.boxes(in: 0..<bytes.count, of: bytes).first(where: { $0.kind == "moov" }) else {
                return nil
            }
            var size: CGSize?
            var seconds = 0.0
            for box in Self.boxes(in: movie.body, of: bytes) {
                if box.kind == "mvhd" { seconds = Self.seconds(box.body, of: bytes) }
                if box.kind == "trak", size == nil {
                    size = Self.boxes(in: box.body, of: bytes).first { $0.kind == "tkhd" }
                        .flatMap { Self.size($0.body, of: bytes) }
                }
            }
            return size.map { ($0, seconds) }
        }
        guard let found else { return nil }
        (size, seconds) = found
    }

    /// The length as a player says it: `0:04`, `1:02:30`.
    public var clock: String {
        let whole = Int(seconds.rounded())
        let (hours, minutes, rest) = (whole / 3600, whole / 60 % 60, whole % 60)
        let two = { (n: Int) in n < 10 ? "0\(n)" : "\(n)" }
        return hours > 0 ? "\(hours):\(two(minutes)):\(two(rest))" : "\(minutes):\(two(rest))"
    }

    /// The boxes standing side by side in `range`.
    private static func boxes(in range: Range<Int>, of bytes: UnsafeRawBufferPointer) -> [(kind: String, body: Range<Int>)] {
        var out: [(String, Range<Int>)] = []
        var at = range.lowerBound
        while range.upperBound - at >= 8 {
            var length = Int(number(bytes, at, 4))
            var head = 8
            if length == 1, range.upperBound - at >= 16 {
                // Too long for the short field: the length follows the name.
                guard let long = Int(exactly: number(bytes, at + 8, 8)) else { break }
                (length, head) = (long, 16)
            } else if length == 0 {
                length = range.upperBound - at
            }
            guard length >= head, length <= range.upperBound - at else { break }
            let kind = String(decoding: bytes[(at + 4)..<(at + 8)], as: UTF8.self)
            out.append((kind, (at + head)..<(at + length)))
            at += length
        }
        return out
    }

    private static func number(_ bytes: UnsafeRawBufferPointer, _ at: Int, _ count: Int) -> UInt64 {
        bytes[at..<(at + count)].reduce(0) { $0 << 8 | UInt64($1) }
    }

    /// A track header ends in its nine-number transform, its width and its
    /// height. A track with no picture has neither.
    private static func size(_ body: Range<Int>, of bytes: UnsafeRawBufferPointer) -> CGSize? {
        guard body.count >= 84 else { return nil }
        let width = CGFloat(number(bytes, body.upperBound - 8, 4)) / 65536
        let height = CGFloat(number(bytes, body.upperBound - 4, 4)) / 65536
        guard width > 0, height > 0 else { return nil }
        let across = number(bytes, body.upperBound - 44, 4)
        return across == 0 ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
    }

    private static func seconds(_ body: Range<Int>, of bytes: UnsafeRawBufferPointer) -> Double {
        let long = bytes[body.lowerBound] == 1
        guard body.count >= (long ? 32 : 20) else { return 0 }
        let at = body.lowerBound + (long ? 20 : 12)
        let scale = number(bytes, at, 4)
        return scale == 0 ? 0 : Double(number(bytes, at + 4, long ? 8 : 4)) / Double(scale)
    }
}

#if canImport(UIKit) || canImport(AppKit)

/// A video drawn as a picture: one of its frames, with a play button on it.
public enum VideoStill {
    /// A frame near the start, its longer side at most `pixels`; nil where
    /// the system cannot read the video.
    public static func frame(_ data: Data, of blob: BlobRef, within pixels: CGFloat) async -> CGImage? {
        // The system reads a movie from a file, and knows it by its ending.
        let ending = blob.mime == "video/quicktime" ? "mov" : "mp4"
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).\(ending)")
        guard (try? data.write(to: file)) != nil else { return nil }
        defer { try? FileManager.default.removeItem(at: file) }
        let maker = AVAssetImageGenerator(asset: AVURLAsset(url: file))
        maker.appliesPreferredTrackTransform = true
        maker.maximumSize = CGSize(width: pixels, height: pixels)
        // Past a first frame that is often black, and then from the middle: a
        // recording can start with a stretch that has no picture at all.
        let seconds = VideoHeader(data)?.seconds ?? 0
        for at in [min(1, seconds / 10), seconds / 2] {
            if let made = try? await maker.image(at: CMTime(seconds: at, preferredTimescale: 600)) { return made.image }
        }
        return nil
    }

    /// Draws the play button in the middle of `box`, and the video's length
    /// in its corner where there is room to read it.
    @MainActor
    public static func mark(_ box: CGRect, in context: CGContext, length: String?) {
        let side = min(52, max(18, min(box.width, box.height) * 0.36)).rounded()
        let disc = CGRect(x: box.midX - side / 2, y: box.midY - side / 2, width: side, height: side)
        context.saveGState()
        defer { context.restoreGState() }
        // Dark enough to show the white on any frame.
        let shade = CGColor(gray: 0, alpha: 0.55)
        context.setFillColor(shade)
        context.fillEllipse(in: disc)
        context.setStrokeColor(CGColor(gray: 1, alpha: 1))
        context.setFillColor(CGColor(gray: 1, alpha: 1))
        // Its corners are round by the line drawn about it, and it sits a
        // little right of the middle, where its weight looks centred.
        let (wide, tall) = (side * 0.28, side * 0.34)
        let left = disc.midX - wide * 0.40
        context.setLineWidth(side * 0.07)
        context.setLineJoin(.round)
        context.move(to: CGPoint(x: left, y: disc.midY - tall / 2))
        context.addLine(to: CGPoint(x: left + wide, y: disc.midY))
        context.addLine(to: CGPoint(x: left, y: disc.midY + tall / 2))
        context.closePath()
        context.drawPath(using: .fillStroke)

        guard let length, box.height >= 80, box.width >= 80 else { return }
        let words = NSAttributedString(string: length, attributes: [
            .font: NativeFont.monospacedDigitSystemFont(ofSize: 11, weight: .medium),
            .foregroundColor: NativeColor.white,
        ])
        let size = words.size()
        let tag = CGRect(
            x: box.maxX - size.width - 18, y: box.maxY - size.height - 12, width: size.width + 12, height: size.height + 6)
        context.setFillColor(shade)
        context.addPath(CGPath(
            roundedRect: tag, cornerWidth: tag.height / 2, cornerHeight: tag.height / 2, transform: nil))
        context.fillPath()
        words.draw(at: CGPoint(x: tag.minX + 6, y: tag.minY + 3))
    }
}

#endif
