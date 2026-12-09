import CoreText
import UIKit
import XCTest
@testable import AmuxDesign

final class FontsTests: XCTestCase {
    func testTheBundledFacesRegisterAndAreAvailable() {
        XCTAssertTrue(BundledFonts.register(), "the bundled faces did not register")
        XCTAssertTrue(BundledFonts.isAvailable(Design.app.faces.body))
        XCTAssertTrue(BundledFonts.isAvailable(Design.app.faces.mono))
    }

    func testEveryBundledFontFileIsInTheResourceBundle() {
        for file in BundledFonts.files {
            XCTAssertNotNil(BundledFonts.url(file), "\(file) is missing")
        }
    }

    func testItalicsAreTheDrawnItalicFace() {
        let italic = Faces.font(family: Faces.geist.body, size: 16, weight: .regular, italic: true)
        XCTAssertEqual(italic.familyName, "Geist")
        XCTAssertTrue(italic.fontName.contains("Italic"), italic.fontName)
        let code = Faces.font(family: Faces.geist.mono, size: 14, weight: .semibold, italic: true)
        XCTAssertEqual(code.familyName, "JetBrains Mono")
        XCTAssertTrue(code.fontName.contains("Italic"), code.fontName)
    }

    /// Code reads as the characters in the file: `!=` stays two of them.
    /// The face draws a ligature as substitute glyphs in the same number of
    /// cells, so the test compares each glyph with the character's own.
    func testCodeIsSetWithoutLigatures() {
        let code = Design.app.uiFont(.mono, at: .large)
        XCTAssertEqual(code.familyName, "JetBrains Mono")
        for written in ["!=", "->", "===", "<=", "=>", "//", "::", "www", "|>"] {
            XCTAssertEqual(glyphs(written, in: code), written.flatMap { glyphs(String($0), in: code) }, written)
        }
        // The face left to itself does join them, so the check above can fail.
        let joining = UIFont(descriptor: UIFontDescriptor(fontAttributes: [.name: "JetBrainsMono-Regular"]), size: 17)
        XCTAssertEqual(joining.familyName, "JetBrains Mono")
        XCTAssertNotEqual(glyphs("!=", in: joining), glyphs("!", in: joining) + glyphs("=", in: joining))
    }

    private func glyphs(_ written: String, in font: UIFont) -> [CGGlyph] {
        let line = CTLineCreateWithAttributedString(NSAttributedString(string: written, attributes: [.font: font]))
        return (CTLineGetGlyphRuns(line) as! [CTRun]).flatMap { run in
            var out = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
            CTRunGetGlyphs(run, CFRange(location: 0, length: 0), &out)
            return out
        }
    }
}
