import AmuxCore
import AmuxDesign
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
    @Environment(\.reportsIdentifiedElements) private var reportsElements
    @Environment(\.reportedIdentifierPrefix) private var reportedPrefix
    @Environment(\.reportsIdentifiedElementGeometry) private var reportsGeometry
    @AppStorage(CodeSize.key) private var kept = 0.0
    let session: ReviewSession
    /// The file to open the page at, by its path in the repository.
    let opening: String?
    let touches: ReviewActions
    @State private var writing: Bool
    /// The comment being edited.
    @State private var editing: ReviewCommentRow?
    @State private var note: String
    @State private var asking: Asking?
    @State private var mapping = false
    @State private var hands = ReviewHands()
    /// What the rows on screen are, for a driver.
    @State private var reported = ReportedElements()
    @State private var footHeight: CGFloat = 0
    @State private var screen: CGFloat?
    @State private var opened = false

    public init(
        session: ReviewSession, opening: String? = nil, writing: Bool = false, editing: ReviewCommentRow? = nil,
        actions: ReviewActions
    ) {
        self.session = session
        self.opening = opening
        touches = actions
        _writing = State(initialValue: writing)
        _editing = State(initialValue: editing)
        _note = State(initialValue: editing?.text ?? "")
    }

    /// What the person is asked to confirm before it happens.
    enum Asking: Identifiable {
        case discardDrafts(UInt32)
        case startOver
        var id: String {
            switch self {
            case .discardDrafts: "discard"
            case .startOver: "start-over"
            }
        }
    }

    private var page: ReviewPage { session.page }

    public var body: some View {
        ZStack(alignment: .bottom) {
            Ground()
            content
            foot.modifier(FootFade(shown: footHeight > 1)).onGeometryChange(for: CGFloat.self) { $0.size.height } action: { footHeight = $0 }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { screen = $0 }
        .backBar()
        .toolbar { bar }
        .sheet(isPresented: $mapping) {
            ReviewMapSheet(session: session, reading: hands.reading) { hands.go(to: $0) }
                .surface()
        }
        .onAppear { if !opened, let opening { session.include(opening) } }
        .onChange(of: page.rows.isEmpty, initial: true) {
            guard !opened, !page.rows.isEmpty else { return }
            opened = true
            if let opening { Task { hands.go(to: "f/\(opening)") } }
        }
        .confirmationDialog(
            question, isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
            titleVisibility: .visible, presenting: asking
        ) { asked in
            switch asked {
            case .discardDrafts:
                Button(String(localized: "Discard Drafts"), role: .destructive) { session.discardDrafts() }
                    .identified("review.discard.confirm", label: String(localized: "Discard Drafts"))
            case .startOver:
                Button(String(localized: "Start Over"), role: .destructive) { session.startOver() }
                    .identified("review.startOver.confirm", label: String(localized: "Start Over"))
            }
        } message: { asked in
            switch asked {
            case .discardDrafts: Text(ChatWords.discardDraftsDetail)
            case .startOver: Text(ChatWords.startOverDetail)
            }
        }
        .accessibilityElement(children: .contain)
        .reported("review", value: page.header.map { "\($0.drafts) drafts" } ?? "opening")
    }

    private var question: String {
        switch asking {
        case .discardDrafts(let count)?: ChatWords.discardDrafts(count)
        case .startOver?: ChatWords.startOverQuestion
        case nil: ""
        }
    }

    // MARK: - The bar

    @ToolbarContentBuilder
    private var bar: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) { title }
        if page.header != nil {
            ToolbarItem(placement: .topBarTrailing) {
                BarButton(.list, label: String(localized: "Changes"), identifier: "review.files") { mapping = true }
            }
            ToolbarItem(placement: .topBarTrailing) { more }
        }
    }

    /// "Review" over what it is against and how far the reader is: "Since
    /// main · 2 of 9 read". A tap goes back to the top, as tapping a bar
    /// does.
    private var title: some View {
        Button { hands.scrollToTop() } label: {
            BarTitle(title: String(localized: "Review"), screen: screen, buttons: page.header == nil ? 0 : 2) {
                if let header = page.header, let said = subtitle(header) { Text(verbatim: said) }
            }
        }
        .accessibilityLabel(titleWords)
        .accessibilityHint("Goes to the top")
        .identified("review.summary", label: titleWords)
    }

    /// With the two views to switch between, the switch already says what
    /// the change is against.
    private func subtitle(_ header: ReviewHeader) -> String? {
        let read = ChatWords.reviewRead(header)
        if header.files == 0 { return header.views.count > 1 ? nil : ChatWords.reviewAgainst(header) }
        return header.views.count > 1 ? read : "\(ChatWords.reviewAgainst(header)) · \(read)"
    }

    private var titleWords: String {
        guard let header = page.header else { return String(localized: "Review") }
        return [ChatWords.reviewAgainst(header), ChatWords.reviewCounts(header), ChatWords.reviewRead(header)]
            .joined(separator: ", ")
    }

    /// Refreshing, and the two that delete, each asked first.
    private var more: some View {
        Menu {
            Button { session.refresh() } label: {
                Label(String(localized: "Refresh"), icon: .refreshCw)
            }
            if let header = page.header, header.discardDrafts {
                Button(role: .destructive) { asking = .discardDrafts(header.drafts) } label: {
                    Label(String(localized: "Discard Drafts"), icon: .trash)
                }
            }
            if page.header?.startOver == true {
                Button(role: .destructive) { asking = .startOver } label: {
                    Label(String(localized: "Start Over"), icon: .rotateCcw)
                }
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
    private var content: some View {
        if page.header == nil && page.banners.isEmpty {
            PagePlaceholder(.waiting(ChatWords.reviewOpening), identifier: "review")
        } else {
            let rows = !page.rows.isEmpty
            let above = (page.header?.views.count ?? 0) > 1 || !page.banners.isEmpty || page.empty != nil
            ReviewFeed(
                session: session,
                env: ReviewHostEnvironment(
                    design: design, dynamicTypeSize: type, size: CodeSize.drawn(kept, at: type),
                    reportsElements: reportsElements, reportedPrefix: reportedPrefix, reportsGeometry: reportsGeometry),
                aboveSignature: aboveSignature, footHeight: footHeight, hands: hands, reported: reported,
                touches: ReviewTouches(
                    tapLine: tap, commentOnFile: commentOnFile,
                    editComment: { comment in
                        note = comment.text
                        writing = false
                        editing = comment
                        Task { hands.reveal("c/" + ReviewWords.hex(comment.id)) }
                    },
                    wholeFile: touches.wholeFile),
                above: above ? { AnyView(self.above) } : nil)
                .ignoresSafeArea(edges: .bottom)
                .accessibilityHidden(!rows && !above)
                .preference(key: IdentifiedElements.self, value: reported.elements)
        }
    }

    private var aboveSignature: Int {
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
    private var above: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if let header = page.header, header.views.count > 1 {
                Picker(String(localized: "View"), selection: Binding(
                    get: { header.view }, set: { session.show($0) }
                )) {
                    ForEach(header.views, id: \.view) { tab in
                        Text(ChatWords.reviewView(tab.view)).tag(tab.view)
                    }
                }
                .pickerStyle(.segmented)
                .identified("review.views", label: ChatWords.reviewView(header.view), value: header.view.rawValue)
            }
            ForEach(Array(page.banners.enumerated()), id: \.offset) { _, banner in
                ReviewBannerCard(banner: banner) { act(on: banner) }
            }
            if let empty = page.empty { emptied(empty) }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, Space.s)
    }

    private func act(on banner: ReviewBanner) {
        switch banner {
        case .changedSinceYouStarted, .changedSince: session.refresh()
        case .snapshotFailed: session.open()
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

    // MARK: - Picking lines

    /// A file's head held for a comment: the selection is the head alone,
    /// which the page reads as the whole file.
    private func commentOnFile(_ index: Int) {
        session.select(index)
        write()
    }

    /// A tap on a line: it stretches a selection begun in its file to it,
    /// and otherwise selects it alone.
    private func tap(_ index: Int) {
        if let selected = session.selected, session.anchor != nil,
           sameFile(selected.lowerBound, index) {
            if selected == index...index {
                session.clearSelection()
            } else {
                session.extend(to: index)
            }
        } else {
            session.select(index)
        }
    }

    /// The two rows are under one file's head, checked in O(log F).
    private func sameFile(_ one: Int, _ other: Int) -> Bool {
        let sections = session.fileSections
        func sectionOf(_ index: Int) -> Int? {
            var lo = 0
            var hi = sections.count - 1
            while lo <= hi {
                let mid = (lo + hi) >> 1
                let sec = sections[mid]
                if index < sec.rowOffset {
                    hi = mid - 1
                } else if index >= sec.rowOffset + sec.rows.count {
                    lo = mid + 1
                } else {
                    return mid
                }
            }
            return nil
        }
        guard let a = sectionOf(one), let b = sectionOf(other) else { return false }
        return a == b
    }

    /// How long a line is held before the finger draws a selection from
    /// it, as text is selected: the selection follows the finger through
    /// the lines of the file it began in, and the list runs under a finger
    /// held at its top or bottom edge. A swipe moves before the hold is up,
    /// so it scrolls.
    static let hold: Double = 0.3

    // MARK: - The foot

    @ViewBuilder
    private var foot: some View {
        VStack(spacing: 6) {
            if let notice = session.notice {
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
            if let editing {
                ReviewCommentField(
                    on: ChatWords.reviewCommentState(editing.state),
                    remove: {
                        session.delete(editing.id)
                        leaveNote()
                    },
                    note: $note, cancel: leaveNote
                ) {
                    session.reword(editing.id, as: note)
                    leaveNote()
                }
                .padding(.bottom, Space.s)
            } else if writing, let selected = session.selected, session.canComment {
                ReviewCommentField(on: commentWords(selected), note: $note, cancel: leaveNote) {
                    if session.comment(note) != nil { leaveNote() }
                }
                .padding(.bottom, Space.s)
            } else if let selected = session.selected {
                PickedBar(
                    words: pickedWords(selected), action: String(localized: "Comment"), enabled: session.canComment,
                    identifiers: ("review.selected", "review.deselect", "review.commentOn"), clear: { session.clearSelection() }, act: write)
            } else if let drafts = page.header?.drafts, drafts > 0 {
                waiting(drafts)
            }
        }
    }

    /// The comments that go with the next message, and the way to it.
    private func waiting(_ drafts: UInt32) -> some View {
        HStack(spacing: 10) {
            Icon(.messageSquareText, size: 20).foregroundStyle(design.accent.color)
            Text(verbatim: ChatWords.reviewWaiting(drafts: drafts))
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
            Spacer(minLength: Space.s)
            Button(action: touches.writeMessage) {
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

    private func lines(_ selected: ClosedRange<Int>) -> Int {
        max(1, selected.count { page.rows.indices.contains($0) && page.rows[$0].isLine })
    }

    /// "3 lines", the file's name for a comment on all of it, or why nothing
    /// can be written on what is picked.
    private func pickedWords(_ selected: ClosedRange<Int>) -> String {
        guard let anchor = session.anchor else { return ChatWords.reviewOneFile }
        return anchor.start == 0 ? (anchor.path as NSString).lastPathComponent : ChatWords.lines(UInt32(lines(selected)))
    }

    /// "Comment on 3 lines", or on the file.
    private func commentWords(_ selected: ClosedRange<Int>) -> String {
        session.anchor?.start == 0 ? String(localized: "Comment on the File") : ChatWords.commentOn(lines: lines(selected))
    }

    private func write() {
        note = ""
        editing = nil
        writing = true
        // The lines being written about stay in sight above the keyboard.
        if let last = session.selected?.upperBound, page.rows.indices.contains(last) {
            let key = page.rows[last].key
            Task { hands.reveal(key) }
        }
    }

    private func leaveNote() {
        note = ""
        writing = false
        editing = nil
    }
}

/// What the review asks of the pages around it.
public struct ReviewActions {
    /// To the chat's message, which sends the drafts.
    let writeMessage: () -> Void
    /// All of a file, by its path in the repository, at a line.
    let wholeFile: (String, UInt32?) -> Void

    public init(writeMessage: @escaping () -> Void = {}, wholeFile: @escaping (String, UInt32?) -> Void = { _, _ in }) {
        self.writeMessage = writeMessage
        self.wholeFile = wholeFile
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
