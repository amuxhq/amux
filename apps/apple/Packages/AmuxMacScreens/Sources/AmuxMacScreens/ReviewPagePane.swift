import AmuxReview
import AmuxValues
import AmuxWords
import SwiftUI

/// The tool window's Review tab over the agent's review, read and written
/// at the agent's host, drawn as the runtime composed it: what it compares
/// and how much is read in the bar, then each file under a head that stays,
/// with its changes, the lines left out between them, and the comments
/// where they sit. A list of the files and the definitions touched stands
/// beside it where there is room, and floats over it where there is not.
///
/// A click on a line picks it and opens a comment on it; dragging across
/// lines picks them all, within the file it began in, with the page running
/// under a pointer held at its top or bottom edge; Shift-click takes in
/// more. From the keyboard, the arrow keys move a line at a time and Shift
/// with them takes in more, Return opens a comment on what is picked, and
/// Escape steps back out. Every draft written here rides on the chat's next
/// message under the composer's chip.
struct ReviewPagePane: View {
    let review: any ReviewPageSurface
    /// The chat is out of sight, so its composer is asked for from here.
    var writeMessage: (@MainActor () -> Void)?
    @State private var discarding = false
    @State private var startingOver = false
    /// The list has a column of its own wherever there is room for one: the
    /// person's choice, the same in every review.
    @AppStorage("reviewFileColumn") private var column = true
    @State private var roomy = false

    /// The narrowest pane that has room for the list beside the code.
    private static let room: CGFloat = 800

    private var reading: ReviewReading { review.reading }

