import AmuxValues
import AmuxWords
import SwiftUI

/// An open agent: its chat down the reading width, and under it the ask it
/// waits on or the composer. Where it works, its relatives and the tools
/// that open its folder sit in the window's bar above, not over the chat.
public struct ChatPane: View {
    let chat: any ChatSurface
    /// The agent's row in the fleet: its name, host and place.
    let row: FleetRow?
    let actions: AgentActions
    /// The chat's feed as the app keeps it between visits, its rows laid
    /// out and the reader's place held; nil makes one for this screen.
    let feed: ChatFeedView?

    public init(
        chat: any ChatSurface, row: FleetRow?, feed: ChatFeedView? = nil, actions: AgentActions = AgentActions()
    ) {
        self.chat = chat
        self.row = row
        self.feed = feed
        self.actions = actions
    }

    public var body: some View {
        VStack(spacing: 0) {
            Feed(chat: chat, feed: feed, host: host, openChanges: actions.openChanges, openAgent: actions.openAgent)
            Footer(chat: chat, row: row, host: host, openReview: actions.openChanges)
                // What the person was doing in one chat's composer or ask
                // stays with that chat.
                .id(ObjectIdentifier(chat))
        }
    }

    private var host: String { row.map { PlaceNames.host($0.hostName) } ?? "its device" }
}

/// The rows, oldest first, following the newest while the reader is there,
/// and a way back to the newest once they leave it.
private struct Feed: View {
    let chat: any ChatSurface
    let feed: ChatFeedView?
    let host: String
    let openChanges: @MainActor () -> Void
    let openAgent: @MainActor (AgentKey) -> Void

    var body: some View {
        ChatFeed(
            chat: chat, kept: feed, host: host, actions: FeedActions(openChanges: openChanges, openAgent: openAgent))
            // What scrolls under the panel's top fades rather than being cut.
            .overlay(alignment: .top) {
                LinearGradient(colors: [Palette.content, Palette.content.opacity(0)], startPoint: .top, endPoint: .bottom)
                    .frame(height: 16)
                    .allowsHitTesting(false)
            }
            .overlay(alignment: .bottom) { ToNewest(chat: chat) }
    }
}

/// The way back to the newest row the feed offers, as the phone offers it:
/// "New activity" while rows that arrived are held for a reader in history,
/// otherwise a round arrow while they are away from the bottom.
public enum NewestOffer: Equatable, Sendable {
    case newActivity
    case arrow

    @MainActor
    public static func of(_ chat: any ChatSurface) -> NewestOffer? {
        if chat.newActivity { return .newActivity }
        return chat.following ? nil : .arrow
    }
}

private struct ToNewest: View {
    let chat: any ChatSurface

    var body: some View {
        Group {
            switch NewestOffer.of(chat) {
            case .newActivity?:
                Button { chat.jumpToNewest() } label: {
                    HStack(spacing: 5) {
                        Icon("arrow-down", size: 12)
                        Text("New activity")
                    }
                    .font(.ui(.meta, weight: .medium))
                    .padding(.horizontal, 12)
                    .frame(height: 28)
                    .background(Capsule().fill(Palette.raised))
                    .overlay(Capsule().strokeBorder(Palette.line))
                    .elevation(.raised)
                    .contentShape(Capsule())
                }
                .help("Go to newest")
            case .arrow?:
                Button { chat.jumpToNewest() } label: {
                    Icon("arrow-down", size: 14)
                        .frame(width: 28, height: 28)
                        .background(Circle().fill(Palette.raised))
                        .overlay(Circle().strokeBorder(Palette.line))
                        .elevation(.raised)
                        .contentShape(Circle())
                }
                .help("Go to newest")
                .accessibilityLabel("Go to newest")
            case nil:
                EmptyView()
            }
        }
        .buttonStyle(.plain)
        .padding(.bottom, 10)
    }
}

/// One thing in the feed, as its hosted view draws it and as the feed
/// measures it.
struct FeedCellContent: View {
    let chat: any ChatSurface
    let item: FeedItem
    /// The activity, for the row it names as at work; handed in by the
    /// feed, so no other row redraws when it moves.
    let live: Activity?
    let host: String
    let openAgent: @MainActor (AgentKey) -> Void

    var body: some View {
        switch item {
        case .older:
            if let older = chat.olderNotice {
                Text(older).font(.ui(.meta)).foregroundStyle(Palette.textTertiary)
                    .frame(maxWidth: .infinity)
                    .padding(.bottom, 12)
            }
        case .loading:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Loading chat from \(host)…").foregroundStyle(Palette.textSecondary)
            }
            .font(.ui(.body))
            .frame(maxWidth: .infinity)
            .padding(.top, 40)
        case .blank:
            Text("Nothing here yet. Write to the agent below to start.")
                .font(.ui(.body))
                .foregroundStyle(Palette.textTertiary)
                .frame(maxWidth: .infinity)
                .padding(.top, 40)
        case .row(let id):
            RowCell(chat: chat, id: id, live: live, host: host, openAgent: openAgent)
        case .landing(let index):
            if index < chat.landing.count {
                let prompt = chat.landing[index]
                VStack(alignment: .trailing, spacing: 2) {
                    PromptBubble(segments: prompt.text.map(\.segment), steered: false)
                    Text(ChatWords.underway(prompt.underway, host: host))
                        .font(.ui(.caption))
                        .foregroundStyle(Palette.textTertiary)
                }
                .padding(.bottom, 12)
            }
        case .activity:
            ActivityLine(chat: chat)
        }
    }
}

