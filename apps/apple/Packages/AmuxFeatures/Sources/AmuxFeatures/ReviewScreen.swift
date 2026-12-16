import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The agent's review, read and commented on with a thumb.
///
/// The change is one long page, each file under a head that stays while it
/// is read and names the definition at the top. A tap on the head folds the
/// file, its circle marks it read and goes on to the next, and its page
/// opens all of it. Breaks between changes open more of the code around
/// them, or the whole function they are in. The list button opens the map:
/// every file and definition changed, and a search.
///
/// A tap on a line picks it, a tap on another line of the same file
/// stretches to it, and holding a line then dragging draws a selection; a
/// file's head is held for a comment on the whole file. The page's foot then
/// offers the comment. Tapping a comment edits or deletes it. Drafts wait on
/// the agent's device and show as a chip in the chat's composer, which sends
/// them with the next message: Write Message goes there.
public struct ReviewScreen: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    @Environment(\.phone) private var phone
    @Environment(\.reportsIdentifiedElements) private var reportsElements
    @Environment(\.reportedIdentifierPrefix) private var reportedPrefix
    @Environment(\.reportsIdentifiedElementGeometry) private var reportsGeometry
    @AppStorage(CodeSize.key) private var kept = 0.0

    let chat: ChatMirror
    let id: ChatId
    let back: @MainActor () -> Void

    @State private var mapping = false
    @State private var hands = ReviewHands()
    /// What the rows on screen are, for a driver.
    @State private var reported = ReportedElements()
    @State private var footHeight: CGFloat = 0
    @State private var screen: CGFloat?

    public init(chat: ChatMirror, id: ChatId, back: @escaping @MainActor () -> Void) {
        self.chat = chat
        self.id = id
        self.back = back
    }

    /// How long a line is held before the finger draws a selection from
    /// it, as text is selected.
    static let hold: Double = 0.3

    public var body: some View {
        let shown = chat.parts.review
        Group {
            if let round = shown?.round {
                ReviewRoundContent(round: round, rows: chat.review, openReview: { phone.press(round.toReview) })
                    .navigationTitle(ChatWords.reviewRound(round.number))
                    .navigationBarTitleDisplayMode(.inline)
                    .backBar()
            } else if let shown, let page = shown.page {
                pageBody(shown, page)
            } else {
                ZStack {
                    Ground()
                    PagePlaceholder(.waiting(ChatWords.reviewOpening), identifier: "review")
                }
                .backBar()
                .accessibilityElement(children: .contain)
                .reported("review", value: "opening")
            }
        }
        .confirmationDialog(
            Self.questionTitle(shown?.question),
            isPresented: phone.shown(shown?.question != nil, putAway: shown?.question.map(Self.questionCancel)),
            titleVisibility: .visible,
            presenting: shown?.question
        ) { question in
            switch question {
            case .discard(_, let confirm, _):
                Button(String(localized: "Discard Drafts"), role: .destructive) { phone.press(confirm) }
                    .identified("review.discard.confirm", label: String(localized: "Discard Drafts"))
            case .startOver(_, let confirm, _):
                Button(String(localized: "Start Over"), role: .destructive) { phone.press(confirm) }
                    .identified("review.startOver.confirm", label: String(localized: "Start Over"))
            }
        } message: { question in
            switch question {
            case .discard: Text(ChatWords.discardDraftsDetail)
            case .startOver: Text(ChatWords.startOverDetail)
            }
        }
    }

    private func pageBody(_ shown: ReviewShown, _ page: ReviewPageView) -> some View {
        ZStack(alignment: .bottom) {
            Ground()
            content(page)
            foot(shown, page)
                .modifier(FootFade(shown: footHeight > 1))
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { footHeight = $0 }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { screen = $0 }
        .backBar()
        .toolbar { bar(shown, page) }
        .sheet(isPresented: $mapping) {
            ReviewMapSheet(chat: chat, id: id, page: page, reading: hands.reading)
                .surface()
        }
        .accessibilityElement(children: .contain)
        .reported("review", value: page.header.map { "\($0.drafts) drafts" } ?? "opening")
    }

    private static func questionTitle(_ question: ReviewQuestion?) -> String {
        switch question {
        case .discard(let count, _, _)?: ChatWords.discardDrafts(count)
        case .startOver?: ChatWords.startOverQuestion
        case nil: ""
        }
    }

    private static func questionCancel(_ question: ReviewQuestion) -> AmuxAppCore.Offer {
        switch question {
        case .discard(_, _, let cancel), .startOver(_, _, let cancel): cancel
        }
    }

    // MARK: - The bar

    @ToolbarContentBuilder
    private func bar(_ shown: ReviewShown, _ page: ReviewPageView) -> some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) { title(page) }
        if page.header != nil {
            ToolbarItem(placement: .topBarTrailing) {
                BarButton(.list, label: String(localized: "Changes"), identifier: "review.files") { mapping = true }
            }
            ToolbarItem(placement: .topBarTrailing) { more(shown, page) }
        }
    }

    /// "Review" over what it is against and how far the reader is: "Since
    /// main · 2 of 9 read". A tap goes back to the top, as tapping a bar
    /// does.
    private func title(_ page: ReviewPageView) -> some View {
        Button { hands.scrollToTop() } label: {
            BarTitle(title: String(localized: "Review"), screen: screen, buttons: page.header == nil ? 0 : 2) {
                if let header = page.header, let said = subtitle(header) { Text(verbatim: said) }
            }
        }
        .accessibilityLabel(titleWords(page))
        .accessibilityHint("Goes to the top")
        .identified("review.summary", label: titleWords(page))
    }

    /// With the two views to switch between, the switch already says what
    /// the change is against.
    private func subtitle(_ header: ReviewHeader) -> String? {
        let read = ChatWords.reviewRead(header)
        if header.files == 0 { return header.views.count > 1 ? nil : ChatWords.reviewAgainst(header) }
        return header.views.count > 1 ? read : "\(ChatWords.reviewAgainst(header)) · \(read)"
    }

    private func titleWords(_ page: ReviewPageView) -> String {
        guard let header = page.header else { return String(localized: "Review") }
        return [ChatWords.reviewAgainst(header), ChatWords.reviewCounts(header), ChatWords.reviewRead(header)]
            .joined(separator: ", ")
    }

    /// Refreshing, and the two that delete, each asked first.
    private func more(_ shown: ReviewShown, _ page: ReviewPageView) -> some View {
        Menu {
            if page.refresh.shown {
                Button { phone.press(page.refresh) } label: {
                    Label(String(localized: "Refresh"), icon: .refreshCw)
                }
                .disabled(page.refresh.ready == nil)
            }
            if shown.discard.shown {
                Button(role: .destructive) { phone.press(shown.discard) } label: {
                    Label(String(localized: "Discard Drafts"), icon: .trash)
                }
                .disabled(shown.discard.ready == nil)
            }
            if page.startOver.shown {
                Button(role: .destructive) { phone.press(page.startOver) } label: {
                    Label(String(localized: "Start Over"), icon: .rotateCcw)
                }
                .disabled(page.startOver.ready == nil)
            }
        } label: {
            Icon(.ellipsis, fixed: true)
                .foregroundStyle(design.ink.color)
                .accessibilityLabel("More")
        }
        .accessibilityLabel("More")
        .identified("review.more", label: String(localized: "More"))
    }

    // MARK: - The page

    @ViewBuilder
    private func content(_ page: ReviewPageView) -> some View {
        if page.opening, page.header == nil, page.banners.isEmpty {
            PagePlaceholder(.waiting(ChatWords.reviewOpening), identifier: "review")
        } else {
            let hasRows = !chat.review.isEmpty
            let hasAbove = (page.header?.views.count ?? 0) > 1 || !page.banners.isEmpty || page.empty != nil
            ReviewFeed(
                chat: chat, id: id, page: page,
                env: ReviewHostEnvironment(
                    design: design, dynamicTypeSize: type, size: CodeSize.drawn(kept, at: type),
                    reportsElements: reportsElements, reportedPrefix: reportedPrefix, reportsGeometry: reportsGeometry),
                aboveSignature: aboveSignature(page), footHeight: footHeight, hands: hands, reported: reported,
                above: hasAbove ? { AnyView(self.above(page)) } : nil)
                .ignoresSafeArea(edges: .bottom)
                .accessibilityHidden(!hasRows && !hasAbove)
                .preference(key: IdentifiedElements.self, value: reported.elements)
        }
    }

    private func aboveSignature(_ page: ReviewPageView) -> Int {
        var hasher = Hasher()
        hasher.combine(page.header?.view)
        hasher.combine(page.header?.views)
        hasher.combine(page.banners)
        hasher.combine(page.empty)
        return hasher.finalize()
    }

    /// What stands above the files: the switch between the views, what the
    /// page says about itself, and why there is nothing to read.
    @ViewBuilder
    private func above(_ page: ReviewPageView) -> some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if let header = page.header, header.views.count > 1 {
                Picker(String(localized: "View"), selection: Binding(
                    get: { header.view },
                    set: { phone.act(.review(id, .view($0))) }
                )) {
                    ForEach(header.views, id: \.view) { tab in
                        Text(ChatWords.reviewView(tab.view)).tag(tab.view)
                    }
                }
                .pickerStyle(.segmented)
                .identified("review.views", label: ChatWords.reviewView(header.view), value: header.view.rawValue)
            }
            ForEach(Array(page.banners.enumerated()), id: \.offset) { _, banner in
                ReviewBannerCard(banner: banner) { act(on: banner, page: page) }
            }
            if let empty = page.empty { emptied(empty) }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, Space.s)
    }

    private func act(on banner: ReviewBanner, page: ReviewPageView) {
        switch banner {
        case .changedSinceYouStarted, .changedSince, .snapshotFailed:
            phone.press(page.refresh)
        default: break
        }
    }

    /// Nothing to review at all, or nothing since the last round, with all
    /// changes on the switch above.
    private func emptied(_ empty: ReviewEmpty) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(ChatWords.reviewEmpty(empty))
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, Space.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .identified("review.empty", label: ChatWords.reviewEmpty(empty), value: empty.rawValue)
    }

    // MARK: - The foot

    @ViewBuilder
    private func foot(_ shown: ReviewShown, _ page: ReviewPageView) -> some View {
        VStack(spacing: 6) {
            if let notice = troubleText(shown, page) {
                Text(notice)
                    .designFont(.detail, design)
                    .foregroundStyle(design.removed.color)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                    .frosted(RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous))
                    .padding(.horizontal, design.metrics.gutter)
                    .identified("review.notice", label: notice)
            }
            if let writing = page.writing {
                CoreReviewCommentField(id: id, writing: writing)
                    .padding(.bottom, Space.s)
            } else if let picked = page.picked {
                PickedBar(
                    words: pickedWords(picked),
                    action: String(localized: "Comment"),
                    enabled: picked.comment.ready != nil,
                    identifiers: ("review.selected", "review.deselect", "review.commentOn"),
                    clear: { phone.act(.review(id, .unselect)) },
                    act: {
                        phone.press(picked.comment)
                        Task { hands.reveal(picked.last) }
                    })
            } else if let drafts = page.header?.drafts, drafts > 0 {
                waiting(drafts, toMessage: page.toMessage)
            }
        }
    }

    private func troubleText(_ shown: ReviewShown, _ page: ReviewPageView) -> String? {
        if let trouble = shown.trouble { return Self.notDoneWords(trouble.why) }
        if let failed = page.writing?.failed { return Self.notDoneWords(failed) }
        return nil
    }

    private static func notDoneWords(_ why: NotDone) -> String {
        switch why {
        case .unreachable: String(localized: "Its device can’t be reached.")
        case .notCarried(let words), .unpaired(let words), .refused(let words): words
        case .mayHaveBeen: String(localized: "No answer came, so it may have been done.")
        }
    }

    /// The comments that go with the next message, and the way to it.
    private func waiting(_ drafts: UInt32, toMessage: AmuxAppCore.Offer) -> some View {
        HStack(spacing: 10) {
            Icon(.messageSquareText, size: 20).foregroundStyle(design.accent.color)
            Text(verbatim: ChatWords.reviewWaiting(drafts: drafts))
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
            Spacer(minLength: Space.s)
            Button { phone.press(toMessage) } label: {
                Text(ChatWords.reviewWriteMessage)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ground.color)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, 18)
                    .frame(minHeight: 40)
                    .background(Capsule().fill(design.ink.color))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.amuxControl)
            .disabled(toMessage.ready == nil)
            .accessibilityHint("Goes to the chat, where the next message sends the comments")
            .identified("review.done", label: ChatWords.reviewWriteMessage, value: "\(drafts)")
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.leading, 18)
        .padding(.trailing, 5)
        .padding(.vertical, 3)
        .frosted(Capsule(), as: .glass)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.bottom, Space.s)
    }

    /// "3 lines", the file's name for a comment on all of it, or why nothing
    /// can be written on what is picked.
    private func pickedWords(_ picked: ReviewPicked) -> String {
        guard picked.comment.ready != nil else { return ChatWords.reviewOneFile }
        if picked.first.hasPrefix("f/") {
            return (String(picked.first.dropFirst(2)) as NSString).lastPathComponent
        }
        let rows = chat.review
        if let a = rows.firstIndex(where: { $0.key == picked.first }),
           let b = rows.firstIndex(where: { $0.key == picked.last })
        {
            let range = min(a, b)...max(a, b)
            let count = max(1, range.count { rows[$0].isLine })
            return ChatWords.lines(UInt32(count))
        }
        return ChatWords.lines(1)
    }
}

