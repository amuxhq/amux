import AmuxAppCore
import AmuxDesign
import AmuxReview
import AmuxValues
import AmuxWords
import SwiftUI

/// The round a review sent into the chat closed: its whole diff, from the
/// base to the round's snapshot, with each comment it sent on its lines, read
/// from the agent's computer; each comment with the code stored with it once
/// the computer no longer keeps the round's snapshot. When the computer no
/// longer holds the round, as after starting over, or cannot be reached with
/// none of it loaded, it shows the text the agent read. The review itself, as
/// it stands now, is one tap away.
public struct ReviewRoundSheet: View {
    let round: ReviewRoundView
    let rows: [ReviewRow]
    let openReview: @MainActor () -> Void
    let close: @MainActor () -> Void

    public init(
        round: ReviewRoundView, rows: [ReviewRow],
        openReview: @escaping @MainActor () -> Void, close: @escaping @MainActor () -> Void
    ) {
        self.round = round
        self.rows = rows
        self.openReview = openReview
        self.close = close
    }

    public var body: some View {
        NavigationStack {
            ReviewRoundContent(round: round, rows: rows, openReview: {
                close()
                openReview()
            })
            .navigationTitle(ChatWords.reviewRound(round.number))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(String(localized: "Done"), action: close)
                        .identified("review.round.done", label: String(localized: "Done"))
                }
            }
        }
    }
}

/// The body of a sent review round, shared between ``ReviewRoundSheet`` and
/// ``ReviewScreen`` when a round is open in place of the live review page.
struct ReviewRoundContent: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    @AppStorage(CodeSize.key) private var kept = 0.0
    let round: ReviewRoundView
    let rows: [ReviewRow]
    let openReview: @MainActor () -> Void

    var body: some View {
        ZStack(alignment: .bottom) {
            Ground()
            content
            if !round.opening { foot }
        }
        .accessibilityElement(children: .contain)
        .reported("review.round", value: round.opening ? "reading" : (round.text == nil ? "round" : "text"))
    }

    private var size: CGFloat { CodeSize.drawn(kept, at: type) }

    private var instead: String {
        switch round.why {
        case .unreachable: ChatWords.reviewRoundUnreachable
        case .notHeld, nil: ChatWords.reviewRoundGone
        }
    }

    @ViewBuilder
    private var content: some View {
        if round.opening {
            PagePlaceholder(.waiting(ChatWords.reviewOpening), identifier: "review.round")
        } else if let text = round.text {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.m) {
                    Explain(instead)
                        .identified("review.round.gone", label: instead)
                    Text(verbatim: text)
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.ink.color)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .identified("review.round.text", label: text)
                }
                .padding(.horizontal, design.metrics.gutter)
                .padding(.top, Space.m)
                .padding(.bottom, 96)
            }
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                    VStack(alignment: .leading, spacing: Space.s) {
                        ForEach(Array(round.banners.enumerated()), id: \.offset) { _, banner in
                            ReviewBannerCard(banner: banner)
                        }
                    }
                    .padding(.horizontal, design.metrics.gutter)
                    .padding(.vertical, round.banners.isEmpty ? 0 : Space.s)
                    ForEach(RoundFile.of(rows)) { file in
                        SwiftUI.Section {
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
        Button(action: openReview) {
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
