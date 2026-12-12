import AmuxValues
import AmuxWords
import Foundation
import Observation

/// One file section of a review page, tracked with a per-file revision so
/// incremental patches only touch the files whose rows actually changed.
public struct ReviewFileSection: Identifiable, Sendable {
    public var id: String { path }
    public let path: String
    public let head: ReviewFileHead
    /// Complete rows for this file, starting with `.file(head)` at local index 0.
    public let rows: [ReviewRow]
    /// Global index of `rows[0]` inside `ReviewPage.rows`.
    public var rowOffset: Int
    /// Incremented only when this file's rows change.
    public let revision: UInt64

    public init(path: String, head: ReviewFileHead, rows: [ReviewRow], rowOffset: Int, revision: UInt64) {
        self.path = path
        self.head = head
        self.rows = rows
        self.rowOffset = rowOffset
        self.revision = revision
    }
}

/// The agent's review page as both Apple apps draw it: the page the shared
/// runtime composes, handed over whole on open/switch and incrementally per
/// file as batches, folds, and edits land, and what the person does on it,
/// sent to the agent's host.
///
/// Nothing here works the page out again. Its rows, banners and header are
/// drawn as handed; what the page still needs is read from its
/// `toFetch` and asked for; and a selection of rows becomes the lines a
/// comment is on through the runtime, which counts the rows of the page it
/// handed over last. A selection is held by its rows' keys, which name a
/// row across compositions, so a page that moves under it keeps it on the
/// same rows or drops it when they go.
///
/// The chat model owns one while its page is open and hands it every page
/// the chat's deltas carry. Each act returns the task that waits on the
/// agent's host, which answers what it came to; a failure the page itself
/// does not say is put into `notice`.
@MainActor
@Observable
public final class ReviewSession {
    /// What the runtime draws before the review's summary arrives: the page
    /// opening, with nothing wrong.
    public static let opening = ReviewPage(
        header: nil, banners: [], rows: [], empty: nil, toFetch: [], opening: true)

    @ObservationIgnored public private(set) var source: ChatSource
    /// The page as the runtime handed it last.
    public private(set) var page: ReviewPage
    /// Structured per-file sections kept in sync with `page.rows`, updated
    /// incrementally in O(F) on per-file patches.
    public private(set) var fileSections: [ReviewFileSection] = []
    /// Monotonically incremented whenever `page` or `fileSections` changes.
    public private(set) var revision: UInt64 = 0
    /// The rows selected, first to last, by index into `page.rows`.
    public private(set) var selected: ClosedRange<Int>?
    /// Where a comment on the selection goes; nil with nothing selected,
    /// and for a selection with no line or across files.
    public private(set) var anchor: ReviewAnchor?
    /// Acts on their way to the agent's host.
    public private(set) var waiting = 0
    /// Why the last act came to nothing, when the page does not say it
    /// itself; cleared by the next act.
    public private(set) var notice: String?
    /// The page was closed: nothing more is asked of the host for it.
    public private(set) var closed = false

    /// Where the selection started and the row it reaches, by key.
    @ObservationIgnored private var from: String?
    @ObservationIgnored private var to: String?
    /// Each row's index in the page, by key; populated lazily only while a
    /// selection is active.
    @ObservationIgnored private var places: [String: Int] = [:]
    @ObservationIgnored private var placesValid = false
    /// Section index by file path for O(1) patch application.
    @ObservationIgnored private var sectionIndexByPath: [String: Int] = [:]
    /// Next per-section revision counter.
    @ObservationIgnored private var nextSectionRevision: UInt64 = 1
    /// The files asked for, each as the comparison (the commits and view) and
    /// path its body is read for, so a page that moves before they land asks
    /// nothing twice.
    /// A fetch that failed stays here until the page is opened again or the
    /// host can be reached again, so a failing host is not asked in a loop.
    @ObservationIgnored private var asked: Set<Asked> = []
    /// Most recent active fetch order (either default `toFetch` or a
    /// viewport-prioritized order) so we never cancel a stream that is already
    /// delivering the visible files next.
    @ObservationIgnored private var activeFetchOrder: [String] = []
    /// The newest act, so a test can wait for its answer rather than guess
    /// how long the host takes.
    @ObservationIgnored private(set) var latest: Task<ReviewOutcome?, Never>?

    /// A page on the review open on `source`'s chat, starting from the page
    /// the runtime holds there, if one is open already.
    public init(source: ChatSource) {
        self.source = source
        page = source.reviewPage() ?? Self.opening
        rebuildSections()
    }

    // MARK: - Reading

    public func isSelected(_ row: Int) -> Bool {
        selected?.contains(row) ?? false
    }

    /// A comment can be written on what is selected.
    public var canComment: Bool { anchor != nil && !closed }

