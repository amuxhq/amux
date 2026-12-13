import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// What the card's rows do.
public struct ChatCardActions {
    public var openReview: @MainActor () -> Void
    public var openAgent: @MainActor (AgentKey) -> Void
    /// Stops one background job, by the key its `JobStop` gives.
    public var stopJob: @MainActor (String) -> Void
    /// Shows a terminal, by its id, or a page in the tools pane.
    public var openTerminal: @MainActor (String) -> Void
    public var openPreview: @MainActor (UUID) -> Void

    public init(
        openReview: @escaping @MainActor () -> Void = {},
        openAgent: @escaping @MainActor (AgentKey) -> Void = { _ in },
        stopJob: @escaping @MainActor (String) -> Void = { _ in },
        openTerminal: @escaping @MainActor (String) -> Void = { _ in },
        openPreview: @escaping @MainActor (UUID) -> Void = { _ in }
    ) {
        self.openReview = openReview
        self.openAgent = openAgent
        self.stopJob = stopJob
        self.openTerminal = openTerminal
        self.openPreview = openPreview
    }
}

/// The card floating at the top right of a chat: where the agent works and
/// what it changed, then what it has under way, then, past a firmer rule,
/// what the person opened beside it.
struct ChatCardView: View, @MainActor Equatable {
    let card: ChatCard
    let apps: FolderApps
    let actions: ChatCardActions

    @AppStorage("foldedCardSections") private var folds = CardFolds()

    /// The actions do the same whichever time they were made.
    static func == (a: ChatCardView, b: ChatCardView) -> Bool {
        a.card == b.card && a.apps == b.apps
    }

