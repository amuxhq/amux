import AmuxValues
import AmuxWords
import Foundation

/// A device's files that hold still, for the storybooks, the catalogue and
/// the client tests: folders made from a list of paths, a search of them,
/// and the files given. It answers at once, and simply: what the shared
/// view ranks, joins and cuts is tested where it does.
@MainActor
public final class StillLook: FilesSource {
    /// The folder the look starts at, and whether it is a repository's top.
    public let top: String
    public let repository: Bool
    /// Every file, by its path from the top; one ending in "/" is a folder
    /// with nothing in it.
    public var paths: [String]
    public var changed: [String: LinesChanged]
    /// What git ignores, by path from the top.
    public var ignored: Set<String>
    public var pages: [String: FilePage] = [:]
    public var marks: [FileMarks] = []
    public var lately: [String] = []
    /// What is wrong with a folder, by its path from the top: "" for the
    /// top itself.
    public var problems: [String: FilesProblem] = [:]
    /// Nothing answers, as when a device is slow.
    public var silent = false
    /// The folders offered for a new agent.
    public var kept: [FolderChoice] = []
    public var recent: [FolderChoice] = []
    public var home: String

    public var moved: (FilesDelta) -> Void = { _ in }
    private var open: Set<String> = []
    private var whole: Set<String> = []
    private var words: String?
    private var searched = ""
    /// What a test looks at: what was asked, in order.
    public private(set) var asked: [String] = []

    public init(
        top: String, repository: Bool = true, paths: [String], changed: [String: LinesChanged] = [:],
        ignored: Set<String> = [], home: String = "/Users/ada"
    ) {
        self.home = home
        self.top = top
        self.repository = repository
        self.paths = paths
        self.changed = changed
        self.ignored = ignored
    }

    /// A model that shows it.
    public func model() -> FilesModel {
        let model = FilesModel(source: self)
        moved = { [weak model] in model?.apply($0) }
        return model
    }

    // MARK: The tree

    private struct Entry {
        let name: String
        let path: String
        let folder: Bool
    }

    private func whole(_ path: String) -> String { path.isEmpty ? top : "\(top)/\(path)" }

    private func short(_ path: String) -> String {
        path == top || path.isEmpty ? "" : path.hasPrefix(top + "/") ? String(path.dropFirst(top.count + 1)) : path
    }

    private func entries(_ folder: String) -> [Entry] {
        let under = folder.isEmpty ? "" : folder + "/"
        var seen: Set<String> = []
        let all: [Entry] = paths.compactMap { path in
            guard path.hasPrefix(under), path != under else { return nil }
            let rest = path.dropFirst(under.count)
            let name = String(rest.prefix { $0 != "/" })
            guard seen.insert(name).inserted else { return nil }
            return Entry(name: name, path: under + name, folder: rest.contains("/"))
        }
        return all.sorted { ($0.folder ? 0 : 1, $0.name.lowercased()) < ($1.folder ? 0 : 1, $1.name.lowercased()) }
    }

    private func row(_ entry: Entry, depth: UInt32) -> FolderRow {
        FolderRow(
            path: whole(entry.path), name: entry.name, depth: depth,
            of: entry.folder ? .folder(open: open.contains(entry.path)) : .file(size: 2_048),
            ignored: ignored.contains(entry.path), repository: !repository && entry.name == "amux",
            changed: changed[entry.path], changedInside: entry.folder && changed.keys.contains { $0.hasPrefix(entry.path + "/") })
    }

    private func note(_ folder: String, _ of: FolderRowOf, depth: UInt32) -> FolderRow {
        FolderRow(
            path: whole(folder) + "/", name: "", depth: depth, of: of, ignored: false, repository: false, changed: nil,
            changedInside: false)
    }

    private func rows(_ folder: String, depth: UInt32, deep: Bool) -> [FolderRow] {
        if let problem = problems[folder] { return [note(folder, .problem(problem: problem), depth: depth)] }
        let entries = entries(folder)
        if entries.isEmpty { return [note(folder, .empty, depth: depth)] }
        return entries.flatMap { entry in
            [row(entry, depth: depth)]
                + (deep && entry.folder && open.contains(entry.path) ? rows(entry.path, depth: depth + 1, deep: true) : [])
        }
    }

