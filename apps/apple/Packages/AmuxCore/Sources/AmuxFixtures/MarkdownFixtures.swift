import AmuxValues
import Foundation

/// Prose as the Rust parser reads it, for screens drawn from values alone.
///
/// A chat row's words come parsed from the bridge, so a story, the
/// catalogue or a test that builds rows without it takes the parse from
/// `Fixtures/markdown-fixtures.json`, which `cargo run -p ios-tools --
/// markdown-fixtures` writes from the texts listed in
/// `crates/ios-tools/src/markdown_fixtures.rs`. A text is found by its
/// source, so a story keeps its words where it uses them.
public enum MarkdownFixtures {
    private struct FileDTO: Decodable {
        let finished: [MarkdownDTO]
        let streaming: [MarkdownDTO]
        let labels: [LabelDTO]
        let gallery: [ShownDTO]
    }

    private struct ShownDTO: Decodable {
        let name: String
        let markdown: MarkdownDTO
    }

    private struct LabelDTO: Decodable {
        let source: String
        let runs: [InlineRunDTO]
    }

    private struct MarkdownDTO: Decodable {
        let source: String
        let blocks: [ProseBlockDTO]

        func intoValue() -> Markdown {
            Markdown(source: source, blocks: blocks.map { $0.intoValue() })
        }
    }

    private struct InlineRunDTO: Decodable {
        let text: String
        let strong: Bool
        let emphasis: Bool
        let strikethrough: Bool
        let code: Bool
        let link: String?
        let file: FileLinkDTO?

        func intoValue() -> InlineRun {
            InlineRun(
                text: text, strong: strong, emphasis: emphasis,
                strikethrough: strikethrough, code: code, link: link,
                file: file.map { FileLink(path: $0.path, line: $0.line, lastLine: $0.last_line) })
        }
    }

    private struct FileLinkDTO: Decodable {
        let path: String
        let line: UInt32?
        let last_line: UInt32?
    }

    private struct ProseItemDTO: Decodable {
        let task: Bool?
        let blocks: [ProseBlockDTO]

        func intoValue() -> ProseItem {
            ProseItem(task: task, blocks: blocks.map { $0.intoValue() })
        }
    }

    private enum TableAlignDTO: String, Decodable {
        case None, Left, Center, Right

        func intoValue() -> TableAlign {
            switch self {
            case .None: .none
            case .Left: .left
            case .Center: .center
            case .Right: .right
            }
        }
    }

    private enum ProseBlockDTO: Decodable {
        case heading(level: UInt32, text: [InlineRunDTO])
        case paragraph(text: [InlineRunDTO])
        case list(ordered: Bool, start: UInt64, depth: UInt32, tight: Bool, items: [ProseItemDTO])
        case quote(blocks: [ProseBlockDTO])
        case table(alignments: [TableAlignDTO], header: [[InlineRunDTO]], rows: [[[InlineRunDTO]]])
        case rule
        case code(language: String, code: String, closed: Bool)

        private enum Tag: String, CodingKey {
            case Heading, Paragraph, List, Quote, Table, Code
        }

        private struct HeadingPayload: Decodable { let level: UInt32; let text: [InlineRunDTO] }
        private struct ParagraphPayload: Decodable { let text: [InlineRunDTO] }
        private struct ListPayload: Decodable { let ordered: Bool; let start: UInt64; let depth: UInt32; let tight: Bool; let items: [ProseItemDTO] }
        private struct QuotePayload: Decodable { let blocks: [ProseBlockDTO] }
        private struct TablePayload: Decodable { let alignments: [TableAlignDTO]; let header: [[InlineRunDTO]]; let rows: [[[InlineRunDTO]]] }
        private struct CodePayload: Decodable { let language: String; let code: String; let closed: Bool }

        init(from decoder: any Decoder) throws {
            if let single = try? decoder.singleValueContainer(),
               let raw = try? single.decode(String.self), raw == "Rule" {
                self = .rule
                return
            }
            let c = try decoder.container(keyedBy: Tag.self)
            if let p = try c.decodeIfPresent(HeadingPayload.self, forKey: .Heading) {
                self = .heading(level: p.level, text: p.text)
            } else if let p = try c.decodeIfPresent(ParagraphPayload.self, forKey: .Paragraph) {
                self = .paragraph(text: p.text)
            } else if let p = try c.decodeIfPresent(ListPayload.self, forKey: .List) {
                self = .list(ordered: p.ordered, start: p.start, depth: p.depth, tight: p.tight, items: p.items)
            } else if let p = try c.decodeIfPresent(QuotePayload.self, forKey: .Quote) {
                self = .quote(blocks: p.blocks)
            } else if let p = try c.decodeIfPresent(TablePayload.self, forKey: .Table) {
                self = .table(alignments: p.alignments, header: p.header, rows: p.rows)
            } else if let p = try c.decodeIfPresent(CodePayload.self, forKey: .Code) {
                self = .code(language: p.language, code: p.code, closed: p.closed)
            } else {
                throw DecodingError.dataCorrupted(
                    DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "unknown ProseBlock"))
            }
        }

