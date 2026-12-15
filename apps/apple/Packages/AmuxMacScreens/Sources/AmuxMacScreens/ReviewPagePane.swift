import AmuxAppCore
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
import SwiftUI

/// The tool window's Review tab over the agent's review, read and written
/// at the agent's host, drawn as the core has it: what it compares and how
/// much is read in the bar, then each file under a head that stays, with
/// its changes, the lines left out between them, and the comments where
/// they sit. A list of the files and the definitions touched stands beside
/// it where there is room, and floats over it where there is not. A round
/// that was sent takes the page's place while it is looked at.
///
/// A press on a line picks it, and on another in its file stretches to it;
/// dragging across lines picks them all, within the file it began in, with
/// the page running under a pointer held at its top or bottom edge. From the
/// keyboard, the arrow keys move a line at a time and Shift with them takes
/// in more, Return begins a comment on what is picked, and Escape lets it
/// go. Every draft written here rides on the chat's next message under the
/// composer's chip.
struct ReviewPagePane: View {
    let chat: ChatMirror
    /// The tool window has the chat's room as well, so the chat is hidden.
    let wide: Bool
    /// The menu bar's moves to the next change and the one before.
    let nextChange: DeskOffer
    let previousChange: DeskOffer
    /// Where the core wants the keys: the list with the search shows when
    /// they are asked for there.
    let keysWanted: KeysWanted?
    @Environment(\.desk) private var desk
    @State private var kept = ReviewKept()
    @State private var floating = false
    /// The files whose definitions the person opened in the list, or shut;
    /// the rest list them while they are read.
    @State private var outlined: [String: Bool] = [:]
    /// The list has a column of its own wherever there is room for one: the
    /// person's choice, the same in every review.
    @AppStorage("reviewFileColumn") private var column = true
    @State private var roomy = false

    /// The narrowest pane that has room for the list beside the code.
    private static let room: CGFloat = 800

