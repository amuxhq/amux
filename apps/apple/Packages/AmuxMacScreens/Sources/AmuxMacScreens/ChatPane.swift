import AmuxValues
import AmuxWords
import QuickLook
import Quartz
import SwiftUI

/// An open agent: its chat down the reading width, and under it the ask it
/// waits on or the composer, with its card beside them where there is room.
public struct ChatPane: View {
    let chat: any ChatSurface
    /// The agent's row in the fleet: its name, host and place.
    let row: FleetRow?
    let actions: AgentActions
    /// The chat's feed as the app keeps it between visits, its rows laid
    /// out and the reader's place held; nil makes one for this screen.
    let feed: ChatFeedView?
    /// What goes on around the chat; nil when there is nothing to say.
    let card: ChatCard?
    /// What the card opens the agent's folder in.
    let apps: FolderApps
    let cardActions: ChatCardActions

    public init(
        chat: any ChatSurface, row: FleetRow?, feed: ChatFeedView? = nil, actions: AgentActions = AgentActions(),
        card: ChatCard? = nil, apps: FolderApps = FolderApps(), cardActions: ChatCardActions = ChatCardActions()
    ) {
        self.chat = chat
        self.row = row
        self.feed = feed
        self.actions = actions
        self.card = card
        self.apps = apps
        self.cardActions = cardActions
    }

    public var body: some View {
        GeometryReader { pane in
            let column = ChatColumn(room: pane.size.width, card: card != nil)
            VStack(spacing: 0) {
                Feed(
                    chat: chat, feed: feed, host: host, actions: actions, column: column,
                    shift: column.shift(in: pane.size.width))
                Footer(chat: chat, row: row, host: host, openReview: actions.openChanges)
                    .frame(width: column.width)
                    .padding(.leading, column.x)
                    .padding(.bottom, 18)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .overlay(alignment: .topTrailing) {
                if let card, column.showsCard {
                    ChatCardView(card: card, apps: apps, actions: cardActions)
                        .equatable()
                        .frame(maxHeight: max(0, pane.size.height - 2 * ChatColumn.inset), alignment: .top)
                        .padding(ChatColumn.inset)
                        .transition(.opacity)
                }
            }
            // The column moves over as the card comes or goes, unless the
            // window is sliding anyway: then it all moves together.
            .transaction(value: column.showsCard) {
                if $0.animation == nil, !$0.disablesAnimations { $0.animation = .easeOut(duration: 0.12) }
            }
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
    let actions: AgentActions
    let column: ChatColumn
    /// How far the rows' column is from the middle.
    let shift: CGFloat
    @State private var openedSentReview: SentReviewChip.Sent?

    private var openChanges: @MainActor () -> Void { actions.openChanges }

    var body: some View {
        ChatFeed(
            chat: chat, kept: feed, host: host, column: column,
            actions: FeedActions(
                openChanges: actions.openChanges,
                openAgent: actions.openAgent,
                openFile: actions.openFile,
                openSentReview: { openedSentReview = $0 },
                openWeb: actions.openWeb,
                openAsPreview: actions.openAsPreview,
                previewDevice: actions.previewDevice))
            // What scrolls under the panel's top fades rather than being cut.
            .overlay(alignment: .top) {
                LinearGradient(colors: [Palette.content, Palette.content.opacity(0)], startPoint: .top, endPoint: .bottom)
                    .frame(height: 16)
                    .allowsHitTesting(false)
            }
            .overlay(alignment: .bottom) { ToNewest(chat: chat).offset(x: shift) }
            .quickLookPreview(Binding(get: { chat.previewed }, set: { chat.previewed = $0 }))
            // The chat outlives its pane for a while, so an attachment left
            // marked open would show again each time the chat comes back.
            // It stops being open when its panel closes, however that
            // happens, and when the reader leaves the chat.
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.willCloseNotification)) { note in
                if note.object is QLPreviewPanel { chat.previewed = nil }
            }
            .onDisappear { chat.previewed = nil }
            .sheet(item: $openedSentReview) { review in
                ReviewRoundSheet(
                    round: review.sent.round, text: review.text,
                    read: { await chat.reviewRound(review.sent) },
                    openReview: openChanges, close: { openedSentReview = nil })
            }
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
                        Icon(.arrowDown, size: 12)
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
                    Icon(.arrowDown, size: 14)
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

    /// An agent its host is still making has no name yet.
    private var name: String {
        let named = row?.card.name ?? chat.frame?.name ?? ""
        return named.isEmpty ? "agent" : named
    }

    var body: some View {
        VStack(spacing: 8) {
            if let notice = chat.notice {
                Text(notice).font(.ui(.meta)).foregroundStyle(Palette.failure)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if let ended = chat.frame?.ended {
                // The ask the agent ended with stays as a record above it.
                if let ask = chat.ask {
                    AskCardView(card: ask, chat: chat).id(ObjectIdentifier(chat))
                }
                Text(ended).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 8)
            } else if let ask = chat.ask, ask.state != .dismissed {
                AskCardView(card: ask, chat: chat).id(ObjectIdentifier(chat))
            } else {
                if let ask = chat.ask {
                    AskCardView(card: ask, chat: chat).id(ObjectIdentifier(chat))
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
                    if chat.frame?.startUnknown == true {
                        ComposerNotice(
                            title: ChatWords.startUnknown, detail: ChatWords.startUnknownDetail(host: host))
                    }
                    if let frame = chat.frame, !frame.queue.isEmpty {
                        QueueList(queue: frame.queue.map { row in
                            (
                                row, row.canSendNow ? { chat.sendNow(row) } : nil,
                                row.canWithdraw ? { chat.withdraw(row) } : nil
                            )
                        })
                    }
                    Composer(
                        chat: chat, name: name, host: host, reach: row?.hostReach,
                        openReview: openReview)
                }
            }
        }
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
                Icon(.agent, size: 15).foregroundStyle(Palette.textSecondary)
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
struct QueueList: View {
    /// Each with what sends it now and what takes it back, where it can be.
    let queue: [(row: QueuedRow, sendNow: (() -> Void)?, takeBack: (() -> Void)?)]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(queue.enumerated()), id: \.offset) { _, queued in
                HStack(spacing: 8) {
                    Icon(.clock, size: 12).foregroundStyle(Palette.textTertiary)
                    Text(ChatWords.text(of: queued.row.text)).lineLimit(1)
                    Text(ChatWords.queued(queued.row)).foregroundStyle(Palette.textTertiary)
                    Spacer()
                    if let sendNow = queued.sendNow {
                        Button("Send Now", action: sendNow).buttonStyle(.link)
                    }
                    if let takeBack = queued.takeBack {
                        Button("Take Back", action: takeBack).buttonStyle(.link)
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
