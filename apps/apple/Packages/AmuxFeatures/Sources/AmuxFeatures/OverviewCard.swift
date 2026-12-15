import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The overview: the Mac's chat card, on the phone. Where the agent works
/// and what it changed, then what it has under way, each kind under a
/// heading of its own and there only with something in it: its task list,
/// its background jobs and the tool servers it is without, the agents it
/// started, and the terminals open in its folder.
///
/// It stands where the reply box does, as tall as what it says, and scrolls
/// inside itself once that is more than the screen.
public struct OverviewCard: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.phone) private var phone
    let chat: ChatMirror
    let card: CardView
    /// The most height the card may take.
    let room: CGFloat?
    /// Closes the overview when a row navigates elsewhere.
    let close: @MainActor () -> Void
    @State private var showsDone = false
    @State private var showsOver = false
    /// The tool server whose error is open under it.
    @State private var explained: String?
    /// There is more under the card's foot.
    @State private var more = false

    public init(
        chat: ChatMirror, card: CardView, room: CGFloat? = nil,
        close: @escaping @MainActor () -> Void = {}
    ) {
        self.chat = chat
        self.card = card
        self.room = room
        self.close = close
    }

    private var agentCard: FleetCard? { chat.parts.agent.card }
    private var shells: [AmuxAppCore.TerminalItem] { chat.parts.terminals?.shells ?? [] }
    private var host: String { chat.hostName ?? agentCard?.host ?? "" }

    private var sectionNames: [String] {
        var names: [String] = []
        if card.tasks != nil { names.append("tasks") }
        if !card.servers.isEmpty || !card.jobs.isEmpty { names.append("background") }
        if !card.subagents.isEmpty { names.append("subagents") }
        if !shells.isEmpty { names.append("tools") }
        return names
    }

    /// The card's corners are the reply box's, which it stands in place of.
    private var shape: RoundedRectangle {
        RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous)
    }

    public var body: some View {
        Hugged(cap: room) {
            ScrollView {
                rows.padding(.vertical, Space.s)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollIndicators(.hidden)
            .onScrollGeometryChange(for: Bool.self) {
                $0.contentOffset.y + $0.containerSize.height < $0.contentSize.height - 6
            } action: { more = $1 }
            .mask {
                VStack(spacing: 0) {
                    Color.black
                    LinearGradient(colors: [.black, .black.opacity(more ? 0 : 1)], startPoint: .top, endPoint: .bottom)
                        .frame(height: 56)
                }
            }
        }
        .background(shape.fill(design.raised.color))
        .clipShape(shape)
        .overlay(shape.strokeBorder(design.hairline.color, lineWidth: design.metrics.hairline))
        .shadow(color: .black.opacity(0.16), radius: 24, y: 12)
        .accessibilityElement(children: .contain)
        .reported("chat.overview", value: sectionNames.joined(separator: " "))
    }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 0) {
            head
            if card.worksIn.reviews { changes }
            if !card.worksIn.folder.isEmpty, agentCard?.native != true { files }
            if let parent = card.parent { startedBy(parent) }
            if let tasks = card.tasks { self.tasks(tasks) }
            if !card.servers.isEmpty || !card.jobs.isEmpty { background }
            if !card.subagents.isEmpty || !card.over.isEmpty { subagents }
            if !shells.isEmpty { terminals }
        }
        .moving(value: showsDone)
        .moving(value: showsOver)
        .moving(value: card.stopping)
        .moving(value: explained)
    }

    // MARK: - Where it works

    /// The branch, what it was made from and where the folder is; the folder
    /// itself outside a repository. Held, it copies what it names.
    private var head: some View {
        CardRow(icon: headIcon, height: 60) {
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: headName)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                    .cardLine(typeSize, truncation: .middle)
                Text(verbatim: headPlace)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .cardLine(typeSize)
            }
        }
        .contentShape(Rectangle())
        .contextMenu {
            if card.worksIn.repository, let name = card.worksIn.branch {
                Button { phone.copy(name) } label: { Label("Copy Branch", icon: .copy) }
            }
            if !card.worksIn.folder.isEmpty {
                Button { phone.copy(card.worksIn.folder) } label: { Label("Copy Folder Path", icon: .folder) }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        .identified("chat.overview.branch", label: headPlace, value: headName)
    }

    private var headIcon: AmuxIcon {
        card.worksIn.repository ? .gitBranch : .folder
    }

    private var headName: String {
        if card.worksIn.repository {
            return card.worksIn.branch ?? String(localized: "No branch")
        }
        let folder = (card.worksIn.folder as NSString).lastPathComponent
        return folder.isEmpty ? chat.parts.agent.name : folder
    }

    private var headPlace: String {
        if card.worksIn.repository {
            return ChatWords.workplace(base: card.worksIn.base, place: agentCard?.place ?? "", device: host)
        }
        return ChatWords.workplace(base: nil, place: "", device: host)
    }

    // MARK: - Changes and lineage

    @ViewBuilder
    private var changes: some View {
        if let changes = card.worksIn.changes {
            Button {
                close()
                phone.press(card.worksIn.review)
            } label: {
                CardRow(icon: .review, opens: true) {
                    Text(verbatim: ChatWords.filesChanged(changes.files))
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                        .cardLine(typeSize)
                } end: {
                    HStack(spacing: 6) {
                        if changes.added > 0 {
                            Text(verbatim: "+\(changes.added)").foregroundStyle(design.added.color)
                        }
                        if changes.removed > 0 {
                            Text(verbatim: "\u{2212}\(changes.removed)").foregroundStyle(design.removed.color)
                        }
                    }
                    .designFont(.detail, design)
                    .monospacedDigit()
                    .fixedSize()
                }
            }
            .buttonStyle(.amuxRow)
            .accessibilityLabel(ChatWords.changes(
                files: Int(changes.files), added: changes.added, removed: changes.removed))
            .accessibilityHint("Opens the review")
            .identified(
                "chat.overview.changes", label: ChatWords.filesChanged(changes.files),
                value: ChatWords.counts(added: changes.added, removed: changes.removed))
        } else {
            CardRow(icon: .review, quiet: true) {
                Text("No changes yet")
                    .designFont(.body, design)
                    .foregroundStyle(design.inkFaint.color)
            }
            .accessibilityElement(children: .combine)
            .identified("chat.overview.changes.none")
        }
    }

    private var files: some View {
        Button {
            close()
            phone.send(.open(.tool(chat.id, .folder(""))))
        } label: {
            CardRow(icon: .folder, opens: true) {
                Text(FilesWords.files)
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                    .cardLine(typeSize)
            }
        }
        .buttonStyle(.amuxRow)
        .identified("chat.overview.files", label: FilesWords.files)
    }

    private func startedBy(_ parent: RelatedAgent) -> some View {
        Button {
            close()
            phone.press(parent.go)
        } label: {
            CardRow(icon: .arrowUpLeft, opens: true) {
                Text("Started by \(Text(verbatim: named(parent.card)).foregroundStyle(design.ink.color))")
                    .designFont(.body, design)
                    .foregroundStyle(design.inkMuted.color)
                    .cardLine(typeSize)
            } end: {
                if waits(parent.card) { NeedsYouMark() }
            }
        }
        .buttonStyle(.amuxRow)
        .identified("chat.overview.parent", label: named(parent.card), value: waits(parent.card) ? "needs-you" : nil)
    }

    private func waits(_ card: FleetCard) -> Bool {
        card.attention == .needsYou || card.familyAttention == .needsYou
    }

    private func named(_ card: FleetCard) -> String {
        card.name.isEmpty ? String(localized: "New agent") : card.name
    }

    // MARK: - Tasks

    /// The list as it stands now: how far along, what is under way in its
    /// own words, and what is left. What is done is one line until asked for.
    private func tasks(_ tasks: TasksView) -> some View {
        let done = tasks.entries.enumerated().filter { $0.element.mark == .done }
        return VStack(alignment: .leading, spacing: 0) {
            Heading(String(localized: "Tasks"), count: String(localized: "\(Int(tasks.done)) of \(Int(tasks.total))"))
            TaskBar(marks: tasks.entries.map(\.mark))
                .padding(.horizontal, CardRowMetrics.margin)
                .padding(.top, Space.s)
                .padding(.bottom, Space.xs + 2)
            if !done.isEmpty {
                fold(
                    .circleCheck, String(localized: "\(done.count) done"), open: showsDone, id: "chat.overview.done"
                ) { showsDone.toggle() }
                if showsDone {
                    ForEach(done, id: \.offset) { task($0.offset, $0.element, current: tasks.current) }
                }
            }
            ForEach(tasks.entries.enumerated().filter { $0.element.mark != .done }, id: \.offset) {
                task($0.offset, $0.element, current: tasks.current)
            }
        }
    }

    private func task(_ index: Int, _ task: TaskLine, current: String) -> some View {
        let now = task.mark == .current
        let words = now && !current.isEmpty ? current : task.subject
        return HStack(alignment: .firstTextBaseline, spacing: CardRowMetrics.gap) {
            Icon(task.mark == .done ? .circleCheck : now ? .circleDot : .circle, size: 20)
                .foregroundStyle(now ? design.accent.color : design.inkFaint.color)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + $0.height * 0.28 }
                .modifier(IconColumn())
            // Wrapped, never cut: its words are all the row has to say.
            Text(verbatim: words)
                .designFont(.body, design)
                .fontWeight(now ? .medium : .regular)
                .foregroundStyle(
                    now ? design.ink.color : task.mark == .done ? design.inkFaint.color : design.inkMuted.color)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, CardRowMetrics.margin)
        .padding(.vertical, 9)
        .accessibilityElement(children: .combine)
        .accessibilityValue(ChatWords.taskMark(task.mark))
        .identified("chat.tasks.\(index)", label: words, value: "\(task.mark)")
    }

    // MARK: - Background

    private var background: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading(String(localized: "Background"), count: card.jobs.isEmpty ? "" : "\(card.jobs.count)")
            ForEach(card.servers, id: \.name) { server($0) }
            ForEach(Array(card.jobs.enumerated()), id: \.offset) { index, job in
                self.job(job, index: index)
                if let question = card.stopping, question.job == job.words {
                    confirm(question, words: job.words)
                }
            }
        }
    }

    /// A tool server the agent is without. One that failed is red for as
    /// long as it lasts; one only waiting to be signed in to is not broken,
    /// and can stay that way in every chat, so it reads as any other row.
    @ViewBuilder
    private func server(_ server: ServerView) -> some View {
        let open = explained == server.name
        let row = CardRow(
            icon: server.needsAuth ? .lock : .triangleAlert, ink: server.needsAuth ? nil : design.removed.color,
            turn: server.error.isEmpty ? nil : open
        ) {
            Text(verbatim: ChatWords.failed(server))
                .designFont(.body, design)
                .foregroundStyle(server.needsAuth ? design.ink.color : design.removed.color)
                .cardLine(typeSize)
        }
        if server.error.isEmpty {
            row.accessibilityElement(children: .combine)
                .identified("chat.overview.server.\(server.name)", label: ChatWords.failed(server))
        } else {
            Button { explained = open ? nil : server.name } label: { row }
                .buttonStyle(.amuxRow)
                .accessibilityHint("Shows what went wrong")
                .identified("chat.overview.server.\(server.name)", label: ChatWords.failed(server))
            if open {
                Text(verbatim: server.error)
                    .designFont(.monoSmall, design)
                    .foregroundStyle(design.inkMuted.color)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .wellOnCard()
            }
        }
    }

    /// A command the agent left running, or a watch its provider keeps, how
    /// long it has run, and its own Stop where the provider can stop it
    /// alone.
    private func job(_ job: JobLine, index: Int) -> some View {
        let command = job.kind == .shell || job.kind == .unspecified
        let label = Self.stopJobTitle(job.words)
        let confirming = card.stopping?.job == job.words
        return VStack(alignment: .leading, spacing: 0) {
            CardRow(icon: job.kind == .monitor ? .eye : .terminal) {
                Text(verbatim: ChatWords.firstLine(job.words))
                    .designFont(command ? .mono : .body, design)
                    .foregroundStyle(job.stopping ? design.inkFaint.color : design.ink.color)
                    .cardLine(typeSize)
            } end: {
                if job.stopping {
                    Text(verbatim: ChatWords.stoppingJob)
                        .designFont(.detail, design)
                        .foregroundStyle(design.inkFaint.color)
                } else {
                    JobAge(startedAtMs: job.startedAtMs, index: index)
                }
                if job.stop.ready != nil {
                    Button {
                        if confirming, let keep = card.stopping?.keep {
                            phone.press(keep)
                        } else {
                            phone.press(job.stop)
                        }
                    } label: {
                        RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                            .fill(design.ink.color)
                            .frame(width: 11, height: 11)
                            .frame(width: 32, height: 32)
                            .background(Circle().fill(design.ink.color.opacity(0.07)))
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxControl)
                    // Pressed over 44 points, and taking only its circle's.
                    .padding(.trailing, -6)
                    .padding(.vertical, -6)
                    .accessibilityLabel(label)
                    .identified("chat.overview.job.\(index).stop", label: label)
                }
            }
            .accessibilityElement(children: .contain)
            .reported("chat.overview.job.\(index)", label: job.words)
            if let error = job.refused {
                Text(verbatim: ChatWords.firstLine(error))
                    .designFont(.caption, design)
                    .foregroundStyle(design.removed.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, CardRowMetrics.margin + CardRowMetrics.icon + CardRowMetrics.gap)
                    .padding(.trailing, CardRowMetrics.margin)
                    .padding(.bottom, Space.s)
            }
        }
    }

    private static func stopJobTitle(_ words: String) -> String {
        String(localized: "Stop \(ChatWords.firstLine(words))?")
    }

    /// "Stop cargo test? The agent keeps running.", with Stop and Cancel.
    private func confirm(_ question: StopQuestion, words: String) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: Self.stopJobTitle(words))
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                    .fixedSize(horizontal: false, vertical: true)
                Text(verbatim: ChatWords.stopJobLeaves)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
            }
            HStack(spacing: Space.s) {
                Button { phone.press(question.stop) } label: {
                    ActionLabel(String(localized: "Stop"), kind: .destructive, fill: true)
                }
                .buttonStyle(.amuxControl)
                .identified("chat.overview.stop", label: String(localized: "Stop"))
                Button { phone.press(question.keep) } label: {
                    ActionLabel(String(localized: "Cancel"), kind: .outline, fill: true)
                }
                .buttonStyle(.amuxControl)
                .identified("chat.overview.stop-cancel", label: String(localized: "Cancel"))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .wellOnCard()
        .accessibilityElement(children: .contain)
    }

    // MARK: - Subagents

    private var subagents: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading(String(localized: "Subagents"), count: card.subagents.isEmpty ? "" : "\(card.subagents.count)")
            ForEach(card.subagents, id: \.card.agent) { child in
                agent(child, standing: child.standing ?? .running)
            }
            if !card.over.isEmpty {
                fold(
                    .settled, String(localized: "\(card.over.count) finished"), open: showsOver,
                    id: "chat.overview.over"
                ) { showsOver.toggle() }
                if showsOver {
                    ForEach(card.over, id: \.card.agent) { agent($0, standing: .over) }
                }
            }
        }
    }

    private func agent(_ child: RelatedAgent, standing: ChildStanding) -> some View {
        Button {
            close()
            phone.press(child.go)
        } label: {
            CardRow(mark: child.card, opens: true) {
                Text(verbatim: named(child.card))
                    .designFont(.body, design)
                    .foregroundStyle(standing == .over ? design.inkMuted.color : design.ink.color)
                    .cardLine(typeSize)
            } end: {
                switch standing {
                case .waiting: NeedsYouMark()
                case .failed: Icon(.failed, size: 19).foregroundStyle(design.removed.color)
                case .away: Icon(.offline, size: 19).foregroundStyle(design.inkFaint.color)
                case .running, .over: EmptyView()
                }
            }
        }
        .buttonStyle(.amuxRow)
        .accessibilityLabel("\(named(child.card)), \(ChatWords.childState(child.card))")
        .identified(
            "chat.family.\(child.card.name)", label: child.card.name,
            value: standing == .waiting ? "needs-you" : "\(standing)")
    }

    // MARK: - Terminals

    private var terminals: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading(String(localized: "Terminals"), count: "\(shells.count)")
            ForEach(Array(shells.enumerated()), id: \.element.id) { index, shell in
                let isCommand = !shell.command.isEmpty && (shell.state == .running || shell.exitCode != nil)
                let label = isCommand
                    ? ChatWords.firstLine(shell.command)
                    : (shell.name.isEmpty ? (shell.cwd as NSString).lastPathComponent : shell.name)
                let failed: Bool = switch shell.state {
                case .running: false
                case .prompt: shell.exitCode.map { $0 != 0 } ?? false
                case .exited: (shell.exitCode ?? 0) != 0
                }
                let exited: Bool = switch shell.state {
                case .running: false
                case .prompt: shell.exitCode == 0
                case .exited: (shell.exitCode ?? 0) == 0
                }
                Button {
                    close()
                    phone.press(shell.show)
                } label: {
                    CardRow(icon: .terminal, opens: true) {
                        Text(verbatim: label)
                            .designFont(isCommand ? .mono : .body, design)
                            .foregroundStyle(design.ink.color)
                            .cardLine(typeSize)
                    } end: {
                        if failed {
                            Text("failed").designFont(.detail, design).foregroundStyle(design.removed.color)
                        } else if exited {
                            Text("exited").designFont(.detail, design).foregroundStyle(design.inkFaint.color)
                        }
                    }
                }
                .buttonStyle(.amuxRow)
                .identified("chat.overview.terminal.\(index)", label: label)
            }
        }
    }

    /// The one line the things that are over are, which lists them.
    private func fold(
        _ icon: AmuxIcon, _ words: String, open: Bool, id: String, toggle: @escaping () -> Void
    ) -> some View {
        Button(action: toggle) {
            CardRow(icon: icon, quiet: true, turn: open) {
                Text(verbatim: words)
                    .designFont(.body, design)
                    .foregroundStyle(design.inkFaint.color)
            }
        }
        .buttonStyle(.amuxRow)
        .accessibilityHint(open ? "Folds them away" : "Shows them")
        .identified(id, label: words, value: open ? "open" : "folded")
    }
}