    private func shown(_ path: String) -> String { path.hasPrefix(home) ? "~" + path.dropFirst(home.count) : path }

    private func showTree() {
        guard !silent else { return }
        moved(FilesDelta(
            tree: FileTree(
                root: top, name: (shown(top) as NSString).lastPathComponent, shown: shown(top), repository: repository,
                rows: rows("", depth: 0, deep: true)),
            folders: [], marks: marks))
    }

    private func crumbs(_ path: String) -> [FileCrumb] {
        var out = [FileCrumb(name: (shown(top) as NSString).lastPathComponent, path: top)]
        var at = ""
        for part in path.split(separator: "/") {
            at += (at.isEmpty ? "" : "/") + part
            out.append(FileCrumb(name: String(part), path: whole(at)))
        }
        return out
    }

    public func begin() { showTree() }

    public func toggle(_ path: String) {
        let path = short(path)
        if open.remove(path) == nil { open.insert(path) }
        showTree()
    }

    public func look(_ path: String) {
        var at = ""
        for part in short(path).split(separator: "/") {
            at += (at.isEmpty ? "" : "/") + part
            open.insert(at)
        }
        showTree()
    }

    public func browse(_ path: String) {
        guard !silent else { return }
        let folder = short(path)
        moved(FilesDelta(
            folders: [
                FolderPage(
                    asked: path, path: whole(folder), name: crumbs(folder).last!.name, shown: shown(whole(folder)),
                    crumbs: crumbs(folder), repository: repository, rows: rows(folder, depth: 0, deep: false)),
            ], marks: marks))
    }

    public func refresh() async {
        asked.append("refresh")
        showTree()
    }

    // MARK: Searching

    private func lit(_ text: String, _ words: String) -> [FoundRun]? {
        guard !words.isEmpty else { return [FoundRun(text: text, lit: false)] }
        if let at = text.range(of: words, options: .caseInsensitive) {
            return [
                FoundRun(text: String(text[..<at.lowerBound]), lit: false), FoundRun(text: String(text[at]), lit: true),
                FoundRun(text: String(text[at.upperBound...]), lit: false),
            ].filter { !$0.text.isEmpty }
        }
        // Its letters in order, as the shared search finds them.
        var runs: [FoundRun] = []
        var rest = Substring(words.lowercased())
        for character in text {
            let hit = rest.first.map { character.lowercased() == String($0) } ?? false
            if hit { rest = rest.dropFirst() }
            if runs.last?.lit == hit {
                runs[runs.count - 1].text.append(character)
            } else {
                runs.append(FoundRun(text: String(character), lit: hit))
            }
        }
        return rest.isEmpty ? runs : nil
    }

    private func found(_ path: String, _ words: String) -> FoundFile? {
        let name = (path as NSString).lastPathComponent, folder = (path as NSString).deletingLastPathComponent
        return lit(name, words).map {
            FoundFile(
                path: whole(path), folder: false, name: $0, place: [FoundRun(text: folder, lit: false)],
                changed: changed[path])
        }
    }