        func intoValue() -> ProseBlock {
            switch self {
            case .heading(let level, let text):
                .heading(level: level, text: text.map { $0.intoValue() })
            case .paragraph(let text):
                .paragraph(text: text.map { $0.intoValue() })
            case .list(let ordered, let start, let depth, let tight, let items):
                .list(ordered: ordered, start: start, depth: depth, tight: tight, items: items.map { $0.intoValue() })
            case .quote(let blocks):
                .quote(blocks: blocks.map { $0.intoValue() })
            case .table(let alignments, let header, let rows):
                .table(
                    alignments: alignments.map { $0.intoValue() },
                    header: header.map { $0.map { $0.intoValue() } },
                    rows: rows.map { $0.map { $0.map { $0.intoValue() } } })
            case .rule:
                .rule
            case .code(let language, let code, let closed):
                .code(language: language, code: code, closed: closed)
            }
        }
    }

    private struct Loaded: Sendable {
        let finished: [String: Markdown]
        let streaming: [String: Markdown]
        let labels: [String: [InlineRun]]
        let gallery: [(name: String, markdown: Markdown)]
    }

    private static let loaded: Loaded = {
        #if SWIFT_PACKAGE
        let bundle = Bundle.module
        #else
        let bundle = Bundle.main
        #endif
        guard let url = bundle.url(forResource: "markdown-fixtures", withExtension: "json", subdirectory: "Fixtures")
            ?? bundle.url(forResource: "markdown-fixtures", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let file = try? JSONDecoder().decode(FileDTO.self, from: data)
        else { fatalError("Fixtures/markdown-fixtures.json is missing or unreadable") }
        return Loaded(
            finished: Dictionary(file.finished.map { ($0.source, $0.intoValue()) }, uniquingKeysWith: { a, _ in a }),
            streaming: Dictionary(file.streaming.map { ($0.source, $0.intoValue()) }, uniquingKeysWith: { a, _ in a }),
            labels: Dictionary(file.labels.map { ($0.source, $0.runs.map { $0.intoValue() }) }, uniquingKeysWith: { a, _ in a }),
            gallery: file.gallery.map { ($0.name, $0.markdown.intoValue()) })
    }()

    /// The markdown gallery: every form a reply or a file can take, by
    /// name and in order, for a screen that draws them all.
    public static var gallery: [(name: String, markdown: Markdown)] { loaded.gallery }

    /// `source` parsed; `streaming` for text still being written. A text
    /// not listed stops the program, naming the list it belongs in.
    public static func parsed(_ source: String, streaming: Bool = false) -> Markdown {
        guard let markdown = (streaming ? loaded.streaming : loaded.finished)[source] else {
            fatalError(
                "\(source.debugDescription) is not in the markdown fixtures: add it to "
                    + "crates/ios-tools/src/markdown_fixtures.rs and run "
                    + "`cargo run -p ios-tools -- markdown-fixtures`")
        }
        return markdown
    }

    /// A label read for its inline markdown. One with no markup in it is
    /// its words; one with markup must be listed, as a text must.
    public static func runs(_ label: String) -> [InlineRun] {
        if let runs = loaded.labels[label] { return runs }
        if label.isEmpty { return [] }
        guard !label.contains(where: { "`*~[]<>\\".contains($0) }) else {
            fatalError(
                "\(label.debugDescription) is not in the markdown fixtures' labels: add it to "
                    + "crates/ios-tools/src/markdown_fixtures.rs and run "
                    + "`cargo run -p ios-tools -- markdown-fixtures`")
        }
        return [InlineRun(words: label)]
    }
}

extension QuestionView {
    /// A question as a story writes it, its words read from the fixtures.
    public init(
        header: String, question: String, multiSelect: Bool, options: [OptionView], allowOther: Bool,
        secret: Bool
    ) {
        self.init(
            header: header, question: question, headerRuns: MarkdownFixtures.runs(header),
            questionRuns: MarkdownFixtures.runs(question), multiSelect: multiSelect, options: options,
            allowOther: allowOther, secret: secret)
    }
}

extension OptionView {
    /// An option as a story writes it, its words read from the fixtures.
    public init(label: String, description: String, preview: String, recommended: Bool) {
        self.init(
            label: label, description: description, preview: preview, recommended: recommended,
            labelRuns: MarkdownFixtures.runs(label), descriptionRuns: MarkdownFixtures.runs(description))
    }
}

extension AnswerView {
    /// An answer as a story writes it, its picks read from the fixtures.
    public init(picked: [String], other: String?, hidden: Bool, note: String?, skipped: Bool) {
        self.init(
            picked: picked, pickedRuns: picked.map(MarkdownFixtures.runs), other: other, hidden: hidden,
            note: note, skipped: skipped)
    }
}

extension Markdown {
    /// Words with no markup in them, as the one paragraph they parse to:
    /// a test's sentence that is not drawn for its styling. Anything with
    /// markup comes from ``MarkdownFixtures``.
    public init(words: String) {
        self.init(
            source: words,
            blocks: words.isEmpty ? [] : [.paragraph(text: [InlineRun(words: words)])])
    }
}

extension InlineRun {
    /// `words` in no style.
    public init(words: String) {
        self.init(text: words, strong: false, emphasis: false, strikethrough: false, code: false, link: nil)
    }
}

extension ProsePart {
    /// A row's words, parsed, from the fixtures.
    public static func fixture(_ source: String, streaming: Bool = false) -> ProsePart {
        .text(MarkdownFixtures.parsed(source, streaming: streaming))
    }
}
