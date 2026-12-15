import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// One agent's chat.
///
/// The rows run full height under a floating header that names the agent
/// and where it runs. Exactly one thing stands at the bottom: settings or
/// plus over the composer, the head ask docked where the composer was, a
/// card saying why the agent cannot take a message, or the composer with
/// the dock above it. The draft outlives all of them.
public struct ChatScreen: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.phone) private var phone
    @Environment(\.photographed) private var photographed
    @Environment(\.reducesMotion) private var reducesMotion
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver

    let chat: ChatMirror
    let id: ChatId
    let back: @MainActor () -> Void
    let onPickPhotos: @MainActor () -> Void
    let onPickFiles: @MainActor () -> Void
    let onTakePhoto: @MainActor () -> Void

    /// Whether the plus card stands open over the composer.
    @State private var plusOpen = false
    /// The overview over the chat: shut, open, or under a finger.
    @State private var reveal = OverviewReveal()
    /// The overview's tab says what is live, rather than only marking it.
    @State private var tabSpeaks = false
    @State private var speaking: Task<Void, Never>?
    /// How much of the overview is drawn now, for a finger to take it from.
    @State private var place = OverviewPlace()
    /// How much of it showed when the finger took it.
    @State private var taken: CGFloat = 0
    /// What the tab stood for when a finger took it, until it lets go.
    @State private var heldWork: AmuxWords.LiveWork?
    /// How tall what stands at the chat's foot is, which the tab sits over.
    @State private var standingHeight: CGFloat = 0
    /// Bumped to put the keyboard down.
    @State private var putDown = 0
    /// The screen's height and its header's, which bound how tall a docked
    /// card may grow.
    @State private var screenHeight: CGFloat?
    @State private var screenWidth: CGFloat?
    /// How wide the two items of the bar's trailing pill are.
    @State private var changesWidth: CGFloat = 0
    @State private var moreWidth: CGFloat = 44
    /// How wide the bar's trailing pill is, which the title gives way to:
    /// the changes, when there are any, and the menu.
    private var trailingWidth: CGFloat { (chat.parts.card?.worksIn.changes == nil ? 0 : changesWidth) + moreWidth }
    @State private var headerHeight: CGFloat = 0

    public init(
        chat: ChatMirror, id: ChatId, back: @escaping @MainActor () -> Void,
        onPickPhotos: @escaping @MainActor () -> Void = {},
        onPickFiles: @escaping @MainActor () -> Void = {},
        onTakePhoto: @escaping @MainActor () -> Void = {}
    ) {
        self.chat = chat
        self.id = id
        self.back = back
        self.onPickPhotos = onPickPhotos
        self.onPickFiles = onPickFiles
        self.onTakePhoto = onTakePhoto
    }

    /// How much of the chat a docked ask card always leaves showing above
    /// it, so a long one at a large text size still reads as part of the
    /// conversation rather than a page of its own.
    static let feedGlimpse: CGFloat = 48

    private var agentView: AgentView { chat.parts.agent }
    private var agentCard: FleetCard? { agentView.card }
    private var agentName: String {
        if let card = agentCard, !card.name.isEmpty { return card.name }
        return agentView.name
    }
    private var host: String { chat.hostName ?? agentCard?.host ?? "" }
    private var reach: Reach { agentCard?.hostReach ?? .online(.local) }
    private var reachable: Bool { reach.online }
    private var pickingSettings: Bool { chat.parts.card?.picking != nil }

    public var body: some View {
        ZStack(alignment: .bottom) {
            Ground()
            ChatFeedHost(chat: chat, id: id)
            if plusOpen {
                // The plus card is a choice about the composer: the rows step
                // back behind it, and a tap on them puts it away.
                Color.black.opacity(0.22)
                    .ignoresSafeArea()
                    .onTapGesture { plusOpen = false }
                    .accessibilityHidden(true)
            }
            ChatScrollButtons(chat: chat, id: id)
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            ChatParentHeader(chat: chat)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { headerHeight = $0 }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            ChatStanding(
                chat: chat, id: id, host: host, plusOpen: $plusOpen, putDown: putDown,
                askRoom: screenHeight.map { max(0, $0 - headerHeight - Self.feedGlimpse) },
                onPickPhotos: onPickPhotos, onPickFiles: onPickFiles, onTakePhoto: onTakePhoto)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { standingHeight = $0 }
        }
        .onGeometryChange(for: CGSize.self) { $0.size } action: {
            screenHeight = $0.height
            screenWidth = $0.width
        }
        .overlay { overview }
        .gesture(EdgeSwipe(
            enabled: !reveal.open, moved: drag(by:), ended: { settle(after: $0, velocity: $1) }))
        .environment(\.attachmentAccess, AttachmentAccess(
            bytes: { phone.blob($0.hash) },
            failed: { blob in
                chat.parts.bytes.contains { entry in
                    guard entry.key == blob.hash, case .failed = entry.status else { return false }
                    return true
                }
            },
            open: { phone.act(.feed(id, .open($0))) },
            openRound: { sent, text in phone.act(.review(id, .openRound(sent: sent, text: text))) }))
        .onChange(of: chat.parts.card?.open) { _, now in
            guard let now, reveal.dragged == nil, reveal.open != now else { return }
            slide(open: now, tellCore: false)
        }
        // The system's own way back, chevron alone: its edge swipe moves the
        // page with the finger and can be changed mid-way, as every pushed
        // page's does.
        .toolbarRole(.editor)
        .toolbarTitleDisplayMode(.inline)
        .toolbar { bar }
        .accessibilityElement(children: .contain)
        .reported("chat", value: agentName)
    }

    // MARK: - The overview

    private static func liveWork(_ live: AmuxAppCore.LiveWork?) -> AmuxWords.LiveWork? {
        guard let live else { return nil }
        return switch live {
        case .waiting(let name, let count): .waiting(name: name, count: Int(count))
        case .tasks(let done, let total): .tasks(done: Int(done), total: Int(total))
        case .subagents(let count): .subagents(Int(count))
        case .background(let count): .background(Int(count))
        }
    }

    /// The card's width: the reply box's less a glimpse of the chat, and all
    /// of it once the text is large.
    private var cardWidth: CGFloat {
        min(typeSize >= .xxLarge ? 380 : 346, (screenWidth ?? 390) - 2 * OverviewLayer<EmptyView, EmptyView>.inset)
    }

    /// How far the card travels to be all in view.
    private var travel: CGFloat { cardWidth + OverviewLayer<EmptyView, EmptyView>.inset }

    /// The overview's card and its tab over the chat. The tab shows while
    /// something is live; one a finger holds stays until it is let go, even
    /// if what it stood for ends mid-drag.
    @ViewBuilder
    private var overview: some View {
        if let card = chat.parts.card {
            let live = Self.liveWork(card.live)
            let shown = reveal.shown(of: travel)
            OverviewLayer(
                shown: shown, whole: travel, open: reveal.open, place: place, cardWidth: cardWidth,
                tabHeight: standingHeight + 8, close: closeOverview,
                dismiss: CardSwipe(
                    direction: .outward, moved: { drag(by: -$0) }, ended: { settle(after: -$0, velocity: -$1) })
            ) {
                OverviewCard(chat: chat, card: card, room: screenHeight.map { $0 - 18 }, close: closeOverview)
                    // Modal once open: VoiceOver stays on the card, and its escape
                    // gesture closes it. On its way in or out it is not there.
                    .accessibilityAddTraits(reveal.open ? .isModal : [])
                    .accessibilityHidden(!reveal.open)
                    .accessibilityAction(.escape) { closeOverview() }
            } tab: {
                tab(live ?? heldWork, riding: shown > 0)
            }
            .onChange(of: live, initial: true) { before, live in
                announce(live, after: before == live ? nil : before)
            }
        }
    }

    @ViewBuilder
    private func tab(_ live: AmuxWords.LiveWork?, riding: Bool) -> some View {
        if let live, !plusOpen, !pickingSettings, !reveal.open || reveal.dragged != nil {
            OverviewTab(work: live, slim: !tabSpeaks || reveal.dragged != nil, riding: riding)
                // The finger's target reaches into the margin around a tab
                // too slight to press on its own.
                .padding(.leading, 29)
                .padding(.top, 16)
                .padding(.bottom, 8)
                .contentShape(Rectangle())
                .onTapGesture { openOverview() }
                .gesture(CardSwipe(
                    direction: .inward, moved: drag(by:), ended: { settle(after: $0, velocity: $1) }))
                .padding(.bottom, -8)
                .accessibilityElement()
                .accessibilityLabel(String(localized: "Overview"))
                .accessibilityValue(live.words)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { openOverview() }
                .identified("chat.tab", label: String(localized: "Overview"), value: live.words)
                // Reported on its own while the tab speaks, so a reader can
                // tell the words from the handle at rest.
                .background { if tabSpeaks { Color.clear.reported("chat.tab.words", label: live.words) } }
                // It slides out from the screen's side; at the card's it fades,
                // since a slide would take it across the card.
                .transition(reducesMotion || riding ? .opacity : .move(edge: .trailing))
        }
    }

    /// Something went live, or the person's turn came: the tab says so in
    /// words for a few seconds, then keeps only its handle. The first time,
    /// the card leans in with it to show what it is the edge of.
    private func announce(_ live: AmuxWords.LiveWork?, after before: AmuxWords.LiveWork?) {
        guard let live else { return }
        guard before == nil || (live.needsYou && before?.needsYou == false) else { return }
        speaking?.cancel()
        speaking = Task {
            withAnimation(Motion.standard) { tabSpeaks = true }
            if !photographed, !reducesMotion, !voiceOver, !reveal.open, reveal.dragged == nil,
               !plusOpen, !pickingSettings, OverviewLesson(defaults: .standard).begins(in: id.agent)
            {
                try? await Task.sleep(for: .milliseconds(600))
                await leanIn()
            }
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled, !photographed else { return }
            withAnimation(Motion.standard) { tabSpeaks = false }
        }
    }

    /// The card leans in with its tab and springs back, then again by less.
    /// A finger on it takes it from wherever it is.
    private func leanIn() async {
        for (far, hold) in [(CGFloat(92), 620), (40, 320)] {
            guard !Task.isCancelled, !reveal.open, reveal.dragged == nil else { return }
            withAnimation(.easeOut(duration: 0.42)) { reveal.leaning = far }
            try? await Task.sleep(for: .milliseconds(hold))
            withAnimation(.snappy(duration: 0.5, extraBounce: 0.15)) { reveal.leaning = 0 }
            try? await Task.sleep(for: .milliseconds(700))
        }
    }

    private func openOverview() {
        putDown += 1
        hushTab()
        slide(open: true, tellCore: true)
    }

    private func closeOverview() { slide(open: false, tellCore: true) }

    private func slide(open: Bool, tellCore: Bool) {
        if open { OverviewLesson(defaults: .standard).learned() }
        withAnimation(photographed || reducesMotion ? nil : .snappy(duration: 0.3)) {
            reveal = OverviewReveal(open: open)
        }
        if tellCore, chat.parts.card?.open != open {
            phone.act(.card(id, open ? .open : .close))
        }
    }

    /// The person has the overview in hand: the tab has nothing left to say,
    /// and the card no reason to lean in.
    private func hushTab() {
        speaking?.cancel()
        tabSpeaks = false
    }

    /// The card follows the finger from wherever the finger took it, so one
    /// that leans in does not jump back to the edge first.
    private func drag(by moved: CGFloat) {
        if reveal.dragged == nil {
            putDown += 1
            hushTab()
            taken = place.shown
            heldWork = Self.liveWork(chat.parts.card?.live)
        }
        reveal.dragged = taken + moved
        reveal.leaning = 0
    }

    /// The finger lifted: the card settles open or shut from where it is.
    private func settle(after moved: CGFloat, velocity: CGFloat) {
        heldWork = nil
        slide(
            open: OverviewReveal.settles(
                open: taken + moved, of: travel, wasOpen: reveal.open, velocity: velocity),
            tellCore: true)
    }

    // MARK: - The header

    /// The title pill's width at most: what the bar has left once the way
    /// back and the trailing pill are drawn, and never more than 220.
    private var titleWidth: CGFloat {
        guard let screenWidth else { return Self.widestTitle }
        return min(Self.widestTitle, max(Self.narrowestTitle, screenWidth - trailingWidth - Self.barSpends))
    }

    private static let widestTitle: CGFloat = 220
    private static let narrowestTitle: CGFloat = 96
    /// The bar's margins, the way back and the gaps between the three
    /// pieces, measured on a 402-point phone.
    private static let barSpends: CGFloat = 146

    private var detached: Bool { chat.composerStatic.mode == .waiting(.detached) }

    private var located: String {
        if let card = agentCard, !card.placeAndDevice.isEmpty { return card.placeAndDevice }
        return PlaceNames.host(host)
    }

    /// Where the agent works, whether it is running or stopped: why it
    /// stopped is the feed's last row, and a reply starts it again.
    private var placeLine: String {
        if detached, reachable { return String(localized: "\(host) · out of reach") }
        switch reach {
        case .online: return located
        case .offline(.revoked): return String(localized: "\(host) · unpaired this phone")
        case .offline(.signedOut): return String(localized: "\(host) · this phone is signed out")
        case .away: return String(localized: "\(host) · away on the free plan")
        case .offline(.plain): return String(localized: "\(host) · away")
        }
    }

    /// The system's bar, as Slack and Messages use it: the system's way
    /// back in a circle, who the chat is with in a pill beside it, and the
    /// chat's own actions — its changes when it has any, and the menu —
    /// sharing one pill at the trailing edge. Every pill is the bar's height.
    @ToolbarContentBuilder
    private var bar: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            title
        }
        // Two items, which the bar sets on one piece of glass. One item
        // holding both would be one button to the bar: VoiceOver read it
        // out unnamed, and the menu inside it never opened for a tap.
        if let card = chat.parts.card, let changes = card.worksIn.changes {
            ToolbarItem(placement: .topBarTrailing) {
                changesButton(changes, open: card.worksIn.review)
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { changesWidth = $0 }
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            overflow
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { moreWidth = $0 }
        }
    }

    /// The agent's name over where it runs; tapping it opens the overview,
    /// as tapping a name in a chat app opens its details, and again takes it
    /// away.
    private var title: some View {
        Button {
            if reveal.open { closeOverview() } else { openOverview() }
        } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 3) {
                    Text(agentName)
                        .designFont(.bodyEmphasis, design)
                        .foregroundStyle(design.ink.color)
                        .lineLimit(1)
                    Icon(.chevronRight, size: 13, fixed: true)
                        .foregroundStyle(design.inkFaint.color)
                }
                HStack(spacing: Space.xs) {
                    if detached || !reachable {
                        Icon(.circleDashed, size: 12)
                            .foregroundStyle(design.inkFaint.color)
                    }
                    Text(placeLine)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            // The bar does not grow with the text: past the largest ordinary
            // size the pill would no longer fit it.
            .dynamicTypeSize(...DynamicTypeSize.xLarge)
            .padding(.horizontal, Space.m)
            .modifier(Capped(width: titleWidth))
            .frame(height: 36)
        }
        .accessibilityLabel("\(agentName), \(placeLine)")
        .accessibilityHint(reveal.open ? "Back to the chat" : "Opens the overview")
        .identified("chat.title", label: agentName, value: agentName)
        .identified(
            "chat.header", label: placeLine,
            value: detached ? "detached" : (reachable ? "live" : "away"))
    }

    /// "+42 −7", which opens the review. What the counts are against is said
    /// on the review page rather than here: a branch's name squeezed the
    /// pill until neither read.
    private func changesButton(_ changes: ChangeTotals, open: AmuxAppCore.Offer) -> some View {
        Button {
            putDown += 1
            if open.ready != nil {
                phone.press(open)
            } else {
                phone.act(.review(id, .open(nil)))
            }
        } label: {
            HStack(spacing: Space.xs) {
                Text(verbatim: "+\(changes.added)").foregroundStyle(design.added.color)
                Text(verbatim: "\u{2212}\(changes.removed)").foregroundStyle(design.removed.color)
            }
            .designFont(.caption, design)
            .monospacedDigit()
            .dynamicTypeSize(...DynamicTypeSize.xLarge)
            // Counts never break across lines: on a narrow phone the title
            // beside them gives way instead.
            .fixedSize()
            .padding(.leading, Space.m)
            .padding(.trailing, Space.xs)
            .frame(height: 36)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(ChatWords.changes(
            files: Int(changes.files), added: changes.added, removed: changes.removed))
        .accessibilityHint("Opens the review")
        .identified("chat.changes", label: "+\(changes.added) \u{2212}\(changes.removed)")
    }

    /// The system's own menu, as the home's account menu is.
    private var overflow: some View {
        Menu {
            if chat.parts.card != nil {
                Button { choose { openOverview() } } label: {
                    Label("Overview", icon: .info)
                }
            }
            if let openTerm = chat.parts.terminals?.open, openTerm.shown {
                Button { choose { phone.press(openTerm) } } label: { Label("Terminal", icon: .terminal) }
                    .disabled(openTerm.ready == nil)
            }
            if let menu = agentView.menu {
                if menu.rename.shown {
                    Button { choose { phone.press(menu.rename) } } label: { Label("Rename", icon: .pencil) }
                        .disabled(menu.rename.ready == nil)
                }
                if menu.unpin.shown {
                    Button { choose { phone.press(menu.unpin) } } label: { Label("Unpin", icon: .pinOff) }
                        .disabled(menu.unpin.ready == nil)
                } else if menu.pin.shown {
                    Button { choose { phone.press(menu.pin) } } label: { Label("Pin", icon: .pin) }
                        .disabled(menu.pin.ready == nil)
                }
                if menu.cancelSettle.shown {
                    Button { choose { phone.press(menu.cancelSettle) } } label: {
                        Label("Cancel Settle", icon: .undo2)
                    }
                    .disabled(menu.cancelSettle.ready == nil)
                } else if menu.putBack.shown {
                    Button { choose { phone.press(menu.putBack) } } label: {
                        Label("Un-settle", icon: .archiveRestore)
                    }
                    .disabled(menu.putBack.ready == nil)
                } else if menu.settle.shown {
                    Button { choose { phone.press(menu.settle) } } label: {
                        Label("Settle", icon: .settled)
                    }
                    .disabled(menu.settle.ready == nil)
                }
                if menu.delete.shown {
                    Button(role: .destructive) { choose { phone.press(menu.delete) } } label: {
                        Label("Delete Agent", icon: .trash)
                    }
                    .disabled(menu.delete.ready == nil)
                }
            }
        } label: {
            Icon(.ellipsis, fixed: true)
                .foregroundStyle(design.ink.color)
                .accessibilityLabel("More")
        }
        .accessibilityLabel("More")
        .identified("chat.more", label: String(localized: "More"))
    }

    /// A row of the menu, with the keyboard put down first: what each opens
    /// is a page or a card the keyboard would cover.
    private func choose(_ action: () -> Void) {
        putDown += 1
        action()
    }

    // MARK: - The rows
}

