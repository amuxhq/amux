import AmuxAppCore
import AppKit
import CoreImage
import XCTest

/// Setting up a Mac on a daemon of the test's own: past Welcome, the
/// pairing step draws the daemon's link as a QR code a phone reads back as
/// that link. What the steps are and when they come is the core's, and its
/// tests hold that; this holds the drawing.
///
/// The app's window is drawn past the edge of every display.
@MainActor
final class PairingCode: XCTestCase {
    private var desk: LiveDesk?

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        desk?.stop()
        desk = nil
    }

    func testThePairingStepsCodeReadsAsTheDaemonsLink() async throws {
        let desk = try await LiveDesk(settingUp: true)
        self.desk = desk
        let window = try await desk.window(size: CGSize(width: 900, height: 640))
        window.appearance = NSAppearance(named: .darkAqua)
        let welcome = try await desk.value("Welcome") { desk.pages.setup?.step }
        guard case .welcome = welcome.screen else { return XCTFail("setting up opens at \(welcome.step)") }
        desk.act(try XCTUnwrap(welcome.next.ready))
        let link = try await desk.value("the pairing step's code") { () -> String? in
            guard case .pairPhone(let pairing)? = desk.pages.setup?.step?.screen else { return nil }
            return pairing.code
        }
        // What the view loads as it appears lands first.
        try await Task.sleep(for: .milliseconds(600))
        let host = try XCTUnwrap(window.contentView)
        host.layoutSubtreeIfNeeded()
        let drawn = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: drawn)
        let image = try XCTUnwrap(drawn.cgImage)
        let detector = CIDetector(
            ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])
        let features = detector?.features(in: CIImage(cgImage: image)) ?? []
        let read = features.compactMap { ($0 as? CIQRCodeFeature)?.messageString }
        XCTAssertEqual(read, [link], "the code on screen is the daemon's link")
    }
}