    public func search(_ words: String?, from path: String?) {
        self.words = words
        guard let words, !silent else { return }
        let typed = words.trimmingCharacters(in: .whitespaces)
        if typed.isEmpty {
            let files = changed.keys.sorted().compactMap { found($0, "") }
            moved(FilesDelta(
                folders: [],
                found: FilesFound(
                    words: words, files: files, filesTotal: UInt32(files.count), filesMore: false,
                    lately: lately.compactMap { found($0, "") }, text: [], linesTotal: 0, linesMore: false,
                    searching: false),
                marks: []))
            return
        }
        let files = paths.filter { !ignored.contains($0) }.compactMap { found($0, typed) }
            .sorted { $0.name.count < $1.name.count }
        let text: [FoundText] = !repository ? [] : pages.keys.sorted().compactMap { path in
            let lines = (pages[path]?.plainText ?? "").components(separatedBy: "\n").enumerated().compactMap { at, line in
                line.range(of: typed, options: .caseInsensitive) == nil
                    ? nil
                    : FoundTextLine(line: UInt32(at + 1), runs: lit(line.trimmingCharacters(in: .whitespaces), typed) ?? [])
            }
            guard !lines.isEmpty else { return nil }
            let most = whole.contains(path) ? lines.count : 3
            return FoundText(
                path: whole(path), name: (path as NSString).lastPathComponent,
                place: (path as NSString).deletingLastPathComponent, lines: Array(lines.prefix(most)),
                more: UInt32(max(0, lines.count - most)))
        }
        moved(FilesDelta(
            folders: [],
            found: FilesFound(
                words: words, files: Array(files.prefix(8)), filesTotal: UInt32(files.count), filesMore: false, lately: [],
                text: text, linesTotal: text.reduce(0) { $0 + UInt32($1.lines.count) + $1.more }, linesMore: false,
                searching: false),
            marks: []))
    }

    public func showAllFound(_ path: String) {
        whole.insert(short(path))
        search(words, from: nil)
    }

    // MARK: Reading

    public func read(_ link: FileLink, fromTop: Bool) async -> FileAnswer {
        asked.append("read \(link.path)")
        let path = short(link.path)
        if silent { try? await Task.sleep(for: .seconds(3_600)) }
        if let problem = problems[path] { return .problem(problem) }
        guard var page = pages[path] else { return .problem(.gone) }
        page.path = whole(path)
        page.name = (path as NSString).lastPathComponent
        page.place = path
        page.crumbs = crumbs(path)
        page.line = link.line
        page.lastLine = link.lastLine
        return .page(page)
    }

    public func save(_ path: String, to destination: URL) async -> FilesProblem? { nil }

    // MARK: Choosing

    public func choose(_ words: String, inside: String?) {
        guard !silent else { return }
        var choices = FolderChoices(words: words, folders: [], recent: [], loading: false)
        let typed = words.trimmingCharacters(in: .whitespaces)
        if typed.hasPrefix("~") || typed.hasPrefix("/") || (typed.isEmpty && inside != nil) {
            let wanted = (typed.isEmpty ? inside! : typed).replacingOccurrences(of: "~", with: home)
            let at = typed.isEmpty ? wanted : (wanted as NSString).deletingLastPathComponent
            let whole = typed.hasSuffix("/") || typed == "~" ? (wanted as NSString).standardizingPath : at
            let start = typed.isEmpty || typed.hasSuffix("/") || typed == "~" ? "" : (wanted as NSString).lastPathComponent
            let folder = short(whole)
            choices.inside = FileCrumb(name: shown(whole), path: whole)
            if typed.isEmpty, whole != home { choices.above = (whole as NSString).deletingLastPathComponent }
            choices.problem = problems[folder]
            let listed = entries(folder).filter(\.folder)
            if choices.problem == nil {
                choices.folders = listed.filter { $0.name.lowercased().hasPrefix(start.lowercased()) && !$0.name.hasPrefix(".") }
                    .map { choice($0.path) }
                if start.isEmpty, whole == top || listed.isEmpty == false || paths.contains(folder + "/") {
                    choices.take = choice(folder)
                } else {
                    choices.take = choices.folders.first { $0.plainName == start }
                }
                if choices.folders.isEmpty, choices.take == nil { choices.missing = shown(wanted) }
            }
        } else if typed.isEmpty {
            choices.folders = kept
            choices.recent = recent
        } else {
            choices.folders = (kept + recent).compactMap { folder in
                lit(folder.plainName, typed).map {
                    var folder = folder
                    folder.name = $0
                    return folder
                }
            }
        }
        moved(FilesDelta(folders: [], marks: [], choices: choices))
    }