    var body: some View {
        let shown = chat.parts.review
        Group {
            if let round = shown?.round {
                RoundPane(round: round, rows: chat.review)
            } else if let shown, let page = shown.page {
                pageView(shown, page)
            } else {
                VStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text(ChatWords.reviewOpening).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(Palette.content)
        .confirmationDialog(Self.title(shown?.question), isPresented: asked) {
            if let question = shown?.question {
                Button(Self.verb(question), role: .destructive) { desk.press(Self.confirm(question)) }
            }
        } message: {
            Text(Self.detail(shown?.question))
        }
    }

    /// Whether a question is up; put away, it is answered no.
    private var asked: Binding<Bool> {
        Binding(
            get: { chat.parts.review?.question != nil },
            set: { up in
                if !up, let question = chat.parts.review?.question { desk.press(Self.cancel(question)) }
            })
    }

    private static func title(_ question: ReviewQuestion?) -> String {
        switch question {
        case .discard(let comments, _, _)?: ChatWords.discardDrafts(comments)
        case .startOver?: ChatWords.startOverQuestion
        case nil: ""
        }
    }

    private static func detail(_ question: ReviewQuestion?) -> String {
        switch question {
        case .discard?: ChatWords.discardDraftsDetail
        case .startOver?: ChatWords.startOverDetail
        case nil: ""
        }
    }

    private static func verb(_ question: ReviewQuestion) -> String {
        if case .discard = question { "Discard Drafts" } else { "Start Over" }
    }

    private static func confirm(_ question: ReviewQuestion) -> Offer {
        switch question {
        case .discard(_, let confirm, _), .startOver(_, let confirm, _): confirm
        }
    }

    private static func cancel(_ question: ReviewQuestion) -> Offer {
        switch question {
        case .discard(_, _, let cancel), .startOver(_, _, let cancel): cancel
        }
    }

    private func pageView(_ shown: ReviewShown, _ page: ReviewPageView) -> some View {
        let lists = page.header != nil && !chat.review.isEmpty
        return VStack(spacing: 0) {
            WindowBar(leading: 8) { bar(shown, page, lists: lists) }
            if page.header != nil {
                ForEach(Array(page.banners.enumerated()), id: \.offset) { _, banner in
                    BannerRow(banner: banner, act: { desk.press(page.refresh) })
                }
            }
            HStack(spacing: 0) {
                content(page)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .overlay(alignment: .topTrailing) { if floating, !roomy, lists { floatingMap(page) } }
                    .overlay(alignment: .bottom) { foot(page) }
                if column, roomy, lists {
                    Rectangle().fill(Palette.line).frame(width: 1)
                    map(page, ground: Palette.nsContent).frame(width: ReviewMapPane.column - 1)
                }
            }
            if let trouble = shown.trouble {
                Text(RenameSheet.words(trouble.why))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.failure)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .overlay(alignment: .top) { Rectangle().fill(Palette.line).frame(height: 1) }
            }
        }
        .onGeometryChange(for: Bool.self) { $0.size.width >= Self.room } action: { now in
            roomy = now
            if now { floating = false }
        }
        .onChange(of: keysWanted?.asked, initial: true) {
            guard keysWanted?.target == .field(.reviewSearch(chat.id)) else { return }
            if roomy { column = true } else { floating = true }
        }
    }

    // MARK: - The list

    private func map(_ page: ReviewPageView, ground: NSColor, went: @escaping @MainActor () -> Void = {}) -> ReviewMapPane {
        ReviewMapPane(
            chat: chat.id, files: chat.parts.reviewMap, page: page, following: kept.following, outlined: $outlined,
            ground: ground, went: went)
    }

    /// The list over the code, gone with a click anywhere else.
    private func floatingMap(_ page: ReviewPageView) -> some View {
        let map = map(page, ground: Palette.nsCard, went: { floating = false })
        return FloatingList(height: max(map.height, 220), close: { floating = false }) { map }
    }

    // MARK: - The bar

    @ViewBuilder private func bar(_ shown: ReviewShown, _ page: ReviewPageView, lists: Bool) -> some View {
        let working = page.refresh == .disabled(.working)
        if let header = page.header {
            ViewSwitch(header: header, show: { desk.act(.review(chat.id, .view($0))) })
            Counts(changed: LinesChanged(added: header.added, removed: header.removed))
                .help(ChatWords.reviewCounts(header))
            Spacer(minLength: 6)
            if working { ProgressView().controlSize(.mini) }
            if header.files > 0 {
                Text(ChatWords.reviewRead(header))
                    .font(.ui(.meta).monospacedDigit())
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.trailing, 4)
            }
            refresh(page)
            if lists {
                let on = roomy ? column : floating
                BarButton(symbol: .list, help: on ? "Hide the files" : "Show the files", active: on, size: 15) {
                    if roomy { column.toggle() } else { floating.toggle() }
                }
            }
            menu(shown, page)
        } else if !page.opening {
            // Nothing could be opened: why, in a word, beside the way to
            // ask again. The note below says it in full.
            Text(Self.unopened(page.banners))
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .padding(.leading, 6)
            Spacer(minLength: 6)
            if working { ProgressView().controlSize(.mini) }
            refresh(page)
        }
    }

    private func refresh(_ page: ReviewPageView) -> some View {
        BarButton(symbol: .refreshCw, help: FilesWords.refresh, size: 14, disabled: page.refresh.ready == nil) {
            desk.press(page.refresh)
        }
    }

    /// Why no review opened, as the bar says it.
    static func unopened(_ banners: [ReviewBanner]) -> String {
        switch banners.first {
        case .notARepository?: "Not a git repository"
        case .unreachable?: "The device can’t be reached"
        case .snapshotFailed?: "No snapshot of the changes"
        default: "No review"
        }
    }