    var body: some View {
        // A card taller than the chat scrolls inside itself.
        ViewThatFits(in: .vertical) {
            rows
            ScrollView { rows }.scrollBounceBehavior(.basedOnSize)
        }
        .frame(width: ChatColumn.card)
        .background(shape.fill(Palette.card))
        .clipShape(shape)
        .overlay(shape.strokeBorder(Palette.line))
        .elevation(.floating)
    }

    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Radius.panel, style: .continuous) }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 0) {
            head
            if card.reviews { changes }
            if let parent = card.parent { startedBy(parent) }
            ForEach(parts) { part in
                let section = part.id
                if section == .tools {
                    Rectangle().fill(Palette.line).frame(height: 2).padding(.vertical, 6)
                } else if !part.follows {
                    Rectangle().fill(Palette.line).frame(height: 1).padding(.horizontal, 8).padding(.vertical, 4)
                }
                SectionHead(
                    title: Self.title(section), count: card.count(section), urgent: card.urgent(section),
                    current: section == .tasks ? card.tasks?.current : nil, folded: part.folded
                ) { folds.toggle(section) }
                if !part.folded { content(section) }
            }
        }
        .padding(4)
        .font(.ui(.body))
    }

    /// A section and how it stands. The list is of these rather than of the
    /// sections: SwiftUI leaves a row of a list as it was while its element
    /// is the same, so a fold read inside the row showed only by chance.
    private struct Part: Identifiable {
        let id: ChatCard.Section
        let folded: Bool
        /// Under another folded heading and folded too: the two read as one
        /// list, with no rule between them.
        let follows: Bool
    }

    private var parts: [Part] {
        var above = false
        return card.sections.map { section in
            let folded = folds.contains(section)
            defer { above = folded }
            return Part(id: section, folded: folded, follows: folded && above)
        }
    }

    private static func title(_ section: ChatCard.Section) -> String {
        switch section {
        case .tasks: "Tasks"
        case .background: "Background"
        case .subagents: "Subagents"
        case .tools: "Tools"
        }
    }

    @ViewBuilder private func content(_ section: ChatCard.Section) -> some View {
        switch section {
        case .tasks:
            if let tasks = card.tasks {
                ForEach(Array(tasks.entries.enumerated()), id: \.offset) { _, task in
                    TaskRow(task: task, current: tasks.current)
                }
            }
        case .background:
            ForEach(card.servers, id: \.name) { ServerRow(server: $0) }
            ForEach(Array(card.jobs.enumerated()), id: \.offset) { _, job in
                BackgroundRow(job: job, stop: actions.stopJob)
            }
        case .subagents:
            ForEach(card.subagents, id: \.card.agent) { subagent in
                SubagentRow(subagent: subagent) { actions.openAgent(subagent.card.agent) }
            }
        case .tools:
            ForEach(card.terminals) { terminal in
                TerminalRow(terminal: terminal) { actions.openTerminal(terminal.id) }
            }
            ForEach(card.previews) { preview in
                CardRow(icon: .globe, open: { actions.openPreview(preview.id) }) {
                    Text(preview.title).lineLimit(1).truncationMode(.middle)
                }
                .help("Show the page")
            }
        }
    }

    // MARK: - The top rows

    private var head: some View {
        HStack(spacing: 8) {
            switch card.head {
            case .branch(let name, let base):
                CardIcon(.gitBranch)
                Text(name ?? "No branch")
                    .foregroundStyle(name == nil ? Palette.textTertiary : Palette.text)
                    .lineLimit(1).truncationMode(.middle)
                    .layoutPriority(1)
                    .help(name ?? "This folder is at a commit, not on a branch")
                if let base {
                    Text("from \(base)").foregroundStyle(Palette.textTertiary).lineLimit(1)
                }
            case .folder(let name):
                CardIcon(.folder)
                Text(name).lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 4)
            if let folder = card.editable {
                EditorButton(apps: apps, folder: folder, branch: branch).padding(.trailing, -4)
            }
        }
        .padding(.horizontal, 8)
        .frame(height: CardRow<EmptyView>.height)
    }

    private var branch: String? {
        if case .branch(let name, _) = card.head { return name }
        return nil
    }

    @ViewBuilder private var changes: some View {
        if let changes = card.changes {
            CardRow(icon: .review, open: actions.openReview) {
                Text(changes.files == 1 ? "1 file changed" : "\(changes.files) files changed").lineLimit(1)
                Spacer(minLength: 4)
                HStack(spacing: 4) {
                    if changes.added > 0 { Text("+\(changes.added)").foregroundStyle(Palette.added) }
                    if changes.removed > 0 { Text("−\(changes.removed)").foregroundStyle(Palette.removed) }
                }
                .monospacedDigit()
            }
            .help("Review changes")
        } else {
            CardRow(icon: .review, open: nil) {
                Text("No changes yet").foregroundStyle(Palette.textTertiary)
            }
        }
    }

    private func startedBy(_ parent: FleetCard) -> some View {
        CardRow(icon: .arrowUpLeft, open: { actions.openAgent(parent.agent) }) {
            Text("Started by").foregroundStyle(Palette.textSecondary)
            Text(parent.name.isEmpty ? String(localized: "New agent") : parent.name).lineLimit(1)
        }
        .help("Open the agent that started it")
    }
}

/// A row's icon, in the column every row's stands in.
private struct CardIcon: View {
    let icon: AmuxIcon
    init(_ icon: AmuxIcon) { self.icon = icon }
    var body: some View { Icon(icon, size: 14, optical: false).foregroundStyle(Palette.textSecondary).frame(width: 14) }
}

/// A row of the card: an icon and words, lit under the pointer where it
/// opens something.
private struct CardRow<Content: View>: View {
    static var height: CGFloat { 30 }

    let icon: AmuxIcon
    let open: (@MainActor () -> Void)?
    @ViewBuilder let content: Content

    var body: some View {
        let row = HStack(spacing: 8) {
            CardIcon(icon)
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 8)
        .frame(height: Self.height)
        .contentShape(Rectangle())
        if let open {
            Button(action: open) { row }.buttonStyle(HoverButtonStyle())
        } else {
            row
        }
    }
}

