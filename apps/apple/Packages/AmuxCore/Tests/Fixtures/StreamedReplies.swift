import AmuxValues
import CoreGraphics

/// Made-up replies as they are written, for holding a view that draws one
/// reply after another, word by word, to what a fresh view draws. The same
/// seed makes the same replies.
public struct StreamedReplies {
    /// One moment of a reply.
    public struct Moment {
        /// Which reply, from zero.
        public let reply: Int
        public let blocks: [ProseBlock]
        /// How wide the window is: it changes now and then, mid-reply.
        public let width: CGFloat
        /// Whether the view is handed back to its list and taken out again
        /// for this reply, as one scrolled away is.
        public let reused: Bool
    }

    private var dice: Dice

    public init(seed: UInt64) { dice = Dice(state: seed) }

    /// Every moment of `replies` replies, in order.
    public mutating func moments(replies: Int, widths: ClosedRange<Int>) -> [Moment] {
        var out: [Moment] = []
        var width = CGFloat(widths.upperBound)
        for reply in 0..<replies {
            let whole = (0...dice.roll(5)).map { _ in block(depth: 0) }
            var reused = dice.roll(3) == 0
            for (index, last) in whole.enumerated() {
                for growing in Self.written(last) {
                    if dice.roll(12) == 0 {
                        width = CGFloat(widths.lowerBound + dice.roll(widths.count))
                    }
                    out.append(Moment(
                        reply: reply, blocks: whole[..<index] + [growing], width: width, reused: reused))
                    reused = false
                }
            }
        }
        return out
    }

    /// The first thing two drawings say differently.
    public static func difference(_ held: [String], _ fresh: [String]) -> String {
        guard let (was, should) = zip(held, fresh).first(where: { $0 != $1 }) else {
            return "\(held.count) views, \(fresh.count) drawn fresh"
        }
        return "\(was), drawn fresh \(should)"
    }

    // MARK: What a reply is made of

    /// Short and long words, words in other scripts, marks that combine, and
    /// a path no column fits.
    private static let words = [
        "relay", "the", "a", "ok", "42", "—", "link_settled", "émigré", "e\u{301}", "日本語のテスト", "👩‍👩‍👧‍👦",
        "supercalifragilisticexpialidocious/with/a/long/path.swift",
    ]

    private mutating func runs(_ most: Int) -> [InlineRun] {
        (0..<dice.roll(most + 1)).map { _ in
            let words = (0...dice.roll(6)).map { _ in Self.words[dice.roll(Self.words.count)] }
            return InlineRun(
                text: words.joined(separator: " ") + " ",
                strong: dice.roll(4) == 0, emphasis: dice.roll(5) == 0, strikethrough: dice.roll(9) == 0,
                code: dice.roll(4) == 0, link: dice.roll(9) == 0 ? "https://amux.sh" : nil, file: nil)
        }
    }

    private mutating func block(depth: Int) -> ProseBlock {
        func some(_ most: Int, _ make: (inout Self) -> ProseBlock, _ this: inout Self) -> [ProseBlock] {
            (0...this.dice.roll(most)).map { _ in make(&this) }
        }
        // Past two deep, only the blocks that hold no others.
        switch dice.roll(depth > 1 ? 4 : 9) {
        case 0, 1: return .paragraph(text: runs(4))
        case 2: return .heading(level: UInt32(1 + dice.roll(6)), text: runs(2))
        case 3:
            let lines = (0..<dice.roll(5)).map { _ in "let x = \(dice.roll(99))" }
            return .code(
                language: ["", "rust", "swift"][dice.roll(3)], code: lines.joined(separator: "\n"),
                closed: dice.roll(2) == 0)
        case 4: return .quote(blocks: some(2, { $0.block(depth: depth + 1) }, &self))
        case 5: return .rule
        case 6:
            return .list(
                ordered: dice.roll(2) == 0, start: UInt64(dice.roll(120)), depth: UInt32(depth),
                tight: dice.roll(2) == 0,
                items: (0...dice.roll(3)).map { _ in
                    ProseItem(
                        task: [nil, true, false][dice.roll(3)],
                        blocks: some(2, { $0.block(depth: depth + 1) }, &self))
                })
        default:
            let columns = 1 + dice.roll(4)
            return .table(
                alignments: (0..<columns).map { _ in [.none, .left, .center, .right][dice.roll(4)] },
                header: (0..<columns).map { _ in runs(2) },
                rows: (0..<dice.roll(5)).map { _ in (0..<columns).map { _ in runs(2) } })
        }
    }

    // MARK: How it is written

    /// What the parser makes of a block at each step of its being written:
    /// a table is a paragraph until its second line, and then gains a row
    /// and fills it a cell at a time.
    private static func written(_ block: ProseBlock) -> [ProseBlock] {
        func prefixes(_ runs: [InlineRun]) -> [[InlineRun]] { (0...runs.count).map { Array(runs.prefix($0)) } }
        switch block {
        case .paragraph(let text):
            return prefixes(text).map { .paragraph(text: $0) }
        case .heading(let level, let text):
            return [.paragraph(text: text)] + prefixes(text).map { .heading(level: level, text: $0) }
        case .code(let language, let code, _):
            return stride(from: 0, through: code.count, by: 5).map {
                .code(language: language, code: String(code.prefix($0)), closed: false)
            } + [block]
        case .quote(let blocks):
            return blocks.indices.flatMap { at in
                written(blocks[at]).map { .quote(blocks: blocks[..<at] + [$0]) }
            }
        case .rule:
            return [.paragraph(text: []), .rule]
        case .list(let ordered, let start, let depth, let tight, let items):
            return items.indices.flatMap { at in
                items[at].blocks.indices.flatMap { inner in
                    written(items[at].blocks[inner]).map { last in
                        let item = ProseItem(task: items[at].task, blocks: items[at].blocks[..<inner] + [last])
                        return .list(
                            ordered: ordered, start: start, depth: depth, tight: tight, items: items[..<at] + [item])
                    }
                }
            }
        case .table(let alignments, let header, let rows):
            return [.paragraph(text: header.flatMap { $0 })]
                + rows.indices.flatMap { at in
                    (0...header.count).map { filled in
                        let row = rows[at].indices.map { $0 < filled ? rows[at][$0] : [] }
                        return .table(alignments: alignments, header: header, rows: rows[..<at] + [row])
                    }
                } + [block]
        }
    }

    /// A xorshift generator: small, and the same on every machine.
    private struct Dice {
        var state: UInt64

        mutating func roll(_ sides: Int) -> Int {
            state ^= state << 13
            state ^= state >> 7
            state ^= state << 17
            return Int(state % UInt64(sides))
        }
    }
}
