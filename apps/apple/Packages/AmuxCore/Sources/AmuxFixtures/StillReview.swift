import AmuxAppCore
import AmuxValues
import AmuxWords
import Foundation

/// A review that holds still, for the storybooks, the catalogue and the
/// client tests: each file's change written as it reads, and the page the
/// shared view would make of it, coloured as that view colours.
///
/// A change is written a line at a time, by its first character:
///
///     @ 38 38                the numbers the next line has on each side
///     # async fn cut | impl Link   the definition the lines from here sit in
///     ~ 37 fn 88             37 lines hidden, offering the 88 of a function
///      code                  kept
///     +code  -code           put in, taken out; ⟦words⟧ are what changed in it
///     ! draft id | words     a comment on the line before
///     ! 1 id | words         one sent in that round
public struct StillReview {
    public struct File {
        public var path: String
        public var patch: String
        public var status = FileStatus.modified
        public var oldPath: String?
        public var flags: [ReviewFileFlag] = []
        public var counts: (added: UInt32, removed: UInt32)?
        public var read = false
        public var folded: Bool?
        public var opened = false
        public var changedSinceLast = false
        /// What stands where its lines would.
        public var noLines: ReviewNoLines?
        public var loading = false

        public init(_ path: String, _ patch: String = "") {
            self.path = path
            self.patch = patch
        }

        public func with(_ change: (inout File) -> Void) -> File {
            var file = self
            change(&file)
            return file
        }
    }

    public static let base = "a41f2b7e9013"
    public static let snapshot = "5e1d0c94b2a7"
    public static let lastRound = "c03b9e2d17f4"

    public static func page(
        _ files: [File], view: ReviewView = .all, rounds: UInt32 = 0, sinceFiles: UInt32 = 0, allFiles: UInt32? = nil,
        at: String = snapshot, banners: [ReviewBanner] = [], empty: ReviewEmpty? = nil, opening: Bool = false
    ) -> ReviewPage {
        let made = files.map { rows($0, view: view) }
        let heads = made.compactMap { rows -> ReviewFileHead? in
            if case .file(let head)? = rows.first?.of { head } else { nil }
        }
        let comments = made.joined().compactMap { row -> ReviewCommentRow? in
            if case .comment(let comment) = row.of { comment } else { nil }
        }
        let drafts = UInt32(comments.filter { $0.state == .draft }.count)
        let header = ReviewHeader(
            baseBranch: "main", baseCommit: base, snapshot: at, view: view,
            comparedWith: view == .all ? base : lastRound, comparedBase: view == .all ? "" : base,
            views: [ReviewViewTab(view: .all, files: allFiles ?? UInt32(files.count))]
                + (rounds > 0 ? [ReviewViewTab(view: .sinceLast, files: sinceFiles)] : []),
            rounds: rounds, files: UInt32(files.count), added: heads.reduce(0) { $0 + $1.added },
            removed: heads.reduce(0) { $0 + $1.removed }, read: UInt32(heads.filter(\.read).count), drafts: drafts,
            sent: UInt32(comments.count) - drafts, discardDrafts: drafts > 0, startOver: true)
        return ReviewPage(
            header: opening ? nil : header, banners: banners, rows: Array(made.joined()), empty: empty, toFetch: [],
            opening: opening)
    }