    // MARK: - Following the chat

    /// The page as the runtime handed it now, from the chat's delta. The
    /// selection is kept on its rows, and the files the page still needs
    /// are asked for.
    func apply(_ page: ReviewPage) {
        let unreachable = self.page.banners.contains(.unreachable)
        self.page = page
        rebuildSections()
        placesValid = false
        activeFetchOrder.removeAll()
        revision &+= 1
        // The host answers again: what failed to come from it is asked for
        // once more.
        if unreachable, !page.banners.contains(.unreachable) { asked.removeAll() }
        if from != nil { resolve() }
        fetchWanted()
    }

    /// Applies an incremental per-file patch in-place without deep-comparing
    /// or reallocating untouched file sections.
    func apply(_ patch: ReviewPagePatch) {
        let unreachable = self.page.banners.contains(.unreachable)
        var nextRows = self.page.rows
        // Drop self.page's reference before mutating so `nextRows` stays uniquely
        // referenced whenever no external copy of `page` is retained.
        self.page.rows = []
        if !patch.files.isEmpty {
            var sections = fileSections
            var patched = false
            if patch.files.count == 1, let file = patch.files.first,
               let secIdx = sectionIndexByPath[file.path],
               case .file(let head) = file.rows.first?.of
            {
                let oldSection = sections[secIdx]
                let oldStart = oldSection.rowOffset
                let oldEnd = oldStart + oldSection.rows.count
                let delta = file.rows.count - oldSection.rows.count
                let secRev = nextSectionRevision
                nextSectionRevision &+= 1
                sections[secIdx] = ReviewFileSection(
                    path: file.path, head: head, rows: file.rows, rowOffset: oldStart, revision: secRev)
                if delta != 0, secIdx + 1 < sections.count {
                    for i in (secIdx + 1)..<sections.count {
                        let newOffset = sections[i].rowOffset + delta
                        if !sections[i].head.outline.isEmpty {
                            let shifted = Self.shiftOutline(sections[i], by: delta, newOffset: newOffset)
                            sections[i] = shifted
                        } else {
                            sections[i].rowOffset = newOffset
                        }
                    }
                }
                if oldStart <= oldEnd, oldEnd <= nextRows.count {
                    nextRows.replaceSubrange(oldStart..<oldEnd, with: file.rows)
                    if delta != 0, secIdx + 1 < sections.count {
                        for i in (secIdx + 1)..<sections.count where !sections[i].head.outline.isEmpty {
                            let headAt = sections[i].rowOffset
                            if headAt < nextRows.count, let firstRow = sections[i].rows.first {
                                nextRows[headAt] = firstRow
                            }
                        }
                    }
                    patched = true
                }
            }
            if !patched {
                var byPath: [String: [ReviewRow]] = [:]
                byPath.reserveCapacity(patch.files.count)
                for file in patch.files {
                    byPath[file.path] = file.rows
                }
                var offset = 0
                var totalRows = 0
                for i in sections.indices {
                    let path = sections[i].path
                    if let newRows = byPath[path], case .file(let head) = newRows.first?.of {
                        let secRev = nextSectionRevision
                        nextSectionRevision &+= 1
                        sections[i] = ReviewFileSection(
                            path: path, head: head, rows: newRows, rowOffset: offset, revision: secRev)
                    } else {
                        let delta = offset - sections[i].rowOffset
                        if delta != 0, !sections[i].head.outline.isEmpty {
                            sections[i] = Self.shiftOutline(sections[i], by: delta, newOffset: offset)
                        } else {
                            sections[i].rowOffset = offset
                        }
                    }
                    offset += sections[i].rows.count
                    totalRows = offset
                }
                var rebuilt: [ReviewRow] = []
                rebuilt.reserveCapacity(totalRows)
                for section in sections {
                    rebuilt.append(contentsOf: section.rows)
                }
                nextRows = rebuilt
            }
            fileSections = sections
        }
        self.page = ReviewPage(
            header: patch.header,
            banners: patch.banners,
            rows: nextRows,
            empty: patch.empty,
            toFetch: patch.toFetch,
            opening: patch.opening)
        placesValid = false
        revision &+= 1
        if unreachable, !page.banners.contains(.unreachable) { asked.removeAll() }
        if from != nil { resolve() }
        fetchWanted()
    }

    private static func shiftOutline(
        _ section: ReviewFileSection, by delta: Int, newOffset: Int
    ) -> ReviewFileSection {
        var head = section.head
        head.outline = head.outline.map { entry in
            guard let row = entry.row else { return entry }
            let shifted = Int(row) + delta
            var updated = entry
            updated.row = shifted >= 0 ? UInt32(shifted) : nil
            return updated
        }
        var rows = section.rows
        if !rows.isEmpty {
            rows[0] = ReviewRow(key: rows[0].key, of: .file(head))
        }
        return ReviewFileSection(
            path: section.path, head: head, rows: rows, rowOffset: newOffset, revision: section.revision)
    }

