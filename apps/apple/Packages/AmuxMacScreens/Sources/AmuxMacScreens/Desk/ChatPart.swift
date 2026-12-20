import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// The chat in the middle of the window: its rows down the reading width,
/// and under them the ask its agent waits on or the composer, with its card
/// beside them where there is room.
@MainActor
public final class ChatPartView: MacView {
    private var chat: ChatMirror
    private var mirror: DeskMirror
    private let desk: DeskDoing
    private let feeds: Feeds

    private let feedStage = FlippedStageView()
    private var stagedFeeds: [ChatFeedView] = []
    private static let maxStagedFeeds = 6

    private let topFade = TopFadeView()
    private let toNewestView: ToNewestView
    private let footerView: ChatFooterView
    private let cardPartView: CardPartView

    private var activeFeed: ChatFeedView?
    private var activeCoreChat: CoreChat?

    /// The width the chat is sliding to, while the desk animates its
    /// columns; nil at rest.
    var slidingTo: CGFloat? {
        didSet { if slidingTo != oldValue { needsLayout = true } }
    }

    public init(
        chat: ChatMirror,
        mirror: DeskMirror,
        desk: DeskDoing = DeskDoing(),
        feeds: Feeds = Feeds()
    ) {
        self.chat = chat
        self.mirror = mirror
        self.desk = desk
        self.feeds = feeds

        let kept = feeds.kept(chat, desk: desk)
        self.activeCoreChat = kept.chat
        self.activeFeed = kept.feed
        self.toNewestView = ToNewestView(chat: kept.chat)
        self.footerView = ChatFooterView(chat: chat, desk: desk)
        self.cardPartView = CardPartView(chat: chat, desk: desk)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        feedStage.translatesAutoresizingMaskIntoConstraints = true
        topFade.translatesAutoresizingMaskIntoConstraints = true
        toNewestView.translatesAutoresizingMaskIntoConstraints = true
        footerView.translatesAutoresizingMaskIntoConstraints = true
        cardPartView.translatesAutoresizingMaskIntoConstraints = true

        addSubview(feedStage)
        addSubview(topFade)
        addSubview(toNewestView)
        addSubview(footerView)
        addSubview(cardPartView)

        toNewestView.onVisibilityChanged = { [weak self] in
            self?.needsLayout = true
        }
        footerView.onHeightChanged = { [weak self] in
            self?.needsLayout = true
        }
        cardPartView.onHeightChanged = { [weak self] in
            self?.needsLayout = true
        }

        updateProperties()
        setNeedsUpdateProperties()
    }

    public func update(chat nextChat: ChatMirror, mirror nextMirror: DeskMirror) {
        chat = nextChat
        mirror = nextMirror
        footerView.update(chat: nextChat)
        cardPartView.update(chat: nextChat)
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
        needsLayout = true
    }

    public override func updateProperties() {
        super.updateProperties()
        // Observe chat-level properties that govern layout and feed context.
        let cardWorthShowing = chat.cardWorthShowing
        let host = chat.hostName.map { PlaceNames.host($0) } ?? "its device"

        let kept = feeds.kept(chat, desk: desk)
        activeCoreChat = kept.chat
        activeFeed = kept.feed
        toNewestView.update(chat: kept.chat)

        mountFeed(kept.feed)

        let column = ChatColumn(room: bounds.width, card: cardWorthShowing)
        kept.feed.stand(in: FeedColumn(column))
        kept.feed.show(kept.chat, context: FeedContext(host: host, highlighting: .shared, actions: makeActions()))
        needsLayout = true
    }