/// Isolated scroll-to-newest buttons so feed-following toggles don't re-run ChatScreen.body.
private struct ChatScrollButtons: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let chat: ChatMirror
    let id: ChatId

    var body: some View {
        let feed = chat.feedStanding
        if feed.newActivity {
            Button { phone.act(.feed(id, .toNewest)) } label: {
                HStack(spacing: 6) {
                    Icon(.arrowDown)
                    Text("New activity")
                }
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .frosted(Capsule(), as: .glass)
            }
            .buttonStyle(.amuxControl)
            .padding(.bottom, 10)
            .identified("chat.newActivity", label: String(localized: "New activity"), value: "shown")
        } else if !feed.following {
            Button { phone.act(.feed(id, .toNewest)) } label: {
                Icon(.arrowDown)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                    .frame(width: 44, height: 44)
                    .frosted(Circle(), as: .glass)
            }
            .buttonStyle(.amuxControl)
            .padding(.bottom, 10)
            .accessibilityLabel(String(localized: "Go to newest"))
            .identified("chat.toNewest", label: String(localized: "Go to newest"), value: "shown")
        }
    }
}

/// Isolated parent-agent strip so card updates don't re-run ChatScreen.body.
private struct ChatParentHeader: View {
    @Environment(\.phone) private var phone
    let chat: ChatMirror

