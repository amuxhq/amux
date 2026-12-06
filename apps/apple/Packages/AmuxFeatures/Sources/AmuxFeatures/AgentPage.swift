import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// The agent's own page, the phone's version of the Mac's tool column: its
/// name and where it runs, then everything around the chat, each in a
/// section of its own: its task list, the agents it started (each opening
/// its chat) and the one that started it, the background jobs, the changed
/// files by folder for the chosen comparison, the tool servers that failed,
/// the usage windows near a limit and the context near its end. A section
/// is one more entry in `body`.
///
/// Opened by tapping the chat's title, from its menu, by swiping in from the
/// screen's right edge or by dragging the grip at the chat's edge. It asks
/// for the changed files while it is on screen, and again when the
/// comparison or the agent's totals move.
public struct AgentPage: View {
    @Environment(\.design) private var design
    let model: ChatModel
    let subject: ChatSubject
    let now: Date
    /// The agents this one started, and the one that started it.
    let family: FamilyHeader?
    /// Opens another agent's chat.
    let open: (AgentKey) -> Void
    /// The review page for the chosen comparison.
    let review: () -> Void
    /// The background job the person asked to stop, while they confirm.
    @State private var stopping: JobRow?

    /// `confirming` opens on that job's stop question, for a catalogue
    /// that shows it.
    public init(
        model: ChatModel, subject: ChatSubject, now: Date, family: FamilyHeader? = nil,
        confirming: JobRow? = nil, open: @escaping (AgentKey) -> Void = { _ in },
        review: @escaping () -> Void
    ) {
        self.model = model
        self.subject = subject
        self.now = now
        self.family = family
        self.open = open
        self.review = review
        _stopping = State(initialValue: confirming)
    }

