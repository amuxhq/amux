import AmuxValues
import CoreGraphics
import CoreText
import XCTest

@testable import AmuxTerminal

final class TerminalThemeTests: XCTestCase {
    /// The two steps back a program asks for: bright black in both
    /// appearances, and black itself on a dark ground, where it is a
    /// ground more often than a text.
    private func stepsBack(_ index: Int, dark: Bool) -> Bool { index == 8 || (dark && index == 0) }

    func testTheNamedColoursReadOnTheGround() {
        for theme in [TerminalTheme.light, .dark] {
            XCTAssertGreaterThanOrEqual(theme.foreground.contrast(with: theme.background), 7)
            for (index, colour) in theme.ansi.enumerated() {
                let ratio = colour.contrast(with: theme.background)
                let least = stepsBack(index, dark: theme.dark) ? (index == 8 ? 3.0 : 1.2) : 4.5
                XCTAssertGreaterThanOrEqual(
                    ratio, least, "\(theme.dark ? "dark" : "light") ansi \(index) \(colour) reads at \(ratio)")
            }
        }
    }

    func testBrightStandsOutMore() {
        for theme in [TerminalTheme.light, .dark] {
            for index in 1..<8 {
                XCTAssertGreaterThan(
                    theme.ansi[index + 8].contrast(with: theme.background),
                    theme.ansi[index].contrast(with: theme.background),
                    "\(theme.dark ? "dark" : "light") bright \(index)")
            }
        }
    }

    func testEveryPaletteColourIsDrawnLegibly() {
        for theme in [TerminalTheme.light, .dark] {
            for index in UInt8.min...UInt8.max {
                var span = blank
                span.fg = .palette(index: index)
                let (ground, text) = theme.inks(of: span)
                XCTAssertNil(ground)
                XCTAssertGreaterThanOrEqual(
                    text.contrast(with: theme.background), TerminalTheme.floor - 0.01, "palette \(index)")
                // And on a ground of its own.
                span.bg = .palette(index: 255 - index)
                let drawn = theme.inks(of: span)
                XCTAssertGreaterThanOrEqual(drawn.text.contrast(with: drawn.ground!), TerminalTheme.floor - 0.01)
                span.faint = true
                let faint = theme.inks(of: span)
                XCTAssertGreaterThanOrEqual(faint.text.contrast(with: faint.ground!), TerminalTheme.floor - 0.01)
            }
        }
    }

    func testBoldTakesTheBrightFormOfTheNamedColours() {
        var span = blank
        (span.fg, span.bold) = (.palette(index: 1), true)
        XCTAssertEqual(TerminalTheme.dark.inks(of: span).text, TerminalTheme.dark.ansi[9])
        // As a ground it keeps its colour, to match the runs beside it.
        span.inverse = true
        XCTAssertEqual(TerminalTheme.dark.inks(of: span).ground, TerminalTheme.dark.ansi[1])
    }

    func testAHardCodedPaleYellowIsDarkenedInLightMode() {
        var span = blank
        span.fg = .rgb(r: 255, g: 255, b: 150)
        let text = TerminalTheme.light.inks(of: span).text
        XCTAssertGreaterThanOrEqual(text.contrast(with: TerminalTheme.light.background), 2.99)
        XCTAssertEqual(
            TerminalTheme.dark.inks(of: span).text, TerminalColour(255, 255, 150), "already legible, drawn as asked")
    }

    /// A prompt's separator is the colour of the segment it ends, whatever
    /// it stands on, or the two segments come apart.
    func testASeparatorMatchesTheSegmentItEnds() {
        var segment = blank
        segment.bg = .palette(index: 4)
        var separator = blank
        (separator.fg, separator.bg, separator.bold) = (.palette(index: 4), .palette(index: 2), true)
        for theme in [TerminalTheme.light, .dark] {
            XCTAssertEqual(theme.paint(of: separator), theme.inks(of: segment).ground)
        }
        XCTAssertTrue(BoxDrawing.paints("\u{E0B0}"))
        XCTAssertTrue(BoxDrawing.paints("█"))
        XCTAssertFalse(BoxDrawing.paints("─"), "a line is read, and held to the floor")
    }

    private let blank = TerminalSpan(
        text: "x", cells: 1, column: 0, fg: .default, bg: .default, bold: false, italic: false, faint: false,
        inverse: false, invisible: false, strikethrough: false, underline: .none, underlineColor: .default)
}

@MainActor
final class TerminalScreenTests: XCTestCase {
    func testADeltaReplacesTheLinesItNames() {
        let failed = TestTerminal.delta((0..<12).map { "failed \($0)" })
        let idle = TestTerminal.delta(["idle 0", "idle 1", "idle 2"])
        let screen = TerminalScreen(failed)
        var delta = failed
        delta.full = false
        delta.historyMoved = false
        let changed = TerminalLineAt(index: 1, line: idle.lines[1].line)
        delta.lines = [changed]
        screen.apply(delta)
        XCTAssertEqual(screen.lines[1], changed.line)
        XCTAssertEqual(screen.lines[0], failed.lines[0].line)
        delta = idle
        screen.apply(delta)
        XCTAssertEqual(screen.lines[9], TerminalLine.blank, "a full delta leaves nothing of what was held")
    }