    private func menu(_ shown: ReviewShown, _ page: ReviewPageView) -> some View {
        Menu {
            // Their keys are the menu bar's, whose commands these are.
            DeskButton("Next Change", nextChange)
            DeskButton("Previous Change", previousChange)
            Divider()
            ActButton("Discard Drafts…", shown.discard)
            ActButton("Start Over…", page.startOver)
        } label: {
            Icon(.ellipsis, size: 15, optical: false)
                .foregroundStyle(Palette.textSecondary)
                .frame(width: 28, height: 26)
                .contentShape(Rectangle())
        }
        .menuStyle(.button)
        .buttonStyle(HoverButtonStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .help("More")
    }

    // MARK: - Over the foot of the page

    /// A comment whose lines are not on the page, what can be done with the
    /// lines picked, or the comments waiting while the chat is hidden.
    @ViewBuilder private func foot(_ page: ReviewPageView) -> some View {
        if let writing = page.writing {
            if writing.under == nil {
                CommentWriter(chat: chat.id, writing: writing)
                    .frame(maxWidth: 560)
                    .padding(.bottom, 12)
            }
        } else if let picked = page.picked {
            BottomBar(words: pickedWords(picked)) {
                ActButton("Comment", picked.comment)
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
            }
        } else if wide, page.toMessage.shown, let drafts = page.header?.drafts, drafts > 0 {
            BottomBar(words: ChatWords.reviewWaiting(drafts: drafts)) {
                ActButton(ChatWords.reviewWriteMessage, page.toMessage)
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
            }
        }
    }

    /// Which lines are picked, as their numbers say it; a file's head picks
    /// the whole file.
    private func pickedWords(_ picked: ReviewPicked) -> String {
        func number(_ key: String) -> UInt32? {
            guard let row = chat.review.first(where: { $0.key == key }) else { return nil }
            if case .line(let line) = row.of { return line.newLine ?? line.oldLine }
            return nil
        }
        guard let first = number(picked.first) else { return ChatWords.reviewCommentOn(start: 0, end: 0) }
        return ChatWords.reviewLines(start: first, end: number(picked.last) ?? first)
    }

    // MARK: - The page

    @ViewBuilder private func content(_ page: ReviewPageView) -> some View {
        if page.header == nil {
            if page.opening {
                VStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text(ChatWords.reviewOpening).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
            } else {
                // Nothing could be opened: what the page says is all of it.
                VStack(spacing: 14) {
                    ForEach(Array(page.banners.enumerated()), id: \.offset) { _, banner in
                        CentreNote(
                            symbol: BannerRow.symbol(banner), text: ChatWords.reviewBanner(banner),
                            action: ChatWords.reviewBannerAction(banner), act: { desk.press(page.refresh) })
                    }
                }
                .padding(24)
            }
        } else if chat.review.isEmpty, let empty = page.empty {
            CentreNote(
                symbol: empty == .nothing ? .circleCheck : .diff, text: ChatWords.reviewEmpty(empty),
                action: empty == .nothingSince ? ChatWords.reviewView(.all) : nil,
                act: { desk.act(.review(chat.id, .view(.all))) })
                .padding(24)
        } else {
            ReviewRows(feed: kept.feed, chat: chat.id, rows: chat.review, page: page)
                .focusedValue(\.keepsAnswerKeys, true)
        }
    }
}

/// What a review tab keeps of its own while it is on screen: its list,
/// laid out and scrolled, and which file that list is at.
@MainActor
final class ReviewKept {
    let following = FollowedFile()
    private(set) lazy var feed: ReviewFeedView = {
        let feed = ReviewFeedView()
        feed.following = following
        return feed
    }()
}

/// A round that was sent, in the review's place: each comment it sent under
/// its file with the code it was written on, or the text the agent read
/// when that is all there is, and the way on to the review as it is now.
private struct RoundPane: View {
    let round: ReviewRoundView
    let rows: [ReviewRow]