/// One row, read on its own so that only it redraws when it moves. Every
/// row the feed hands over draws, placed as given: a finished turn's line
/// is a row of its own.
private struct RowCell: View {
    let chat: any ChatSurface
    let id: String
    /// The activity, when it is this row at work: the row then carries
    /// the working dot and the time, and the activity line stands aside.
    let live: Activity?
    let host: String
    let openAgent: @MainActor (AgentKey) -> Void

    var body: some View {
        if let row = chat.row(id) {
            ChatRow(
                row: row, expanded: chat.isExpanded(row.id),
                rail: RailJoin.of(row, next: chat.row(below: row.id)),
                closing: chat.closing(under: row.id),
                bytes: chat.bytes(of:),
                opened: chat.opened(by: row),
                groupState: row.group.flatMap(chat.state(of:)),
                toggle: { chat.toggle(row.id) },
                toggleRun: { if let run = row.run { chat.toggleRun(run) } },
                toggleGroup: { if let group = row.group { chat.toggleGroup(group) } },
                toggleTurn: { if case .turnLine(let line) = row.kind { chat.toggleTurn(line, at: row.id) } },
                openAgent: { openAgent($0) },
                host: host)
            .environment(\.liveStep, live)
        }
    }
}

extension ActivityKind {
    var isRunningStep: Bool {
        if case .running = self { return true }
        return false
    }

    var isSubagents: Bool {
        if case .subagents = self { return true }
        return false
    }

    var isBackground: Bool {
        if case .background = self { return true }
        return false
    }
}

extension EnvironmentValues {
    /// The activity, for the one row it names as at work.
    @Entry var liveStep: Activity?
    /// How a review sent into the chat opens its round.
    @Entry var reviewRounds = ReviewRounds()
}

/// What a sent review's chip opens: its round, read from the agent's host,
/// and from there the review as it is now.
struct ReviewRounds {
    var read: @MainActor (SentReviewRef) async -> ReviewPage? = { _ in nil }
    var openReview: @MainActor () -> Void = {}
}

/// The time a step has been at work, counting.
struct LiveTime: View {
    let activity: Activity

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let elapsed = activity.sinceMs > 0
                ? activity.elapsedMs + Int64(max(0, context.date.timeIntervalSince1970 * 1000 - Double(activity.sinceMs)))
                : activity.elapsedMs
            Text(ChatWords.duration(elapsed / 1_000 * 1_000)).monospacedDigit()
        }
    }
}

/// What the agent is doing now, under the newest row.
private struct ActivityLine: View {
    let chat: any ChatSurface

    var body: some View {
        // A step at work says so itself, with its time.
        if let activity = chat.frame?.composer.activity, !activity.kind.isRunningStep {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                // With no start time the elapsed time stands as given.
                let elapsed = activity.sinceMs > 0
                    ? activity.elapsedMs
                        + Int64(max(0, context.date.timeIntervalSince1970 * 1000 - Double(activity.sinceMs)))
                    : activity.elapsedMs
                let parts = ChatWords.activityParts(
                    activity.kind, elapsedMs: elapsed, subject: nil,
                    sinceMs: activity.sinceMs, subagents: chat.liveSubagents)
                // The subagents' group row above says how they stand; this
                // line only says the agent waits on them, and how long.
                let words = activity.kind.isSubagents ? "Waiting on subagents" : parts.words
                let time = activity.kind.isSubagents
                    ? (elapsed > 0 ? ChatWords.duration(elapsed / 1_000 * 1_000) : nil) : parts.time
                HStack(spacing: 10) {
                    Working(size: GridLine.cell).offset(y: 1.5)
                    Text(words).foregroundStyle(Palette.textSecondary)
                    if let subject = parts.subject {
                        Text(subject).font(.mono(.meta)).foregroundStyle(Palette.textSecondary)
                    }
                    if let time {
                        Text(time).foregroundStyle(Palette.textTertiary).monospacedDigit()
                    }
                    // Work past a turn is the agent's: counted beside what
                    // it does now, never on a turn.
                    if chat.backgroundJobs > 0, !activity.kind.isBackground {
                        Text(ChatWords.inBackground(chat.backgroundJobs))
                            .foregroundStyle(Palette.textTertiary)
                    }
                }
                .font(.ui(.body))
                .padding(.top, 2)
                .padding(.bottom, 8)
            }
        }
    }
}

