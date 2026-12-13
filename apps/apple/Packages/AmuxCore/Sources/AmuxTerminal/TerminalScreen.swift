import AmuxValues
import Foundation
import Observation

/// One open terminal as an Apple app draws it: the screen the shared
/// runtime handed over, kept line by line as its deltas move it, and where
/// the reader has scrolled to in its history.
///
/// The runtime works the screen out; this only holds what it handed over.
/// A delta that is `full` replaces every line, any other replaces the lines
/// it names. History above the screen is read through `history` as the
/// reader scrolls into it, and read again when a delta says it moved.
@MainActor
@Observable
public final class TerminalScreen {
    public private(set) var header: TerminalHeader?
    /// The screen's lines, top to bottom; as many as the terminal has rows.
    public private(set) var lines: [TerminalLine] = []
    /// Moves whenever anything drawn moves.
    public private(set) var revision = 0
    /// The history row at the top of the view while the reader is scrolled
    /// back; nil while following the screen.
    public private(set) var scrolledTo: UInt64?

    /// History rows read so far, by row.
    @ObservationIgnored private var history: [UInt64: TerminalLine] = [:]
    /// Pages of history already asked for since it last moved.
    @ObservationIgnored private var asked: Set<UInt64> = []
    @ObservationIgnored private let read: (UInt64, UInt64) -> [TerminalHistoryLine]
    static let page: UInt64 = 200
    /// Until the terminal answers its reopening, or has taken too long to.
    @ObservationIgnored private var answering: Task<Void, Never>?

    /// A screen reading history through `history(first, count)`, which
    /// answers the rows it holds and fetches the rest.
    public init(history: @escaping (UInt64, UInt64) -> [TerminalHistoryLine] = { _, _ in [] }) {
        self.read = history
    }

    /// A screen as a delta draws it, for a storybook or a test.
    public convenience init(_ delta: TerminalDelta, history: [TerminalHistoryLine] = []) {
        self.init { first, count in
            history.filter { $0.row >= first && $0.row < first + count }
        }
        apply(delta)
    }

    /// The screen's text, as VoiceOver reads it.
    public var text: String {
        lines.map { $0.spans.map(\.text).joined() }.joined(separator: "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// What the screen links to, the last first, each once though its lines
    /// wrap or repeat it.
    public var links: [TerminalLink] {
        var seen: Set<String> = []
        return lines.reversed().flatMap { $0.links.reversed() }.filter { seen.insert($0.target).inserted }
    }

    /// The last column of a row.
    public var lastColumn: UInt32 { max(1, header?.cols ?? 1) - 1 }

    /// How many history rows are above the screen.
    public var scrollback: UInt64 { header?.scrollback ?? 0 }

    /// Shown as it was left while its terminal is asked for again. One that
    /// takes longer to answer than a moment is out of reach, and says so.
    public func reopen() {
        answering = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, let self else { return }
            self.header?.connected = false
            self.revision &+= 1
        }
    }

    /// Nobody views it now.
    public func leave() { answering?.cancel() }

    public func apply(_ delta: TerminalDelta) {
        answering?.cancel()
        let rows = Int(delta.header.rows)
        if delta.full || lines.count != rows {
            lines = Array(repeating: TerminalLine.blank, count: rows)
        }
        for at in delta.lines where Int(at.index) < lines.count {
            lines[Int(at.index)] = at.line
        }
        if delta.historyMoved || delta.full {
            history.removeAll()
            asked.removeAll()
        }
        header = delta.header
        if let top = scrolledTo, top >= delta.header.scrollback { scrolledTo = nil }
        revision &+= 1
    }

    // MARK: - Reading

    /// The line at `row` of the whole history (history first, then the
    /// screen); nil for history not read yet, which is asked for.
    public func line(at row: UInt64) -> TerminalLine? {
        let scrollback = scrollback
        if row >= scrollback {
            let index = Int(row - scrollback)
            return index < lines.count ? lines[index] : nil
        }
        if let line = history[row] { return line }
        let page = row / Self.page * Self.page
        if asked.insert(page).inserted {
            for held in read(page, Self.page) { history[held.row] = held.line }
        }
        return history[row]
    }

    /// How many rows the view shows. Set by the view as it is laid out; a
    /// terminal sized for another device may have more than fit.
    public var shown = 0

    /// The row at the top of the view.
    public var top: UInt64 { scrolledTo ?? followTop }

    /// The top while following: the screen's first row, or far enough down
    /// it to keep the cursor in a view shorter than the terminal.
    public var followTop: UInt64 {
        guard shown > 0, lines.count > shown else { return scrollback }
        let cursor = header?.cursor.map { Int($0.line) } ?? lines.count - 1
        return scrollback + UInt64(max(0, min(lines.count - shown, cursor - shown + 1)))
    }

    /// `count` lines from `top`; a history row not read yet is blank until
    /// it lands.
    public func visible(_ count: Int, from top: UInt64) -> [TerminalLine] {
        (0..<UInt64(max(0, count))).map { line(at: top + $0) ?? TerminalLine.blank }
    }

    // MARK: - Commands and links

    /// The command a row belongs to: its mark's row, at or above it.
    public func command(at row: UInt64) -> TerminalMarkView? {
        var at = Int64(row)
        while at >= 0, Int64(row) - at < 4_000, let line = line(at: UInt64(at)) {
            if let mark = line.mark { return mark }
            at -= 1
        }
        return nil
    }

    /// The link on a cell.
    public func link(at point: TerminalPoint) -> TerminalLinkPlace? {
        line(at: point.row)?.links
            .first { point.column >= $0.column && point.column < $0.column + $0.cells }
            .map { TerminalLinkPlace(row: point.row, link: $0) }
    }

    // MARK: - Scrolling

    /// Scrolls by `rows`, up when negative; back at the screen it follows
    /// it again.
    public func scroll(by rows: Int) {
        let newest = Int64(followTop)
        let target = max(0, min(newest, Int64(top) + Int64(rows)))
        scrolledTo = target >= newest ? nil : UInt64(target)
        revision &+= 1
    }

    /// Back at the screen, following it.
    public func follow() {
        guard scrolledTo != nil else { return }
        scrolledTo = nil
        revision &+= 1
    }

    /// The screen's line a whole-history row is on, if it is on the screen.
    public func screenLine(of row: UInt64) -> UInt32? {
        row >= scrollback ? UInt32(row - scrollback) : nil
    }
}

extension TerminalLine {
    public static let blank = TerminalLine(spans: [], wrapped: false, mark: nil, links: [])
}