    public override func layout() {
        super.layout()
        guard bounds.width > 0, bounds.height > 0 else { return }

        // While the desk slides to another layout the column already has
        // the width it ends at, so the rows' lines and the reply box break
        // once, and only its place follows the room on its way there.
        let room = slidingTo ?? bounds.width
        let settled = ChatColumn(room: room, card: chat.cardWorthShowing)
        let column = ChatColumn(
            x: settled.x + ((bounds.width - room) / 2).rounded(), width: settled.width, showsCard: settled.showsCard)
        let columnWidth = max(1, column.width)

        // Measure and place footer at the bottom of the reading column.
        footerView.frame = NSRect(x: column.x, y: 0, width: columnWidth, height: footerView.frame.height)
        let footerHeight = footerView.height(forWidth: columnWidth)
        let footerBottomInset: CGFloat = 18
        let footerY = max(0, bounds.height - footerBottomInset - footerHeight)
        footerView.frame = NSRect(x: column.x, y: footerY, width: columnWidth, height: footerHeight)

        // Feed stage fills everything above the footer.
        let feedHeight = max(0, footerY)
        feedStage.frame = NSRect(x: 0, y: 0, width: bounds.width, height: feedHeight)

        if let activeFeed {
            activeFeed.frame = feedStage.bounds
            activeFeed.stand(in: FeedColumn(column))
        }

        // Top 16pt fade over feed.
        topFade.frame = NSRect(x: 0, y: 0, width: bounds.width, height: min(16, feedHeight))

        // ToNewest pill/arrow 10pt above feed bottom, centered on the reading column.
        toNewestView.updatePropertiesIfNeeded()
        if !toNewestView.isHidden {
            let size = toNewestView.intrinsicContentSize
            let x = (column.x + (column.width - size.width) / 2).rounded()
            let y = max(0, feedHeight - 10 - size.height)
            toNewestView.frame = NSRect(x: x, y: y, width: size.width, height: size.height)
        }

        // Floating right card when room allows.
        if column.showsCard {
            cardPartView.isHidden = false
            let maxCardHeight = max(0, bounds.height - 2 * ChatColumn.inset)
            let cardWidth = ChatColumn.card
            cardPartView.frame = NSRect(
                x: bounds.width - ChatColumn.inset - cardWidth,
                y: ChatColumn.inset,
                width: cardWidth,
                height: maxCardHeight
            )
            cardPartView.layoutSubtreeIfNeeded()
            let fitHeight = min(maxCardHeight, cardPartView.preferredHeight(forWidth: cardWidth))
            cardPartView.frame = NSRect(
                x: bounds.width - ChatColumn.inset - cardWidth,
                y: ChatColumn.inset,
                width: cardWidth,
                height: fitHeight
            )
        } else {
            cardPartView.isHidden = true
        }
    }

    private func mountFeed(_ feed: ChatFeedView) {
        if feed.superview !== feedStage {
            feed.removeFromSuperview()
            feed.frame = feedStage.bounds
            feed.autoresizingMask = [.width, .height]
            feedStage.addSubview(feed)
        }
        stagedFeeds.removeAll { $0 === feed || $0.superview !== feedStage }
        stagedFeeds.append(feed)
        while stagedFeeds.count > Self.maxStagedFeeds {
            stagedFeeds.removeFirst().removeFromSuperview()
        }
        for other in stagedFeeds where other !== feed {
            other.isHidden = true
        }
        feed.isHidden = false
        feed.frame = feedStage.bounds
    }

    /// What the rows open: another agent's chat, a link, a file the agent
    /// wrote, or the review round a message sent.
    private func makeActions() -> FeedActions {
        let desk = self.desk
        let id = chat.id
        let chat = self.chat
        var actions = FeedActions()
        actions.openAgent = { agent in
            if let go = chat.parts.feed.goTo.first(where: { $0.agent == agent })?.go { desk.press(go) }
        }
        actions.openFile = { link in desk.act(.files(.agent(id), .open(link: link, aside: false))) }
        actions.openSentReview = { round in desk.act(.review(id, .openRound(sent: round.sent, text: round.text))) }
        actions.openWeb = { url in desk.act(.feed(id, .link(url.absoluteString))) }
        actions.previewDevice = { chat.parts.previews?.device }
        actions.openAsPreview = { url in desk.act(.previews(id, .asPreview(url: url.absoluteString))) }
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

/// Flipped stage container hosting the LRU of live `ChatFeedView`s.
@MainActor
private final class FlippedStageView: NSView {
    nonisolated override var isFlipped: Bool { true }
}

/// Top 16pt content-to-clear gradient so rows scrolling under the panel top
/// fade rather than clip hard.
@MainActor
private final class TopFadeView: MacView {
    private let gradient = CAGradientLayer()

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        gradient.startPoint = CGPoint(x: 0.5, y: 0)
        gradient.endPoint = CGPoint(x: 0.5, y: 1)
        layer?.addSublayer(gradient)
        applyAppearance()
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        gradient.frame = bounds
    }

    override func applyAppearance() {
        super.applyAppearance()
        gradient.colors = [
            resolvedCGColor(Palette.nsContent),
            resolvedCGColor(Palette.nsContent.withAlphaComponent(0)),
        ]
    }
}

/// What stands under the rows: what the feed has to say, then the ask the
/// agent waits on in the composer's place, or the composer. Isolated in its
/// own `MacView` so ask changes do not re-evaluate `ChatPartView`'s feed.
@MainActor
private final class ChatFooterView: MacView {
    private var chat: ChatMirror
    private let desk: DeskDoing

    private let stack = MacVStackView(spacing: 8, alignment: .width)
    private let noticesView: FeedNoticesView
    private let composerView: ChatComposerView
    private var asksView: AsksPartView?

    var onHeightChanged: (@MainActor () -> Void)?

    init(chat: ChatMirror, desk: DeskDoing) {
        self.chat = chat
        self.desk = desk
        self.noticesView = FeedNoticesView(chat: chat, desk: desk)
        self.composerView = ChatComposerView(chat, desk: desk)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        noticesView.onHeightChanged = { [weak self] in self?.onHeightChanged?() }
        composerView.onHeightChanged = { [weak self] in self?.onHeightChanged?() }

        stack.addArrangedSubview(noticesView)
        stack.addArrangedSubview(composerView)
        addPinnedSubview(stack)

        updateProperties()
        setNeedsUpdateProperties()
    }