/// A section's heading, which folds it: its name, then at the end what a
/// fold must not hide, the current task, and the count.
private struct SectionHead: View {
    let title: String
    let count: String
    let urgent: ChatCard.Urgent?
    let current: String?
    let folded: Bool
    let toggle: @MainActor () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                Text(title).fontWeight(.medium).fixedSize()
                Spacer(minLength: 8)
                if folded {
                    if let urgent { mark(urgent) }
                    if let current, !current.isEmpty {
                        Text(current).foregroundStyle(Palette.textSecondary).lineLimit(1)
                    }
                }
                Text(count).monospacedDigit().fixedSize()
                Icon(folded ? .chevronRight : .chevronDown, size: 11, optical: false)
                    .foregroundStyle(Palette.textQuaternary)
            }
            .font(.ui(.meta))
            .foregroundStyle(Palette.textTertiary)
            .padding(.horizontal, 8)
            .frame(height: 26)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .accessibilityLabel(count.isEmpty ? title : "\(title), \(count)")
        .accessibilityHint(folded ? "Shows them" : "Folds them away")
    }

    @ViewBuilder private func mark(_ urgent: ChatCard.Urgent) -> some View {
        switch urgent {
        case .waiting:
            Icon(.needsYou, size: 13, optical: false).foregroundStyle(Palette.you)
                .help("A subagent is waiting on you").accessibilityLabel("A subagent is waiting on you")
        case .failed:
            Icon(.failed, size: 13, optical: false).foregroundStyle(Palette.failure)
                .help("A subagent failed").accessibilityLabel("A subagent failed")
        case .server:
            Icon(.triangleAlert, size: 13, optical: false).foregroundStyle(Palette.failure)
                .help("A tool server failed").accessibilityLabel("A tool server failed")
        }
    }
}

/// One of the agent's tasks, wrapping rather than cut: its words are all
/// the row has to say.
private struct TaskRow: View {
    let task: TaskLine
    /// The task under way, in its active form.
    let current: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(glyph, size: 14, optical: false)
                .foregroundStyle(task.mark == .current ? Palette.text : task.mark == .done ? Palette.textTertiary : Palette.textQuaternary)
                .frame(width: 14)
                .onLowercaseMiddle(.body)
            Text(task.mark == .current && !current.isEmpty ? current : task.subject)
                .fontWeight(task.mark == .current ? .medium : .regular)
                .foregroundStyle(task.mark == .current ? Palette.text : task.mark == .done ? Palette.textTertiary : Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .accessibilityElement(children: .combine)
        .accessibilityValue(task.mark == .done ? "Done" : task.mark == .current ? "Under way" : "To do")
    }

    private var glyph: AmuxIcon {
        switch task.mark {
        case .done: .circleCheck
        case .current: .circleDot
        case .todo: .circle
        }
    }
}

/// A command the agent left running, or a watch its provider keeps, and how
/// long it has run; under the pointer, Stop, which ends it alone.
private struct BackgroundRow: View {
    let job: JobRow
    let stop: @MainActor (String) -> Void
    @State private var hovering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                CardIcon(job.kind == .monitor ? .eye : .terminal)
                Text(ChatWords.firstLine(job.command))
                    .font(isCommand ? .mono(.small) : .ui(.body))
                    .foregroundStyle(job.stop == .stopping ? Palette.textTertiary : Palette.text)
                    .lineLimit(1)
                    .help(job.command)
                Spacer(minLength: 4)
                end
            }
            .frame(height: CardRow<EmptyView>.height)
            if case .refused(_, let error) = job.stop {
                Text(ChatWords.firstLine(error)).font(.ui(.meta)).foregroundStyle(Palette.failure)
                    .lineLimit(2).padding(.leading, 22).padding(.bottom, 6)
            }
        }
        .padding(.horizontal, 8)
        .background(RoundedRectangle(cornerRadius: Radius.row, style: .continuous).fill(hovering ? Palette.hover : .clear))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
    }

    private var isCommand: Bool { job.kind == .shell || job.kind == .unspecified }

    private var key: String? {
        switch job.stop {
        case .offered(let key), .refused(let key, _): key
        case .stopping, .unavailable: nil
        }
    }

    @ViewBuilder private var end: some View {
        if job.stop == .stopping {
            Text(ChatWords.stoppingJob).foregroundStyle(Palette.textTertiary).fixedSize()
        } else if let key, hovering {
            Button { stop(key) } label: {
                HStack(spacing: 4) {
                    Icon(.square, size: 10, optical: false)
                    Text("Stop")
                }
                .font(.ui(.meta))
                .padding(.horizontal, 6)
                .frame(height: 22)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.well))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(ChatWords.stopJobLeaves)
        } else {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                Text(ChatWords.ran(since: job.startedAtMs, now: context.date))
                    .monospacedDigit().foregroundStyle(Palette.textTertiary)
            }
            .fixedSize()
        }
    }
}