    var body: some View {
        Group {
            if let parent = chat.parts.card?.parent {
                FamilyLine(parent: parent.card) { phone.press(parent.go) }
                    .padding(.horizontal, Space.margin)
                    .padding(.bottom, Space.s)
            }
        }
    }
}

/// Isolated transcript feed host so streaming updates never re-evaluate
/// ChatScreen.body, ChatComposer, or the toolbar.
private struct ChatFeedHost: View {
    @Environment(\.phone) private var phone
    let chat: ChatMirror
    let id: ChatId

    private var agentCard: FleetCard? { chat.parts.agent.card }
    private var host: String { chat.hostName ?? agentCard?.host ?? "" }
    private var reach: Reach { agentCard?.hostReach ?? .online(.local) }
    private var reachable: Bool { reach.online }

    private var ended: String? {
        guard case .failed(let detail)? = agentCard?.exitCause, !detail.isEmpty else { return nil }
        return ChatWords.exited(.failed(detail))
    }

    var body: some View {
        TranscriptList(
            chat: chat, notices: notices, landings: landings, ended: ended,
            openAgent: { agent in
                if let go = chat.parts.feed.goTo.first(where: { $0.agent == agent })?.go {
                    phone.press(go)
                } else {
                    phone.act(.card(id, .goTo(agent)))
                }
            },
            openFile: { link in phone.act(.files(.agent(id), .open(link: link, aside: false))) },
            links: WebLinks(
                open: { url in phone.act(.feed(id, .link(url.absoluteString))) },
                previewDevice: chat.parts.previews?.device,
                openAsPreview: { url in phone.act(.previews(id, .asPreview(url: url.absoluteString))) }))
            .environment(\.chatHost, host)
    }

