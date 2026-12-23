import AmuxValues
import AmuxWords
import AppKit
import XCTest

@testable import AmuxMacScreens

/// What a message with attachments is drawn as.
@MainActor
final class ChatRowTests: XCTestCase {
    // MARK: - A reply

    /// A reply's table grows a row at a time as it is written, in the view
    /// that drew the rows before it.
    func testATableStandsAsTallAsItsRowsAsTheyArrive() {
        func table(_ rows: Int) -> [ProseBlock] {
            func cell(_ text: String) -> [InlineRun] {
                [InlineRun(
                    text: text, strong: false, emphasis: false, strikethrough: false, code: false, link: nil,
                    file: nil)]
            }
            return [.table(
                alignments: [.none, .none], header: [cell("Fix"), cell("State")],
                rows: (0..<rows).map { [cell("Fix \($0)"), cell("Landed")] })]
        }
        func drawn(_ view: MacProseBlockListView, _ rows: Int) -> CGFloat {
            view.configure(blocks: table(rows), streaming: true, quiet: false, highlighting: .plain)
            view.layoutSubtreeIfNeeded()
            return view.preferredHeight(forWidth: 600)
        }
        let view = MacProseBlockListView(frame: CGRect(x: 0, y: 0, width: 600, height: 400))
        for rows in [2, 3, 1] {
            let fresh = MacProseBlockListView(frame: view.frame)
            XCTAssertEqual(drawn(view, rows), drawn(fresh, rows), "\(rows) rows")
        }
    }

    // MARK: - A message

    func testAMessagesAttachmentsStayWhereTheyWerePut() throws {
        let file = AttachmentView.file(Self.blob("notes.pdf"))
        let pieces = pieces([Self.said("Read "), .attachment(file), Self.said(" first.\n\nThen go.")])
        XCTAssertEqual(pieces.count, 1)
        guard case .words(let words) = pieces[0] else { return XCTFail("not words") }
        XCTAssertEqual(words.wordsWithChips, "Read [notes.pdf] first.\nThen go.")
    }

    func testAPasteStandsBetweenTheWordsAroundIt() {
        let pieces = pieces([
            Self.said("This:\n"), .attachment(.text(name: "Pasted text", lines: 1, text: "log")), Self.said("\nWhy?"),
        ])
        guard pieces.count == 3, case .words(let before) = pieces[0], case .paste("log") = pieces[1],
            case .words(let after) = pieces[2]
        else { return XCTFail("\(pieces)") }
        XCTAssertEqual([before.string, after.string], ["This:", "Why?"])
    }

    func testPicturesStandAtTheirPlaces() {
        let (one, two) = (Self.blob("a.png"), Self.blob("b.png"))
        let sentence = pieces([
            Self.said("Make "), .attachment(.image(one)), Self.said(" match "), .attachment(.image(two)),
        ])
        guard sentence.count == 1, case .words(let words) = sentence[0] else { return XCTFail("\(sentence)") }
        XCTAssertEqual(words.wordsWithChips, "Make [a.png] match [b.png]", "in the line, where words go on after one")

        let lines = pieces([
            Self.said("First:"), .attachment(.image(one)), Self.said("\nThen:\n"), .attachment(.image(two)),
        ])
        guard lines.count == 4, case .words(let first) = lines[0], case .pictures([one]) = lines[1],
            case .words(let then) = lines[2], case .pictures([two]) = lines[3]
        else { return XCTFail("\(lines)") }
        XCTAssertEqual([first.string, then.string], ["First:", "Then:"])

        let beside = pieces([.attachment(.image(one)), Self.said(" "), .attachment(.image(two))])
        guard beside.count == 1, case .pictures([one, two]) = beside[0] else { return XCTFail("\(beside)") }

        let video = pieces([Self.said("Watch:"), .attachment(.video(one))])
        guard video.count == 2, case .pictures([one]) = video[1] else { return XCTFail("\(video)") }

        let chip = pieces([.attachment(.image(Self.blob("raw.tiff", size: Thumbnails.limit + 1)))])
        guard chip.count == 1, case .words(let name) = chip[0] else { return XCTFail("\(chip)") }
        XCTAssertEqual(name.wordsWithChips, "[raw.tiff]", "one too large to draw is its chip")
    }