// MARK: - The card's parts

/// The measures every row of the card shares, so their icons and words stand
/// in one column each.
private enum CardRowMetrics {
    static let margin: CGFloat = 18
    static let icon: CGFloat = 20
    static let gap: CGFloat = 12
}

/// A row of the card: an icon, its words, what stands at its end, and a
/// chevron where it opens something or folds.
private struct CardRow<Content: View, End: View>: View {
    @Environment(\.design) private var design
    private let icon: AmuxIcon?
    private let mark: FleetCard?
    private let ink: Color?
    private let quiet: Bool
    private let opens: Bool
    /// Open or folded, on a row that unfolds what is under it.
    private let turn: Bool?
    private let height: CGFloat
    private let content: Content
    private let end: End
    /// What keeps the words of two rows apart once they are too tall for
    /// the rows' least height to.
    @ScaledMetric(relativeTo: .body) private var padding: CGFloat = 5

    init(
        icon: AmuxIcon? = nil, mark: FleetCard? = nil, ink: Color? = nil, quiet: Bool = false, opens: Bool = false,
        turn: Bool? = nil, height: CGFloat = 44, @ViewBuilder content: () -> Content,
        @ViewBuilder end: () -> End = { EmptyView() }
    ) {
        self.icon = icon
        self.mark = mark
        self.ink = ink
        self.quiet = quiet
        self.opens = opens
        self.turn = turn
        self.height = height
        self.content = content()
        self.end = end()
    }