    /// The head and rows of one file.
    private static func rows(_ file: File, view: ReviewView) -> [ReviewRow] {
        let path = file.path
        var rows: [ReviewRow] = []
        var outline: [ReviewOutlineEntry] = []
        var scopes: [CodeScope] = []
        var old: UInt32 = 1, new: UInt32 = 1
        var added: UInt32 = 0, removed: UInt32 = 0, comments: UInt32 = 0
        var entry: Int?
        let folded = file.folded ?? file.read

        for written in file.patch.split(separator: "\n", omittingEmptySubsequences: false) where !written.isEmpty {
            let rest = String(written.dropFirst())
            switch written.first {
            case "@":
                let numbers = rest.split(separator: " ").compactMap { UInt32($0) }
                (old, new) = (numbers[0], numbers[1])
            case "#":
                let parts = rest.components(separatedBy: " | ").map { $0.trimmingCharacters(in: .whitespaces) }
                let labels = parts.dropFirst() + [parts[0]].filter { !$0.isEmpty }
                scopes.append(CodeScope(line: new, labels: Array(labels)))
                entry = nil
            case "~":
                let words = rest.split(separator: " ")
                let hidden = UInt32(words[0])!
                let (first, last) = (new, new + hidden - 1)
                // The lines after it are in what the next mark names.
                var offered = ReviewBreak(
                    path: path, hidden: hidden, scope: scopes.last?.labels ?? [], all: nil, whole: nil, up: nil, down: nil,
                    loading: false)
                let end = words.last == "end"
                let hold = "l/\(path)/\(end ? old - 1 : old + hidden)/\(end ? new - 1 : last + 1)"
                if hidden <= 20 {
                    offered.all = ReviewLines(start: first, end: last, hold: hold)
                } else {
                    if words.count > 2, let count = UInt32(words[2]) {
                        offered.whole = ReviewWhole(
                            lines: ReviewLines(start: first, end: last, hold: hold),
                            of: words[1] == "type" ? .type : .function, count: count)
                    }
                    if !end { offered.up = ReviewLines(start: last - 19, end: last, hold: hold) }
                    if first > 1 {
                        offered.down = ReviewLines(
                            start: first, end: first + 19, hold: "l/\(path)/\(old - 1)/\(first - 1)")
                    }
                }
                rows.append(ReviewRow(key: "b/\(path)/\(first)", of: .break(offered)))
                old += hidden
                new += hidden
            case "!":
                let parts = rest.components(separatedBy: " | ")
                let names = parts[0].split(separator: " ")
                guard case .line(var line)? = rows.last?.of else { continue }
                line.commented = true
                rows[rows.count - 1].of = .line(line)
                let at = line.newLine ?? line.oldLine ?? 1
                comments += 1
                rows.append(comment(
                    String(names[1]), path, parts[1], names[0] == "draft" ? .draft : .sent(round: UInt32(names[0])!),
                    .lines(start: at, end: at)))
            default:
                let kind: LineKind = written.first == "+" ? .added : written.first == "-" ? .removed : .context
                let (text, changed) = marked(rest)
                var line = ReviewCodeLine(
                    path: path, kind: kind, oldLine: kind == .added ? nil : old, newLine: kind == .removed ? nil : new,
                    text: text, runs: changed, commented: false, extra: false,
                    scope: scopes.isEmpty ? nil : UInt32(scopes.count - 1))
                line.runs = changed
                let key = "l/\(path)/\(line.oldLine ?? 0)/\(line.newLine ?? 0)"
                if kind != .context {
                    if kind == .added { added += 1 } else { removed += 1 }
                    if entry == nil, let labels = scopes.last?.labels, let label = labels.last {
                        entry = outline.count
                        let words = label.split(separator: " ")
                        outline.append(ReviewOutlineEntry(
                            word: words.dropLast().joined(separator: " "), name: String(words.last!), scope: labels, added: 0,
                            removed: 0, gone: false, target: key))
                    }
                    if let entry {
                        if kind == .added { outline[entry].added += 1 } else { outline[entry].removed += 1 }
                    }
                }
                rows.append(ReviewRow(key: key, of: .line(line)))
                if kind != .added { old += 1 }
                if kind != .removed { new += 1 }
            }
        }

        colour(&rows, path: path)
        let head = ReviewFileHead(
            path: path, oldPath: file.oldPath, status: file.status, added: file.counts?.added ?? added,
            removed: file.counts?.removed ?? removed, binary: file.noLines == .binary,
            language: "", flags: file.flags, folded: folded, read: file.read, opened: file.opened,
            changedSinceLast: file.changedSinceLast, inChange: true, comments: comments, outline: outline, scopes: scopes)
        let top = ReviewRow(key: "f/\(path)", of: .file(head))
        if folded { return [top] }
        if file.loading { return [top, ReviewRow(key: "w/\(path)", of: .loading(path: path))] }
        if let why = file.noLines { return [top, ReviewRow(key: "n/\(path)", of: .noLines(path: path, why: why))] }
        return [top] + rows
    }

