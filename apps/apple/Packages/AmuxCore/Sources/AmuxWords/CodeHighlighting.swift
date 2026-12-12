import AmuxValues
import Foundation
import Observation
import SwiftUI

/// How an Apple client gets code coloured: a fenced block in an agent's
/// markdown, and the patch an edit card shows. The colouring is the shared
/// view's, so a block reads with the same runs here as in the terminal;
/// each client maps a ``TokenKind`` to its own palette.
///
/// A screen reads it from the environment (`codeHighlighting`), where it is
/// the shared view's unless something else is put in. Colouring needs no
/// runtime, so a screen drawn from values alone, such as the Mac's
/// storybook, is coloured as the app's is.
///
/// An answer can come back unsettled: a grammar is being built in the
/// background on its first use, or a block still streaming has lines not
/// yet passed over. It is drawn as it is and asked for again shortly
/// (``follow(_:_:)``). Settled answers are kept by content, so a block
/// scrolled back into view draws coloured at once, without asking Rust
/// again.
///
/// A view draws `kept(request) ?? the answer follow last handed it`. The
/// kept answers are observed request by request: a view that drew a block
/// plain is drawn again the moment any view showing the same code settles
/// it, so no view can be left plain by having asked a moment before
/// another answered, and settling one block leaves every view showing
/// other code alone.
/// What a view holds itself is only what its own ``follow(_:_:)`` handed
/// it, which covers the unsettled answers that are never kept and the
/// moment the kept ones are let go.
public struct CodeHighlighting: Sendable, Equatable {
    /// What colours are asked for.
    public enum Request: Hashable, Sendable {
        /// A fenced block: its code, the fence's info string, and whether
        /// it is the block still being written (the open fence of a
        /// message still streaming). Its completed lines are coloured at a
        /// bounded rate while it streams, so the cost does not grow with
        /// the square of its length.
        case block(code: String, info: String, streaming: Bool)
        /// One file's change in an edit card, coloured as the file at
        /// `path` reads: its hunks exactly as the shared view handed them,
        /// each coloured apart from the others. The answer has a line for
        /// each of the hunks' lines, hunk after hunk.
        case patch(path: String, hunks: [PatchHunk])
        /// A whole file, coloured as the file at `path` reads. Its answer
        /// is never kept: the page holds it, and it goes with the page.
        case file(path: String, text: String)

        var isKept: Bool {
            if case .file = self { false } else { true }
        }
    }

    /// How long to wait before asking again for an unsettled answer: under
    /// the shared view's tenth of a second between passes over a streaming
    /// block, so a due pass starts and a finished one shows without
    /// waiting for more text to arrive.
    public static let again = Duration.milliseconds(50)

    private let answer: (@Sendable (Request) -> HighlightedCode?)?
    private let kept: Kept?

    /// Colours from `answer`, which may be called on any thread; nil from
    /// it draws the code plain.
    public init(_ answer: @escaping @Sendable (Request) -> HighlightedCode?) {
        self.answer = answer
        kept = Kept()
    }

    private init() {
        answer = nil
        kept = nil
    }

    /// Nothing coloured.
    public static let plain = CodeHighlighting()

    /// Code coloured by the shared view.
    public static let shared = CodeHighlighting { request in
        switch request {
        case .block(let code, let info, let streaming):
            highlightBlock(code: code, info: info, streaming: streaming)
        case .patch(let path, let hunks):
            highlightPatch(path: path, hunks: hunks)
        case .file(let path, let text):
            highlightFile(path: path, text: text)
        }
    }

    /// Two are the same when they share their keeping: the environment
    /// compares them, and a value carried into a hosted cell must compare
    /// equal to itself.
    public static func == (lhs: CodeHighlighting, rhs: CodeHighlighting) -> Bool {
        lhs.kept === rhs.kept
    }

    /// The settled answer kept for `request`, without asking. Read in a
    /// view's body, it is observed: the view is drawn again when an answer
    /// for `request` is kept, by whichever view asked for it, and not when
    /// one is kept for other code.
    @MainActor
    public func kept(_ request: Request) -> HighlightedCode? {
        kept?.answer(request)
    }

    /// Asks for `request`'s colours away from the main thread and hands
    /// each answer to `draw`, asking again shortly while it is unsettled,
    /// and keeps a settled one. An answer already kept is handed at once,
    /// without asking Rust. Returns once an answer is settled or
    /// the task is cancelled, as a view's task is when what it draws
    /// changes. Nil is handed when nothing could colour the code, so a
    /// view stops drawing an earlier answer.
    @MainActor
    public func follow(_ request: Request, _ draw: (HighlightedCode?) -> Void) async {
        guard let answer, let kept else { return }
        while !Task.isCancelled {
            // Asked before every crossing: another view showing the same
            // code may have settled it while this one waited.
            if request.isKept, let held = kept.answer(request) {
                draw(held)
                return
            }
            let code = await Task.detached(priority: .userInitiated) { answer(request) }.value
            guard !Task.isCancelled else { return }
            guard let code else {
                draw(nil)
                return
            }
            if code.settled, request.isKept { kept.keep(code, for: request) }
            draw(code)
            if code.settled { return }
            try? await Task.sleep(for: Self.again)
        }
    }