    /// Its height at `width`. Its frame is the chat's to set, so the width
    /// is held on the stack inside, to the same value, only while measuring.
    func height(forWidth width: CGFloat) -> CGFloat {
        let held = stack.widthAnchor.constraint(equalToConstant: width)
        held.isActive = true
        defer { held.isActive = false }
        return ceil(stack.fittingSize.height)
    }

    func update(chat next: ChatMirror) {
        chat = next
        noticesView.update(chat: next)
        composerView.update(chat: next)
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override func updateProperties() {
        super.updateProperties()
        if let asks = chat.parts.asks {
            composerView.isHidden = true
            if let asksView {
                asksView.update(chat: chat, asks: asks)
            } else {
                let view = AsksPartView(chat: chat, asks: asks, desk: desk)
                view.onHeightChanged = { [weak self] in self?.onHeightChanged?() }
                stack.addArrangedSubview(view)
                asksView = view
            }
        } else {
            // Taken out rather than hidden: an answered card would otherwise keep its keys and its key-press timer live.
            asksView?.removeFromSuperview()
            asksView = nil
            composerView.isHidden = false
        }
        onHeightChanged?()
    }
}

/// Why the chat is not current, why a jump to a message failed and what could
/// not be opened. Isolated in its own `MacView` so streaming `parts.feed`
/// updates only touch these lines.
@MainActor
private final class FeedNoticesView: MacView {
    private var chat: ChatMirror
    private let desk: DeskDoing

    private let stack = MacVStackView(spacing: 4, alignment: .width)
    private let problemLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
    private let notReadLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
    private let openingRow: MacHStackView
    private let openingLabel = MacLabel("", size: .meta, color: Palette.nsFailure, lines: 0, lineBreakMode: .byWordWrapping)
    private let tryAgainButton = MacLinkButton("Try Again", size: .meta)
    private let dismissOpeningButton: MacButton

    private var lastProblem: ChatProblem?
    private var lastNotRead: NotRead?
    private var lastOpening: Opening?

    var onHeightChanged: (@MainActor () -> Void)?

    init(chat: ChatMirror, desk: DeskDoing) {
        self.chat = chat
        self.desk = desk
        let closeIcon = MacIconView(.x, size: 11, tint: Palette.nsTextSecondary, optical: false)
        let closeHolder = NSView()
        closeHolder.translatesAutoresizingMaskIntoConstraints = false
        closeHolder.addSubview(closeIcon)
        closeIcon.center(in: closeHolder)
        closeHolder.constrainSize(width: 20, height: 20)
        self.dismissOpeningButton = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: 4, content: closeHolder)
        self.openingRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [openingLabel, tryAgainButton, dismissOpeningButton]
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        openingLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        tryAgainButton.setContentHuggingPriority(.required, for: .horizontal)
        dismissOpeningButton.setContentHuggingPriority(.required, for: .horizontal)

        stack.addArrangedSubview(problemLabel)
        stack.addArrangedSubview(notReadLabel)
        stack.addArrangedSubview(openingRow)
        addPinnedSubview(stack)

        updateProperties()
        setNeedsUpdateProperties()
    }

    func update(chat next: ChatMirror) {
        chat = next
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override func updateProperties() {
        super.updateProperties()
        let feed = chat.parts.feed
        let problem = feed.problem
        let notRead = feed.notRead
        let opening = feed.opening
        let changed = problem != lastProblem || notRead != lastNotRead || opening != lastOpening
        lastProblem = problem
        lastNotRead = notRead
        lastOpening = opening

        if let problem {
            problemLabel.stringValue = ChatWords.problem(problem)
            problemLabel.isHidden = false
        } else {
            problemLabel.isHidden = true
        }

        if let notRead {
            notReadLabel.stringValue = ChatWords.notRead(notRead)
            notReadLabel.isHidden = false
        } else {
            notReadLabel.isHidden = true
        }

        if let opening, let failed = opening.failed {
            openingLabel.stringValue = "It couldn’t be opened: \(failed)"
            tryAgainButton.isHidden = !opening.again.shown
            tryAgainButton.isEnabled = opening.again.ready != nil
            tryAgainButton.onClick = { [desk] in desk.press(opening.again) }
            dismissOpeningButton.apply(opening.putAway, desk: desk, defaultHelp: "Dismiss")
            openingRow.isHidden = false
        } else {
            openingRow.isHidden = true
        }

        isHidden = problemLabel.isHidden && notReadLabel.isHidden && openingRow.isHidden
        if changed {
            onHeightChanged?()
        }
    }
}