    var body: some View {
        HStack(spacing: CardRowMetrics.gap) {
            Group {
                if let mark, ProviderMarks.has(mark.provider) {
                    ProviderMarkView(
                        provider: mark.provider, name: mark.providerName, size: 17, ink: design.ink.color)
                } else {
                    Icon(icon ?? .agent, size: 20)
                        .foregroundStyle(ink ?? (quiet ? design.inkFaint.color : design.inkMuted.color))
                }
            }
            .modifier(IconColumn())
            content.frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: Space.s) { end }
                .layoutPriority(1)
            if opens || turn != nil {
                Icon(turn == nil ? .chevronRight : .chevronDown, size: 16)
                    .foregroundStyle(design.inkFaint.color)
                    .rotationEffect(.degrees(turn == true ? 180 : 0))
            }
        }
        .padding(.horizontal, CardRowMetrics.margin)
        .padding(.vertical, padding)
        .frame(maxWidth: .infinity, minHeight: height, alignment: .leading)
    }
}

/// The column the icons stand in, which grows with them as the text does.
private struct IconColumn: ViewModifier {
    @ScaledMetric(relativeTo: .body) private var width = CardRowMetrics.icon

    func body(content: Content) -> some View { content.frame(width: width) }
}

/// A section's heading, ruled off from what is above it.
private struct Heading: View {
    @Environment(\.design) private var design
    let title: String
    let count: String