    var body: some View {
        VStack(spacing: 0) {
            WindowBar(leading: 12) {
                Icon(.messageSquareText, size: 15).foregroundStyle(Palette.textSecondary)
                Text(ChatWords.reviewRound(round.number)).font(.ui(.body, weight: .medium))
                Spacer(minLength: 6)
                ActButton(ChatWords.reviewOpenReview, round.toReview)
                    .buttonStyle(PillButtonStyle(small: true))
                    .help("Show the agent’s changes as they are now")
            }
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder private var content: some View {
        if round.opening {
            VStack(spacing: 10) {
                ProgressView().controlSize(.small)
                Text(ChatWords.reviewOpening).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            }
        } else if let why = round.why {
            RoundText(
                instead: why == .unreachable ? ChatWords.reviewRoundUnreachable : ChatWords.reviewRoundGone,
                text: round.text ?? "")
        } else {
            RoundRows(banners: round.banners, rows: rows)
        }
    }
}

/// The lines a change added and took away.
struct Counts: View {
    let changed: LinesChanged

    var body: some View {
        HStack(spacing: 5) {
            if changed.added > 0 { Text("+\(changed.added)").foregroundStyle(Palette.added) }
            if changed.removed > 0 { Text("−\(changed.removed)").foregroundStyle(Palette.removed) }
        }
        .font(.ui(.meta).monospacedDigit())
        .lineLimit(1)
        .fixedSize()
    }
}

/// A list over the pane it is of, where there is no room for it beside:
/// gone with a click anywhere else, or Escape.
struct FloatingList<Content: View>: View {
    /// How tall it would be with nothing in the way.
    let height: CGFloat
    let close: @MainActor () -> Void
    @ViewBuilder let content: Content

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
        ZStack(alignment: .topTrailing) {
            Color.clear.contentShape(Rectangle()).onTapGesture(perform: close)
            content
                .frame(width: 284)
                .frame(maxHeight: height)
                .background(shape.fill(Palette.card))
                .clipShape(shape)
                .overlay(shape.strokeBorder(Palette.line))
                .elevation(.floating)
                .padding(.top, 8)
                .padding(.trailing, 10)
                .padding(.bottom, 12)
            Button("Close", action: close)
                .keyboardShortcut(.cancelAction)
                .hidden()
        }
    }
}

/// What can be done with what is picked or waiting, over the foot of a
/// page of code.
struct BottomBar<Buttons: View>: View {
    let words: String
    @ViewBuilder let buttons: Buttons

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
        HStack(spacing: 6) {
            Text(words)
                .font(.ui(.body).monospacedDigit())
                .foregroundStyle(Palette.textSecondary)
                .padding(.horizontal, 8)
            buttons
        }
        .padding(6)
        .background(shape.fill(Palette.card))
        .overlay(shape.strokeBorder(Palette.line))
        .elevation(.floating)
        .fixedSize()
        .padding(.bottom, 16)
    }
}

/// "All changes ⌄": the view shown, and a menu of the views where a round
/// has been sent; with only one, what it compares against ("Since main").
private struct ViewSwitch: View {
    let header: ReviewHeader
    let show: (ReviewView) -> Void

    var body: some View {
        let label = HStack(spacing: 4) {
            Text(header.views.count > 1 ? ChatWords.reviewView(header.view) : ChatWords.reviewAgainst(header))
                .font(.ui(.body, weight: .medium))
                .lineLimit(1)
            if header.views.count > 1 {
                Icon(.chevronDown, size: 11).foregroundStyle(Palette.textTertiary)
            }
        }
        .padding(.horizontal, 6)
        .frame(height: 28)
        if header.views.count > 1 {
            Menu {
                ForEach(header.views, id: \.view) { tab in
                    Toggle(isOn: Binding(get: { tab.view == header.view }, set: { _ in show(tab.view) })) {
                        Text(ChatWords.reviewView(tab.view))
                        Text(ChatWords.files(Int(tab.files)))
                    }
                }
            } label: {
                label
            }
            .menuStyle(.button)
            .buttonStyle(HoverButtonStyle())
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Switch between all changes and what changed since your last review")
        } else {
            label
        }
    }
}

/// Something the page says above the files, with what can be done about
/// it.
private struct BannerRow: View {
    let banner: ReviewBanner
    let act: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(Self.symbol(banner), size: 13).foregroundStyle(tone)
            Text(ChatWords.reviewBanner(banner))
                .foregroundStyle(Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 6)
            if let action = ChatWords.reviewBannerAction(banner) {
                Button(action, action: act).buttonStyle(PillButtonStyle(small: true))
            }
        }
        .font(.ui(.meta))
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.inset)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    /// Failure in red; everything else is news, not alarm.
    private var tone: Color {
        if case .snapshotFailed = banner { return Palette.failure }
        return Palette.textSecondary
    }

    static func symbol(_ banner: ReviewBanner) -> AmuxIcon {
        switch banner {
        case .changedSinceYouStarted, .changedSince: .refreshCw
        case .movedDrafts: .cornerDownRight
        case .mergeUnderway: .gitBranch
        case .roundGone: .triangleAlert
        case .snapshotFailed: .circleAlert
        case .unreachable: .offline
        case .notARepository: .folder
        }
    }
}

/// A page with nothing in it, said in its middle, with what to do next.
private struct CentreNote: View {
    let symbol: AmuxIcon
    let text: String
    var action: String?
    var act: () -> Void = {}

