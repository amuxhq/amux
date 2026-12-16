import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The chat in the middle of the window: its rows down the reading width,
/// and under them the ask its agent waits on or the composer, with its card
/// beside them where there is room.
public struct ChatPart: View {
    let chat: ChatMirror
    let mirror: DeskMirror
    let active: Bool
    @Environment(\.desk) private var desk
    @Environment(\.feeds) private var feeds

    public init(chat: ChatMirror, mirror: DeskMirror, active: Bool = true) {
        self.chat = chat
        self.mirror = mirror
        self.active = active
    }

    public var body: some View {
        let kept = feeds.kept(chat, desk: desk)
        let card = chat.cardWorthShowing
        GeometryReader { pane in
            let column = ChatColumn(room: pane.size.width, card: card)
            VStack(spacing: 0) {
                ChatFeed(chat: kept.chat, kept: kept.feed, host: host, column: column, actions: actions)
                    // What scrolls under the panel's top fades rather than
                    // being cut.
                    .overlay(alignment: .top) {
                        LinearGradient(
                            colors: [Palette.content, Palette.content.opacity(0)], startPoint: .top,
                            endPoint: .bottom
                        )
                        .frame(height: 16)
                        .allowsHitTesting(false)
                    }
                    .overlay(alignment: .bottom) { ToNewest(chat: kept.chat).offset(x: column.shift(in: pane.size.width)) }
                ChatFooter(chat: chat, active: active)
                    .frame(width: column.width)
                    .padding(.leading, column.x)
                    .padding(.bottom, 18)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .overlay(alignment: .topTrailing) {
                if column.showsCard {
                    CardPart(chat: chat)
                        .frame(width: ChatColumn.card)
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

    private var host: String { chat.hostName.map { PlaceNames.host($0) } ?? "its device" }

    /// What the rows open: another agent's chat, a link, a file the agent
    /// wrote, or the review round a message sent.
    private var actions: FeedActions {
        let desk = desk
        let id = chat.id
        let chat = chat
        var actions = FeedActions()
        actions.openAgent = { agent in
            if let go = chat.parts.feed.goTo.first(where: { $0.agent == agent })?.go { desk.press(go) }
        }
        actions.openFile = { link in desk.act(.feed(id, .link(link.path))) }
        actions.openSentReview = { round in desk.act(.review(id, .openRound(sent: round.sent, text: round.text))) }
        actions.openWeb = { url in desk.act(.feed(id, .link(url.absoluteString))) }
        actions.openAsPreview = { url in desk.act(.feed(id, .link(url.absoluteString))) }
        return actions
    }
}

/// The feeds of the chats shown lately, kept with their rows laid out, so
/// going back to one only shows it again.
@MainActor
public final class Feeds {
    private var recent: [(mirror: ChatMirror, chat: CoreChat, feed: ChatFeedView)] = []
    /// As many as the window keeps on its stage.
    private static let kept = 6

    nonisolated public init() {}

    public func kept(_ mirror: ChatMirror, desk: DeskDoing) -> (chat: CoreChat, feed: ChatFeedView) {
        if let at = recent.firstIndex(where: { $0.mirror.id == mirror.id }) {
            var one = recent.remove(at: at)
            // The core closes a chat once another is shown, and opens it
            // afresh on the way back: its feed, rows laid out, is kept.
            if one.mirror !== mirror { one = (mirror, CoreChat(mirror, desk: desk), one.feed) }
            recent.append(one)
            return (one.chat, one.feed)
        }
        let one = (mirror: mirror, chat: CoreChat(mirror, desk: desk), feed: ChatFeedView())
        recent.append(one)
        if recent.count > Self.kept { recent.removeFirst() }
        return (one.chat, one.feed)
    }
}

extension EnvironmentValues {
    @Entry public var feeds = Feeds()
}

/// What stands under the rows: what the feed has to say, then the ask the
/// agent waits on in the composer's place, or the composer. A view of its own
/// so ask changes do not re-evaluate ChatPart's feed and geometry wrapper.
private struct ChatFooter: View {
    let chat: ChatMirror
    let active: Bool
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(spacing: 8) {
            FeedNotices(chat: chat)
            if let asks = chat.parts.asks {
                AsksPart(chat: chat, asks: asks)
            } else {
                ChatComposer(chat, files: desk.picked, bytes: { desk.blob($0.hash) }, act: desk.act, active: active)
            }
        }
    }
}

/// Why the chat is not current, why a jump to a message failed and what
/// could not be opened. A view of its own, as the feed's part changes with
/// every change the chat takes, and only these lines read it.
private struct FeedNotices: View {
    let chat: ChatMirror

    var body: some View {
        let feed = chat.parts.feed
        if let problem = feed.problem {
            Text(ChatWords.problem(problem))
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        if let notRead = feed.notRead {
            Text(ChatWords.notRead(notRead))
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        if let opening = feed.opening, let failed = opening.failed {
            HStack(spacing: 8) {
                Text("It couldn’t be opened: \(failed)")
                    .foregroundStyle(Palette.failure)
                    .frame(maxWidth: .infinity, alignment: .leading)
                ActButton("Try Again", opening.again).buttonStyle(.link)
                ActButton(opening.putAway) { Icon(.x, size: 11).foregroundStyle(Palette.textSecondary) }
                    .buttonStyle(.plain)
                    .help("Dismiss")
                    .accessibilityLabel("Dismiss")
            }
            .font(.ui(.meta))
        }
    }
}