    func testAPictureTakesItsOwnRoomBeforeItsBytesAreHere() throws {
        let image = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 300, pixelsHigh: 120, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        let png = try XCTUnwrap(image.representation(using: .png, properties: [:]))
        let blob = Self.blob("wide.png", width: 300, height: 120)
        func size(_ bytes: Data?) -> NSSize {
            MacPictureView(
                blob, box: NSSize(width: 280, height: 200), fills: false, links: MessageLinks(bytes: { _ in bytes })
            ).size(within: 500)
        }
        XCTAssertEqual(size(nil), NSSize(width: 150, height: 60))
        XCTAssertEqual(size(png), size(nil))

        let unread = pieces([.attachment(.image(Self.blob("torn.png", width: 0, height: 0)))])
        guard unread.count == 1, case .words(let name) = unread[0] else { return XCTFail("\(unread)") }
        XCTAssertEqual(name.wordsWithChips, "[torn.png]", "one of no known size is its chip")
    }

    func testALongPasteIsCutToItsFirstLines() {
        let text = (1...20).map(String.init).joined(separator: "\n") + "\n"
        XCTAssertEqual(MessagePiece.cut(text).text, (1...8).map(String.init).joined(separator: "\n"))
        XCTAssertFalse(MessagePiece.cut(text).whole)
        XCTAssertTrue(MessagePiece.cut("one\ntwo\n").whole, "a last line break ends a line")
        let line = MessagePiece.cut(String(repeating: "x", count: 5_000))
        XCTAssertFalse(line.whole)
        XCTAssertEqual(line.text.count, MessagePiece.pasteCharacters + 1)
        XCTAssertFalse(MessagePiece.cut(String(repeating: "x", count: MessagePiece.pasteCharacters + 1)).whole)
    }

    // MARK: - A step

    func testAClosedMessageStandsOneLineTallHoweverManyItHas() {
        func height(_ detail: String) -> CGFloat {
            let line = MacGridLineView(frame: .zero)
            line.configure(MacGridLineSpec(
                glyph: .cornerDownLeft, rail: RailJoin(), verb: "From", subject: "docs",
                detail: detail, proseDetail: true, detailLines: 1, opens: true))
            return line.preferredHeight(forWidth: 700)
        }
        XCTAssertEqual(height("Done.\n\nAll pass:\n- one\n- two"), height("Done."))
    }

    func testARowGivenNewWordsAndOnlyMovedShowsThemWhole() throws {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 800, height: 600), styleMask: [], backing: .buffered, defer: true)
        let cell = MacRuleCell()
        window.contentView?.addSubview(cell)
        cell.configure(label: "Compacted")
        cell.place(at: CGRect(x: 0, y: 0, width: 700, height: 38))
        window.contentView?.layoutSubtreeIfNeeded()
        let label = try XCTUnwrap(cell.subviews.compactMap { $0 as? NSTextField }.first)
        let before = label.frame.width
        cell.configure(label: "Compacted from 180k to 24k tokens")
        cell.place(at: CGRect(x: 0, y: 90, width: 700, height: 38))
        window.contentView?.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(label.frame.width, before * 2)
    }

    // MARK: - The faces

    func testTheAppsOwnFacesLoad() {
        XCTAssertEqual(Faces.ui(.prose).familyName, "Geist")
        XCTAssertEqual(Faces.mono(.callout).familyName, "JetBrains Mono")
        XCTAssertTrue(Faces.mono(.callout).isFixedPitch)
        XCTAssertEqual(Faces.ui(.prose, italic: true).familyName, "Geist")
    }

    // MARK: - Fixtures

    private func pieces(_ parts: [ProsePart]) -> [MessagePiece] {
        MessagePiece.pieces(of: parts, theme: MacFeedTypography.messageTheme) { _ in nil }
    }

    /// Plain words, as they parse: paragraphs, without the space round them.
    private static func said(_ words: String) -> ProsePart {
        let paragraphs = words.trimmingCharacters(in: .whitespacesAndNewlines).components(separatedBy: "\n\n")
        return .text(Markdown(
            source: words,
            blocks: paragraphs.map { .paragraph(text: [InlineRun(
                text: $0, strong: false, emphasis: false, strikethrough: false, code: false, link: nil)]) }))
    }

    private static func blob(_ name: String, size: UInt64 = 3, width: UInt32 = 600, height: UInt32 = 400) -> BlobRef {
        BlobRef(
            hash: Array(name.utf8), name: name, mime: "application/octet-stream", size: size, width: width, height: height)
    }
}