    var body: some View {
        VStack(spacing: 10) {
            Icon(symbol, size: 22).foregroundStyle(Palette.textTertiary)
            Text(text)
                .font(.ui(.body))
                .foregroundStyle(Palette.textSecondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 320)
                .fixedSize(horizontal: false, vertical: true)
            if let action {
                Button(action, action: act).buttonStyle(PillButtonStyle(small: true))
            }
        }
    }
}

/// Over the earlier comments when nothing changed since the last review.
struct NothingSince: View {
    let all: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text(ChatWords.reviewEmpty(.nothingSince)).foregroundStyle(Palette.textSecondary)
            Spacer(minLength: 6)
            Button(ChatWords.reviewView(.all), action: all).buttonStyle(PillButtonStyle(small: true))
        }
        .font(.ui(.meta))
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }
}

/// Rows of a change drawn as the page draws them, to read only: the code a
/// comment was written on, and the changes a round sent.
struct PaintedRows: NSViewRepresentable {
    let rows: [ReviewRow]
    /// Stands on a card, whose ground shows between the lines.
    var ground = Palette.nsContent
    @AppStorage(CodeSize.key) private var size = CodeSize.usual

    init(_ rows: [ReviewRow]) { self.rows = rows }

    init(code: [ReviewCodeLine], ground: NSColor) {
        rows = code.enumerated().map { ReviewRow(key: "\($0)", of: .line($1)) }
        self.ground = ground
    }

    func makeNSView(context: Context) -> PaintedRowsView { PaintedRowsView() }

    func updateNSView(_ view: PaintedRowsView, context: Context) {
        view.show(rows, size: CGFloat(CodeSize.clamped(size)), ground: ground)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: PaintedRowsView, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite else { return nil }
        return CGSize(width: width, height: nsView.height(width: width))
    }
}

final class PaintedRowsView: NSView {
    private var rows: [ReviewRow] = []
    private var size: CGFloat = 0
    private var ground = Palette.nsContent
    private let lines = ReviewLineCache()
    private var index = ReviewSectionIndex(bottomPadding: 0)
    private var painter: ReviewPainter?
    private var painted: CGFloat = 0

    override var isFlipped: Bool { true }

    func show(_ rows: [ReviewRow], size: CGFloat, ground: NSColor) {
        guard self.rows != rows || self.size != size else { return }
        self.rows = rows
        self.size = size
        self.ground = ground
        painter = nil
        lines.clear()
        invalidateIntrinsicContentSize()
        needsDisplay = true
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        painter = nil
        needsDisplay = true
    }

    func height(width: CGFloat) -> CGFloat {
        lay(width)
        return index.totalHeight
    }

    private func lay(_ width: CGFloat) {
        guard painter == nil || painted != width else { return }
        painted = width
        let digits = rows.reduce(0) { most, row in
            if case .line(let line) = row.of { max(most, String(line.newLine ?? line.oldLine ?? 0).count) } else { most }
        }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            painter = .mac(
                width: width, size: size, digits: digits,
                dark: effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua, lines: lines)
        }
        index.sync(
            sections: [ReviewSectionInput(path: "", revision: 0, rowOffset: 0, rows: rows)], forceRebuildAll: true
        ) { [painter] row, measured, dropping in
            painter?.height(of: row, measured: measured, dropping: dropping, unmeasured: 0) ?? 0
        }
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(
            rows.compactMap { if case .line(let line) = $0.of { line.text } else { nil } }.joined(separator: "\n"))
    }

    override func draw(_ dirty: NSRect) {
        lay(bounds.width)
        guard let painter, let context = NSGraphicsContext.current?.cgContext else { return }
        index.forEachVisibleItem(in: dirty.minY, maxY: dirty.maxY, width: bounds.width) { item, frame in
            guard case .row(_, _, _, let row) = item else { return }
            switch row.of {
            case .line(let line):
                painter.draw(line, key: row.key, revision: 0, dropping: 0, in: frame, picked: false, context)
            case .break(let gap):
                let face = ReviewBreakFace(
                    gap, width: frame.width, height: frame.height, faces: painter.faces, metrics: painter.metrics,
                    compact: false)
                painter.draw(gap, face: face, in: frame, hovered: nil, context)
            case .noLines(_, let why): painter.note(ChatWords.reviewNoLines(why), in: frame, inset: 14, context)
            case .file, .loading, .comment: break
            }
        }
    }
}