    var body: some View {
        let header = review.page.header
        let banners = review.page.banners
        let lists = header != nil && !review.page.rows.isEmpty
        VStack(spacing: 0) {
            WindowBar(leading: 8) { bar(header, banners: banners, lists: lists) }
            if header != nil {
                ForEach(Array(banners.enumerated()), id: \.offset) { _, banner in
                    BannerRow(banner: banner, act: { review.refresh() })
                }
            }
            HStack(spacing: 0) {
                content(header, banners: banners)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .overlay(alignment: .topTrailing) { if reading.floating, !roomy, lists { floatingMap } }
                    .overlay(alignment: .bottom) { waiting(header) }
                if column, roomy, lists {
                    Rectangle().fill(Palette.line).frame(width: 1)
                    ReviewMapPane(review: review).frame(width: ReviewMapPane.column - 1)
                }
            }
            if let notice = review.notice {
                Text(notice)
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
            if now { reading.floating = false }
        }
        .onChange(of: reading.finds) { if roomy { column = true } else { reading.floating = true } }
        .focusedSceneValue(\.findInTool, lists ? finds : nil)
        .focusedSceneValue(\.reviewMoves, lists ? moves : nil)
        .confirmationDialog(ChatWords.discardDrafts(header?.drafts ?? 0), isPresented: $discarding) {
            Button("Discard Drafts", role: .destructive) { review.discardDrafts() }
        } message: {
            Text(ChatWords.discardDraftsDetail)
        }
        .confirmationDialog(ChatWords.startOverQuestion, isPresented: $startingOver) {
            Button("Start Over", role: .destructive) { review.startOver() }
        } message: {
            Text(ChatWords.startOverDetail)
        }
    }

    private var finds: @MainActor () -> Void { { reading.find() } }

    private var moves: ReviewMoves {
        ReviewMoves(change: { reading.feed.step(change: $0) }, file: { reading.feed.step(file: $0) })
    }

    // MARK: - The list

    /// The list over the code, gone with a click anywhere else.
    private var floatingMap: some View {
        let map = ReviewMapPane(review: review, ground: Palette.nsCard, went: { reading.floating = false })
        return FloatingList(height: max(map.height, 220), close: { reading.floating = false }) { map }
    }

    // MARK: - The bar

    @ViewBuilder private func bar(_ header: ReviewHeader?, banners: [ReviewBanner], lists: Bool) -> some View {
        if let header {
            ViewSwitch(header: header, show: { review.show($0) })
            Counts(changed: LinesChanged(added: header.added, removed: header.removed))
                .help(ChatWords.reviewCounts(header))
            Spacer(minLength: 6)
            if review.waiting > 0 { ProgressView().controlSize(.mini) }
            if header.files > 0 {
                Text(ChatWords.reviewRead(header))
                    .font(.ui(.meta).monospacedDigit())
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.trailing, 4)
            }
            BarButton(symbol: .refreshCw, help: FilesWords.refresh, size: 14) { review.refresh() }
            if lists {
                let shown = roomy ? column : reading.floating
                BarButton(
                    symbol: .list, help: shown ? "Hide the files" : "Show the files", active: shown, size: 15
                ) { if roomy { column.toggle() } else { reading.floating.toggle() } }
            }
            menu(header)
        } else if !review.page.opening {
            // Nothing could be opened: why, in a word, beside the way to
            // ask again. The note below says it in full.
            Text(Self.unopened(banners))
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .padding(.leading, 6)
            Spacer(minLength: 6)
            if review.waiting > 0 { ProgressView().controlSize(.mini) }
            BarButton(symbol: .refreshCw, help: FilesWords.refresh, size: 14) { review.refresh() }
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

    private func menu(_ header: ReviewHeader) -> some View {
        Menu {
            // Their keys are the menu bar's, whose commands these are.
            Button("Next Change") { reading.feed.step(change: true) }
            Button("Previous Change") { reading.feed.step(change: false) }
            Button("Next File") { reading.feed.step(file: true) }
            Button("Previous File") { reading.feed.step(file: false) }
            Divider()
            Button("Discard Drafts…") { discarding = true }.disabled(!header.discardDrafts)
            Button("Start Over…") { startingOver = true }.disabled(!header.startOver)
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

    /// The comments waiting, and the way to the message that carries them,
    /// while the chat is hidden behind the review.
    @ViewBuilder private func waiting(_ header: ReviewHeader?) -> some View {
        if let writeMessage, let drafts = header?.drafts, drafts > 0, !review.writing {
            BottomBar(words: ChatWords.reviewWaiting(drafts: drafts)) {
                Button(ChatWords.reviewWriteMessage, action: writeMessage)
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
            }
        }
    }

    // MARK: - The page

    @ViewBuilder private func content(_ header: ReviewHeader?, banners: [ReviewBanner]) -> some View {
        if header == nil {
            if review.page.opening {
                VStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text(ChatWords.reviewOpening).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
            } else {
                // Nothing could be opened: what the page says is all of it.
                VStack(spacing: 14) {
                    ForEach(Array(banners.enumerated()), id: \.offset) { _, banner in
                        CentreNote(
                            symbol: BannerRow.symbol(banner), text: ChatWords.reviewBanner(banner),
                            action: ChatWords.reviewBannerAction(banner), act: { review.refresh() })
                    }
                }
                .padding(24)
            }
        } else if review.page.rows.isEmpty, let empty = review.page.empty {
            CentreNote(
                symbol: empty == .nothing ? .circleCheck : .diff, text: ChatWords.reviewEmpty(empty),
                action: empty == .nothingSince ? ChatWords.reviewView(.all) : nil, act: { review.show(.all) })
                .padding(24)
        } else {
            ReviewRows(review: review)
                .focusedValue(\.keepsAnswerKeys, true)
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

/// Preserves in-progress comment edit drafts keyed by comment id so scrolling a
/// hosted `CommentCard` outside the scroll view's overscan area never discards
/// typed text.
@MainActor
@Observable
final class CommentEdits {
    var drafts: [[UInt8]: String] = [:]
}

/// A comment where the page places it: whether it is a draft or which
/// round sent it, where it sits when not under its lines, the code it was
/// written on when that is not drawn above it, and its words. An outdated
/// one is folded to a line until opened. Under the pointer it offers to
/// edit or delete it, where it can be changed.
struct CommentCard: View {
    let comment: ReviewCommentRow
    var edits: CommentEdits? = nil
    var toggle: () -> Void = {}
    var reword: ((String) -> Void)?
    var delete: (() -> Void)?
    @State private var hovering = false
    @State private var localEditing: String?

    private var editingText: String? {
        if let edits { return edits.drafts[comment.id] }
        return localEditing
    }

    private func setEditing(_ value: String?) {
        if let edits {
            edits.drafts[comment.id] = value
        } else {
            localEditing = value
        }
    }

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
                if let editing = editingText {
                    CommentWriter(
                        on: nil, words: Binding(get: { editing }, set: { setEditing($0) }),
                        save: {
                            reword?(editing)
                            setEditing(nil)
                        },
                        cancel: { setEditing(nil) }, framed: false, verb: "Save")
                } else {
                    Text(comment.text)
                        .font(.ui(.body))
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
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
            if hovering, editingText == nil, reword != nil {
                Button { setEditing(comment.text) } label: { Icon(.pencil, size: 12) }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.textSecondary)
                    .help("Edit")
            }
            if hovering, editingText == nil, let delete {
                Button {
                    setEditing(nil)
                    delete()
                } label: { Icon(.trash, size: 12) }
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

/// Where a comment is written: what it is on, a field that grows with it
/// (Return saves, Shift-Return starts a line, Escape steps back), and
/// Cancel and Comment.
struct CommentWriter: View {
    /// "Comment on 2 lines"; nil when editing a comment in place.
    let on: String?
    @Binding var words: String
    let save: () -> Void
    let cancel: () -> Void
    var framed = true
    var verb = "Comment"
    @FocusState private var focused: Bool
    @State private var selection: TextSelection?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            TextField(on ?? "Add a comment", text: $words, selection: $selection, axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(1...8)
                .focused($focused)
                .onKeyPress(.return, phases: .down) { press in
                    if press.modifiers.contains(.shift) || press.modifiers.contains(.option) {
                        words.insertLine(at: &selection)
                    } else if !blank {
                        save()
                    }
                    return .handled
                }
                .onKeyPress(.escape) {
                    cancel()
                    return .handled
                }
            HStack {
                Spacer()
                Button("Cancel", action: cancel).buttonStyle(PillButtonStyle(small: true))
                Button(verb, action: save)
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
                    .disabled(blank)
            }
        }
        .font(.ui(.body))
        .padding(framed ? 10 : 0)
        .background {
            if framed {
                RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card)
            }
        }
        .overlay {
            if framed {
                RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.accent)
            }
        }
        .padding(.horizontal, framed ? 10 : 0)
        .padding(.vertical, framed ? 4 : 0)
        .onAppear { focused = true }
        // Taking the keyboard selects all of a field's words, and what is
        // typed next would replace a comment come back to.
        .onChange(of: focused) {
            if focused { selection = TextSelection(insertionPoint: words.endIndex) }
        }
    }

    private var blank: Bool { words.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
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
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                    ForEach(Array(page.banners.enumerated()), id: \.offset) { _, banner in
                        BannerRow(banner: banner, act: {})
                    }
                    ForEach(RoundFile.of(page.rows)) { file in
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
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text(instead ?? ChatWords.reviewRoundGone)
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