    private var landings: [FeedLanding] {
        let underway = chat.composerStatic.underway
        guard !underway.isEmpty else { return [] }
        return underway
            .filter { $0.prompt.lands == .feed && !$0.discard.shown }
            .enumerated()
            .map { index, item in
                FeedLanding(
                    id: "chat.landing.\(index)", text: item.prompt.text,
                    state: ChatWords.underway(item.prompt.underway, host: host))
            }
    }

    private var notices: [FeedNotice] {
        let feed = chat.feedStanding
        var notices: [FeedNotice] = []
        switch feed.older {
        case .loading:
            notices.append(FeedNotice(id: "chat.paging", text: String(localized: "Loading older messages…"), value: "fetching"))
        case .unreachable:
            notices.append(FeedNotice(
                id: "chat.paging", text: String(localized: "Can’t reach \(host) for older messages"),
                value: "unreachable"))
        case .failed:
            notices.append(FeedNotice(
                id: "chat.paging", text: String(localized: "Couldn’t load older messages"), value: "failed"))
        case .idle:
            break
        }
        if chat.isEmpty {
            if !reachable {
                notices.append(FeedNotice(id: "chat.away", text: awayNotice, value: awayCause))
            } else if feed.loading {
                notices.append(FeedNotice(
                    id: "chat.loading", text: String(localized: "Loading this chat from \(host)…"),
                    value: "shown"))
            } else if feed.nothingYet, chat.composerStatic.mode == .send, !feed.hasActivity, landings.isEmpty {
                notices.append(FeedNotice(
                    id: "chat.blank", text: String(localized: "Nothing here yet. Write to the agent below to start."),
                    value: "shown"))
            }
        }
        return notices
    }