/// A comment where the page places it: whether it is a draft or which
/// round sent it, where it sits when not under its lines, the code it was
/// written on when that is not drawn above it, and its words. An outdated
/// one is folded to a line until opened. Under the pointer it offers to
/// edit or delete it, where it can be changed.
struct CommentCard: View {
    let comment: ReviewCommentRow
    var toggle: () -> Void = {}
    var edit: (() -> Void)?
    var delete: (() -> Void)?
    @State private var hovering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            heading
            if !comment.folded {
                if !comment.scope.isEmpty {
                    Text(comment.scope.joined(separator: " › "))
                        .font(.mono(.caption))
                        .foregroundStyle(Palette.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.head)
                }
                if !comment.snippet.isEmpty { snippet }
                Text(comment.text)
                    .font(.ui(.body))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Palette.raised))
        .overlay(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).strokeBorder(Palette.line))
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .onHover { hovering = $0 }
    }

    /// "Draft", "Sent in round 1 · Outdated", with the folded words after
    /// it and the actions under the pointer.
    private var heading: some View {
        HStack(spacing: 6) {
            if comment.at == .outdated {
                Button(action: toggle) {
                    Icon(comment.folded ? .chevronRight : .chevronDown, size: 11)
                        .foregroundStyle(Palette.textTertiary)
                        .frame(width: 12)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(comment.folded ? "Show the comment" : "Fold the comment")
            }
            Icon(.messageSquareText, size: 13)
                .foregroundStyle(comment.state == .draft ? Palette.accent : Palette.textTertiary)
            Text(words)
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .layoutPriority(1)
            if comment.folded {
                Text(comment.text).foregroundStyle(Palette.textTertiary).lineLimit(1)
            }
            Spacer(minLength: 4)
            if hovering, let edit {
                Button(action: edit) { Icon(.pencil, size: 12) }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.textSecondary)
                    .help("Edit")
            }
            if hovering, let delete {
                Button(action: delete) { Icon(.trash, size: 12) }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.textSecondary)
                    .help("Delete")
            }
        }
        .font(.ui(.meta))
        .contentShape(Rectangle())
        .onTapGesture { if comment.at == .outdated { toggle() } }
    }

    private var words: String {
        var parts = [ChatWords.reviewCommentState(comment.state)]
        if let at = ChatWords.reviewCommentAt(comment.at) { parts.append(at) }
        if case .lines(let start, let end) = comment.at, !comment.snippet.isEmpty {
            parts.append(ChatWords.reviewLines(start: start, end: end))
        }
        if comment.changedNear { parts.append(ChatWords.reviewChangedNear) }
        return parts.joined(separator: " · ")
    }

    private var snippet: some View {
        PaintedRows(code: comment.snippet, ground: Palette.nsInset)
            .padding(.vertical, 4)
            .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Palette.inset))
            .clipShape(RoundedRectangle(cornerRadius: Radius.well, style: .continuous))
    }
}