    func testScrollingReadsHistoryAndFollowsAgain() {
        var asked: [UInt64] = []
        let history = (0..<500).map { TerminalHistoryLine(row: UInt64($0), line: TestTerminal.line("row \($0)")) }
        let screen = TerminalScreen { first, count in
            asked.append(first)
            return history.filter { $0.row >= first && $0.row < first + count }
        }
        var delta = TestTerminal.delta(["prompt", "out"])
        delta.header.scrollback = 500
        screen.apply(delta)
        screen.shown = 24
        XCTAssertEqual(screen.top, 500)
        screen.scroll(by: -10)
        XCTAssertEqual(screen.top, 490)
        XCTAssertEqual(screen.visible(24, from: screen.top).first, history[490].line)
        XCTAssertEqual(screen.visible(24, from: screen.top)[10], delta.lines[0].line, "the screen's first row follows the history")
        _ = screen.visible(24, from: screen.top)
        XCTAssertEqual(asked, [400], "a page is asked for once")
        delta.full = false
        delta.lines = []
        delta.header.scrollback = 505
        screen.apply(delta)
        XCTAssertEqual(screen.top, 490, "output below does not move the reader")
        screen.scroll(by: 100)
        XCTAssertNil(screen.scrolledTo)
        XCTAssertEqual(screen.top, 505)
        screen.scroll(by: -1_000)
        XCTAssertEqual(screen.top, 0)
        screen.follow()
        XCTAssertEqual(screen.top, 505)
    }

    func testAViewShorterThanTheTerminalKeepsTheCursor() {
        var delta = TestTerminal.delta(["prompt"])
        delta.header.rows = 40
        delta.header.cursor = TerminalCursorView(column: 0, line: 30, shape: .block, blinking: false)
        let screen = TerminalScreen(delta)
        screen.shown = 24
        XCTAssertEqual(screen.top, 7)
        delta.header.cursor?.line = 3
        screen.apply(delta)
        XCTAssertEqual(screen.top, 0)
    }
}

/// What is drawn, read back from the pixels.
final class TerminalPaintingTests: XCTestCase {
    private let metrics: TerminalMetrics = {
        let font = CTFontCreateWithName("Menlo" as CFString, 16, nil)
        return TerminalMetrics(font: font, bold: font, italic: font, boldItalic: font)
    }()

    /// Every arm a box-drawing character has reaches the cell's edge, so it
    /// meets the next cell's, and none reaches an edge it has no arm to.
    func testLinesReachTheEdgesTheyShould() {
        let edges: [(String, top: Bool, right: Bool, bottom: Bool, left: Bool)] = [
            ("─", false, true, false, true), ("│", true, false, true, false), ("┌", false, true, true, false),
            ("┘", true, false, false, true), ("├", true, true, true, false), ("┼", true, true, true, true),
            ("━", false, true, false, true), ("╔", false, true, true, false), ("╗", false, false, true, true),
            ("╬", true, true, true, true), ("╒", false, true, true, false), ("╓", false, true, true, false),
            ("╭", false, true, true, false), ("╯", true, false, false, true), ("╴", false, false, false, true),
            ("╼", false, true, false, true), ("┻", true, true, false, true),
        ]
        for (text, top, right, bottom, left) in edges {
            let drawn = draw(text)
            XCTAssertEqual(drawn.row(0), top, "\(text) top")
            XCTAssertEqual(drawn.row(drawn.height - 1), bottom, "\(text) bottom")
            XCTAssertEqual(drawn.column(0), left, "\(text) left")
            XCTAssertEqual(drawn.column(drawn.width - 1), right, "\(text) right")
        }
    }

    func testBlocksFillTheirShare() {
        let shares: [(String, Double)] = [
            ("█", 1), ("▀", 0.5), ("▄", 0.5), ("▌", 0.5), ("▐", 0.5), ("▂", 0.25), ("▖", 0.25), ("▟", 0.75),
        ]
        for (text, share) in shares {
            XCTAssertEqual(draw(text).filled, share, accuracy: 0.02, text)
        }
        XCTAssertFalse(BoxDrawing.covers("a"))
        XCTAssertTrue(BoxDrawing.covers("\u{E0B0}"))
    }

