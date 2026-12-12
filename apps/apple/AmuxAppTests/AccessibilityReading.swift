import Darwin
import XCTest

/// Accessibility as an attached reader has it. The system fills a screen's
/// accessibility tree in only while something reads it: the debug door's
/// driver does, and a test turns on the same automation reading for itself
/// alone.
@MainActor
enum AccessibilityReading {
    static func on(_ test: XCTestCase) async throws {
        let handle = try XCTUnwrap(dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW))
        let symbol = try XCTUnwrap(dlsym(handle, "_AXSSetAutomationEnabled"))
        let automation = unsafeBitCast(symbol, to: (@convention(c) (Int32) -> Void).self)
        automation(1)
        test.addTeardownBlock { automation(0) }
        try await Task.sleep(for: .milliseconds(500))
    }
}