/// Where a comment is written, as the core has it: what it is on and what
/// became of it meanwhile, a field that grows with it (Return saves,
/// Shift-Return starts a line, Escape cancels), and Delete, Cancel and Save.
/// Its words are the core's, which every device writing the same review
/// shares.
struct CommentWriter: View {
    let chat: ChatId
    let writing: ReviewWritingView
    @Environment(\.desk) private var desk
    @FocusState private var focused: Bool
    @State private var text = ""
    @State private var rev: UInt64?
    @State private var selection: TextSelection?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let note = Self.note(writing) {
                Text(note)
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if writing.at == .changed, !writing.code.isEmpty {
                PaintedRows(code: writing.code, ground: Palette.nsInset)
                    .padding(.vertical, 4)
                    .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Palette.inset))
                    .clipShape(RoundedRectangle(cornerRadius: Radius.well, style: .continuous))
            }
            TextField(
                ChatWords.reviewCommentOn(start: writing.first ?? 0, end: writing.last ?? 0), text: $text,
                selection: $selection, axis: .vertical
            )
            .textFieldStyle(.plain)
            .lineLimit(1...8)
            .focused($focused)
            .keysTarget(.field(.reviewComment(chat)), focused: $focused)
            .onKeyPress(.return, phases: .down) { press in
                if press.modifiers.contains(.shift) || press.modifiers.contains(.option) {
                    text.insertLine(at: &selection)
                } else {
                    desk.press(writing.save)
                }
                return .handled
            }
            .onKeyPress(.escape) {
                desk.press(writing.cancel)
                return .handled
            }
            if let failed = writing.failed {
                Text(RenameSheet.words(failed))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.failure)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                ActButton("Delete", writing.delete).buttonStyle(PillButtonStyle(small: true))
                Spacer()
                ActButton("Cancel", writing.cancel).buttonStyle(PillButtonStyle(small: true))
                ActButton(writing.of == .new ? "Comment" : "Save", writing.save)
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
            }
        }
        .font(.ui(.body))
        .padding(10)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.accent))
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .onChange(of: writing.field.rev, initial: true) { _, now in
            guard now != rev else { return }
            rev = now
            text = writing.field.words.text
        }
        .onChange(of: text) { _, now in
            guard let rev, now != writing.field.words.text else { return }
            desk.act(
                fieldTyped(field: .reviewComment(chat), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
        }
        // Taking the keyboard selects all of a field's words, and what is
        // typed next would replace a comment come back to.
        .onChange(of: focused) {
            if focused { selection = TextSelection(insertionPoint: text.endIndex) }
        }
    }

    /// What became of the comment while it was being written, and where its
    /// lines are.
    static func note(_ writing: ReviewWritingView) -> String? {
        var said: [String] = []
        switch writing.of {
        case .new, .draft: break
        case .sent(let round): said.append("Sent in round \(round): the agent has the words as they were.")
        case .sentMeanwhile(let round):
            said.append("Sent in round \(round) while you changed it: these words are saved as a comment of their own.")
        case .deleted: said.append("Deleted while you changed it: saving puts it back.")
        }
        switch writing.at {
        case .lines: break
        case .hidden: said.append("Its lines aren’t shown just now.")
        case .changed: said.append("Its lines have changed since.")
        }
        if writing.lost {
            said.append("The device no longer has the code this was begun on: refreshing finds its lines again.")
        }
        return said.isEmpty ? nil : said.joined(separator: " ")
    }
}

/// The round a review sent into the chat closed, as a sheet over the
/// window from its chip: each comment it sent under its file, with the
/// code it was written on as stored with it, read from the agent's host.
/// When the host no longer holds the round, as after starting over, it
/// shows the text the agent read. The review as it is now is one click
/// away.
public struct ReviewRoundSheet: View {
    /// The round the chip expected; the host's own number once read.
    let round: UInt32
    /// What the agent read.
    let text: String
    let read: @MainActor () async -> ReviewPage?
    let openReview: @MainActor () -> Void
    let close: @MainActor () -> Void
    @State private var asked: Bool
    @State private var page: ReviewPage?

    public init(
        round: UInt32, text: String, page: ReviewPage? = nil, read: @escaping @MainActor () async -> ReviewPage?,
        openReview: @escaping @MainActor () -> Void, close: @escaping @MainActor () -> Void
    ) {
        self.round = round
        self.text = text
        self.read = read
        self.openReview = openReview
        self.close = close
        _page = State(initialValue: page)
        _asked = State(initialValue: page != nil)
    }

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Icon(.messageSquareText, size: 16).foregroundStyle(Palette.textSecondary)
                Text(ChatWords.reviewRound(number)).font(.ui(.title, weight: .semibold))
                Spacer()
            }
            .padding(.horizontal, 20)
            .frame(height: 52)
            .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
            HStack(spacing: 8) {
                Spacer()
                if asked {
                    Button(ChatWords.reviewOpenReview) {
                        close()
                        openReview()
                    }
                    .buttonStyle(PillButtonStyle())
                    .help("Show the agent’s changes as they are now")
                }
                Button("Done", action: close)
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            }
            .padding(16)
            .overlay(alignment: .top) { Rectangle().fill(Palette.line).frame(height: 1) }
        }
        .frame(width: 520, height: 560)
        .background(Palette.content)
        .onExitCommand(perform: close)
        .task {
            guard !asked else { return }
            page = await read()
            asked = true
        }
    }

    /// "Round 2", as the agent's host numbered it when the message arrived.
    private var number: UInt32 {
        page?.rows.lazy.compactMap { row -> UInt32? in
            if case .comment(let comment) = row.of, case .sent(let round) = comment.state { return round }
            return nil
        }.first ?? round
    }

    /// Why the sheet shows the text the agent read rather than the round:
    /// the host holds none of it, or cannot be reached and none of it was
    /// loaded. Nil while it shows the round.
    private var instead: String? {
        guard let page else { return ChatWords.reviewRoundGone }
        let unloaded = page.header == nil && page.banners.contains(.unreachable)
        return unloaded ? ChatWords.reviewRoundUnreachable : nil
    }

    @ViewBuilder private var content: some View {
        if !asked {
            VStack(spacing: 10) {
                ProgressView().controlSize(.small)
                Text(ChatWords.reviewOpening).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            }
        } else if let page, instead == nil {
            RoundRows(banners: page.banners, rows: page.rows)
        } else {
            RoundText(instead: instead ?? ChatWords.reviewRoundGone, text: text)
        }
    }
}