    private func choice(_ path: String) -> FolderChoice {
        let whole = whole(path)
        if let known = (kept + recent).first(where: { $0.path == whole }) { return known }
        return FolderChoice(
            path: whole, shown: shown(whole),
            name: [FoundRun(text: path.isEmpty ? shown(whole) : (path as NSString).lastPathComponent, lit: false)],
            takes: false, inRepository: false)
    }

    public func stopChoosing() {}
}

extension FilePage {
    /// A page of text or prose for a still look, which says where it is.
    public init(still body: FileBody, size: UInt64 = 4_096, cut: Bool = false, scopes: [CodeScope] = []) {
        self.init(path: "", name: "", place: "", crumbs: [], size: size, cut: cut, scopes: scopes, body: body)
    }

    fileprivate var plainText: String? {
        switch body {
        case .text(let text): text
        case .prose(let markdown): markdown.source
        default: nil
        }
    }
}

// MARK: - The relay's repository

extension StillLook {
    /// The repository the relay flake is in, with the agent's changes to it.
    public static func relay(home: String = "/Users/ada") -> StillLook {
        let look = StillLook(
            top: home + "/src/amux",
            paths: [
                ".github/workflows/ci.yml", "apps/apple/Mac/Sources/AmuxMacApp.swift",
                "apps/apple/Packages/AmuxCore/Sources/AmuxWords/LinkWords.swift", "crates/app-bridge/src/lib.rs",
                "crates/relay/src/frame.rs", "crates/relay/src/hello.rs", "crates/relay/src/lib.rs",
                "crates/relay/src/link.rs", "crates/relay/src/session.rs", "crates/relay/tests/fixtures/",
                "crates/relay/tests/reconnect.rs",
                "crates/relay/tests/a_link_cut_before_its_hello_was_answered_comes_back_with_every_frame_in_order.rs",
                "crates/relay/Cargo.toml", "crates/ui-view/src/lib.rs", "crates/wire/src/lib.rs",
                "docs/IOS.md", "docs/README.md", "docs/RELAY.md", "docs/assets/relay-hello.png", "target/debug/amux", "AGENTS.md",
                "Cargo.lock", "Cargo.toml", "justfile", "README.md",
            ],
            changed: [
                "Cargo.lock": LinesChanged(added: 12, removed: 4),
                "apps/apple/Packages/AmuxCore/Sources/AmuxWords/LinkWords.swift": LinesChanged(added: 2, removed: 1),
                "crates/relay/src/hello.rs": LinesChanged(added: 16, removed: 0),
                "crates/relay/src/link.rs": LinesChanged(added: 10, removed: 2),
                "crates/relay/tests/reconnect.rs": LinesChanged(added: 3, removed: 2),
                "docs/RELAY.md": LinesChanged(added: 1, removed: 1),
            ],
            ignored: ["target"], home: home)
        look.lately = ["crates/relay/src/session.rs", "docs/IOS.md"]
        look.pages = [
            StillReview.link: FilePage(
                still: .text(text: relayLink), size: UInt64(relayLink.utf8.count),
                scopes: [
                    CodeScope(line: 11, labels: ["struct Link"]), CodeScope(line: 17, labels: []),
                    CodeScope(line: 18, labels: ["impl Link"]), CodeScope(line: 20, labels: ["impl Link", "async fn dial"]),
                    CodeScope(line: 33, labels: ["impl Link"]), CodeScope(line: 35, labels: ["impl Link", "async fn settled"]),
                    CodeScope(line: 38, labels: ["impl Link"]),
                    CodeScope(line: 40, labels: ["impl Link", "async fn reconnected"]),
                    CodeScope(line: 54, labels: ["impl Link"]), CodeScope(line: 56, labels: ["impl Link", "async fn send"]),
                    CodeScope(line: 66, labels: ["impl Link"]),
                    CodeScope(line: 67, labels: ["impl Link", "async fn dial_again"]), CodeScope(line: 71, labels: []),
                ]),
            "docs/IOS.md": FilePage(
                still: .prose(markdown: MarkdownFixtures.gallery.first { $0.name == "file-wrapped" }!.markdown)),
            "docs/assets/relay-hello.png": FilePage(still: .other, size: 48_214),
            "target/debug/amux": FilePage(still: .other, size: 88_214_016),
        ]
        look.marks = [
            FileMarks(
                path: look.top + "/" + StillReview.link, changed: LinesChanged(added: 10, removed: 2),
                lines: [
                    MarkedLines(start: 4, count: 1, removed: 0), MarkedLines(start: 15, count: 1, removed: 0),
                    MarkedLines(start: 35, count: 3, removed: 0), MarkedLines(start: 41, count: 1, removed: 1),
                    MarkedLines(start: 44, count: 4, removed: 1),
                ]),
        ]
        return look
    }