    /// Settled answers by what they answer, each observed apart by the
    /// views that read it. Observed as one dictionary, keeping any answer
    /// would draw again every code view on screen, and an approval card
    /// showing several files would colour each file again for every one
    /// that settled. So what is observed is the request, not the storage:
    /// a view that read a request before its answer came is told when it
    /// comes, and starting the storage again leaves nobody watching
    /// something gone.
    ///
    /// Started again when full, as the shared view's own keeping is: what
    /// is on screen is asked for again within a frame, and nothing here is
    /// worth an eviction order. Letting answers go tells no view: one
    /// drawing a dropped answer draws on the same colours, from what its
    /// own follow handed it, the next time it is drawn.
    @MainActor
    final class Kept: Observable {
        static let limit = 256
        private var held: [Request: HighlightedCode] = [:]
        private let registrar = ObservationRegistrar()

        nonisolated init() {}

        /// The answer kept for `request`, observed as that request's.
        func answer(_ request: Request) -> HighlightedCode? {
            registrar.access(self, keyPath: \.[request])
            return held[request]
        }

        func keep(_ code: HighlightedCode, for request: Request) {
            if held.count >= Self.limit { held.removeAll(keepingCapacity: true) }
            registrar.withMutation(of: self, keyPath: \.[request]) {
                held[request] = code
            }
        }

        /// What a request's observers are keyed by: a key path names the
        /// request it was formed with, so two views reading the same code
        /// watch the same thing and views reading other code do not.
        private subscript(request: Request) -> HighlightedCode? { held[request] }
    }
}

extension EnvironmentValues {
    /// How code on this screen is coloured.
    @Entry public var codeHighlighting: CodeHighlighting = .shared
}

extension HighlightedCode {
    /// 31-bit FNV-1a hash of a line's UTF-8 bytes, matching `ui_view::line_hash`.
    public static func lineHash(_ line: String) -> UInt32 {
        let stripped = line.hasSuffix("\r") ? String(line.dropLast()) : line
        var h: UInt32 = 0x811c_9dc5
        for b in stripped.utf8 {
            h ^= UInt32(b)
            h = h &* 0x0100_0193
        }
        return h & 0x7fff_ffff
    }

    public static func tokenKind(_ tag: UInt32) -> TokenKind {
        switch tag {
        case 1: .keyword
        case 2: .string
        case 3: .number
        case 4: .type
        case 5: .function
        case 6: .comment
        case 7: .inserted
        case 8: .deleted
        default: .plain
        }
    }

    /// The runs to draw for `lines`, the code's lines as they are now: each
    /// line this answer coloured while its text is still that line's text,
    /// and any other line plain. So an answer for an earlier text of the
    /// same code goes on colouring what it still knows (a streaming block
    /// before its newest lines, a block that has just finished) while the
    /// answer for the new text is on its way, rather than the code
    /// flashing plain between them.
    public func runs(_ lines: [String]) -> [[CodeRun]] {
        lines.enumerated().map { index, raw in
            let line = raw.hasSuffix("\r") ? String(raw.dropLast()) : raw
            guard !line.isEmpty else { return [] }
            guard index < self.lines.count, index < self.hashes.count,
                  Self.lineHash(line) == self.hashes[index] else {
                return Self.plain(line)
            }
            let spans = self.lines[index]
            guard !spans.isEmpty else { return Self.plain(line) }
            let utf8 = line.utf8
            let totalBytes = utf8.count
            var out: [CodeRun] = []
            out.reserveCapacity((spans.count / 3) * 2 + 1)
            var cursor = utf8.startIndex
            var offset = 0
            var i = 0
            while i + 2 < spans.count {
                let start = Int(spans[i])
                let end = Int(spans[i + 1])
                let kind = Self.tokenKind(spans[i + 2])
                i += 3
                guard start >= offset, end > start, end <= totalBytes else { continue }
                if start > offset {
                    let sIdx = utf8.index(cursor, offsetBy: start - offset)
                    out.append(CodeRun(text: String(line[cursor..<sIdx]), kind: .plain))
                    cursor = sIdx
                    offset = start
                }
                let eIdx = utf8.index(cursor, offsetBy: end - offset)
                out.append(CodeRun(text: String(line[cursor..<eIdx]), kind: kind))
                cursor = eIdx
                offset = end
            }
            if offset < totalBytes {
                out.append(CodeRun(text: String(line[cursor...]), kind: .plain))
            }
            return out
        }
    }

