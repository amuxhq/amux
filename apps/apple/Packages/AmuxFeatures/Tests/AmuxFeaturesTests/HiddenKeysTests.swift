import UIKit
import XCTest

@testable import AmuxFeatures

/// The keys in a shared file, in the system's own text view.
@MainActor
final class HiddenKeysTests: XCTestCase {
    /// What the view lays out, which is what it draws.
    private func drawn(_ words: UITextView) throws -> String {
        let layout = try XCTUnwrap(words.textLayoutManager)
        var lines = ""
        layout.enumerateTextLayoutFragments(from: layout.documentRange.location, options: .ensuresLayout) { fragment in
            lines += (fragment.textElement as? NSTextParagraph)?.attributedString.string ?? ""
            return true
        }
        return lines
    }

    func testAKeyShowsOnTheLineThePersonIsOnAndNowhereElse() throws {
        let stripe = "sk_test_4eC39HqLyjWDarjtT1"
        let resend = "re_8XyQ2vLmN4pRsTuV"
        let dots = { (key: String) in String(repeating: "•", count: key.count) }
        let file = { (stripe: String, resend: String) in
            "PORT=3000\nSTRIPE_KEY=\(stripe)\nRESEND_API_KEY=\(resend)\n"
        }
        let words = UITextView(frame: CGRect(x: 0, y: 0, width: 600, height: 400))
        let keys = HiddenKeys(in: words)
        words.text = file(stripe, resend)
        XCTAssertEqual(try drawn(words), file(dots(stripe), dots(resend)))

        keys.show(NSRange(location: 15, length: 0))
        XCTAssertEqual(try drawn(words), file(stripe, dots(resend)))
        XCTAssertEqual(words.text, file(stripe, resend))

        keys.show(nil)
        XCTAssertEqual(try drawn(words), file(dots(stripe), dots(resend)))
    }
}