/// What stands under the feed, one thing at a time, as on the phone: an
/// open ask takes the composer's place until it is answered; a chat that
/// ended says so instead; otherwise the composer, with the prompts queued
/// for the agent above it. An ask the agent exited with stays above the
/// composer as a record. The draft outlives all of them.
private struct Footer: View {
    let chat: any ChatSurface
    let row: FleetRow?
    let host: String
    let openReview: @MainActor () -> Void

    var body: some View {
        VStack(spacing: 8) {
            if let notice = chat.notice {
                Text(notice).font(.ui(.meta)).foregroundStyle(Palette.failure)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if let ended = chat.frame?.ended {
                // The ask the agent ended with stays as a record above it.
                if let ask = chat.ask {
                    AskCardView(card: ask, chat: chat)
                }
                Text(ended).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 8)
            } else if let ask = chat.ask, ask.state != .dismissed {
                AskCardView(card: ask, chat: chat)
            } else {
                if let ask = chat.ask {
                    AskCardView(card: ask, chat: chat)
                }
                if let stop = chat.frame?.composer.mode.nativeStop {
                    NativeBar(chat: chat, stop: stop)
                } else if chat.frame?.composer.mode == .ended {
                    // Its program cannot reopen the conversation: there is
                    // nowhere to type, only what says so.
                    Text(ChatWords.endedForGood(provider: chat.frame?.provider.name ?? "")).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, 8)
                } else {
                    if let signIn = chat.frame?.signIn {
                        SignInNotice(signIn: signIn, host: host)
                    }
                    if let frame = chat.frame, !frame.queue.isEmpty {
                        QueueList(chat: chat, queue: frame.queue)
                    }
                    Composer(
                        chat: chat, name: row?.name ?? chat.frame?.name ?? "agent", host: host, reach: row?.hostReach,
                        openReview: openReview)
                }
            }
        }
        .frame(maxWidth: Metrics.reading)
        .padding(.horizontal, Metrics.gutter)
        .padding(.bottom, 18)
        .frame(maxWidth: .infinity)
    }
}

/// Where the composer stands in a provider subagent's chat. Claude and
/// Codex let only the parent's model talk to a subagent they run, so there
/// is no field: one quiet bar says what runs it and that it takes no
/// messages, with its own Stop where the provider stops one subagent on
/// request. ⌘. stops it, as it stops a turn elsewhere.
private struct NativeBar: View {
    let chat: any ChatSurface
    let stop: JobStop

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                Icon("bot", size: 15).foregroundStyle(Palette.textSecondary)
                VStack(alignment: .leading, spacing: 1) {
                    Text(ChatWords.nativeRunner(chat.frame?.provider.name)).foregroundStyle(.primary)
                    Text(ended ?? ChatWords.nativeTakesNoMessages).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
                Spacer(minLength: 12)
                control
            }
            if case .refused(_, let error) = stop {
                Text(error).font(.ui(.meta)).foregroundStyle(Palette.failure)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, 25)
            }
        }
        .font(.ui(.body))
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .background(RoundedRectangle(cornerRadius: Radius.composer, style: .continuous).fill(Palette.raised))
        .overlay(RoundedRectangle(cornerRadius: Radius.composer, style: .continuous).strokeBorder(Palette.line))
    }

    /// How it ended, once it has, in place of the reason there is no field.
    private var ended: String? {
        guard case .exited(let cause)? = chat.frame?.phase else { return nil }
        return ChatWords.exited(cause)
    }

    @ViewBuilder private var control: some View {
        switch stop {
        case .offered(let key), .refused(let key, _):
            Button("Stop") { chat.stopJob(key) }
                .buttonStyle(PillButtonStyle())
                .keyboardShortcut(".", modifiers: .command)
                .help("Stop this subagent (⌘.)")
        case .stopping:
            Text("Stopping…").foregroundStyle(Palette.textSecondary)
        case .unavailable:
            EmptyView()
        }
    }
}

/// Prompts waiting their turn, each to take back or send now.
private struct QueueList: View {
    let chat: any ChatSurface
    let queue: [QueuedRow]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(queue.enumerated()), id: \.offset) { _, queued in
                HStack(spacing: 8) {
                    Icon("clock", size: 12).foregroundStyle(Palette.textTertiary)
                    Text(ChatWords.text(of: queued.text)).lineLimit(1)
                    Text(ChatWords.queued(queued)).foregroundStyle(Palette.textTertiary)
                    Spacer()
                    if queued.canSendNow {
                        Button("Send Now") { chat.sendNow(queued) }.buttonStyle(.link)
                    }
                    if queued.canWithdraw {
                        Button("Take Back") { chat.withdraw(queued) }.buttonStyle(.link)
                    }
                }
                .font(.ui(.meta))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.well))
    }
}