    private func rebuildSections() {
        var sections: [ReviewFileSection] = []
        var byPath: [String: Int] = [:]
        var i = 0
        let count = page.rows.count
        while i < count {
            if case .file(let head) = page.rows[i].of {
                let start = i
                i += 1
                while i < count {
                    if case .file = page.rows[i].of { break }
                    i += 1
                }
                let secRev = nextSectionRevision
                nextSectionRevision &+= 1
                byPath[head.path] = sections.count
                sections.append(ReviewFileSection(
                    path: head.path,
                    head: head,
                    rows: Array(page.rows[start..<i]),
                    rowOffset: start,
                    revision: secRev))
            } else {
                i += 1
            }
        }
        fileSections = sections
        sectionIndexByPath = byPath
    }

    private func ensurePlaces() {
        guard !placesValid else { return }
        places = Dictionary(
            page.rows.enumerated().map { ($1.key, $0) }, uniquingKeysWith: { first, _ in first })
        placesValid = true
    }

    /// Re-prioritizes host file streaming around the currently visible unfetched
    /// file paths (cancelling any previous in-flight background stream so
    /// scrubbing jumps straight to the visible files).
    public func prioritize(_ visiblePaths: [String]) {
        guard !closed, !page.toFetch.isEmpty else { return }
        let wanted = Set(page.toFetch)
        var front: [String] = []
        var seen: Set<String> = []
        for path in visiblePaths where wanted.contains(path) && seen.insert(path).inserted {
            front.append(path)
        }
        guard !front.isEmpty else { return }
        let remainingActive = (activeFetchOrder.isEmpty ? page.toFetch : activeFetchOrder)
            .filter { wanted.contains($0) }
        if remainingActive.prefix(front.count).elementsEqual(front) {
            return
        }
        var ordered = front
        ordered.reserveCapacity(page.toFetch.count)
        for path in page.toFetch where !seen.contains(path) {
            ordered.append(path)
        }
        activeFetchOrder = ordered
        source.prioritizeReviewFiles(ordered)
    }

    // MARK: - Opening

    /// Opens the review at the agent's host for this look: on a new snapshot
    /// when the tree changed and no drafts wait, else on the drafts' own,
    /// which the page says has changed since. `base` picks the branch the
    /// change is counted against anew.
    @discardableResult
    public func open(base: String? = nil) -> Task<ReviewOutcome?, Never>? {
        reopen(base: base, refresh: false)
    }

    /// Takes a new snapshot even with drafts, moving them onto it; the page
    /// says how many moved.
    @discardableResult
    public func refresh() -> Task<ReviewOutcome?, Never>? {
        reopen(base: nil, refresh: true)
    }

    /// The chat the page was opened on before it had opened itself: the
    /// review is read there from now.
    func connect(_ source: ChatSource) {
        self.source = source
        open()
    }

    private func reopen(base: String?, refresh: Bool) -> Task<ReviewOutcome?, Never>? {
        asked.removeAll()
        activeFetchOrder.removeAll()
        return act(changing: false) { await $0.openReview(baseBranch: base, refresh: refresh) }
    }

    // MARK: - Reading more

    /// Asks for every file the page lists as needed and not yet asked for,
    /// in page order, which is reading order: the runtime asks the host in
    /// batches and the page moves as each lands, the first on screen first.
    private func fetchWanted() {
        guard !closed, let header = page.header else { return }
        let keys = page.toFetch
            .map { Asked(from: header.comparedWith, snapshot: header.snapshot, view: header.view, path: $0) }
            .filter { !asked.contains($0) }
        guard !keys.isEmpty else { return }
        asked.formUnion(keys)
        let paths = keys.map(\.path)
        let source = self.source
        let task = Task { [weak self] () -> ReviewOutcome? in
            let outcome = await source.reviewFiles(paths)
            guard let self else { return outcome }
            if outcome == .done {
                // Fetched for whichever view the runtime showed when they
                // were asked, which a choice may have moved since: one a
                // later page still needs is asked for again. The page that
                // says what landed came before this answer, so nothing is
                // asked again for it now.
                self.asked.subtract(keys)
            } else if case .failed = outcome {
                // The host's own words. A host out of reach, or a review
                // that cannot be had, the page's banners say instead.
                self.notice = ChatWords.reviewNotice(outcome)
            }
            return outcome
        }
        latest = task
    }

