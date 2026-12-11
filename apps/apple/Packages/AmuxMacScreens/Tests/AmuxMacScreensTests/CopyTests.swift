import AppKit
import XCTest
@testable import AmuxMacScreens

final class CopyTests: XCTestCase {
    /// A code span is drawn with a joiner between its letters; a copy of it,
    /// plain or rich, is the address as written, which a browser opens.
    @MainActor
    func testCopyingAnAddressTakesOutWhatHeldItOnOneLine() {
        let tv = MacSelectableTextView()
        let drawn = "h\u{2060}t\u{2060}t\u{2060}p\u{2060}s\u{2060}:\u{2060}/\u{2060}/a\u{2060}m\u{2060}u\u{2060}x"
        tv.setAttributedText(NSAttributedString(string: "see \(drawn) now"))
        tv.setSelectedRange(NSRange(location: 4, length: (drawn as NSString).length))
        let board = NSPasteboard(name: .init("amux-copy-\(UUID().uuidString)"))

        XCTAssertTrue(tv.writeSelection(to: board, types: tv.writablePasteboardTypes))

        XCTAssertEqual(board.string(forType: .string), "https://amux")
        let rich = board.data(forType: .rtf).flatMap { NSAttributedString(rtf: $0, documentAttributes: nil) }
        XCTAssertEqual(rich?.string, "https://amux")
    }
}