/// A round's comments, each under its file with the code it was written on.
struct RoundRows: View {
    let banners: [ReviewBanner]
    let rows: [ReviewRow]

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                ForEach(Array(banners.enumerated()), id: \.offset) { _, banner in
                    BannerRow(banner: banner, act: {})
                }
                ForEach(RoundFile.of(rows)) { file in
                    Section {
                        ForEach(Array(file.parts.enumerated()), id: \.offset) { _, part in
                            switch part {
                            case .comment(let comment): CommentCard(comment: comment)
                            case .code(let rows): PaintedRows(rows)
                            }
                        }
                    } header: {
                        if let head = file.head {
                            HStack(spacing: 6) {
                                FileName(path: head.path, from: head.oldPath).layoutPriority(1)
                                if !head.inChange {
                                    Text(ChatWords.reviewOutsideChange)
                                        .foregroundStyle(Palette.textTertiary)
                                        .lineLimit(1)
                                }
                                Spacer(minLength: 6)
                            }
                            .font(.ui(.meta))
                            .padding(.horizontal, 12)
                            .frame(height: 34)
                            .background(Palette.content)
                            .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
                        }
                    }
                }
            }
            .padding(.bottom, 12)
        }
    }
}

/// The text the agent read of a round, and why it is shown in place of the
/// round.
struct RoundText: View {
    let instead: String
    let text: String

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                Text(instead)
                    .font(.ui(.body))
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                Text(text)
                    .font(.mono(.small))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(20)
        }
    }
}

/// A file of a round that was sent: its head, then its changes with the
/// comments between them.
struct RoundFile: Identifiable {
    enum Part: Equatable {
        case comment(ReviewCommentRow)
        case code([ReviewRow])
    }

    let id: String
    /// None for rows before the first file.
    let head: ReviewFileHead?
    private(set) var parts: [Part] = []

    static func of(_ rows: [ReviewRow]) -> [RoundFile] {
        var files: [RoundFile] = []
        for row in rows {
            if case .file(let head) = row.of {
                files.append(RoundFile(id: row.key, head: head))
                continue
            }
            if files.isEmpty { files.append(RoundFile(id: "", head: nil)) }
            files[files.count - 1].add(row)
        }
        return files
    }

    private mutating func add(_ row: ReviewRow) {
        if case .comment(let comment) = row.of {
            parts.append(.comment(comment))
        } else if case .code(let rows)? = parts.last {
            parts[parts.count - 1] = .code(rows + [row])
        } else {
            parts.append(.code([row]))
        }
    }
}

/// A file's name in the text colour after its folder in a quieter one, so
/// the eye finds the file; its old path first when it moved.
struct FileName: View {
    let path: String
    let from: String?

    var body: some View {
        let folder = (path as NSString).deletingLastPathComponent
        let name = (path as NSString).lastPathComponent
        (Text(from.map { "\($0) → " } ?? "").foregroundStyle(Palette.textTertiary)
            + Text(folder.isEmpty ? "" : folder + "/").foregroundStyle(Palette.textTertiary)
            + Text(name).foregroundStyle(.primary).fontWeight(.medium))
            .font(.ui(.meta))
            .lineLimit(1)
            .truncationMode(.head)
    }
}