    public var body: some View {
        let overview = model.overview
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                place
                if let tasks = overview?.tasks, !tasks.entries.isEmpty { self.tasks(tasks) }
                if family?.parent != nil || !(family?.children.isEmpty ?? true) { agents }
                if let overview, !overview.jobs.isEmpty { background(overview.jobs) }
                changes(overview?.changes)
                if let overview, !overview.failedServers.isEmpty { servers(overview.failedServers) }
                if let usage = overview?.usageNearLimit { self.usage(usage) }
                if let context = model.context, let left = ChatWords.contextLeft(context) {
                    self.context(left, context)
                }
            }
            .padding(24)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onAppear { model.showOverview(true) }
        .onDisappear { model.showOverview(false) }
        .identified("chat.overview")
    }

    // MARK: Tasks

    /// The agent's task list, done ones faint, the current one bold.
    private func tasks(_ tasks: TasksView) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionHead(title: String(localized: "Tasks"), trailing: "\(tasks.done)/\(tasks.total)")
            ForEach(Array(tasks.entries.enumerated()), id: \.offset) { index, entry in
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Image(systemName: Self.glyph(entry.mark))
                        .font(.system(size: 13, weight: entry.mark == .done ? .semibold : .regular))
                        .foregroundStyle(entry.mark == .todo ? design.inkMuted.color : design.inkFaint.color)
                        .frame(width: 18)
                    Text(verbatim: entry.subject)
                        .designFont(entry.mark == .current ? .bodyEmphasis : .body, design)
                        .foregroundStyle(entry.mark == .done ? design.inkFaint.color : design.ink.color)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
                .identified("chat.tasks.\(index)", label: entry.subject, value: "\(entry.mark)")
            }
        }
    }

    private static func glyph(_ mark: TaskMark) -> String {
        switch mark {
        case .done: "checkmark"
        case .current: "circle.inset.filled"
        case .todo: "circle"
        }
    }

    // MARK: Agents

    /// The agent that started this one, then the ones it started, each a
    /// row that opens that agent's chat.
    private var agents: some View {
        VStack(alignment: .leading, spacing: 4) {
            SectionHead(
                title: String(localized: "Agents"),
                trailing: (family?.children.isEmpty ?? true) ? nil : "\(family?.children.count ?? 0)")
            if let parent = family?.parent {
                agentRow(parent, words: String(localized: "Started this agent"), id: "chat.family.parent")
            }
            ForEach(family?.children ?? [], id: \.agent) { child in
                agentRow(child, words: ChatWords.childState(child), id: "chat.family.\(child.name)")
            }
        }
    }

    private func agentRow(_ card: FleetCard, words: String, id: String) -> some View {
        let waiting = card.attention == .needsYou || card.familyAttention == .needsYou
        return Button { open(card.agent) } label: {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: card.name)
                        .designFont(.identifier, design)
                        .foregroundStyle(design.ink.color)
                        .lineLimit(1)
                    Text(verbatim: words)
                        .designFont(.monoSmall, design)
                        .foregroundStyle(waiting ? design.accent.color : design.inkFaint.color)
                        .lineLimit(1)
                }
                Spacer(minLength: 6)
                Image(systemName: "chevron.right")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(design.inkFaint.color)
            }
            .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .accessibilityLabel("\(card.name), \(words)")
        .identified(id, label: card.name, value: waiting ? "needs-you" : nil)
    }

    // MARK: Where it runs

    /// The name, and the host, folder and address in full: the title pill
    /// shortens all three to fit the bar. The branch is said only here: a
    /// fleet row has no room for it beside the name it would crowd.
    private var place: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            Text(subject.name)
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: Space.m, verticalSpacing: Space.s) {
                if !subject.host.isEmpty { fact(String(localized: "Device"), subject.host) }
                if !subject.directory.isEmpty { fact(String(localized: "Directory"), subject.directory) }
                if let branch = subject.branch, !branch.isEmpty {
                    fact(String(localized: "Branch"), branch, identifier: "chat.overview.branch")
                }
                fact(String(localized: "Address"), subject.address)
            }
        }
        .identified("chat.place", label: subject.address)
    }

    private func fact(_ label: String, _ value: String, identifier: String? = nil) -> some View {
        SwiftUI.GridRow {
            Text(label)
                .designFont(.caption, design)
                .foregroundStyle(design.inkFaint.color)
            let shown = Text(value)
                .designFont(.monoSmall, design)
                .foregroundStyle(design.inkMuted.color)
                .textSelection(.enabled)
            if let identifier {
                shown.identified(identifier, label: label, value: value)
            } else {
                shown
            }
        }
    }

    // MARK: Background

    /// The jobs still running. One the agent's kind can stop alone is a
    /// button; a tap opens a card under it that asks first, naming it. The
    /// agent keeps running either way.
    private func background(_ jobs: [JobRow]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHead(title: String(localized: "Background"), trailing: "\(jobs.count)")
            ForEach(Array(jobs.enumerated()), id: \.offset) { index, job in
                if let key = Self.stopKey(job) {
                    Button { stopping = stopping == job ? nil : job } label: { self.job(job, index: index) }
                        .buttonStyle(.amuxControl)
                        .accessibilityHint(Text(ChatWords.stopJob(job)))
                    if stopping == job { confirm(job, key: key) }
                } else {
                    self.job(job, index: index)
                }
            }
        }
    }

    /// "Stop cargo test? The agent keeps running.", with Stop and Cancel.
    private func confirm(_ job: JobRow, key: String) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: ChatWords.stopJob(job))
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Text(verbatim: ChatWords.stopJobLeaves)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
            }
            HStack(spacing: 10) {
                Button {
                    stopping = nil
                    model.stopJob(key)
                } label: {
                    ActionLabel(String(localized: "Stop"), kind: .destructive, fill: true)
                }
                .buttonStyle(.amuxControl)
                .identified("chat.overview.stop", label: String(localized: "Stop"))
                Button { stopping = nil } label: {
                    ActionLabel(String(localized: "Cancel"), kind: .quiet, fill: true)
                }
                .buttonStyle(.amuxControl)
                .identified("chat.overview.stop-cancel", label: String(localized: "Cancel"))
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: design.metrics.cardRadius, style: .continuous)
                .fill(design.raised.color))
        .accessibilityElement(children: .contain)
    }

    /// The key a stop names, for a job the person can stop now.
    private static func stopKey(_ job: JobRow) -> String? {
        switch job.stop {
        case .offered(let key), .refused(let key, _): key
        case .unavailable, .stopping: nil
        }
    }

    private func job(_ job: JobRow, index: Int) -> some View {
        let ran = ChatWords.ran(since: job.startedAtMs, now: now)
        return VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 10) {
                Text(verbatim: ChatWords.firstLine(job.command))
                    .designFont(.mono, design)
                    .foregroundStyle(design.ink.color)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 6)
                if case .stopping = job.stop {
                    Text(verbatim: ChatWords.stoppingJob)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                } else {
                    Text(verbatim: ran)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkFaint.color)
                        // How long a job has run moves with the clock.
                        .reported("chat.overview.job.\(index).age.volatile")
                }
                if Self.stopKey(job) != nil {
                    Image(systemName: "stop.circle")
                        .foregroundStyle(design.inkMuted.color)
                        .accessibilityHidden(true)
                }
            }
            if case .refused(_, let error) = job.stop {
                Text(verbatim: ChatWords.firstLine(error))
                    .designFont(.caption, design)
                    .foregroundStyle(design.accent.color)
                    .lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .identified("chat.overview.job.\(index)", label: job.command, value: ran)
    }

    // MARK: Changes

    @ViewBuilder
    private func changes(_ changes: Changes?) -> some View {
        let comparisons = model.comparisons
        let totals = model.changes
        VStack(alignment: .leading, spacing: 10) {
            SectionHead(
                title: String(localized: "Changes"),
                // What is listed, once it is; until then the totals the
                // frame carries.
                trailing: (changes?.totals ?? totals).map { ChatWords.files(Int($0.files)) })
            if comparisons.count > 1 {
                Picker(
                    String(localized: "Compare"),
                    selection: Binding(get: { model.comparison }, set: { model.compare($0) })
                ) {
                    ForEach(comparisons, id: \.self) { comparison in
                        Text(ChatWords.comparison(comparison, base: model.listedBase)).tag(comparison)
                    }
                }
                .pickerStyle(.segmented)
                .identified("chat.overview.comparison", value: model.comparison.rawValue)
            }
            if let changes, changes.totals.files > 0 {
                ForEach(Array(changes.folders.enumerated()), id: \.offset) { _, folder in
                    self.folder(folder)
                }
                Button(action: review) {
                    Text("Review changes")
                        .designFont(.bodyEmphasis, design)
                        .foregroundStyle(design.accent.color)
                        .frame(minHeight: 44)
                }
                .buttonStyle(.amuxControl)
                .identified("chat.overview.review", label: String(localized: "Review changes"))
            } else {
                // A listing that came back empty is the answer, even while
                // the last turn's totals still count files the folder has
                // since dropped.
                Text(changes == nil && totals != nil
                    ? String(localized: "Listing the changed files…") : String(localized: "Nothing changed"))
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkFaint.color)
                    .identified("chat.overview.changes.none")
            }
        }
    }

    /// A folder's path, then its files under it; files at the root stand
    /// alone.
    private func folder(_ folder: Folder) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if !folder.path.isEmpty {
                Text(verbatim: folder.path)
                    .designFont(.monoSmall, design)
                    .foregroundStyle(design.inkFaint.color)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            ForEach(folder.files, id: \.path) { file in
                HStack(spacing: 10) {
                    Text(verbatim: ChatWords.changedFile(file))
                        .designFont(.mono, design)
                        .foregroundStyle(file.status == .deleted ? design.inkFaint.color : design.ink.color)
                        .strikethrough(file.status == .deleted)
                        .lineLimit(1)
                        .truncationMode(.head)
                    Spacer(minLength: 6)
                    HStack(spacing: 5) {
                        if file.added > 0 {
                            Text(verbatim: "+\(file.added)").foregroundStyle(design.added.color)
                        }
                        if file.removed > 0 {
                            Text(verbatim: "\u{2212}\(file.removed)").foregroundStyle(design.removed.color)
                        }
                    }
                    .designFont(.monoSmall, design)
                }
                .padding(.leading, folder.path.isEmpty ? 0 : 14)
                .accessibilityElement(children: .combine)
                .identified(
                    "chat.overview.file.\(file.path)", label: ChatWords.changedPath(file),
                    value: ChatWords.counts(added: file.added, removed: file.removed))
            }
        }
    }

    // MARK: Tool servers

    private func servers(_ servers: [ServerView]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHead(title: String(localized: "Tool servers"), trailing: "\(servers.count)")
            ForEach(servers, id: \.name) { server in
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: ChatWords.failed(server))
                        .designFont(.body, design)
                        .foregroundStyle(design.accent.color)
                    if !server.error.isEmpty {
                        Text(verbatim: ChatWords.firstLine(server.error))
                            .designFont(.caption, design)
                            .foregroundStyle(design.inkFaint.color)
                            .lineLimit(2)
                    }
                }
                .accessibilityElement(children: .combine)
                .identified("chat.overview.server.\(server.name)", label: ChatWords.failed(server))
            }
        }
    }

    // MARK: Context

    /// How full the conversation's context is, while that is worth saying:
    /// near its end the agent compacts what it remembers.
    private func context(_ left: String, _ context: ContextView) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHead(title: String(localized: "Context"), trailing: left)
            Text(verbatim: ChatWords.contextUsed(context))
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
        }
        .accessibilityElement(children: .combine)
        .identified("chat.overview.context", label: left)
    }

    // MARK: Usage

    private func usage(_ usage: UsageView) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHead(
                title: String(localized: "Usage"),
                trailing: usage.blocked ? String(localized: "limit reached") : String(localized: "near a limit"))
            ForEach(Array(usage.windows.enumerated()), id: \.offset) { index, window in
                let label = ChatWords.usageLabel(window.label)
                let detail = ChatWords.usageDetail(window, now: now)
                let loud = window.state == .blocked || window.state == .nearLimit
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text(verbatim: label)
                        Spacer(minLength: 6)
                        Text(verbatim: ChatWords.used(window))
                    }
                    .designFont(.body, design)
                    .foregroundStyle(window.state == .blocked ? design.accent.color
                                     : loud ? design.ink.color : design.inkMuted.color)
                    if let detail {
                        Text(verbatim: detail)
                            .designFont(.caption, design)
                            .foregroundStyle(design.inkFaint.color)
                            // When a window resets is read against the clock.
                            .reported("chat.overview.usage.\(index).detail.volatile")
                    }
                }
                .accessibilityElement(children: .combine)
                .identified(
                    "chat.overview.usage.\(index)", label: label, value: ChatWords.used(window))
            }
            if let credits = usage.credits {
                Text(verbatim: String(localized: "Credits \(credits)"))
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkFaint.color)
            }
        }
    }
}