    /// Text lands in the cells the host put it in, wide characters too.
    func testEveryCharacterIsDrawnInItsCell() {
        let lines = [
            TerminalLine(
                spans: [
                    TestTerminal.span("ab", column: 0, cells: 2),
                    TestTerminal.span("日", column: 2, cells: 2),
                    TestTerminal.span("c", column: 4, cells: 1),
                ],
                wrapped: false, mark: nil, links: []),
            TerminalLine(
                spans: [
                    TestTerminal.span("    ", column: 0, cells: 4),
                    TestTerminal.span(" x", column: 4, cells: 2, bg: .palette(index: 1)),
                ],
                wrapped: false, mark: nil, links: []),
        ]
        let image = Pixels(width: Int(metrics.cell.width * 12), height: Int(metrics.cell.height * 2)) { cg in
            TerminalPainter(
                picture: TerminalPicture(lines: lines), metrics: metrics, theme: .dark, gutter: 0,
                focused: true, on: cg
            ).draw(CGSize(width: metrics.cell.width * 12, height: metrics.cell.height * 2))
        }
        func inked(_ column: Int, _ line: Int) -> Bool {
            image.any(
                CGRect(
                    x: CGFloat(column) * metrics.cell.width, y: CGFloat(line) * metrics.cell.height,
                    width: metrics.cell.width, height: metrics.cell.height))
        }
        XCTAssertEqual((0..<7).map { inked($0, 0) }, [true, true, true, true, true, false, false])
        XCTAssertEqual((0..<7).map { inked($0, 1) }, [false, false, false, false, true, true, false])
    }

    /// An opened card has its output as text, with no word of cells: a line
    /// of wide characters has the room they take, and stays on one line.
    func testAnOpenedCardHasRoomForWideCharacters() {
        func card(_ text: String) -> CGFloat {
            TerminalCardPainter(
                card: TerminalCard(
                    name: "output.txt", command: "", exitCode: 0, durationMs: nil, cwd: "", text: text, file: nil, tail: []),
                outcome: "", expanded: true, metrics: metrics, theme: .dark
            ).size(within: 10_000).width - TerminalCardPainter.inset.width * 2
        }
        let wide = String(repeating: "日本語", count: 10)
        let line = CTLineCreateWithAttributedString(
            NSAttributedString(
                string: wide, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): metrics.font]))
        XCTAssertGreaterThanOrEqual(card(wide), CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)))
        XCTAssertEqual(card(String(repeating: "abc", count: 10)), metrics.cell.width * 30, accuracy: 1)
    }

    private func draw(_ text: String) -> Pixels {
        let cell = CGSize(width: 10, height: 20)
        return Pixels(width: 10, height: 20) { cg in
            BoxDrawing.draw(
                text, in: CGRect(origin: .zero, size: cell), colour: CGColor(gray: 1, alpha: 1), on: cg)
        }
    }
}

/// A picture drawn top-left down, and whether its pixels were drawn on.
private struct Pixels {
    let width: Int
    let height: Int
    private let bytes: [UInt8]

    init(width: Int, height: Int, _ draw: (CGContext) -> Void) {
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        bytes.withUnsafeMutableBytes { buffer in
            let cg = CGContext(
                data: buffer.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            cg.translateBy(x: 0, y: CGFloat(height))
            cg.scaleBy(x: 1, y: -1)
            draw(cg)
        }
        self.width = width
        self.height = height
        self.bytes = bytes
    }

    private func on(_ x: Int, _ y: Int) -> Bool { bytes[(y * width + x) * 4 + 3] > 100 }
    func row(_ y: Int) -> Bool { (0..<width).contains { on($0, y) } }
    func column(_ x: Int) -> Bool { (0..<height).contains { on(x, $0) } }
    func any(_ rect: CGRect) -> Bool {
        (Int(rect.minY.rounded(.up))..<min(height, Int(rect.maxY))).contains { y in
            (Int(rect.minX.rounded(.up))..<min(width, Int(rect.maxX))).contains { on($0, y) }
        }
    }
    var filled: Double {
        Double((0..<height).reduce(0) { total, y in total + (0..<width).filter { on($0, y) }.count })
            / Double(width * height)
    }
}

private enum TestTerminal {
    static func span(_ text: String, column: UInt32, cells: UInt32, bg: TerminalInk = .default) -> TerminalSpan {
        TerminalSpan(
            text: text, cells: cells, column: column, fg: .default, bg: bg, bold: false, italic: false,
            faint: false, inverse: false, invisible: false, strikethrough: false, underline: .none,
            underlineColor: .default)
    }

    static func line(_ text: String) -> TerminalLine {
        TerminalLine(
            spans: text.isEmpty ? [] : [span(text, column: 0, cells: UInt32(text.count))],
            wrapped: false, mark: nil, links: [])
    }

    static func delta(_ rows: [String]) -> TerminalDelta {
        let item = TerminalItem(
            id: "a1", name: "zsh", state: .prompt, command: "", exitCode: nil, lastLine: "",
            cwd: "/Users/sam/src/amux", views: 1, runningSinceMs: 0, usedAtMs: 0)
        let header = TerminalHeader(
            id: item.id, item: item, cols: 80, rows: UInt32(max(24, rows.count)), cursor: nil,
            title: "", altScreen: false, mouse: false, password: false, bracketedPaste: true, sizedHere: true,
            sizedFor: "", views: 1, scrollback: 0, connected: true, exited: false, exitCode: nil, finished: false,
            keys: [.tab, .right, .up, .controlC, .escape, .control, .keyboard], control: .off)
        return TerminalDelta(
            header: header, full: true,
            lines: rows.enumerated().map { TerminalLineAt(index: UInt32($0), line: line($1)) },
            historyMoved: true)
    }
}
