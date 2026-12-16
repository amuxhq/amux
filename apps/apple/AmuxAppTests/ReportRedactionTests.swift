import AmuxAppCore
import UIKit
import XCTest
@testable import Amux

/// Problem-report screenshot redaction across 1x, 2x, and 3x Retina scales,
/// and held-picture eviction when reports replace or dismiss them.
final class ReportRedactionTests: XCTestCase {
    func testBlackedOutScalesHiddenAreasAt1x2xAnd3x() throws {
        let points = CGSize(width: 40, height: 60)
        let area = Area(x: 5, y: 10, width: 12, height: 15)

        for scale in [CGFloat(1), 2, 3] {
            let png = try makeSolidPNG(points: points, scale: scale, color: .white)
            let redacted = try PhonePlatformImpl.blackedOut(png, [area], scale: scale)
            let pixels = try decodeRGBA(redacted)

            let expectedWidth = Int(points.width * scale)
            let expectedHeight = Int(points.height * scale)
            XCTAssertEqual(pixels.width, expectedWidth, "scale \(scale) width")
            XCTAssertEqual(pixels.height, expectedHeight, "scale \(scale) height")

            let left = Int(area.x * scale)
            let right = Int((area.x + area.width) * scale)
            let top = Int(area.y * scale)
            let bottom = Int((area.y + area.height) * scale)

            // Every corner and the center of the scaled rect must be black.
            let insidePoints = [
                (left, top),
                (right - 1, top),
                (left, bottom - 1),
                (right - 1, bottom - 1),
                ((left + right) / 2, (top + bottom) / 2),
            ]
            for (x, y) in insidePoints {
                let px = pixels.pixel(x: x, y: y)
                XCTAssertEqual(px.r, 0, "scale \(scale) inside (\(x),\(y)) r")
                XCTAssertEqual(px.g, 0, "scale \(scale) inside (\(x),\(y)) g")
                XCTAssertEqual(px.b, 0, "scale \(scale) inside (\(x),\(y)) b")
            }

            // Pixels immediately outside all four edges and image corners stay white.
            let outsidePoints = [
                (left - 1, top),
                (right, top),
                (left, top - 1),
                (left, bottom),
                (0, 0),
                (expectedWidth - 1, expectedHeight - 1),
            ]
            for (x, y) in outsidePoints {
                let px = pixels.pixel(x: x, y: y)
                XCTAssertEqual(px.r, 255, "scale \(scale) outside (\(x),\(y)) r")
                XCTAssertEqual(px.g, 255, "scale \(scale) outside (\(x),\(y)) g")
                XCTAssertEqual(px.b, 255, "scale \(scale) outside (\(x),\(y)) b")
            }
        }
    }

    @MainActor
    func testHeldPicturesAreEvictedOnReplaceAndClear() throws {
        let platform = PhonePlatformImpl(
            kept: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString),
            cloud: "https://example.invalid",
            discovery: nil
        )
        let first = try makeSolidPNG(points: CGSize(width: 10, height: 10), scale: 2, color: .white)
        let second = try makeSolidPNG(points: CGSize(width: 10, height: 10), scale: 3, color: .red)

        let firstSource = platform.holdPicture(first, scale: 2)
        XCTAssertEqual(platform.picture(firstSource), first)

        let secondSource = platform.holdPicture(second, scale: 3)
        XCTAssertNil(platform.picture(firstSource), "starting a new capture evicts the previous one")
        XCTAssertEqual(platform.picture(secondSource), second)

        platform.clearPictures()
        XCTAssertNil(platform.picture(secondSource), "dismissing a report evicts its held picture")
    }

    private func makeSolidPNG(points: CGSize, scale: CGFloat, color: UIColor) throws -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = scale
        format.opaque = true
        let image = UIGraphicsImageRenderer(size: points, format: format).image { ctx in
            color.setFill()
            ctx.fill(CGRect(origin: .zero, size: points))
        }
        return try XCTUnwrap(image.pngData())
    }

    private struct Pixels {
        let width: Int
        let height: Int
        let bytes: [UInt8]

        func pixel(x: Int, y: Int) -> (r: UInt8, g: UInt8, b: UInt8, a: UInt8) {
            let offset = (y * width + x) * 4
            return (bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3])
        }
    }

    private func decodeRGBA(_ png: Data) throws -> Pixels {
        let image = try XCTUnwrap(UIImage(data: png))
        let cg = try XCTUnwrap(image.cgImage)
        let width = cg.width
        let height = cg.height
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let context = try XCTUnwrap(CGContext(
            data: &bytes,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ))
        context.draw(cg, in: CGRect(x: 0, y: 0, width: width, height: height))
        return Pixels(width: width, height: height, bytes: bytes)
    }
}