    public static func comment(
        _ id: String, _ path: String, _ words: String, _ state: ReviewCommentState, _ at: ReviewCommentAt,
        changedNear: Bool = false, scope: [String] = [], snippet: [ReviewCodeLine] = [], folded: Bool = false
    ) -> ReviewRow {
        ReviewRow(
            key: "c/\(id)",
            of: .comment(ReviewCommentRow(
                id: Array(id.utf8), path: path, text: words, state: state, at: at, changedNear: changedNear, scope: scope,
                snippet: snippet, folded: folded)))
    }

    /// The line without its marks, and the runs the marks make of it.
    private static func marked(_ written: String) -> (String, [ReviewRun]) {
        var text = "", runs: [ReviewRun] = []
        var changed = false
        for piece in written.split(separator: /[⟦⟧]/, omittingEmptySubsequences: false) {
            if !piece.isEmpty { runs.append(ReviewRun(len: UInt32(piece.utf8.count), kind: .plain, changed: changed)) }
            text += piece
            changed.toggle()
        }
        return (text, runs)
    }

    /// Colours each side of a file's change as the file it is from, the way
    /// the shared view does, keeping what changed in each line.
    private static func colour(_ rows: inout [ReviewRow], path: String) {
        for side in [LineKind.removed, .added] {
            let at = rows.indices.filter {
                if case .line(let line) = rows[$0].of { line.kind == side || line.kind == .context } else { false }
            }
            let texts = at.map { index -> String in
                if case .line(let line) = rows[index].of { line.text } else { "" }
            }
            let runs = highlightFile(path: path, text: texts.joined(separator: "\n")).runs(texts)
            for (index, kinds) in zip(at, runs) {
                guard case .line(var line) = rows[index].of else { continue }
                line.runs = meet(line.runs, kinds)
                rows[index].of = .line(line)
            }
        }
    }

    /// The runs where both the change and the colour hold.
    private static func meet(_ changed: [ReviewRun], _ kinds: [CodeRun]) -> [ReviewRun] {
        var out: [ReviewRun] = []
        var changed = changed[...]
        for kind in kinds {
            var left = UInt32(kind.text.utf8.count)
            while left > 0, let next = changed.first {
                let take = min(left, next.len)
                out.append(ReviewRun(len: take, kind: kind.kind, changed: next.changed))
                left -= take
                changed = changed.dropFirst()
                if next.len > take {
                    changed = [ReviewRun(len: next.len - take, kind: .plain, changed: next.changed)] + changed
                }
            }
        }
        return out
    }
}

// MARK: - The relay flake

extension StillReview {
    public static let test = "crates/relay/tests/reconnect.rs"
    public static let link = "crates/relay/src/link.rs"

    /// The relay flake's fix on a first look, everything against main: the
    /// lock file folded, the link's new call, and the test's edit with a
    /// draft on the line that waits for the link to settle.
    public static func flake(
        read: Set<String> = [], banners: [ReviewBanner] = [], drafts: Bool = true
    ) -> ReviewPage {
        page(
            flakeFiles(drafts: drafts).map { file in file.with { $0.read = read.contains(file.path) || file.read } },
            banners: banners)
    }