    /// The folders a device offers a new agent: the repositories kept there
    /// and the folders used lately.
    public static func places(
        home: String = "/Users/ada", mark: (String) -> Repository? = { _ in nil }
    ) -> StillLook {
        let look = StillLook(
            top: home, repository: false,
            paths: [
                "Desktop/notes/today.md", "Documents/Taxes/2026/", "Downloads/", "Library/", "src/amux/Cargo.toml",
                "src/amux/apps/apple/", "src/amux/crates/relay/src/", "src/amux/docs/", "src/amux-a2a/", "src/amuxcloud/",
                "src/dotfiles/", "src/film/", "src/skills/", "src/website/", "todo.txt",
            ],
            home: home)
        func offered(_ path: String, kept: Bool) -> FolderChoice {
            let whole = home + path
            return FolderChoice(
                path: whole, shown: "~" + path,
                name: [FoundRun(text: (path as NSString).lastPathComponent, lit: false)], takes: true, inRepository: true,
                mark: path == "/Desktop/notes" ? nil : mark(whole))
        }
        look.kept = ["/src/amux", "/src/website", "/src/skills"].map { offered($0, kept: true) }
        look.recent = ["/src/amux-a2a", "/Desktop/notes"].map { offered($0, kept: false) }
        return look
    }

    private static let relayLink = """
        //! One connection to the relay, and what keeps it whole.

        use crate::frame::{Frame, Reader, Writer};
        use crate::hello::Hello;
        use std::time::Duration;

        /// Longest wait between two tries at dialling again.
        const PATIENCE: Duration = Duration::from_secs(5);

        /// An open connection, whose far end may not have answered yet: what is sent before it has is kept, \
        and goes first once it does.
        pub struct Link {
            address: Address,
            reader: Reader,
            writer: Writer,
            hello: Hello,
        }

        impl Link {
            /// Dials the relay and says hello, without waiting for its answer.
            pub async fn dial(address: Address) -> Result<Link, LinkError> {
                let socket = Socket::connect(&address)
                    .await
                    .map_err(|error| LinkError::Unreachable { address: address.clone(), error })?;
                let (reader, mut writer) = socket.split();
                let hello = Hello::say(&mut writer).await?;
                Ok(Link {
                    address,
                    reader,
                    writer,
                    hello,
                })
            }

            /// Resolves once the relay acknowledged the hello.
            pub async fn settled(&self) {
                self.hello.wait().await
            }

            /// The link again, once it is back after a cut.
            pub async fn reconnected(&self) -> Result<Link, LinkError> {
                let mut wait = Duration::from_millis(20);
                loop {
                    match self.dial_again().await {
                        Ok(link) => {
                            link.settled().await;
                            return Ok(link);
                        }
                        Err(error) if error.is_final() => return Err(error),
                        Err(_) => tokio::time::sleep(wait).await,
                    }
                    wait = (wait * 2).min(PATIENCE);
                }
            }

            /// Sends a frame, after every one sent before it.
            pub async fn send(&mut self, frame: Frame) -> Result<(), LinkError> {
                if !self.hello.answered() {
                    self.writer.hold(frame);
                    return Ok(());
                }
                for held in self.writer.release() {
                    self.writer.write(held).await?;
                }
                self.writer.write(frame).await
            }

            async fn dial_again(&self) -> Result<Link, LinkError> {
                Link::dial(self.address.clone()).await
            }
        }

        """
}
