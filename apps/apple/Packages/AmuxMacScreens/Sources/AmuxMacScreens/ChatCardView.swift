import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// The card floating at the top right of a chat: where the agent works and
/// what it changed, then what it has under way, each part under a heading
/// that folds it.
struct ChatCardView: View {
    let chat: ChatId
    let card: CardView
    /// The agent's offer to open its folder in the person's app, hidden
    /// where the folder is not on this Mac.
    var openFolder: Offer = .hidden
    @Environment(\.desk) private var desk

    var body: some View {
        // A card taller than the chat scrolls inside itself.
        ViewThatFits(in: .vertical) {
            rows
            ScrollView { rows }.scrollBounceBehavior(.basedOnSize)
        }
        .background(shape.fill(Palette.card))
        .clipShape(shape)
        .overlay(shape.strokeBorder(Palette.line))
        .elevation(.floating)
        .alert(
            stopTitle, isPresented: Binding(get: { card.stopping != nil }, set: { _ in }), presenting: card.stopping
        ) { question in
            Button("Cancel", role: .cancel) { desk.press(question.keep) }
            Button("Stop", role: .destructive) { desk.press(question.stop) }
        } message: { _ in
            Text("It can’t be had back.")
        }
    }

    private var stopTitle: String {
        guard let question = card.stopping else { return "" }
        return question.job.map { String(localized: "Stop \($0)?") } ?? String(localized: "Stop this agent?")
    }

    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Radius.panel, style: .continuous) }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 0) {
            head
            if card.worksIn.reviews { changes }
            if let parent = card.parent { startedBy(parent) }
            if let notDone = card.notDone { NotDoneRow(notDone: notDone) }
            if card.stopAgent.shown {
                CardRow(icon: .square, open: { desk.press(card.stopAgent) }) { Text("Stop This Agent") }
                    .disabled(card.stopAgent.ready == nil)
            }
            ForEach(Array(card.sections.enumerated()), id: \.element.section) { at, line in
                // Under another folded heading and folded too, the two read
                // as one list, with no rule between them.
                let follows = line.folded && at > 0 && card.sections[at - 1].folded
                if !follows {
                    Rectangle().fill(Palette.line).frame(height: 1).padding(.horizontal, 8).padding(.vertical, 4)
                }
                SectionHead(
                    title: Self.title(line.section), count: count(line), urgent: line.urgent,
                    current: line.section == .tasks ? card.tasks?.current : nil, folded: line.folded, fold: line.fold)
                if !line.folded { content(line.section) }
            }
        }
        .padding(4)
        .font(.ui(.body))
    }

    private static func title(_ section: AmuxAppCore.Section) -> String {
        switch section {
        case .tasks: "Tasks"
        case .background: "Background"
        case .subagents: "Subagents"
        }
    }

    /// Of tasks, how many of all are done; of the rest, how many lines.
    private func count(_ line: SectionLine) -> String {
        if line.section == .tasks, let tasks = card.tasks { return "\(line.count)/\(tasks.total)" }
        return "\(line.count)"
    }

    @ViewBuilder private func content(_ section: AmuxAppCore.Section) -> some View {
        switch section {
        case .tasks:
            if let tasks = card.tasks {
                ForEach(Array(tasks.entries.enumerated()), id: \.offset) { _, task in
                    TaskRow(task: task, current: tasks.current)
                }
            }
        case .background:
            ForEach(card.servers, id: \.name) { ServerRow(server: $0) }
            ForEach(Array(card.jobs.enumerated()), id: \.offset) { _, job in BackgroundRow(job: job) }
        case .subagents:
            ForEach(card.subagents, id: \.card.agent) { SubagentRow(subagent: $0) }
            if !card.over.isEmpty { OverRow(over: card.over) }
        }
    }

    // MARK: - The top rows

    private var head: some View {
        HStack(spacing: 8) {
            if card.worksIn.repository {
                let name = card.worksIn.branch
                CardIcon(.gitBranch)
                Text(name ?? "No branch")
                    .foregroundStyle(name == nil ? Palette.textTertiary : Palette.text)
                    .lineLimit(1).truncationMode(.middle)
                    .layoutPriority(1)
                    .help(name ?? "This folder is at a commit, not on a branch")
                if let base = card.worksIn.base {
                    Text("from \(base)").foregroundStyle(Palette.textTertiary).lineLimit(1)
                }
            } else {
                CardIcon(.folder)
                Text(folderName).lineLimit(1).truncationMode(.middle)
                    .help(card.worksIn.folder)
            }
            Spacer(minLength: 4)
            if openFolder.shown {
                EditorButton(folder: card.worksIn.folder, branch: card.worksIn.branch, open: openFolder)
            }
        }
        .padding(.horizontal, 8)
        .frame(height: CardRow<EmptyView>.height)
    }

    private var folderName: String {
        let folder = card.worksIn.folder
        return folder.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? folder
    }

    @ViewBuilder private var changes: some View {
        if let changes = card.worksIn.changes {
            CardRow(icon: .review, open: { desk.send(.tools(chat, .open(.review))) }) {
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

    private func startedBy(_ parent: RelatedAgent) -> some View {
        CardRow(icon: .arrowUpLeft, open: { desk.press(parent.go) }) {
            Text("Started by").foregroundStyle(Palette.textSecondary)
            Text(parent.card.name.isEmpty ? String(localized: "New agent") : parent.card.name).lineLimit(1)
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

/// What was asked of the agent and not done, until put away.
private struct NotDoneRow: View {
    let notDone: NotDoneView
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(.triangleAlert, size: 13, optical: false).foregroundStyle(Palette.caution).frame(width: 14)
            Text(words).font(.ui(.meta)).foregroundStyle(Palette.text)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 4)
            ActButton(notDone.putAway) {
                Icon(.x, size: 11, optical: false).foregroundStyle(Palette.textSecondary)
                    .frame(width: 18, height: 18).contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .help("Dismiss")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }

    private var words: String {
        let asked = switch notDone.asked {
        case .stop: String(localized: "The agent didn’t stop")
        case .set(.model(let model)): String(localized: "The model didn’t change to \(model)")
        case .set(.effort(let effort)): String(localized: "The effort didn’t change to \(effort)")
        case .set: String(localized: "The setting didn’t change")
        }
        guard let detail = notDone.why?.detail, !detail.isEmpty else { return asked }
        return "\(asked): \(detail)"
    }
}

/// A section's heading, which folds it: its name, then at the end what a
/// fold must not hide, the current task, and the count.
private struct SectionHead: View {
    let title: String
    let count: String
    let urgent: Urgent?
    let current: String?
    let folded: Bool
    let fold: Offer
    @Environment(\.desk) private var desk

    var body: some View {
        Button { desk.press(fold) } label: {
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
        .disabled(fold.ready == nil)
        .accessibilityLabel(count.isEmpty ? title : "\(title), \(count)")
        .accessibilityHint(folded ? "Shows them" : "Folds them away")
    }

    @ViewBuilder private func mark(_ urgent: Urgent) -> some View {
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
                .foregroundStyle(
                    task.mark == .current
                        ? Palette.text : task.mark == .done ? Palette.textTertiary : Palette.textQuaternary
                )
                .frame(width: 14)
                .onLowercaseMiddle(.body)
            Text(task.mark == .current && !current.isEmpty ? current : task.subject)
                .fontWeight(task.mark == .current ? .medium : .regular)
                .foregroundStyle(
                    task.mark == .current
                        ? Palette.text : task.mark == .done ? Palette.textTertiary : Palette.textSecondary
                )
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
/// long it has run; under the pointer, Stop, which ends it alone. Clicked,
/// it goes to the step that started it.
private struct BackgroundRow: View {
    let job: JobLine
    @Environment(\.desk) private var desk
    @State private var hovering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                CardIcon(job.kind == .monitor ? .eye : .terminal)
                Text(ChatWords.firstLine(job.words))
                    .font(isCommand ? .mono(.small) : .ui(.body))
                    .foregroundStyle(job.stopping ? Palette.textTertiary : Palette.text)
                    .lineLimit(1)
                    .help(job.words)
                Spacer(minLength: 4)
                end
            }
            .frame(height: CardRow<EmptyView>.height)
            if let refused = job.refused {
                Text(ChatWords.firstLine(refused)).font(.ui(.meta)).foregroundStyle(Palette.failure)
                    .lineLimit(2).padding(.leading, 22).padding(.bottom, 6)
            }
        }
        .padding(.horizontal, 8)
        .background(
            RoundedRectangle(cornerRadius: Radius.row, style: .continuous).fill(hovering ? Palette.hover : .clear)
        )
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture { desk.press(job.show) }
    }

    private var isCommand: Bool { job.kind == .shell || job.kind == .unspecified }

    @ViewBuilder private var end: some View {
        if job.stopping {
            Text(ChatWords.stoppingJob).foregroundStyle(Palette.textTertiary).fixedSize()
        } else if job.stop.shown, hovering {
            Button { desk.press(job.stop) } label: {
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
            .disabled(job.stop.ready == nil)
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
    let subagent: RelatedAgent
    @Environment(\.desk) private var desk

    var body: some View {
        Button { desk.press(subagent.go) } label: {
            HStack(spacing: 8) {
                AgentMark(card: subagent.card)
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
        case .running, .over, nil: "Running"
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
        case .running, .over, nil: EmptyView()
        }
    }
}

/// The agents it started that are over, one line between them, each
/// opened from its menu.
private struct OverRow: View {
    let over: [RelatedAgent]
    @Environment(\.desk) private var desk

    var body: some View {
        Menu {
            ForEach(over, id: \.card.agent) { agent in
                ActButton(agent.go) {
                    Text(agent.card.name.isEmpty ? String(localized: "New agent") : agent.card.name)
                }
            }
        } label: {
            HStack(spacing: 8) {
                CardIcon(.circleCheck)
                Text(over.count == 1 ? "1 finished" : "\(over.count) finished")
                    .foregroundStyle(Palette.textSecondary)
                Spacer(minLength: 4)
            }
            .padding(.horizontal, 8)
            .frame(height: CardRow<EmptyView>.height)
            .contentShape(Rectangle())
        }
        .menuStyle(.button)
        .buttonStyle(HoverButtonStyle())
        .menuIndicator(.hidden)
    }
}

/// An agent's mark: its provider's, else the plain agent glyph.
private struct AgentMark: View {
    let card: FleetCard

    var body: some View {
        Group {
            if let mark = ProviderMark.glyph(card.provider) {
                Icon(mark, size: 12, brand: true, optical: false)
            } else {
                Icon(.agent, size: 13, optical: false).foregroundStyle(Palette.textSecondary)
            }
        }
        .frame(width: 14)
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