    init(_ title: String, count: String) {
        self.title = title
        self.count = count
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Rectangle()
                .fill(design.hairline.color)
                .frame(height: design.metrics.hairline)
                .padding(.top, Space.s)
                .padding(.bottom, 14)
            HStack {
                Text(verbatim: title)
                    .fontWeight(.medium)
                    .foregroundStyle(design.inkMuted.color)
                Spacer(minLength: Space.s)
                Text(verbatim: count)
                    .monospacedDigit()
                    .foregroundStyle(design.inkFaint.color)
            }
            .designFont(.caption, design)
            .padding(.bottom, 2)
        }
        .padding(.horizontal, CardRowMetrics.margin)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// The task list as a bar, a piece for each task: done ones full, the one
/// under way half.
private struct TaskBar: View {
    @Environment(\.design) private var design
    let marks: [TaskMark]

    var body: some View {
        // A long list's pieces would be slivers: it is one bar.
        let pieces = marks.count <= 24
        HStack(spacing: pieces ? 3 : 0) {
            ForEach(Array(marks.enumerated()), id: \.offset) { _, mark in
                GeometryReader { size in
                    let rest = design.accent.color.opacity(0.26)
                    ZStack(alignment: .leading) {
                        (mark == .current ? rest : design.hairline.color)
                        design.accent.color
                            .frame(width: mark == .done ? size.size.width : mark == .current ? size.size.width / 2 : 0)
                    }
                    .clipShape(RoundedRectangle(cornerRadius: pieces ? 2 : 0, style: .continuous))
                }
            }
        }
        .frame(height: 4)
        .clipShape(Capsule())
        .accessibilityHidden(true)
    }
}

/// The app's mark for an agent waiting on the person, in its tinted circle.
private struct NeedsYouMark: View {
    @Environment(\.design) private var design