/// Syncs `ReviewCommentField` with `ReviewWritingView` and dispatches
/// `.reviewComment(id)` edits and save/cancel/delete offers to the core.
private struct CoreReviewCommentField: View {
    @Environment(\.phone) private var phone
    let id: ChatId
    let writing: ReviewWritingView
    @State private var note = ""
    @State private var rev: UInt64?

    private var heading: String {
        switch writing.of {
        case .new:
            if let first = writing.first, let last = writing.last {
                let count = Int(last >= first ? last - first + 1 : 1)
                return ChatWords.commentOn(lines: count)
            }
            return String(localized: "Comment on the File")
        case .draft, .deleted:
            return ChatWords.reviewCommentState(.draft)
        case .sent(let round), .sentMeanwhile(let round):
            return ChatWords.reviewCommentState(.sent(round: round))
        }
    }

    var body: some View {
        ReviewCommentField(
            on: heading,
            remove: writing.delete.shown ? { phone.press(writing.delete) } : nil,
            note: $note,
            cancel: { phone.press(writing.cancel) },
            save: { phone.press(writing.save) })
            .onChange(of: writing.field.rev, initial: true) { _, now in
                guard now != rev else { return }
                rev = now
                note = writing.field.words.text
            }
            .onChange(of: note) { _, now in
                guard let rev, now != writing.field.words.text else { return }
                phone.act(fieldTyped(field: .reviewComment(id), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
            }
    }
}

extension ReviewRow {
    var isLine: Bool { if case .line = of { true } else { false } }
}

/// How fast the page runs under a finger drawing a selection at its edge.
enum SelectionDrag {
    /// How deep the band at each edge is where the list runs, in points.
    static let edge: CGFloat = 56
    /// How fast it runs with the finger at or past the edge, in points a
    /// second: a screenful in about half a second.
    static let fastest: CGFloat = 1400
    /// How fast it runs as the finger enters the band.
    static let slowest: CGFloat = 120

    /// Points a second the list runs with the finger at a height between a
    /// visible top and bottom: up as a negative, nothing away from the
    /// edges, and faster the deeper into an edge's band.
    static func speed(at y: CGFloat, top: CGFloat, bottom: CGFloat) -> CGFloat {
        guard bottom - top > edge * 2 else { return 0 }
        func pace(_ depth: CGFloat) -> CGFloat {
            let reach = min(1, depth / edge)
            return slowest + (fastest - slowest) * reach * reach
        }
        if y < top + edge { return -pace(top + edge - y) }
        if y > bottom - edge { return pace(y - (bottom - edge)) }
        return 0
    }
}

/// The review's words that only the phone's page uses.
enum ReviewWords {
    /// "+3 −4 · 1 comment", leaving out what is nothing.
    static func fileSummary(_ head: ReviewFileHead) -> String {
        var parts: [String] = []
        let delta = delta(head.added, head.removed)
        if !delta.isEmpty { parts.append(delta) }
        if head.comments > 0 { parts.append(ChatWords.comments(Int(head.comments))) }
        return parts.joined(separator: " · ")
    }

    static func delta(_ added: UInt32, _ removed: UInt32) -> String {
        [added > 0 ? "+\(added)" : nil, removed > 0 ? "\u{2212}\(removed)" : nil].compactMap { $0 }
            .joined(separator: " ")
    }

    /// What a driver reads of a file's head, and VoiceOver after its name.
    static func headValue(_ head: ReviewFileHead, picked: Bool) -> String {
        [head.folded ? "folded" : "open", head.read ? "read" : nil, picked ? "selected" : nil].compactMap { $0 }
            .joined(separator: " ")
    }

    /// What a driver reads of a comment: its state, where it sits, and
    /// whether it is folded.
    static func commentValue(_ comment: ReviewCommentRow) -> String {
        var parts = [ChatWords.reviewCommentState(comment.state)]
        if let at = ChatWords.reviewCommentAt(comment.at) { parts.append(at) }
        if comment.folded { parts.append(String(localized: "Folded")) }
        return parts.joined(separator: " · ")
    }

    /// A comment's id as the page's row key spells it.
    static func hex(_ bytes: [UInt8]) -> String {
        bytes.map { String(format: "%02x", $0) }.joined()
    }
}

/// "+18 −28" in the diff's own green and red, leaving out a side that
/// changed nothing.
struct Delta: View {
    @Environment(\.design) private var design
    let added: UInt32
    let removed: UInt32

    var body: some View {
        HStack(spacing: 4) {
            if added > 0 { Text(verbatim: "+\(added)").foregroundStyle(design.added.color) }
            if removed > 0 { Text(verbatim: "\u{2212}\(removed)").foregroundStyle(design.removed.color) }
        }
        .fixedSize()
    }
}