    public static func flakeFiles(drafts: Bool = true) -> [File] {
        [
            File("Cargo.lock").with {
                $0.counts = (12, 4)
                $0.flags = [.lockfile]
                $0.folded = true
            },
            File("apps/apple/Packages/AmuxCore/Sources/AmuxWords/LinkWords.swift", """
                @ 12 12
                # static func state | enum LinkWords
                     public static func state(_ link: LinkState) -> String {
                         switch link {
                -        case .open: "Connected"
                +        case .⟦settled⟧: "Connected"
                +        case .open: "Connecting…"
                         case .closed: "Offline"
                         }
                     }
                """).with { $0.read = true },
            File("crates/relay/src/greeting.rs").with {
                $0.status = .deleted
                $0.counts = (0, 31)
                $0.folded = true
            },
            File("crates/relay/src/hello.rs", """
                @ 1 1
                # 
                +//! The first words each end of a link says, and the wait for them.
                +
                +use tokio::sync::watch;
                +
                # struct Hello
                +/// Whether the far end has answered.
                +pub struct Hello {
                +    answered: watch::Receiver<bool>,
                +}
                +
                # fn wait | impl Hello
                +impl Hello {
                +    /// Resolves once the relay acknowledged the hello.
                +    pub async fn wait(&self) {
                +        let mut answered = self.answered.clone();
                +        let _ = answered.wait_for(|answered| *answered).await;
                +    }
                +}
                """).with { $0.status = .added },
            File(link, """
                # 
                 use crate::frame::{Frame, Reader, Writer};
                +use crate::hello::Hello;
                 use std::time::Duration;
                # struct Link
                ~ 14
                 pub struct Link {
                     reader: Reader,
                     writer: Writer,
                +    hello: Hello,
                 }
                # async fn settled | impl Link
                ~ 98 fn 24
                     /// Resolves once the relay acknowledged the hello.
                +    pub async fn settled(&self) {
                +        self.hello.wait().await
                +    }
                 
                # async fn reconnected | impl Link
                     /// The link again, once it is back after a cut.
                     pub async fn reconnected(&self) -> Result<Link, LinkError> {
                -        let mut wait = Duration::from_millis(⟦50⟧);
                +        let mut wait = Duration::from_millis(⟦20⟧);
                         loop {
                             match self.dial_again().await {
                -                Ok(link) => return Ok(link),
                +                Ok(link) => {
                +                    link.settled().await;
                +                    return Ok(link);
                +                }
                                 Err(error) if error.is_final() => return Err(error),
                                 Err(_) => tokio::time::sleep(wait).await,
                             }
                             wait = (wait * 2).min(Duration::from_secs(5));
                         }
                     }
                # 
                ~ 143 end
                """),
            File(test, """
                # async fn reconnect_after_cut
                ~ 37 fn 49
                     let relay = Relay::start().await;
                     let link = relay.dial(&host).await?;
                -    // ⟦Give the hello time to land.⟧
                -    tokio::time::sleep(Duration::from_millis(50)).await;
                +    // ⟦Cut only once the relay has acknowledged the hello:⟧
                +    // a slow runner otherwise races the first handshake.
                +    link.settled().await;
                \(drafts ? "! draft draft-settled | Is there a timeout on settled()? A link that never settles would hang the test." : "")
                     relay.cut(&link);
                 
                     let back = link.reconnected().await?;
                # 
                ~ 22 end
                """),
            File("docs/assets/relay-hello.png").with {
                $0.status = .added
                $0.counts = (0, 0)
                $0.noLines = .binary
            },
            File("docs/RELAY.md", """
                @ 41 41
                # A link's life
                 A link is open once its socket is, and nothing is sent on it before the
                -hello is written.
                +hello is ⟦answered: `Link::settled` resolves then, and a test that cuts a link waits for it, so that a slow machine does not cut one that was never whole⟧.
                 
                """),
        ]
    }

