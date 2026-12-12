import AmuxValues
import Foundation

/// Terminals standing still, for the storybooks and the client tests: each
/// is written as a program writes it, colours in SGR codes, and becomes the
/// delta the runtime would hand over.
public enum TerminalStills {
    /// A prompt waiting, after a command that went well.
    public static let idle = still(
        item("zsh", last: "git status"), command: nil,
        [
            mark("git status -sb", 0, 180),
            prompt("git status -sb"),
            "## \(g("mellow-trout"))...\(r("origin/main")) [ahead \(g("3"))]",
            " \(r("M")) crates/node/src/terminals.rs",
            " \(r("M")) docs/TERMINALS.md",
            "\(r("??")) crates/terminal/src/host.rs",
            mark(nil),
            prompt("git commit -am \("\u{1B}[90m")'Keep a terminal'\(end)"),
        ], cursor: 35)

    /// A command under way.
    public static let running = still(
        item("cargo", state: .running, command: "cargo test --workspace"),
        command: nil,
        [
            mark("cargo test --workspace"),
            prompt("cargo test --workspace"),
            "   \(bg("Compiling")) wire v0.10.6 (/Users/sam/src/amux/crates/wire)",
            "   \(bg("Compiling")) ghostty-vt v0.10.6 (/Users/sam/src/amux/crates/ghostty-vt)",
            "   \(bg("Compiling")) terminal v0.10.6 (/Users/sam/src/amux/crates/terminal)",
            "    \(bg("Building")) [=====================>     ] 412/506: node, terminal",
        ])

    /// Commands one after another, one of which failed.
    public static let failed = still(
        item("cargo", exit: 101, last: "cargo test -p terminal"),
        command: 101,
        [
            mark("ls crates", 0, 12),
            prompt("ls crates"),
            "\(b("agent-dir"))   \(b("client"))       \(b("ghostty-vt"))  \(b("terminal"))",
            "\(b("app-runtime")) \(b("daemon-core"))  \(b("node"))        \(b("wire"))",
            mark("cargo test -p terminal", 101, 42_000),
            prompt("cargo test -p terminal"),
            "\(bold("running 12 tests"))",
            "test host::a_new_view_gets_the_whole_screen ... \(g("ok"))",
            "test host::acks_pace_the_frames ... \(g("ok"))",
            "test host::a_slow_view_is_sent_fewer_frames ... \(r("FAILED"))",
            "",
            "\(bold("failures:"))",
            "",
            "---- host::a_slow_view_is_sent_fewer_frames stdout ----",
            "thread 'host::a_slow_view_is_sent_fewer_frames' panicked at",
            "crates/terminal/tests/host.rs:212:5:",
            "assertion `left < right` failed: 41 frames for 40 lines",
            "  left: 41",
            " right: 40",
            "",
            "test result: \(r("FAILED")). 11 passed; 1 failed; finished in 41.90s",
            mark(nil),
            prompt(""),
        ])

    /// The failed command as a message sent with it shows it.
    public static let card: TerminalCard = {
        let lines = failed.lines.map(\.line)
        let output = lines[4...18]
        return TerminalCard(
            name: "cargo-output.txt", command: "cargo test -p terminal", exitCode: 101, durationMs: 41_900,
            cwd: "/Users/sam/src/amux",
            text: output.map { $0.spans.map(\.text).joined() }.joined(separator: "\n"), file: nil,
            tail: output.suffix(6).map(\.spans))
    }()

    /// The shell in it ended.
    public static let exited = still(
        item("zsh", state: .exited, exit: 0), command: 0,
        [
            mark("exit"), prompt("exit"), "",
        ], exited: true, cursor: nil)

    /// The same terminal, drawn at another device's size.
    public static let sizedForPhone: TerminalDelta = {
        var still = running
        still.header.cols = 46
        still.header.sizedHere = false
        still.header.sizedFor = "Sam’s iPhone"
        still.header.views = 2
        return still
    }()

    /// The last screen while the device it runs on cannot be reached.
    public static let reconnecting: TerminalDelta = {
        var still = failed
        still.header.connected = false
        return still
    }()

    /// A program that draws a whole screen in box-drawing characters.
    public static let tui: TerminalDelta = {
        let w = 64
        func side(_ text: String, _ pad: Int) -> String {
            let visible = text.replacing(/\u{1B}\[[0-9;]*m/, with: "").count
            return "│ " + text + String(repeating: " ", count: max(0, pad - visible)) + "│"
        }
        let l = 24
        let rr = w - l - 4
        func rule(_ count: Int) -> String { String(repeating: "─", count: count) }
        let top: String = "╭─ " + bold("Branches") + " " + rule(l - 10) + "┬─ " + bold("main") + " " + rule(rr - 6) + "╮"
        let branches: [String] = [
            "\(inv(" main                  "))", "  \(g("✓")) mellow-trout", "  feature/relay", "  fix/launch-crash", "",
            "\(d("stash (2)"))", "",
        ]
        let commits: [String] = [
            "\(y("●")) 33da5bf Restart into an update", "│", "\(y("●")) 901750a Same, for the Mac app",
            "│\\", "│ \(y("●")) 29f14ac Make markdown read well", "│/", "\(y("●")) f42c11b Make markdown read well",
        ]
        let meters: String = b("CPU") + " ▁▂▃▅▇█▆▄▃▂  " + b("MEM") + " ███████▌        " + b("NET") + " ░░▒▒▓▓██"
        var lines: [String] = [top]
        for (left, right) in zip(branches, commits) { lines.append(side(left, l) + String(side(right, rr).dropFirst())) }
        lines.append("├" + rule(l + 1) + "┴" + rule(rr + 1) + "┤")
        lines.append(side(meters, w - 2))
        lines.append("╰" + rule(w - 1) + "╯")
        lines.append(" " + inv(" q ") + " quit  " + inv(" ↑↓ ") + " move  " + inv(" ⏎ ") + " checkout")
        var still = Self.still(item("lazygit", state: .running, command: "lazygit"), command: nil, lines, cursor: nil)
        still.header.altScreen = true
        still.header.mouse = true
        still.header.keys = [.quit, .space, .up, .down, .escape, .control, .keyboard]
        return still
    }()

    /// A prompt drawn in powerline segments.
    public static let powerline = still(
        item("zsh"), command: nil,
        [
            mark("npm run build", 0, 4_200),
            "\u{1B}[44;30m ~/src/site \u{1B}[42;34m\u{E0B0}\u{1B}[30m main \(end)\u{1B}[32m\u{E0B0}\(end) npm run build",
            "", "> site@2.4.0 build", "> vite build", "",
            "\(g("✓")) 182 modules transformed.",
            "dist/index.html   \(bold("0.46 kB"))",
            mark(nil),
            "\u{1B}[44;30m ~/src/site \u{1B}[42;34m\u{E0B0}\u{1B}[30m main \(end)\u{1B}[32m\u{E0B0}\(end) ",
        ])

    /// Every way a cell can be drawn, and every named colour.
    public static let everything = still(
        item("zsh"), command: nil,
        (0..<2).map { bright in
            (0..<8).map { "\u{1B}[\(bright * 60 + 30 + $0)m colour\($0 + bright * 8) \(end)" }.joined()
        } + [
            (0..<16).map { "\u{1B}[48;5;\($0)m  \(end)" }.joined() + " "
                + (16..<52).map { "\u{1B}[48;5;\($0)m \(end)" }.joined(),
            "\(bold("bold"))  \u{1B}[3mitalic\(end)  \(d("faint"))  \u{1B}[7minverse\(end)  \u{1B}[9mstruck\(end)",
            "\u{1B}[4msingle\(end)  \u{1B}[4:2mdouble\(end)  \u{1B}[4:3mcurly\(end)  \u{1B}[4:4mdotted\(end)  \u{1B}[4:5mdashed\(end)",
            "wide: 日本語 한국어 🚀 ok",
            "light \u{1B}[38;2;255;255;150mhard-coded pale yellow\(end), dark \u{1B}[38;2;20;20;60mhard-coded navy\(end)",
            "┌─┬─┐ ╔═╦═╗ ┏━┳━┓ ╭─╮ ╒═╤═╕ ╓─╥─╖ ┄┄┄ ╱╲╳",
            "│ │ │ ║ ║ ║ ┃ ┃ ┃ │ │ │ │ │ ║ ║ ║ ┆ ┆",
            "├─┼─┤ ╠═╬═╣ ┣━╋━┫ ╰─╯ ╞═╪═╡ ╟─╫─╢ ▀▄█▌▐░▒▓",
            "└─┴─┘ ╚═╩═╝ ┗━┻━┛     ╘═╧═╛ ╙─╨─╜ ▖▗▘▙▚▛▜▝▞▟",
        ])

    /// Two terminals in the workspace, for a list.
    public static let list = TerminalListView(
        offered: true,
        terminals: [
            item("cargo", exit: 101, last: "cargo test -p terminal"),
            item("server", state: .running, command: "npm run dev", id: "b2"),
        ])

    // MARK: - Writing them

    private static let end = "\u{1B}[0m"
    private static func r(_ text: String) -> String { "\u{1B}[31m\(text)\(end)" }
    private static func g(_ text: String) -> String { "\u{1B}[32m\(text)\(end)" }
    private static func y(_ text: String) -> String { "\u{1B}[33m\(text)\(end)" }
    private static func b(_ text: String) -> String { "\u{1B}[34m\(text)\(end)" }
    private static func d(_ text: String) -> String { "\u{1B}[2m\(text)\(end)" }
    private static func bg(_ text: String) -> String { "\u{1B}[1;32m\(text)\(end)" }
    private static func bold(_ text: String) -> String { "\u{1B}[1m\(text)\(end)" }
    private static func inv(_ text: String) -> String { "\u{1B}[7m\(text)\(end)" }
    private static func prompt(_ command: String) -> String {
        "\u{1B}[1;34mamux\(end) \u{1B}[35mmellow-trout\(end) \u{1B}[32m❯\(end) \(command)"
    }

    /// A line standing for the mark on the next one.
    private static func mark(_ command: String?, _ exit: Int32? = nil, _ ms: UInt64? = nil) -> String {
        "\u{0}\(command ?? "")\u{0}\(exit.map(String.init) ?? "")\u{0}\(ms.map(String.init) ?? "")"
    }

    public static func item(
        _ name: String, state: TerminalRunState = .prompt, command: String = "", exit: Int32? = nil,
        last: String = "", id: String = "a1"
    ) -> TerminalItem {
        TerminalItem(
            id: id, name: name, state: state, command: command, exitCode: exit, lastLine: last,
            cwd: "/Users/sam/src/amux", views: 1, runningSinceMs: 0, usedAtMs: 0)
    }

    /// A screen of `text`, 80 by 24 unless the text needs more, its cursor
    /// at the end of the last line unless told.
    public static func still(
        _ item: TerminalItem, command exit: Int32?, _ text: [String], cols: UInt32 = 80, exited: Bool = false,
        cursor at: Int? = -1
    ) -> TerminalDelta {
        var lines: [TerminalLine] = []
        var pending: TerminalMarkView?
        for raw in text {
            if raw.hasPrefix("\u{0}") {
                let parts = raw.dropFirst().split(separator: "\u{0}", omittingEmptySubsequences: false)
                pending = TerminalMarkView(
                    command: String(parts[0]), exitCode: Int32(parts[1]), durationMs: UInt64(parts[2]),
                    row: UInt64(lines.count))
                continue
            }
            lines.append(TerminalLine(spans: spans(raw), wrapped: false, mark: pending, links: []))
            pending = nil
        }
        let last = lines.count - 1
        let filled = lines.last?.spans.last.map { $0.column + $0.cells } ?? 0
        let cursor: TerminalCursorView? = at.map {
            TerminalCursorView(
                column: $0 < 0 ? filled : UInt32($0), line: UInt32(last), shape: .block, blinking: false)
        }
        let header = TerminalHeader(
            id: item.id, item: item, cols: cols, rows: UInt32(max(24, lines.count)), cursor: exited ? nil : cursor,
            title: "", altScreen: false, mouse: false, password: false, bracketedPaste: true, sizedHere: true,
            sizedFor: "", views: 1, scrollback: 0, connected: true, exited: exited, exitCode: exit,
            finished: false,
            keys: [.tab, .right, .up, .controlC, .escape, .control, .keyboard], control: .off)
        return TerminalDelta(
            header: header, full: true,
            lines: lines.enumerated().map { TerminalLineAt(index: UInt32($0), line: $1) }, historyMoved: true)
    }

    /// The text of one line, with its SGR codes, as spans: runs of narrow
    /// characters in one style, each wide one alone.
    static func spans(_ raw: String) -> [TerminalSpan] {
        var spans: [TerminalSpan] = []
        var style = blank
        var column: UInt32 = 0
        var rest = raw[...]
        while let next = rest.first {
            if next == "\u{1B}", let close = rest.firstIndex(of: "m") {
                style = restyled(style, String(rest[rest.index(rest.startIndex, offsetBy: 2)..<close]))
                rest = rest[rest.index(after: close)...]
                continue
            }
            rest = rest.dropFirst()
            let cells: UInt32 = isWide(next) ? 2 : 1
            if cells == 1, let last = spans.last, last.column + last.cells == column, last.cells == last.text.count,
                same(last, style)
            {
                spans[spans.count - 1].text.append(next)
                spans[spans.count - 1].cells += 1
            } else {
                var span = style
                span.text = String(next)
                span.cells = cells
                span.column = column
                spans.append(span)
            }
            column += cells
        }
        return spans
    }

    private static func isWide(_ character: Character) -> Bool {
        guard let scalar = character.unicodeScalars.first?.value else { return false }
        return (0x1100...0x115F).contains(scalar) || (0x2E80...0xA4CF).contains(scalar)
            || (0xAC00...0xD7A3).contains(scalar) || (0xF900...0xFAFF).contains(scalar)
            || (0x1F300...0x1FAFF).contains(scalar)
    }

    private static let blank = TerminalSpan(
        text: "", cells: 0, column: 0, fg: .default, bg: .default, bold: false, italic: false, faint: false,
        inverse: false, invisible: false, strikethrough: false, underline: .none, underlineColor: .default)

    private static func same(_ one: TerminalSpan, _ other: TerminalSpan) -> Bool {
        var one = one
        (one.text, one.cells, one.column) = ("", 0, 0)
        return one == other
    }

    private static func restyled(_ style: TerminalSpan, _ codes: String) -> TerminalSpan {
        var style = style
        var rest = codes.split(separator: ";").map(String.init)[...]
        func ink() -> TerminalInk {
            switch rest.popFirst() {
            case "5": return .palette(index: UInt8(rest.popFirst() ?? "") ?? 0)
            case "2":
                let (r, g, b) = (rest.popFirst(), rest.popFirst(), rest.popFirst())
                return .rgb(r: UInt8(r ?? "") ?? 0, g: UInt8(g ?? "") ?? 0, b: UInt8(b ?? "") ?? 0)
            default: return .default
            }
        }
        while let code = rest.popFirst() {
            if code.hasPrefix("4:") {
                style.underline = [.none, .single, .double, .curly, .dotted, .dashed][Int(code.dropFirst(2)) ?? 1]
                continue
            }
            switch Int(code) ?? 0 {
            case 0: style = blank
            case 1: style.bold = true
            case 2: style.faint = true
            case 3: style.italic = true
            case 4: style.underline = .single
            case 7: style.inverse = true
            case 9: style.strikethrough = true
            case let n where (30...37).contains(n): style.fg = .palette(index: UInt8(n - 30))
            case 38: style.fg = ink()
            case let n where (40...47).contains(n): style.bg = .palette(index: UInt8(n - 40))
            case 48: style.bg = ink()
            case let n where (90...97).contains(n): style.fg = .palette(index: UInt8(n - 82))
            default: break
            }
        }
        return style
    }
}