    /// `lines` with no colour, when there is no answer to draw.
    public static func plain(_ lines: [String]) -> [[CodeRun]] {
        lines.map(plain)
    }

    private static func plain(_ line: String) -> [CodeRun] {
        line.isEmpty ? [] : [CodeRun(text: line, kind: .plain)]
    }
}

/// Code's runs as text to draw, each in its kind's colour from the
/// client's palette. A kind given no colour takes the text's own.
public enum CodeText {
    public static func attributed(
        _ runs: [CodeRun], _ colour: (TokenKind) -> Color?
    ) -> AttributedString {
        attributed(lines: [runs], colour)
    }

    /// Lines of runs as one text, a line break between each.
    public static func attributed(
        lines: [[CodeRun]], _ colour: (TokenKind) -> Color?
    ) -> AttributedString {
        var totalBytes = max(0, lines.count - 1)
        for line in lines {
            for run in line { totalBytes += run.text.utf8.count }
        }
        var raw = String()
        raw.reserveCapacity(totalBytes)
        var spans: [(start: Int, end: Int, color: Color)] = []
        for (index, line) in lines.enumerated() {
            if index > 0 { raw.append("\n") }
            for run in line {
                let start = raw.utf8.count
                raw.append(run.text)
                if let c = colour(run.kind), !run.text.isEmpty {
                    spans.append((start, raw.utf8.count, c))
                }
            }
        }
        var text = AttributedString(raw)
        guard !spans.isEmpty else { return text }
        var cursor = text.startIndex
        var offset = 0
        for span in spans {
            if span.start > offset {
                cursor = text.utf8.index(cursor, offsetBy: span.start - offset)
                offset = span.start
            }
            let end = text.utf8.index(cursor, offsetBy: span.end - offset)
            text[cursor..<end].foregroundColor = span.color
            cursor = end
            offset = span.end
        }
        return text
    }

    /// A fenced block's code as the lines it is drawn in, one for each line
    /// break and one after the last. The shared view answers no line for an
    /// empty last one, which draws as nothing either way.
    ///
    /// These are the shared view's own lines because the code has no other
    /// line ending: the markdown parser turns every `\r\n` and lone `\r`
    /// into `\n` as the text comes in, before a row reaches this app.
    /// Code split here with its `\r` still on would keep it on each line,
    /// which the shared view drops, and no line would read as its answer.
    public static func lines(_ code: String) -> [String] {
        code.components(separatedBy: "\n")
    }
}

/// Shared highlighting state for native Mac and iOS code block views.
/// Preserves the last `HighlightedCode` answer across streaming token appends
/// (as long as language and `CodeHighlighting` source match) so unchanged lines
/// keep their syntax colours via per-line FNV-1a hashes while the next answer
/// is computed asynchronously.
public struct CodeBlockHighlightState {
    public private(set) var lastRequest: CodeHighlighting.Request?
    public private(set) var lastLanguage: String?
    public private(set) var lastAnswer: HighlightedCode?
    public private(set) var lastHighlighting: CodeHighlighting = .plain

    public struct Plan {
        public let request: CodeHighlighting.Request
        public let unchanged: Bool
        public let resolvedAnswer: HighlightedCode?
        public let shouldFollow: Bool
    }

    public init() {}

    public mutating func reset() {
        lastRequest = nil
        lastLanguage = nil
        lastAnswer = nil
        lastHighlighting = .plain
    }

    @MainActor
    public mutating func prepare(
        language: String?, text: String, streaming: Bool, highlighting: CodeHighlighting
    ) -> Plan {
        let info = language ?? ""
        let request = CodeHighlighting.Request.block(code: text, info: info, streaming: streaming)
        let kept = highlighting.kept(request)
        let sameRequest = request == lastRequest && highlighting == lastHighlighting
        if sameRequest && kept == lastAnswer {
            return Plan(request: request, unchanged: true, resolvedAnswer: lastAnswer, shouldFollow: false)
        }
        let keepPrevious = lastLanguage == language && lastHighlighting == highlighting
        let resolved = kept ?? (keepPrevious ? lastAnswer : nil)
        let shouldFollow = !sameRequest ? (kept?.settled != true) : (kept?.settled != true && lastAnswer?.settled != true)
        lastRequest = request
        lastLanguage = language
        lastHighlighting = highlighting
        lastAnswer = resolved
        return Plan(request: request, unchanged: false, resolvedAnswer: resolved, shouldFollow: shouldFollow)
    }

    public mutating func recordAnswer(_ answer: HighlightedCode?, for request: CodeHighlighting.Request) -> Bool {
        guard lastRequest == request else { return false }
        lastAnswer = answer
        return true
    }
}
