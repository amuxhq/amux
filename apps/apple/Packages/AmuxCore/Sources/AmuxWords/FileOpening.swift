import AmuxValues
import Foundation
import Observation

/// A file link as the URL attributed text carries it in, so a tap on the
/// words says which file they name.
///
/// The scheme is this app's alone and registered nowhere: only a run the
/// shared view read as a file is given one (`InlineRun.file`), and a link an
/// agent wrote with the same scheme is refused with every other
/// (``OpenableLink``).
extension FileLink {
    private static let scheme = "amux-open-file"

    public var url: URL? {
        var parts = URLComponents()
        parts.scheme = Self.scheme
        parts.host = "file"
        parts.queryItems = [URLQueryItem(name: "path", value: path)]
        if let line { parts.queryItems?.append(URLQueryItem(name: "line", value: String(line))) }
        if let lastLine { parts.queryItems?.append(URLQueryItem(name: "last", value: String(lastLine))) }
        return parts.url
    }

    public init?(url: URL) {
        guard url.scheme == Self.scheme,
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
            let path = items.first(where: { $0.name == "path" })?.value
        else { return nil }
        func number(_ name: String) -> UInt32? {
            items.first { $0.name == name }?.value.flatMap { UInt32($0) }
        }
        self.init(path: path, line: number("line"), lastLine: number("last"))
    }
}

/// A file being read off a device, as the page that shows it holds it.
@MainActor
@Observable
public final class OpenFile {
    public let link: FileLink
    /// The file as it was last read; kept while it is read again.
    public private(set) var page: FilePage?
    /// Why the last read came to nothing.
    public private(set) var problem: FilesProblem?
    public private(set) var reading = false
    /// A prose file shows its source rather than its prose, which it opens
    /// on unless the link names a line: lines are in the source alone.
    public var source: Bool
    /// The lines the person picked, or the link they came by named.
    public private(set) var picked: ClosedRange<Int>?
    /// The line at the top of the page, for coming back to it.
    @ObservationIgnored public var top: Int?

    @ObservationIgnored private let ask: @MainActor (FileLink) async -> FileAnswer
    @ObservationIgnored private var asked = 0
    /// Where a pick that reaches further started.
    @ObservationIgnored private var from: Int?

    /// `ask` reads the file; nothing is asked until ``read()``. It opens
    /// with `top` at its top, where the link names no line.
    public init(_ link: FileLink, top: Int? = nil, ask: @escaping @MainActor (FileLink) async -> FileAnswer) {
        self.link = link
        self.top = top
        self.ask = ask
        source = link.line != nil
    }

    /// Reads the file now, as it is on its device. A read overtaken by a
    /// later one is dropped.
    public func read() async {
        asked += 1
        let mine = asked
        reading = true
        let first = page == nil
        let answer = await ask(link)
        guard mine == asked else { return }
        reading = false
        switch answer {
        case .page(let page):
            self.page = page
            problem = nil
            if first, let line = page.line {
                from = Int(line)
                picked = Int(line)...Int(max(line, page.lastLine ?? line))
            }
        case .problem(let problem):
            self.problem = problem
        }
    }

    /// Picks a line; with `extending`, every line from the one picked first
    /// to it. Picking the only line picked again lets it go.
    public func pick(_ line: Int, extending: Bool = false) {
        if extending, let from {
            picked = min(from, line)...max(from, line)
        } else if picked == line...line {
            unpick()
        } else {
            from = line
            picked = line...line
        }
    }

    public func unpick() {
        from = nil
        picked = nil
    }

    /// The picked lines as text.
    public var pickedText: String? {
        guard let picked, let text else { return nil }
        // By scalar: a line ended as Windows ends them is one character with
        // its return, which splitting by character would not see.
        let lines = text.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        guard lines.indices.contains(picked.lowerBound - 1) else { return nil }
        return lines[(picked.lowerBound - 1)..<min(picked.upperBound, lines.count)].joined(separator: "\n")
    }

    /// What the page is called before and after the file is read: its name.
    public var name: String {
        page?.name ?? link.path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? link.path
    }

    /// Where the file is: on its device once read, and as written until then.
    public var path: String { page?.path ?? link.path }

    /// The text to draw as numbered lines, and nil when the page draws
    /// something else.
    public var lines: String? {
        switch page?.body {
        case .text(let text): text
        case .prose(let markdown) where source: markdown.source
        default: nil
        }
    }

    /// The prose to draw; nil when the page draws something else.
    public var prose: Markdown? {
        if case .prose(let markdown) = page?.body, !source { markdown } else { nil }
    }

    /// Whether there is both prose and its source to switch between.
    public var hasSource: Bool {
        if case .prose = page?.body { true } else { false }
    }

    /// The file's text, whichever way it is drawn.
    public var text: String? {
        switch page?.body {
        case .text(let text): text
        case .prose(let markdown): markdown.source
        default: nil
        }
    }
}