    private var awayNotice: String {
        switch reach {
        case .offline(.revoked):
            String(localized: "\(host) unpaired this phone. Pair again to see this chat.")
        case .offline(.signedOut):
            String(localized: "This phone is signed out, so \(host) is out of reach. This chat fills in when you sign in again.")
        case .away:
            String(localized: "\(host) is away because reaching it from another network needs Pro. This chat fills in once it can be reached.")
        case .online, .offline(.plain):
            String(localized: "\(host) is away. This chat fills in when it is back.")
        }
    }

    private var awayCause: String {
        switch reach {
        case .offline(.revoked): "revoked"
        case .offline(.signedOut): "signedOut"
        case .online, .away, .offline(.plain): "plain"
        }
    }
}

/// A notice above the oldest row, as the list draws it.
struct FeedNotice: Hashable, Sendable {
    let id: String
    let text: String
    let value: String
}

/// A prompt of this client's on its way, drawn at the feed's end as it
/// will stand once the agent has it, with what keeps it under it.
struct FeedLanding: Hashable, Sendable {
    let id: String
    let text: [ProsePart]
    let state: String?
}

/// What stands at the bottom of a chat, one thing at a time: settings over
/// the composer, the plus card, the head ask docked where the composer was,
/// a card saying why the agent cannot take a message, or the composer with
/// the dock above it. The draft outlives all of them.
private struct ChatStanding: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    @Environment(\.photographed) private var photographed
    let chat: ChatMirror
    let id: ChatId
    let host: String
    @Binding var plusOpen: Bool
    let putDown: Int
    /// The most height an ask card docked here may take; past it the card's
    /// content scrolls under its pinned buttons.
    let askRoom: CGFloat?
    let onPickPhotos: @MainActor () -> Void
    let onPickFiles: @MainActor () -> Void
    let onTakePhoto: @MainActor () -> Void

    @State private var handle = CoreComposerHandle()
    @State private var focused = false

    private var composer: AmuxAppCore.ComposerView { chat.composerStatic }
    private var agentCard: FleetCard? { chat.parts.agent.card }
    private var picking: Bool { chat.parts.card?.picking != nil }
    private var isNative: Bool {
        if case .native = composer.mode { true } else { false }
    }

    var body: some View {
        standing
            .onChange(of: putDown) { focused = false }
            .onChange(of: picking) { _, now in
                if now {
                    plusOpen = false
                    focused = false
                }
            }
    }

    @ViewBuilder
    private var standing: some View {
        VStack(spacing: 8) {
            if agentCard?.closeHeld == true { heldClose }
            if let notice = composer.notice {
                noticeLine(
                    ChatWords.notice(notice, agent: agentCard?.providerName),
                    dismiss: composer.putAwayNotice)
            }
            if let opening = chat.feedStanding.opening, let failed = opening.failed {
                noticeLine(String(localized: "It couldn’t be opened: \(failed)"), dismiss: opening.putAway)
            }
            if let notRead = chat.feedStanding.notRead {
                noticeLine(Self.notReadWords(notRead), dismiss: nil)
            }
            if let notDone = chat.parts.card?.notDone, !isNative {
                noticeLine(
                    notDone.why.map(ChatWords.refusal) ?? ChatWords.notConfirmed,
                    dismiss: notDone.putAway)
            }
            if let card = chat.parts.card, card.picking != nil {
                settingsCard(card)
            } else if plusOpen {
                PlusCard(
                    runsOn: chat.parts.card?.runsOn,
                    onPickPhotos: {
                        plusOpen = false
                        focused = false
                        onPickPhotos()
                    },
                    onPickFiles: {
                        plusOpen = false
                        focused = false
                        onPickFiles()
                    },
                    onTakePhoto: {
                        plusOpen = false
                        focused = false
                        onTakePhoto()
                    },
                    openPermissions: {
                        plusOpen = false
                        focused = false
                        if let open = chat.parts.card?.runsOn.openPermissions, open.ready != nil {
                            phone.press(open)
                        } else if let settings = chat.parts.card?.runsOn.settings {
                            phone.press(settings)
                        }
                    })
                composerStack
            } else if let asks = chat.parts.asks, asks.card.state != .dismissed {
                HeightCap(cap: askRoom) {
                    AskCardView(chat: id, asks: asks, stop: composer.stop)
                }
            } else {
                if let asks = chat.parts.asks {
                    AskCardView(chat: id, asks: asks, stop: composer.stop)
                }
                composerStack
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
        .animation(photographed ? nil : Motion.standard, value: plusOpen)
        .animation(photographed ? nil : Motion.standard, value: picking)
    }

    private func noticeLine(_ text: String, dismiss: AmuxAppCore.Offer?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(text)
                .designFont(.detail, design)
                .foregroundStyle(design.removed.color)
                .frame(maxWidth: .infinity, alignment: .leading)
                .identified("chat.notice", label: text)
            if let dismiss, dismiss.ready != nil {
                Button { phone.press(dismiss) } label: {
                    Icon(.x, size: 12)
                        .foregroundStyle(design.inkMuted.color)
                        .thumbTarget(x: 12, y: 12)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel("Dismiss")
                .reclaimingThumbTarget(x: 12, y: 12)
            }
        }
        .padding(.horizontal, 6)
    }

    private static func notReadWords(_ notRead: NotRead) -> String {
        switch notRead {
        case .unreachable(let host):
            String(localized: "Only \(PlaceNames.host(host)) has that message, and it can’t be reached.")
        case .failed:
            String(localized: "That message couldn’t be read.")
        }
    }

    private func settingsCard(_ card: CardView) -> some View {
        let runsOn = card.runsOn
        let settings = SettingsView(
            models: runsOn.models.map(\.choice),
            efforts: runsOn.efforts.map(\.choice),
            permissions: runsOn.permissions.map(\.choice),
            modes: runsOn.modes.map(\.choice),
            changeable: Changeability(
                model: runsOn.models.contains { $0.pick.ready != nil },
                effort: runsOn.efforts.contains { $0.pick.ready != nil },
                permission: runsOn.permissions.contains { $0.pick.ready != nil },
                mode: runsOn.modes.contains { $0.pick.ready != nil }),
            commands: [])
        let provider = agentCard.map { ProviderLabel(provider: $0.provider, name: $0.providerName) }
        return SettingsCard(
            view: settings, provider: provider,
            change: { phone.act(.card(id, .set($0))) },
            close: { phone.press(card.stopPicking) })
    }

    /// A close that has not gone yet, with the way to take it back.
    private var heldClose: some View {
        HStack(spacing: 10) {
            Icon(.clock, size: 18)
                .foregroundStyle(design.inkMuted.color)
            Text(String(localized: "Settle held · sends when \(host) is back"))
                .designFont(.detail, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let cancel = chat.parts.agent.menu?.cancelSettle, cancel.shown {
                Button { phone.press(cancel) } label: {
                    ActionLabel(String(localized: "Cancel"), kind: .outline)
                }
                .buttonStyle(.amuxControl)
                .disabled(cancel.ready == nil)
                .identified("chat.settleHeld.cancel", label: String(localized: "Cancel"))
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .identified("chat.settleHeld", label: String(localized: "Settle held · sends when \(host) is back"))
    }

    @ViewBuilder
    private var composerStack: some View {
        // A sign-in problem stands above a composer that still sends:
        // sending is how someone who signed in elsewhere tries again. A
        // provider subagent takes no messages, so it has no notice.
        if let signIn = composer.signIn, !isNative, composer.mode != .ended {
            FootCard(
                kind: "sign-in", title: ChatWords.needsSignIn(signIn.providerName),
                detail: ChatWords.signInDetail(signIn, host: host))
        }
        if let start = chat.parts.start {
            VStack(alignment: .leading, spacing: 10) {
                FootCard(
                    kind: "start-unknown", title: ChatWords.startUnknown,
                    detail: ChatWords.startUnknownDetail(host: host))
                if start.tryAgain.shown || start.takeBack.shown {
                    ButtonPair {
                        if start.tryAgain.shown {
                            choiceButton(
                                String(localized: "Try again"), kind: .primary, id: "chat.start.retry",
                                enabled: start.tryAgain.ready != nil
                            ) { phone.press(start.tryAgain) }
                        }
                        if start.takeBack.shown {
                            choiceButton(
                                String(localized: "Cancel"), kind: .outline, id: "chat.start.cancel",
                                enabled: start.takeBack.ready != nil
                            ) { phone.press(start.takeBack) }
                        }
                    }
                }
            }
        }
        if !plusOpen {
            ChatDock(composer: composer, host: host)
        }
        if !composer.commands.isEmpty {
            SlashRows(commands: composer.commands) { offer in
                handle.finish()
                phone.press(offer.pick)
            }
        }
        if isNative {
            NativeComposer(chat: chat)
        } else if composer.mode == .ended {
            // Its program cannot reopen the conversation: there is nowhere
            // to type, only what says so.
            let ended = ChatWords.endedForGood(provider: agentCard?.providerName ?? "")
            Text(ended)
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
                .identified("chat.ended", label: ended)
        } else {
            ComposerBox(
                chat: chat, id: id, placeholder: placeholder, plusOpen: plusOpen,
                togglePlus: {
                    focused = false
                    plusOpen.toggle()
                },
                openSettings: {
                    focused = false
                    plusOpen = false
                    if let settings = chat.parts.card?.runsOn.settings {
                        phone.press(settings)
                    }
                },
                openReview: {
                    focused = false
                    if let review = chat.parts.card?.worksIn.review, review.ready != nil {
                        phone.press(review)
                    } else {
                        phone.act(.review(id, .open(nil)))
                    }
                },
                handle: handle, focused: $focused)
        }
    }

    private var placeholder: String {
        let working = if case .send = composer.button { false } else { true }
        let limit = composer.limit.map { ChatWords.limitReached($0, now: Date()) }
        return ChatWords.placeholder(
            composer.mode, wait: composer.wait, host: host, working: working, limit: limit, device: .phone)
    }
}

/// Who started this agent, one tap from its own chat, with a mark when it
/// needs the person. The agents this one started dock above the composer.
private struct FamilyLine: View {
    @Environment(\.design) private var design
    let parent: FleetCard
    let open: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            Button(action: open) {
                HStack(spacing: 5) {
                    if parent.familyAttention == .needsYou || parent.attention == .needsYou {
                        NeedsYouDot()
                    } else {
                        Icon(.arrowUpLeft, size: 13)
                            .foregroundStyle(design.inkFaint.color)
                    }
                    Text("From \(parent.name)")
                        .designFont(.caption, design)
                        .foregroundStyle(design.ink.color)
                        .lineLimit(1)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .frosted(Capsule(), as: .glass)
            }
            .buttonStyle(.amuxControl)
            .identified(
                "chat.family.\(parent.name)", label: String(localized: "From \(parent.name)"),
                value: parent.attention == .needsYou ? "needs-you" : nil)
            Spacer(minLength: 0)
        }
        .identified("chat.family", value: "parent")
    }
}

/// Lays its one subview out at its own height, never taller than `cap`.
/// A frame with a maximum height grows to that maximum when it is offered
/// more and centres what it holds, so a short docked card would float above
/// the bottom with the feed pushed up behind it; this offers the subview at
/// most `cap` and takes only the height it asks for.
struct HeightCap: Layout {
    let cap: CGFloat?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let subview = subviews.first else { return .zero }
        return subview.sizeThatFits(capped(proposal))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }

    private func capped(_ proposal: ProposedViewSize) -> ProposedViewSize {
        guard let cap else { return proposal }
        return ProposedViewSize(width: proposal.width, height: min(proposal.height ?? cap, cap))
    }
}

/// Lays its one subview out at its own width, never wider than `cap`.
/// The system's bar asks an item how wide it would like to be without
/// offering a width, and a frame with a maximum width passes that question
/// straight to what it holds, so a pill capped by a frame still reported
/// the full width of its longest line.
struct WidthCap: Layout {
    let cap: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let subview = subviews.first else { return .zero }
        let wanted = proposal.width ?? subview.sizeThatFits(.unspecified).width
        return subview.sizeThatFits(ProposedViewSize(width: min(wanted, cap), height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// `WidthCap` as a modifier.
struct Capped: ViewModifier {
    let width: CGFloat

    func body(content: Content) -> some View {
        WidthCap(cap: width) { content }
    }
}
