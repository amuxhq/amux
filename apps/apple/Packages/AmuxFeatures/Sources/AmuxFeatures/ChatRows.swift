import AmuxCore
import AmuxDesign
import AmuxValues
import AmuxWords
import SwiftUI

/// The grid's measures, shared by every native feed row.
enum RowGrid {
    /// The glyph cell: wide enough for the widest glyph, and no wider.
    static let cell: CGFloat = 20
    /// Between the glyph cell and the line.
    static let spacing: CGFloat = 10
    /// Where the line begins: every row's text starts here.
    static var text: CGFloat { cell + spacing }
    /// Under a row whose rail runs on to the next.
    static let inRun: CGFloat = 10
    /// Under the last row of a run.
    static let afterRun: CGFloat = 14
    /// Under a prompt or the agent's prose.
    static let prose: CGFloat = 12
}

/// A row's meta: plain words, or a change's counts in the added and removed
/// colours.
struct RowMeta: Equatable {
    enum Ink: Equatable { case faint, added, removed, accent }
    struct Run: Equatable {
        let text: String
        let ink: Ink
    }

    var runs: [Run] = []

    init(_ text: String = "") {
        runs = text.isEmpty ? [] : [Run(text: text, ink: .faint)]
    }

    /// "+9 −14".
    static func change(added: UInt32, removed: UInt32) -> RowMeta {
        var meta = RowMeta()
        meta.runs = [
            Run(text: "+\(added)", ink: .added), Run(text: " ", ink: .faint),
            Run(text: "−\(removed)", ink: .removed),
        ]
        return meta
    }

    /// Where an agent stands: in the accent while it waits on the person,
    /// as everything that does is, and in the removed ink when it failed.
    static func standing(_ standing: AgentStanding) -> RowMeta {
        var meta = RowMeta()
        meta.runs = [Run(text: standing.words, ink: ink(standing))]
        return meta
    }

    /// What a group's agents come to, each standing inked as its own row's.
    static func group(_ state: GroupState) -> RowMeta {
        var meta = RowMeta()
        for (index, part) in ChatWords.subagentGroupParts(state).enumerated() {
            if index > 0 { meta.runs.append(Run(text: " · ", ink: .faint)) }
            meta.runs.append(Run(text: "\(part.count) \(part.standing.words)", ink: ink(part.standing)))
        }
        return meta
    }

    private static func ink(_ standing: AgentStanding) -> Ink {
        switch standing {
        case .needsYou: .accent
        case .failed: .removed
        case .running, .idle, .done, .stopped: .faint
        }
    }

    /// This meta with more words after it.
    func then(_ text: String) -> RowMeta {
        guard !text.isEmpty else { return self }
        guard !runs.isEmpty else { return RowMeta(text) }
        var meta = self
        meta.runs.append(Run(text: " · \(text)", ink: .faint))
        return meta
    }

    var isEmpty: Bool { runs.isEmpty }
    var string: String { runs.map(\.text).joined() }
}

/// Width-splitting rule shared with `IOSGridLineView` for allocating contested
/// subject and trailing meta space on a single baseline.
enum RowLine {
    /// The most of a contested line the trailing meta may hold: enough for
    /// "exit 101 · 5s" or "12s · this session" beside a long command.
    static let metaShare: CGFloat = 0.6
    /// What a line with nothing on its trailing edge keeps there anyway.
    static let clearance: CGFloat = 8

    static func split(
        content: CGFloat, subject: CGFloat, meta: CGFloat
    ) -> (subject: CGFloat, meta: CGFloat) {
        guard content > 0 else { return (0, 0) }
        guard subject + meta > content else { return (subject, meta) }
        let allowed = max(content - subject, content * metaShare)
        let meta = min(meta, allowed)
        return (min(subject, content - meta), meta)
    }
}

/// An attachment as the composer and sheets show it: its name and size,
/// and a photo's thumbnail once its bytes are here.
public struct AttachmentChip: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The remove mark grows with the chip's words.
    @ScaledMetric(relativeTo: .caption) private var removeGlyph: CGFloat = 10
    let view: AttachmentView
    let bytes: (BlobRef) -> Data?
    var remove: (() -> Void)?

    public init(
        view: AttachmentView, bytes: @escaping (BlobRef) -> Data? = { _ in nil },
        remove: (() -> Void)? = nil
    ) {
        self.view = view
        self.bytes = bytes
        self.remove = remove
    }

    public var body: some View {
        HStack(spacing: 7) {
            if case .image(let blob) = view, let image = Thumbnail.image(blob, bytes: bytes) {
                image.resizable().scaledToFill()
                    .frame(width: 28, height: 28)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            } else {
                Image(systemName: ChatWords.chipGlyph(view))
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(design.inkMuted.color)
            }
            words
            if let remove {
                // The mark is drawn small, but a thumb finds it: its target
                // is grown to 44 points around it, whatever the text size.
                let reach = max(0, (44 - removeGlyph) / 2).rounded(.up)
                Button(action: remove) {
                    Image(systemName: "xmark")
                        .font(.system(size: removeGlyph, weight: .semibold))
                        .foregroundStyle(design.inkFaint.color)
                        .frame(width: removeGlyph, height: removeGlyph)
                        .thumbTarget(x: reach, y: reach)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel("Remove")
                .identified("chat.attachment.remove", label: "Remove")
                .reclaimingThumbTarget(x: reach, y: reach)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 5)
        .background {
            Capsule().fill(design.raised.color)
                .overlay(Capsule().strokeBorder(design.hairline.color, lineWidth: 1))
        }
        .identified("chat.attachment", label: ChatWords.chip(view))
    }
}

extension AttachmentChip {
    /// The chip's words, read out as the one phrase they are, however many
    /// texts draw them.
    private var words: some View {
        wordsLaidOut
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(ChatWords.chip(view))
    }

    /// The name, cut in its middle so its extension stays, and what it
    /// measures, never cut. At an accessibility size the name may take two
    /// lines and the size goes under it.
    @ViewBuilder
    private var wordsLaidOut: some View {
        let (name, detail) = ChatWords.chipParts(view)
        if typeSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: name)
                    .lineLimit(2)
                    .truncationMode(.middle)
                if !detail.isEmpty {
                    Text(verbatim: detail)
                        .foregroundStyle(design.inkFaint.color)
                        .lineLimit(1)
                }
            }
            .designFont(.caption, design)
            .foregroundStyle(design.inkMuted.color)
            .fixedSize(horizontal: false, vertical: true)
        } else {
            HStack(spacing: 0) {
                Text(verbatim: name)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if !detail.isEmpty {
                    Text(verbatim: " · " + detail)
                        .lineLimit(1)
                        .fixedSize()
                }
            }
            .designFont(.caption, design)
            .foregroundStyle(design.inkMuted.color)
        }
    }
}

/// An opened command's output as the terminal shows a step's end: its last
/// lines, with how many came before them.
struct StepTail: Equatable {
    let lines: [String]
    /// The output's lines in all, of which `lines` are the last.
    let total: Int
    /// The output's start was dropped where it was recorded.
    let trimmed: Bool

    var earlier: Int { max(0, total - lines.count) }
}

extension InlineRun {
    /// Words of the app's own, in no style.
    init(_ words: String) {
        self.init(text: words, strong: false, emphasis: false, strikethrough: false, code: false, link: nil)
    }
}

extension EnvironmentValues {
    /// The chat's agent's host, as its rows name it.
    @Entry var chatHost = ""
}
