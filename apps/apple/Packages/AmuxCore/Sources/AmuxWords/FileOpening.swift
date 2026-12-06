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

/// A file being read off an agent's host, as the page that shows it holds
/// it.
@MainActor
@Observable
public final class OpenFile {
    public enum Answer: Sendable {
        case page(FilePage)
        /// Why not, in the host's own words.
        case failed(String)
    }

    public let link: FileLink
    /// The file as it was last read; kept while it is read again.
    public private(set) var page: FilePage?
    public private(set) var failure: String?
    public private(set) var reading = false
    /// A prose file shows its source rather than its prose.
    public var source: Bool

    @ObservationIgnored private let ask: @MainActor (FileLink) async -> Answer
    @ObservationIgnored private var asked = 0

    /// `ask` reads the file; nothing is asked until ``read()``.
    public init(_ link: FileLink, ask: @escaping @MainActor (FileLink) async -> Answer) {
        self.link = link
        self.ask = ask
        // A link to a line is to the source: prose has no lines to open on.
        source = link.line != nil
    }

    /// Reads the file now, as it is on its host. A read overtaken by a
    /// later one is dropped.
    public func read() async {
        asked += 1
        let mine = asked
        reading = true
        let answer = await ask(link)
        guard mine == asked else { return }
        reading = false
        switch answer {
        case .page(let page):
            self.page = page
            failure = nil
        case .failed(let why):
            page = nil
            failure = why
        }
    }

    /// What the page is called before and after the file is read: its name.
    public var name: String {
        page?.name ?? link.path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? link.path
    }

    /// Where the file is: on its host once read, and as written until then.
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

    /// The file a link in this file's prose names: from this file's folder.
    public func link(_ link: FileLink) -> FileLink { linkInFile(path: path, link: link) }
}