    /// The next look, after one round: since the last review the agent put
    /// a timeout round the wait, so the comment sent on that line is
    /// outdated and folded, the one sent on the dial sits with its code as
    /// it was, its code nearby changed, and a new draft is on the new line.
    public static var flakeSince: ReviewPage {
        var page = page(
            [
                File(test, """
                    # async fn reconnect_after_cut
                    ~ 40 fn 49
                         // a slow runner otherwise races the first handshake.
                    -    ⟦link.settled()⟧.await;
                    +    ⟦timeout(SETTLE, link.settled())⟧.await⟦??⟧;
                    ! draft draft-timeout | Good. Say in a comment what SETTLE is sized for.
                         relay.cut(&link);
                     
                         let back = link.reconnected().await?;
                    # 
                    ~ 22 end
                    """).with { $0.changedSinceLast = true },
            ], view: .sinceLast, rounds: 1, sinceFiles: 1, allFiles: 8)
        let scope = ["async fn reconnect_after_cut"]
        page.rows.insert(
            contentsOf: [
                comment(
                    "sent-settled", test, "Is there a timeout on settled()? A link that never settles would hang the test.",
                    .sent(round: 1), .outdated, scope: scope,
                    snippet: snippet("""
                        @ 41 41
                        +    // a slow runner otherwise races the first handshake.
                        +    link.settled().await;
                        """), folded: true),
                comment(
                    "sent-dial", test, "Name the host in the dial, so a failure says which one it was.", .sent(round: 1),
                    .lines(start: 39, end: 39), changedNear: true, scope: scope,
                    snippet: snippet("""
                        @ 37 37
                         async fn reconnect_after_cut() -> Result<()> {
                             let relay = Relay::start().await;
                             let link = relay.dial(&host).await?;
                        """)),
            ], at: 1)
        page.header?.sent = 2
        return page
    }

    /// The first round as its chip in the chat opens it, with the two
    /// comments it sent on the lines they were written on.
    public static var flakeRound: ReviewPage {
        page(
            [
                File(test, """
                    @ 38 38
                    # async fn reconnect_after_cut
                         let relay = Relay::start().await;
                         let link = relay.dial(&host).await?;
                    ! 1 sent-dial | Name the host in the dial, so a failure says which one it was.
                    -    // ⟦Give the hello time to land.⟧
                    -    tokio::time::sleep(Duration::from_millis(50)).await;
                    +    // ⟦Cut only once the relay has acknowledged the hello:⟧
                    +    // a slow runner otherwise races the first handshake.
                    +    link.settled().await;
                    ! 1 sent-settled | Is there a timeout on settled()? A link that never settles would hang the test.
                         relay.cut(&link);
                     
                         let back = link.reconnected().await?;
                    """),
            ], at: lastRound)
    }

    /// Nothing changed, and no comments.
    public static var nothing: ReviewPage { page([], empty: .nothing) }

    public static func snippet(_ patch: String, path: String = test) -> [ReviewCodeLine] {
        rows(File(path, patch), view: .all).compactMap { if case .line(let line) = $0.of { line } else { nil } }
    }

    /// What a search of the page finds: a file and the lines holding the
    /// words, as the shared view lights them.
    public static func found(_ words: String, in page: ReviewPage) -> ReviewFound {
        func lit(_ text: String) -> [FoundRun]? {
            guard let at = text.range(of: words, options: .caseInsensitive) else { return nil }
            return [
                FoundRun(text: String(text[..<at.lowerBound]), lit: false), FoundRun(text: String(text[at]), lit: true),
                FoundRun(text: String(text[at.upperBound...]), lit: false),
            ].filter { !$0.text.isEmpty }
        }
        var found = ReviewFound(files: [], definitions: [], lines: [], count: 0)
        for row in page.rows {
            switch row.of {
            case .file(let head):
                let name = (head.path as NSString).lastPathComponent
                if let runs = lit(name) {
                    found.files.append(ReviewFoundFile(
                        path: head.path, name: runs,
                        folder: [FoundRun(text: (head.path as NSString).deletingLastPathComponent, lit: false)],
                        added: head.added, removed: head.removed))
                }
                for entry in head.outline {
                    guard let runs = lit(entry.name) else { continue }
                    found.definitions.append(ReviewFoundDefinition(
                        path: head.path, word: entry.word, name: runs, gone: entry.gone, added: entry.added,
                        removed: entry.removed, target: entry.target))
                }
            case .line(let line) where line.kind != .context:
                guard let runs = lit(line.text.trimmingCharacters(in: .whitespaces)) else { continue }
                found.lines.append(ReviewFoundLine(path: line.path, added: line.kind == .added, text: runs, target: row.key))
            default: break
            }
        }
        found.count = UInt32(found.files.count + found.definitions.count + found.lines.count)
        return found
    }
}
