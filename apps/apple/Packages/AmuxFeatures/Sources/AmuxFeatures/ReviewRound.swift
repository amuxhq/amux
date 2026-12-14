import AmuxCore
import AmuxDesign
import AmuxReview
import AmuxWords
import SwiftUI

/// The round a review sent into the chat closed, raised over the chat from
/// its chip: its whole diff, from the base to the round's snapshot, with
/// each comment it sent on its lines, read from the agent's computer; each
/// comment with the code stored with it once the computer no longer keeps
/// the round's snapshot. When the computer no longer holds the round, as
/// after starting over, or cannot be reached with none of it loaded, it
/// shows the text the agent read. The review itself, as it stands now, is
/// one tap away.
public struct ReviewRoundSheet: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    @AppStorage(CodeSize.key) private var kept = 0.0
    let round: SentRound
    /// The round's page from the agent's computer; nil once it holds none
    /// of the round.
    let read: () async -> ReviewPage?
    let openReview: () -> Void
    let close: () -> Void
    @State private var asked = false
    @State private var page: ReviewPage?

    public init(
        round: SentRound, page: ReviewPage? = nil, read: @escaping () async -> ReviewPage?,
        openReview: @escaping () -> Void, close: @escaping () -> Void
    ) {
        self.round = round
        self.read = read
        self.openReview = openReview
        self.close = close
        _page = State(initialValue: page)
        _asked = State(initialValue: page != nil)
    }

    public var body: some View {
        NavigationStack {
            ZStack(alignment: .bottom) {
                Ground()
                content
                if asked { foot }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(String(localized: "Done"), action: close)
                        .identified("review.round.done", label: String(localized: "Done"))
                }
            }
        }
        .task {
            guard !asked else { return }
            page = await read()
            asked = true
        }
        .accessibilityElement(children: .contain)
        .reported("review.round", value: !asked ? "reading" : (instead == nil ? "round" : "text"))
    }

    /// "Round 2", as the agent's computer numbered it when the message
    /// arrived; the chip's own guess until the round is read.
    private var title: String {
        let number = page?.rows.lazy.compactMap { row -> UInt32? in
            if case .comment(let comment) = row.of, case .sent(let round) = comment.state { return round }
            return nil
        }.first
        return ChatWords.reviewRound(number ?? round.sent.round)
    }

    private var size: CGFloat { CodeSize.drawn(kept, at: type) }

    /// Why the sheet shows the text the agent read rather than the round:
    /// the computer holds none of it, or cannot be reached and none of it
    /// was loaded. Nil while it shows the round.
    private var instead: String? {
        guard let page else { return ChatWords.reviewRoundGone }
        let unloaded = page.header == nil && page.banners.contains(.unreachable)
        return unloaded ? ChatWords.reviewRoundUnreachable : nil
    }

    @ViewBuilder
    private var content: some View {
        if !asked {
            PagePlaceholder(.waiting(ChatWords.reviewOpening), identifier: "review.round")
        } else if let page, instead == nil {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                    VStack(alignment: .leading, spacing: Space.s) {
                        ForEach(Array(page.banners.enumerated()), id: \.offset) { _, banner in
                            ReviewBannerCard(banner: banner)
                        }
                    }
                    .padding(.horizontal, design.metrics.gutter)
                    .padding(.vertical, page.banners.isEmpty ? 0 : Space.s)
                    ForEach(RoundFile.of(page.rows)) { file in
                        Section {
                            ForEach(Array(file.parts.enumerated()), id: \.offset) { _, part in
                                switch part {
                                case .comment(let comment):
                                    ReviewCommentCard(comment: comment, size: size)
                                        .identified(
                                            "review.round.comment", label: comment.text,
                                            value: ReviewWords.commentValue(comment))
                                case .code(let rows, let dropping):
                                    PaintedRows(rows, size: size, dropping: dropping)
                                }
                            }
                        } header: {
                            if let head = file.head { name(of: head) }
                        }
                    }
                }
                .padding(.bottom, 96)
            }
            // Files' names stay pinned under the bar, as on the review page.
            .scrollEdgeEffectStyle(.hard, for: .top)
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.m) {
                    Explain(instead ?? ChatWords.reviewRoundGone)
                        .identified("review.round.gone", label: instead ?? ChatWords.reviewRoundGone)
                    Text(verbatim: round.text)
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.ink.color)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .identified("review.round.text", label: round.text)
                }
                .padding(.horizontal, design.metrics.gutter)
                .padding(.top, Space.m)
                .padding(.bottom, 96)
            }
        }
    }

    /// A file's name over its folder, which stay while its code is read.
    private func name(of file: ReviewFileHead) -> some View {
        let folder = (file.path as NSString).deletingLastPathComponent
        return VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: (file.path as NSString).lastPathComponent)
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
                .lineLimit(1)
                .truncationMode(.middle)
            if !folder.isEmpty {
                Text(verbatim: folder)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkFaint.color)
                    .lineLimit(1)
                    .truncationMode(.head)
            }
        }
        .padding(.horizontal, design.metrics.gutter)
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .background(design.ground.color)
        .overlay(alignment: .bottom) { Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        .identified("review.round.file", label: file.path)
    }

    private var foot: some View {
        Button {
            close()
            openReview()
        } label: {
            Text(ChatWords.reviewOpenReview)
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
                .frame(maxWidth: .infinity)
                .frame(height: 50)
                .frosted(Capsule(), as: .glass)
        }
        .buttonStyle(.amuxControl)
        .accessibilityHint("Shows the agent’s changes as they are now")
        .identified("review.round.open", label: ChatWords.reviewOpenReview)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.bottom, 8)
    }
}

/// A file of a round that was sent: its name, then its changes with the
/// comments between them.
struct RoundFile: Identifiable {
    enum Part: Equatable {
        case comment(ReviewCommentRow)
        /// Lines and the breaks among them, and the indentation they share.
        case code([ReviewRow], dropping: Int)
    }

    /// As many rows as one view draws: far more than a screen's worth would
    /// be drawn for the few that show.
    private static let most = 40

    let id: String
    /// None for rows before the first file.
    let head: ReviewFileHead?
    private(set) var parts: [Part] = []

    static func of(_ rows: [ReviewRow]) -> [RoundFile] {
        var files: [RoundFile] = []
        var code: [ReviewRow] = []
        func close() {
            guard !code.isEmpty else { return }
            let dropping = CodeWrap.shared(
                code.lazy.compactMap { if case .line(let line) = $0.of { line.text } else { nil } })
            for start in stride(from: 0, to: code.count, by: most) {
                files[files.count - 1].parts.append(
                    .code(Array(code[start..<min(start + most, code.count)]), dropping: dropping))
            }
            code = []
        }
        for row in rows {
            if files.isEmpty, !row.isFile { files.append(RoundFile(id: "", head: nil)) }
            switch row.of {
            case .file(let head):
                close()
                files.append(RoundFile(id: row.key, head: head))
            case .comment(let comment):
                close()
                files[files.count - 1].parts.append(.comment(comment))
            case .break:
                close()
                code.append(row)
            case .line, .noLines: code.append(row)
            case .loading: break
            }
        }
        close()
        return files
    }
}

extension ReviewRow {
    fileprivate var isFile: Bool { if case .file = of { true } else { false } }
}
