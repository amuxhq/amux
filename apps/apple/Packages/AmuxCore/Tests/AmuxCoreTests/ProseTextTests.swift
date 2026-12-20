import AmuxValues
@testable import AmuxWords
import Foundation
import XCTest

/// The agent's prose arrives parsed by the shared view layer; what is left
/// to this app is drawing its runs and its lists' markers, and refusing to
/// open a link that could act on this device.
final class ProseTextTests: XCTestCase {
    private func run(_ text: String, strong: Bool = false) -> InlineRun {
        InlineRun(text: text, strong: strong, emphasis: false, strikethrough: false, code: false, link: nil)
    }

    /// Only web pages and email addresses open; a link to this app or any
    /// other is its words and nothing more.
    func testAnOpenableLinkIsAWebPageOrAnEmailAddress() {
        XCTAssertNotNil(OpenableLink(string: "HTTPS://example.com"))
        XCTAssertNotNil(OpenableLink(string: "mailto:ada@example.com"))
        XCTAssertNil(OpenableLink(string: "amux://callback?code=abc"))
        XCTAssertNil(OpenableLink(string: "shortcuts://run-shortcut?name=x"))
        XCTAssertNil(OpenableLink(string: "javascript:alert(1)"))
        XCTAssertNil(OpenableLink(string: "example.com"))
    }

    func testPlainWordsDropTheMarkup() {
        XCTAssertEqual(ProseText.plain([run("bold", strong: true), run(" words")]), "bold words")
    }

    /// Numbers count up from the list's first, as CommonMark reads them; a
    /// task says whether it is done.
    func testAListsMarkersCountUpFromItsStart() {
        let item = ProseItem(task: nil, blocks: [])
        XCTAssertEqual(
            ProseText.markers(ordered: true, start: 9, items: [item, item]), ["9.", "10."])
        XCTAssertEqual(ProseText.markers(ordered: false, start: 1, items: [item]), ["\u{2022}"])
        XCTAssertEqual(
            ProseText.markers(
                ordered: false, start: 1,
                items: [ProseItem(task: true, blocks: []), ProseItem(task: false, blocks: [])]),
            ["\u{2713}", "\u{25CB}"])
    }
}