    var body: some View {
        Icon(.needsYou, size: 17)
            .foregroundStyle(design.accent.color)
            .frame(width: 28, height: 28)
            .background(Circle().fill(design.accent.color.opacity(0.14)))
    }
}

/// How long a job has run, which moves while the card is open.
private struct JobAge: View {
    @Environment(\.design) private var design
    @Environment(\.photographedAt) private var photographedAt
    let startedAtMs: Int64
    let index: Int

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            Text(verbatim: ChatWords.ran(since: startedAtMs, now: photographedAt ?? context.date))
                .designFont(.detail, design)
                .monospacedDigit()
                .foregroundStyle(design.inkFaint.color)
                .reported("chat.overview.job.\(index).age.volatile")
        }
        .fixedSize()
    }
}

/// As tall as what it holds, and never taller than `cap`: a scroll view
/// otherwise takes all the height it is offered.
private struct Hugged: Layout {
    let cap: CGFloat?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let held = subviews.first else { return .zero }
        let whole = held.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        return CGSize(width: proposal.width ?? whole.width, height: min(whole.height, cap ?? .infinity))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

extension View {
    /// One line, cut where it is too long, until the text is large enough
    /// that a line would hold a word or two: then it wraps.
    fileprivate func cardLine(_ size: DynamicTypeSize, truncation: Text.TruncationMode = .tail) -> some View {
        lineLimit(size >= .accessibility1 ? nil : 1)
            .truncationMode(truncation)
            .fixedSize(horizontal: false, vertical: size >= .accessibility1)
    }

    /// Something opened under a row, set into the card.
    fileprivate func wellOnCard() -> some View { modifier(WellOnCard()) }
}

private struct WellOnCard: ViewModifier {
    @Environment(\.design) private var design

    func body(content: Content) -> some View {
        content
            .padding(14)
            .background(
                RoundedRectangle(cornerRadius: design.metrics.cardRadius, style: .continuous)
                    .fill(design.ink.color.opacity(0.05)))
            .padding(.horizontal, 14)
            .padding(.bottom, Space.s)
    }
}