    /// A file's body as asked for: the comparison it is read for.
    private struct Asked: Hashable {
        var from: String
        var snapshot: String
        var view: ReviewView
        var path: String
    }

    /// Loads the lines one of a gap's asks names; the gap says it is loading
    /// until they arrive.
    @discardableResult
    public func moreContext(_ ask: ReviewContextAsk) -> Task<ReviewOutcome?, Never>? {
        act(changing: false) { await $0.reviewContext(ask) }
    }

    // MARK: - Choosing

    /// Switches to one of the views the header offers.
    public func show(_ view: ReviewView) {
        choose(.view(view))
    }

    /// Folds an open file or opens a folded one.
    public func toggleFile(_ path: String) {
        choose(.toggleFile(path))
    }

    /// Opens a folded outdated comment, or folds it again.
    public func toggleComment(_ id: [UInt8]) {
        choose(.toggleComment(id))
    }

    private func choose(_ choice: ReviewChoice) {
        guard !closed else { return }
        source.chooseInReview(choice)
    }

    // MARK: - Selecting

    /// Starts a selection on one row: a line, or a file's head for a
    /// comment on the whole file.
    public func select(_ row: Int) {
        guard page.rows.indices.contains(row) else { return }
        from = page.rows[row].key
        to = from
        resolve()
    }

    /// Extends the selection to the row reached; across files it holds no
    /// lines, and nothing can be written on it.
    public func extend(to row: Int) {
        guard from != nil, page.rows.indices.contains(row) else { return }
        to = page.rows[row].key
        resolve()
    }

    public func clearSelection() {
        from = nil
        to = nil
        if selected != nil { selected = nil }
        if anchor != nil { anchor = nil }
    }

    /// The selection as indices into the page handed over last, and the
    /// lines the runtime says they are; a row that left the page ends it.
    private func resolve() {
        ensurePlaces()
        guard let from, let to, let first = places[from], let last = places[to] else {
            clearSelection()
            return
        }
        let range = min(first, last)...max(first, last)
        if selected != range { selected = range }
        let anchor = source.reviewAnchor(from: first, to: last)
        if self.anchor != anchor { self.anchor = anchor }
    }

    // MARK: - Commenting

    /// Writes a draft on the selection; once the host has it the selection
    /// ends. Blank words write nothing.
    @discardableResult
    public func comment(_ text: String) -> Task<ReviewOutcome?, Never>? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, let anchor, !closed else { return nil }
        let selection = (from, to)
        return act(done: { [weak self] in
            guard let self, (self.from, self.to) == selection else { return }
            self.clearSelection()
        }) { await $0.editReview([.comment(anchor: anchor, text: text)]) }
    }

    /// New words for a comment, draft or sent; it stays where it was
    /// written. Blank words change nothing.
    @discardableResult
    public func reword(_ id: [UInt8], as text: String) -> Task<ReviewOutcome?, Never>? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        return act { await $0.editReview([.reword(id: id, text: text)]) }
    }

    /// Deletes a comment, draft or sent; the chat keeps a sent one.
    @discardableResult
    public func delete(_ id: [UInt8]) -> Task<ReviewOutcome?, Never>? {
        act { await $0.editReview([.delete(id)]) }
    }

    /// Deletes every draft, leaving what was sent, once the person said so.
    @discardableResult
    public func discardDrafts() -> Task<ReviewOutcome?, Never>? {
        act { await $0.editReview([.discardDrafts]) }
    }

    /// Deletes the review, once the person said so: the next look is a
    /// first look.
    @discardableResult
    public func startOver() -> Task<ReviewOutcome?, Never>? {
        act { await $0.editReview([.startOver]) }
    }

    // MARK: - Closing

    /// The page left the screen: the chat stops following the review for
    /// it. Acts already on their way are answered all the same.
    public func close() {
        guard !closed else { return }
        closed = true
        clearSelection()
        source.closeReview()
    }

    // MARK: - Acting

    /// Starts an act on the agent's host; what it moved arrives in the
    /// chat's deltas before its answer does. An act that changes nothing
    /// says no more of a host out of reach than the page's banner does.
    private func act(
        changing: Bool = true,
        done: (@MainActor () -> Void)? = nil,
        _ body: @escaping @Sendable (ChatSource) async -> ReviewOutcome?
    ) -> Task<ReviewOutcome?, Never>? {
        guard !closed else { return nil }
        notice = nil
        waiting += 1
        let source = self.source
        let task = Task { [weak self] () -> ReviewOutcome? in
            let outcome = await body(source)
            guard let self else { return outcome }
            self.waiting -= 1
            if outcome == .done { done?() }
            if changing || outcome != .unreachable { self.notice = ChatWords.reviewNotice(outcome) }
            return outcome
        }
        latest = task
        return task
    }
}