/// A tool server the agent is without, opening what the provider said. One
/// that failed is the card's one alarm, red for as long as it lasts. One that
/// needs signing in to is not broken, and can stay that way in every chat, so
/// it reads as any other row.
private struct ServerRow: View {
    let server: ServerView
    @State private var showing = false

    var body: some View {
        Button { showing = true } label: {
            HStack(spacing: 8) {
                if server.needsAuth {
                    CardIcon(.lock)
                } else {
                    Icon(.triangleAlert, size: 14, optical: false).frame(width: 14)
                }
                Text(ChatWords.failed(server)).lineLimit(1)
                Spacer(minLength: 4)
                if !server.error.isEmpty { Text("Details").foregroundStyle(Palette.textTertiary).fixedSize() }
            }
            .foregroundStyle(server.needsAuth ? Palette.text : Palette.failure)
            .padding(.horizontal, 8)
            .frame(height: CardRow<EmptyView>.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .disabled(server.error.isEmpty)
        .popover(isPresented: $showing, arrowEdge: .leading) {
            ScrollView {
                Text(server.error).font(.mono(.small)).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(14)
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(width: 360)
            .frame(maxHeight: 320)
            .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// An agent this one started. One simply running carries no mark.
private struct SubagentRow: View {
    let subagent: FamilyChild
    let open: @MainActor () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                Group {
                    if let mark = ProviderMark.glyph(subagent.card.provider) {
                        Icon(mark, size: 12, brand: true, optical: false)
                    } else {
                        Icon(.agent, size: 13, optical: false).foregroundStyle(Palette.textSecondary)
                    }
                }
                .frame(width: 14)
                Text(subagent.card.name.isEmpty ? String(localized: "New agent") : subagent.card.name).lineLimit(1)
                Spacer(minLength: 4)
                mark
            }
            .padding(.horizontal, 8)
            .frame(height: CardRow<EmptyView>.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .help(word)
        .accessibilityValue(word)
    }

    private var word: String {
        switch subagent.standing {
        case .waiting: "Waiting on you"
        case .failed: "Failed"
        case .away: "Its device is away"
        case .running, .over: "Running"
        }
    }

    @ViewBuilder private var mark: some View {
        switch subagent.standing {
        case .waiting:
            NeedsYouMark().padding(.trailing, -4)
        case .failed:
            Icon(.failed, size: 14, optical: false).foregroundStyle(Palette.failure)
        case .away:
            Icon(.offline, size: 14, optical: false).foregroundStyle(Palette.textTertiary)
        case .running, .over: EmptyView()
        }
    }
}

/// The fleet's mark for an agent waiting on the person, in its tinted
/// circle.
struct NeedsYouMark: View {
    static let size: CGFloat = 22

    var body: some View {
        Icon(.needsYou, size: 14, optical: false)
            .foregroundStyle(Palette.you)
            .frame(width: Self.size, height: Self.size)
            .background(Circle().fill(Palette.you.opacity(0.14)))
    }
}

/// A terminal the person opened: what it runs, and how that went once it
/// has. It is stopped in the terminal, not from here.
private struct TerminalRow: View {
    let terminal: ChatCard.Terminal
    let open: @MainActor () -> Void

    var body: some View {
        CardRow(icon: .terminal, open: open) {
            Text(terminal.words).font(terminal.isCommand ? .mono(.small) : .ui(.body)).lineLimit(1)
            Spacer(minLength: 4)
            switch terminal.end {
            case .failed: Text("failed").foregroundStyle(Palette.failure).fixedSize()
            case .exited: Text("exited").foregroundStyle(Palette.textTertiary).fixedSize()
            case nil: EmptyView()
            }
        }
        .help("Show the terminal")
    }
}
