import AmuxValues
import AppKit
import CryptoKit

/// Pictures the stories attach, drawn here: a small dashboard, and the same
/// one fallen over.
enum StillPictures {
    struct Picture {
        let blob: BlobRef
        let data: Data
    }

    static let before = picture("dashboard-broken.png", bars: [0.9, 0.7, 0.2, 0.05, 0.05, 0.05, 0.05], tint: .systemRed)
    static let after = picture("dashboard.png", bars: [0.5, 0.62, 0.58, 0.7, 0.66, 0.82, 0.9], tint: .systemGreen)
    static var all: [Picture] { [before, after] }

    private static func picture(_ name: String, bars: [CGFloat], tint: NSColor) -> Picture {
        let size = NSSize(width: 960, height: 600)
        let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(size.width), pixelsHigh: Int(size.height), bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0,
            bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
        NSColor(white: 0.97, alpha: 1).setFill()
        NSRect(origin: .zero, size: size).fill()
        NSColor(white: 0.88, alpha: 1).setFill()
        NSRect(x: 0, y: 530, width: 960, height: 70).fill()
        tint.setFill()
        for (index, bar) in bars.enumerated() {
            NSRect(x: 70 + CGFloat(index) * 120, y: 60, width: 80, height: 420 * bar).fill()
        }
        NSGraphicsContext.restoreGraphicsState()
        let data = image.representation(using: .png, properties: [:])!
        return Picture(
            blob: BlobRef(
                hash: Array(SHA256.hash(data: data)), name: name, mime: "image/png", size: UInt64(data.count)),
            data: data)
    }
}
