import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// Who a chat is with and where it runs, from the fleet: the header paints
/// from these before the chat's own rows arrive.
public struct ChatSubject: Equatable, Sendable {
    /// Nil for a chat with no agent behind it, as a catalogue draws one.
    public let agent: AgentKey?
    public let name: String
    public let host: String
    public let directory: String
    /// Where it works, as its fleet card says it (`FleetCard.placeAndDevice`):
    /// "amux", or "amux · Studio" when the fleet spans devices. Empty until
    /// the fleet has its card.
    public let cardPlace: String
    /// The same without the device: "amux".
    public let workplace: String
    /// How this phone reaches the agent's host.
    public let reach: Reach
    /// The host is out of reach only because the app has just come forward
    /// and is still dialling it: the chat reads as it last did, with only
    /// the dashed ring saying it is not confirmed.
    public let connecting: Bool
    /// Live agents below this one on every host its host knows of, as its
    /// fleet row counts them: children on hosts this phone is not paired
    /// with included.
    public let descendants: Int
    /// Jobs its provider runs in the background, as its fleet row counts them.
    public let backgroundJobs: Int
    /// A close of it from this phone is held: its host cannot be reached,
    /// and the close goes when the host is back.
    public let closeHeld: Bool
    /// How the person filed it, apart from its lifecycle.
    public let filing: Filing
    /// It has no parent, so it may be pinned.
    public let topLevel: Bool
    /// A subagent its parent's provider runs: it goes with its parent, has
    /// no folder and cannot be messaged, so it is never deleted on its own
    /// and has no address to copy.
    public let native: Bool
    /// What settling it costs, by the fleet's shared rule; nil when the
    /// fleet does not hold it.
    public let settle: SettleWarning?
    /// Its program's name, as its host lists it.
    public let provider: String
    /// The device its pages preview on, through amux; nil when they
    /// cannot be.
    public let previewDevice: String?

    public init(
        agent: AgentKey? = nil, name: String, host: String, directory: String, cardPlace: String = "",
        workplace: String = "", reach: Reach,
        connecting: Bool = false, descendants: Int = 0, backgroundJobs: Int = 0, closeHeld: Bool = false,
        filing: Filing = .open, topLevel: Bool = true,
        native: Bool = false, settle: SettleWarning? = nil, provider: String = "", previewDevice: String? = nil
    ) {
        self.previewDevice = previewDevice
        self.agent = agent
        self.name = name
        self.host = host
        self.directory = directory
        self.cardPlace = cardPlace
        self.workplace = workplace
        self.reach = reach
        self.connecting = connecting
        self.descendants = descendants
        self.backgroundJobs = backgroundJobs
        self.closeHeld = closeHeld
        self.filing = filing
        self.topLevel = topLevel
        self.native = native
        self.settle = settle
        self.provider = provider
    }

    public var reachable: Bool { reach.online }

    /// The card's place; the device alone before the fleet has the card.
    private var located: String {
        cardPlace.isEmpty ? PlaceNames.host(host) : cardPlace
    }

    /// "amux", "amux · Studio" when the fleet spans devices, or why the
    /// host cannot be reached.
    public var place: String {
        if connecting { return located }
        switch reach {
        case .online: return located
        case .offline(.revoked): return String(localized: "\(host) · unpaired this phone")
        case .offline(.signedOut): return String(localized: "\(host) · this phone is signed out")
        case .away: return String(localized: "\(host) · away on the free plan")
        case .offline(.plain): return String(localized: "\(host) · away")
        }
    }
}

/// What a chat asks of whoever presented it: anything that leaves the
/// screen, reaches the clipboard, a picker, or the agent's lifecycle.
public enum ChatAction: Equatable, Sendable {
    case back
    case attach(AttachChoice)
    case rename(String)
    /// Done with it: ends its process when live, and a message resumes it.
    case close
    /// Take back a close held while the agent's host cannot be reached.
    case cancelClose
    /// Keep it at the top of home, or take its pin away.
    case pin
    case unpin
    /// Back among the agents, without resuming it.
    case reopen
    /// Deletes it, keeping any uncommitted changes in a workspace that goes
    /// with it.
    case delete
    /// Deletes it, agreeing to lose the uncommitted changes its confirmation
    /// named.
    case deleteDiscardingChanges
    /// A parent or child in this chat's family.
    case open(AgentKey)
    /// A file the agent named, or one a step read or changed.
    case openFile(FileLink)
    /// A web link in the chat: a page of the agent's machine opens in a
    /// browser page, anything else in the system's browser.
    case openWeb(URL)
    /// A web link opened as a preview as it is written, from its menu.
    case openAsPreview(URL)
    /// The agent's folder, from the overview.
    case files
    /// The agent's uncommitted changes, from the header's changes chip.
    case review
    /// The workspace's terminals, from the header's menu, or one of them
    /// from the overview.
    case terminal(String?)
    /// Start or stop dictating into the draft.
    case dictate
    /// Dictation was refused: open the app's page in Settings.
    case dictationSettings

    /// The delete a confirmation that drew `warning` asks for: it loses
    /// uncommitted changes only when it named them.
    static func deleting(_ warning: DeleteWarning?) -> ChatAction {
        DeleteWords.discards(warning) ? .deleteDiscardingChanges : .delete
    }
}

/// Asks what deleting the agent does to its workspace, for its confirmation
/// to say: nil when the workspace stays. The answer can wait on the agent's
/// host.
public typealias DeleteWarningAsk = @MainActor () async -> Result<DeleteWarning?, RuntimeFailure>

/// What the chat has open over itself; one at a time.
public enum ChatOverlay: String, Equatable, Sendable {
    case rename
    /// Closing the agent, when that cuts work short, with what it cuts
    /// named first.
    case close
    case delete
    /// The model, effort and permission mode.
    case settings
    /// What the plus offers, above the composer.
    case plus
}

/// One agent's chat.
///
/// The rows run full height under a floating header that names the agent
/// and where it runs. Exactly one thing stands at the bottom: a card being
/// asked about the agent itself, the head ask docked where the composer
/// was, a card saying why the agent cannot take a message, or the composer
/// with the dock above it. The draft outlives all of them.
public struct ChatScreen: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.photographed) private var photographed
    @Environment(\.reducesMotion) private var reducesMotion
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    let model: ChatModel
    let subject: ChatSubject
    let family: FamilyHeader?
    let deleteWarning: DeleteWarningAsk
    let actions: (ChatAction) -> Void
    private let writing: Bool
    /// Where a photo or file picked for the draft goes in: at the caret.
    let field: DraftFieldHandle
    @State private var showing: ChatOverlay?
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
    @State private var heldWork: LiveWork?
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
    private var trailingWidth: CGFloat { (model.changes == nil ? 0 : changesWidth) + moreWidth }
    @State private var headerHeight: CGFloat = 0

    /// `writing` opens with the keyboard up, to write the message.
    public init(
        model: ChatModel, subject: ChatSubject, family: FamilyHeader? = nil,
        showing: ChatOverlay? = nil, deleteWarning: DeleteWarningAsk? = nil, field: DraftFieldHandle? = nil,
        writing: Bool = false, actions: @escaping (ChatAction) -> Void
    ) {
        self.model = model
        self.subject = subject
        self.family = family
        self.deleteWarning = deleteWarning ?? DeleteWords.unasked
        self.actions = actions
        self.field = field ?? DraftFieldHandle()
        self.writing = writing
        _showing = State(initialValue: showing)
    }

    /// How much of the chat a docked ask card always leaves showing above
    /// it, so a long one at a large text size still reads as part of the
    /// conversation rather than a page of its own.
    static let feedGlimpse: CGFloat = 48

    /// Everyone below this agent in its family, on any host: a stop or a
    /// delete takes them all with it. The fleet row counts them on hosts this
    /// phone cannot see; the family this phone lists is the floor.
    private var descendants: Int {
        max(subject.descendants, family?.children.reduce(0) { $0 + Int($1.card.members) } ?? 0)
    }

    public var body: some View {
        ZStack(alignment: .bottom) {
            Ground()
            feed
            if showing == .plus {
                // The plus card is a choice about the composer: the rows step
                // back behind it, and a tap on them puts it away.
                Color.black.opacity(0.22)
                    .ignoresSafeArea()
                    .onTapGesture { showing = nil }
                    .accessibilityHidden(true)
            }
            if model.newActivity {
                Button { model.jumpToNewest() } label: {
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
            } else if !model.following {
                Button { model.jumpToNewest() } label: {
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
        .safeAreaInset(edge: .top, spacing: 0) {
            Group {
                if let parent = family?.parent {
                    FamilyLine(parent: parent) { actions(.open($0)) }
                        .padding(.horizontal, Space.margin)
                        .padding(.bottom, Space.s)
                }
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { headerHeight = $0 }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            ChatStanding(
                model: model, subject: subject,
                descendants: descendants, showing: $showing, putDown: putDown,
                askRoom: screenHeight.map { max(0, $0 - headerHeight - Self.feedGlimpse) },
                deleteWarning: deleteWarning, field: field, writing: writing, actions: actions)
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
            bytes: model.bytes(of:), failed: model.fetchFailed(of:), open: model.open(attachment:),
            openRound: model.open(round:)))
        .attachmentPreview(Binding(get: { model.opened }, set: { model.opened = $0 }))
        // The system's own way back, chevron alone: its edge swipe moves the
        // page with the finger and can be changed mid-way, as every pushed
        // page's does.
        .toolbarRole(.editor)
        .toolbarTitleDisplayMode(.inline)
        .toolbar { bar }
        .accessibilityElement(children: .contain)
        .reported("chat", value: subject.name)
        .sheet(item: Binding(get: { model.roundOpened }, set: { model.roundOpened = $0 })) { round in
            ReviewRoundSheet(
                round: round, read: { await model.reviewRound(round.sent) },
                openReview: { actions(.review) }, close: { model.roundOpened = nil })
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .surface()
        }
    }

    // MARK: - The overview

    private var card: ChatCard {
        ChatCard(
            git: model.frame?.git, folder: subject.directory, native: subject.native, changes: model.changes,
            overview: model.overview, family: family, terminals: model.terminals?.terminals ?? [])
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
    private var overview: some View {
        let card = card
        let live = LiveWork(card: card, phase: model.frame?.phase)
        let shown = reveal.shown(of: travel)
        return OverviewLayer(
            shown: shown, whole: travel, open: reveal.open, place: place, cardWidth: cardWidth,
            tabHeight: standingHeight + 8, close: closeOverview,
            dismiss: CardSwipe(
                direction: .outward, moved: { drag(by: -$0) }, ended: { settle(after: -$0, velocity: -$1) })
        ) {
            OverviewCard(model: model, subject: subject, card: card, room: screenHeight.map { $0 - 18 }) { action in
                closeOverview()
                switch action {
                case .review: actions(.review)
                case .files: actions(.files)
                case .open(let agent): actions(.open(agent))
                case .terminal(let id): actions(.terminal(id))
                }
            }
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

    @ViewBuilder
    private func tab(_ live: LiveWork?, riding: Bool) -> some View {
        if let live, showing == nil, !reveal.open || reveal.dragged != nil {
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
    private func announce(_ live: LiveWork?, after before: LiveWork?) {
        guard let live else { return }
        guard before == nil || (live.needsYou && before?.needsYou == false) else { return }
        speaking?.cancel()
        speaking = Task {
            withAnimation(Motion.standard) { tabSpeaks = true }
            if !photographed, !reducesMotion, !voiceOver, !reveal.open, reveal.dragged == nil, showing == nil,
                OverviewLesson(defaults: .standard).begins(in: subject.agent)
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
        slide(open: true)
    }

    private func closeOverview() { slide(open: false) }

    private func slide(open: Bool) {
        if open { OverviewLesson(defaults: .standard).learned() }
        withAnimation(photographed || reducesMotion ? nil : .snappy(duration: 0.3)) {
            reveal = OverviewReveal(open: open)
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
            heldWork = LiveWork(card: card, phase: model.frame?.phase)
        }
        reveal.dragged = taken + moved
        reveal.leaning = 0
    }

    /// The finger lifted: the card settles open or shut from where it is.
    private func settle(after moved: CGFloat, velocity: CGFloat) {
        heldWork = nil
        slide(open: OverviewReveal.settles(
            open: taken + moved, of: travel, wasOpen: reveal.open, velocity: velocity))
    }

    // MARK: - The header

    /// The title pill's width at most: what the bar has left once the way
    /// back and the trailing pill are drawn, and never more than 220.
    ///
    /// The bar does not shrink an item to fit. Given items wider than
    /// itself, it folds every one of them into its own overflow menu, the
    /// way back with them, so a long name or a long exit reason took the
    /// way back off the screen.
    private var titleWidth: CGFloat {
        guard let screenWidth else { return Self.widestTitle }
        return min(Self.widestTitle, max(Self.narrowestTitle, screenWidth - trailingWidth - Self.barSpends))
    }

    private static let widestTitle: CGFloat = 220
    private static let narrowestTitle: CGFloat = 96
    /// The bar's margins, the way back and the gaps between the three
    /// pieces, measured on a 402-point phone.
    private static let barSpends: CGFloat = 146

    private var detached: Bool { model.frame?.composer.mode == .waiting(.detached) }

    /// Where the agent works, whether it is running or stopped: why it
    /// stopped is the feed's last row, and a reply starts it again.
    private var placeLine: String {
        if detached, subject.reachable { return String(localized: "\(subject.host) · out of reach") }
        return subject.place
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
        if let changes = model.changes {
            ToolbarItem(placement: .topBarTrailing) {
                changesButton(changes)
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
                    Text(subject.name)
                        .designFont(.bodyEmphasis, design)
                        .foregroundStyle(design.ink.color)
                        .lineLimit(1)
                    Icon(.chevronRight, size: 13, fixed: true)
                        .foregroundStyle(design.inkFaint.color)
                }
                HStack(spacing: Space.xs) {
                    if detached || !subject.reachable {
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
        .accessibilityLabel("\(subject.name), \(placeLine)")
        .accessibilityHint(reveal.open ? "Back to the chat" : "Opens the overview")
        .identified("chat.title", label: subject.name, value: subject.name)
        .identified(
            "chat.header", label: placeLine,
            value: detached ? "detached" : (subject.reachable ? "live" : "away"))
    }

    /// "+42 −7", which opens the review. What the counts are against is said
    /// on the review page rather than here: a branch's name squeezed the
    /// pill until neither read.
    private func changesButton(_ changes: ChangeTotals) -> some View {
        Button {
            putDown += 1
            actions(.review)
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

    /// What closing would cut short, when anything.
    static func closeCuts(subject: ChatSubject) -> String? {
        subject.settle.flatMap { ChatWords.closeCuts(name: subject.name, $0) }
    }

    /// What settling this agent ends for good, when its program cannot
    /// reopen the conversation; nil when a message resumes it.
    static func endsForGood(model: ChatModel, subject: ChatSubject) -> String? {
        subject.settle.flatMap {
            ChatWords.settleEndsForGood(provider: model.frame?.provider.name ?? subject.provider, $0)
        }
    }

    /// Closes at once, or asks first when that would cut work short or end
    /// a conversation that cannot be reopened.
    private func close() {
        if subject.settle?.asks == true {
            showing = .close
        } else {
            actions(.close)
        }
    }

    /// The system's own menu, as the home's account menu is. The app's
    /// `MenuButton` lays a UIKit button over its label, and in the bar a
    /// finger never reaches that button: only an accessibility activation
    /// opened it, so the menu worked under VoiceOver and the drivers and did
    /// nothing for a tap.
    private var overflow: some View {
        let closed = subject.filing == .closed
        return Menu {
            Button { choose { openOverview() } } label: {
                Label("Overview", icon: .info)
            }
            if model.terminals?.offered == true {
                Button { choose { actions(.terminal(nil)) } } label: { Label("Terminal", icon: .terminal) }
            }
            Button { choose { showing = .rename } } label: { Label("Rename", icon: .pencil) }
            if subject.topLevel && !closed {
                if subject.filing == .pinned {
                    Button { choose { actions(.unpin) } } label: { Label("Unpin", icon: .pinOff) }
                } else {
                    Button { choose { actions(.pin) } } label: { Label("Pin", icon: .pin) }
                }
            }
            // Closing keeps the agent to resume; only a closed one is
            // deleted, so nothing the person has not put away is removed
            // from here.
            if subject.closeHeld {
                Button { choose { actions(.cancelClose) } } label: {
                    Label("Cancel Settle", icon: .undo2)
                }
            } else if closed {
                Button { choose { actions(.reopen) } } label: {
                    Label("Un-settle", icon: .archiveRestore)
                }
                // A provider subagent goes with its parent.
                if !subject.native {
                    Button(role: .destructive) { choose { showing = .delete } } label: {
                        Label("Delete Agent", icon: .trash)
                    }
                }
            } else {
                Button { choose { close() } } label: {
                    Label("Settle", icon: .settled)
                }
            }
        } label: {
            // A bare image named on itself, as the account menu's disc is:
            // the bar makes a menu with an image label its own button, sized
            // and named from the image. Framed or restyled, the label stays
            // a view of ours, and the button the bar puts over it has no name.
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

    /// The list is a UIKit leaf (`Leaves/TranscriptList.swift`): it lays out
    /// the rows in view, keeps the reader's place when rows land above them
    /// and keeps the bottom while they follow. The rows it hosts are the
    /// SwiftUI views below.
    private var feed: some View {
        TranscriptList(
            model: model, notices: notices, landings: landings,
            openAgent: { actions(.open($0)) }, openFile: { actions(.openFile($0)) },
            links: WebLinks(
                open: { actions(.openWeb($0)) }, previewDevice: subject.previewDevice,
                openAsPreview: { actions(.openAsPreview($0)) }))
            .environment(\.chatHost, subject.host)
    }

    /// After the newest row: this client's prompts that land there.
    private var landings: [FeedLanding] {
        model.landingInFeed.enumerated().map { index, prompt in
            FeedLanding(
                id: "chat.landing.\(index)", text: prompt.text,
                state: ChatWords.underway(prompt.underway, host: subject.host))
        }
    }

    /// Above the oldest row: older history on its way or out of reach, or
    /// while the chat is empty, the loading hint or the away notice.
    private var notices: [FeedNotice] {
        var notices: [FeedNotice] = []
        switch model.paging {
        case .fetching:
            notices.append(FeedNotice(id: "chat.paging", text: String(localized: "Loading older messages…"), value: "fetching"))
        case .unreachable:
            notices.append(FeedNotice(
                id: "chat.paging", text: String(localized: "Can’t reach \(subject.host) for older messages"),
                value: "unreachable"))
        case .failed(let reason):
            notices.append(FeedNotice(id: "chat.paging", text: reason, value: "failed"))
        case .idle:
            break
        }
        if model.empty, !(model.frame?.caughtUp ?? false) {
            if !subject.reachable && !subject.connecting {
                notices.append(FeedNotice(id: "chat.away", text: awayNotice, value: awayCause))
            } else if model.loadingHint {
                notices.append(FeedNotice(
                    id: "chat.loading", text: String(localized: "Loading this chat from \(subject.host)…"),
                    value: "shown"))
            }
        } else if model.empty, let frame = model.frame, frame.composer.mode == .send,
            model.activity == nil, landings.isEmpty
        {
            // Nothing has been said yet and nothing is under way: the chat
            // says so rather than standing blank.
            notices.append(FeedNotice(
                id: "chat.blank", text: String(localized: "Nothing here yet. Write to the agent below to start."),
                value: "shown"))
        }
        return notices
    }

    private var awayNotice: String {
        switch subject.reach {
        case .offline(.revoked):
            String(localized: "\(subject.host) unpaired this phone. Pair again to see this chat.")
        case .offline(.signedOut):
            String(localized: "This phone is signed out, so \(subject.host) is out of reach. This chat fills in when you sign in again.")
        case .away:
            String(localized: "\(subject.host) is away because reaching it from another network needs Pro. This chat fills in once it can be reached.")
        case .online, .offline(.plain):
            String(localized: "\(subject.host) is away. This chat fills in when it is back.")
        }
    }

    /// The notice's cause, as a test reads it.
    private var awayCause: String {
        switch subject.reach {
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

/// What stands at the bottom of a chat, one thing at a time: a card about
/// the agent itself, the head ask docked where the composer was, a card
/// saying why the agent cannot take a message, or the composer with the
/// dock above it. The draft outlives all of them.
public struct ChatStanding: View {
    @Environment(\.design) private var design
    @Environment(\.photographed) private var photographed
    let model: ChatModel
    let subject: ChatSubject
    /// The agents a delete takes with this one.
    let descendants: Int
    @Binding var showing: ChatOverlay?
    let putDown: Int
    /// The most height an ask card docked here may take; past it the card's
    /// content scrolls under its pinned buttons.
    let askRoom: CGFloat?
    /// What the delete card asks before it says what goes with the agent.
    let deleteWarning: DeleteWarningAsk
    let field: DraftFieldHandle
    let actions: (ChatAction) -> Void
    /// Whether the keyboard is up on the draft. Plain state rather than
    /// SwiftUI's focus: the field is a UIKit view, which takes and gives up
    /// the keys itself and says so.
    @State private var focused: Bool

    /// `writing` opens with the message's field taking the keyboard.
    public init(
        model: ChatModel, subject: ChatSubject,
        descendants: Int = 0, showing: Binding<ChatOverlay?> = .constant(nil), putDown: Int = 0,
        askRoom: CGFloat? = nil, deleteWarning: DeleteWarningAsk? = nil, field: DraftFieldHandle? = nil,
        writing: Bool = false, actions: @escaping (ChatAction) -> Void = { _ in }
    ) {
        self.model = model
        self.subject = subject
        self.descendants = descendants
        _focused = State(initialValue: writing)
        _showing = showing
        self.putDown = putDown
        self.askRoom = askRoom
        self.deleteWarning = deleteWarning ?? DeleteWords.unasked
        self.field = field ?? DraftFieldHandle()
        self.actions = actions
    }

    public var body: some View {
        standing
            .onChange(of: putDown) { focused = false }
            // A selection quoted into the draft: the reply is typed next.
            .onChange(of: model.replied) { focused = true }
            // A bare /model, /effort or /rename opens amux's own picker or
            // the rename card, as the menu would.
            .onChange(of: model.asks) { _, asks in
                guard let asks else { return }
                model.asks = nil
                focused = false
                switch asks {
                case .settings: showing = .settings
                case .rename: showing = .rename
                }
            }
    }

    /// The ask's reducer draft lives on the chat, like the message draft.
    private func keeping(_ ask: AskCard) -> AskKeeping {
        AskKeeping(kept: model.askDraft(onAsk: ask.key)) { [model] in
            model.keep($0, onAsk: ask.key)
        }
    }

    @ViewBuilder
    private var standing: some View {
        VStack(spacing: 8) {
            if subject.closeHeld { heldClose }
            if let notice = model.notice {
                // Every notice is something that did not happen, so it reads in
                // the failure ink rather than the accent kept for asks.
                Text(notice)
                    .designFont(.detail, design)
                    .foregroundStyle(design.removed.color)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 6)
                    .identified("chat.notice", label: notice)
            }
            switch showing {
            case .rename?:
                RenameCard(current: subject.name, cancel: { showing = nil }) { name in
                    showing = nil
                    actions(.rename(name))
                }
            case .close?:
                CloseCard(
                    name: subject.name, cuts: ChatScreen.closeCuts(subject: subject),
                    endsForGood: ChatScreen.endsForGood(model: model, subject: subject), cancel: { showing = nil }
                ) {
                    showing = nil
                    actions(.close)
                }
            case .delete?:
                DeleteCard(
                    name: subject.name, descendants: descendants, ask: deleteWarning,
                    cancel: { showing = nil }
                ) { shown in
                    showing = nil
                    actions(.deleting(shown))
                }
            case .settings?:
                if let settings = model.settings {
                    SettingsCard(
                        view: settings, provider: model.frame?.provider, change: { model.change($0) },
                        close: { showing = nil })
                } else {
                    composerStack
                }
            case .plus?:
                PlusCard(settings: model.settings, capabilities: model.frame?.capabilities, attach: { choice in
                    showing = nil
                    focused = false
                    actions(.attach(choice))
                }, openSettings: {
                    focused = false
                    showing = .settings
                })
                composerStack
            case nil:
                if let ask = model.ask, ask.state != .dismissed {
                    HeightCap(cap: askRoom) {
                        AskCardView(card: ask, keeping: keeping(ask), act: answer)
                    }
                } else {
                    if let ask = model.ask { AskCardView(card: ask, keeping: keeping(ask), act: answer) }
                    composerStack
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
        .animation(photographed ? nil : Motion.standard, value: showing)
    }

    /// A close that has not gone yet, with the way to take it back.
    private var heldClose: some View {
        HStack(spacing: 10) {
            Icon(.clock, size: 18)
                .foregroundStyle(design.inkMuted.color)
            Text(String(localized: "Settle held · sends when \(subject.host) is back"))
                .designFont(.detail, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button { actions(.cancelClose) } label: {
                ActionLabel(String(localized: "Cancel"), kind: .outline)
            }
            .buttonStyle(.amuxControl)
            .identified("chat.settleHeld.cancel", label: String(localized: "Cancel"))
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .identified("chat.settleHeld", label: String(localized: "Settle held · sends when \(subject.host) is back"))
    }

    @ViewBuilder
    private var composerStack: some View {
        // A sign-in problem stands above a composer that still sends:
        // sending is how someone who signed in elsewhere tries again. A
        // provider subagent takes no messages, so it has no notice.
        if let signIn = model.frame?.signIn, model.frame?.composer.mode.nativeStop == nil,
            model.frame?.composer.mode != .ended
        {
            FootCard(
                kind: "sign-in", title: ChatWords.needsSignIn(signIn.providerName),
                detail: ChatWords.signInDetail(signIn, host: subject.host))
        }
        if model.frame?.startUnknown == true {
            FootCard(
                kind: "start-unknown", title: ChatWords.startUnknown,
                detail: ChatWords.startUnknownDetail(host: subject.host))
        }
        if showing != .plus {
            ChatDock(model: model, host: subject.host)
        }
        let matches = model.slashMatches
        if !matches.isEmpty { SlashRows(matches: matches, pick: model.pick) }
        if let stop = model.frame?.composer.mode.nativeStop {
            NativeComposer(model: model, stop: stop)
        } else if model.frame?.composer.mode == .ended {
            // Its program cannot reopen the conversation: there is nowhere
            // to type, only what says so.
            let ended = ChatWords.endedForGood(provider: model.frame?.provider.name ?? "")
            Text(ended)
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
                .identified("chat.ended", label: ended)
        } else {
            ComposerBox(
                model: model, placeholder: placeholder, plusOpen: showing == .plus,
                togglePlus: {
                    focused = false
                    showing = showing == .plus ? nil : .plus
                }, dictate: { actions($0) }, openSettings: {
                    focused = false
                    showing = .settings
                }, openReview: {
                    focused = false
                    actions(.review)
                }, field: field, focused: $focused)
        }
    }

    private var placeholder: String {
        var working = false
        if case .working? = model.frame?.phase { working = true }
        let limit = model.overview?.limitReached.map { ChatWords.limitReached($0, now: Date()) }
        return ChatWords.placeholder(
            model.frame?.composer.mode, host: subject.host,
            reach: subject.reach, connecting: subject.connecting, working: working, limit: limit)
    }

    private func answer(_ action: AskAction) {
        switch action {
        case .choose(let index, let note): model.answer(choice: index, note: note)
        case .respond(let responses): model.answer(responses: responses)
        case .reply(let text, let soFar): model.replyInstead(text, soFar: soFar)
        case .submit(let values): model.submit(form: values)
        case .stop: model.interrupt()
        case .resend: model.resendAnswer()
        case .discard: model.discardAnswer()
        }
    }
}

/// Who started this agent, one tap from its own chat, with a mark when it
/// needs the person. The agents this one started dock above the composer.
private struct FamilyLine: View {
    @Environment(\.design) private var design
    let parent: FleetCard
    let open: (AgentKey) -> Void

    var body: some View {
        HStack(spacing: 0) {
            Button { open(parent.agent) } label: {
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

/// Renaming the agent, in place of the composer.
private struct RenameCard: View {
    @Environment(\.design) private var design
    let current: String
    let cancel: () -> Void
    let confirm: (String) -> Void
    @State private var name: String
    @FocusState private var focused: Bool

    init(current: String, cancel: @escaping () -> Void, confirm: @escaping (String) -> Void) {
        self.current = current
        self.cancel = cancel
        self.confirm = confirm
        _name = State(initialValue: current)
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    /// Why the host would refuse the name, said while it is typed.
    private var problem: AgentNameProblem? {
        Bridge.agentNameProblem(trimmed)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(String(localized: "Rename \(current)"))
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
            TextField(String(localized: "Name"), text: $name)
                .designFont(.mono, design)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .focused($focused)
                .submitLabel(.done)
                .onSubmit { if problem == nil { confirm(trimmed) } }
                .padding(10)
                .background {
                    RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                        .fill(design.sunken.color)
                }
                .identified("chat.rename.field", value: name)
            if let problem, !trimmed.isEmpty {
                Text(ChatWords.nameProblem(problem))
                    .designFont(.detail, design)
                    .foregroundStyle(design.accent.color)
                    .identified("chat.rename.problem", value: problem.rawValue)
            }
            ButtonPair {
                choiceButton(String(localized: "Cancel"), kind: .outline, id: "chat.rename.cancel", action: cancel)
                choiceButton(
                    String(localized: "Rename"), kind: .primary, id: "chat.rename.confirm",
                    enabled: problem == nil
                ) { confirm(trimmed) }
            }
        }
        .padding(16)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .onAppear { focused = true }
    }
}

/// Closing an agent that is in the middle of something: a close is always
/// now, so what it cuts short is named first. One that cuts nothing closes
/// without asking.
private struct CloseCard: View {
    @Environment(\.design) private var design
    let name: String
    /// What the close cuts short, when anything.
    let cuts: String?
    /// That settling ends the conversation for good, for an agent that
    /// cannot be resumed.
    let endsForGood: String?
    let cancel: () -> Void
    let confirm: () -> Void

    private var said: String { [cuts, endsForGood].compactMap { $0 }.joined(separator: " ") }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(String(localized: "Settle \(name)?"))
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
            if let cuts {
                Text(cuts)
                    .designFont(.detail, design)
                    .foregroundStyle(design.ink.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .identified("chat.settle.cuts", label: cuts)
            }
            Consequence(.x, kept: false, String(localized: "Settling stops it now."))
            if let endsForGood {
                Consequence(.x, kept: false, endsForGood)
                Consequence(.check, kept: true, String(localized: "Its chat and edits stay."))
            } else {
                Consequence(.check, kept: true, String(localized: "Its chat and edits stay. A message resumes it."))
            }
            ButtonPair {
                choiceButton(String(localized: "Cancel"), kind: .outline, id: "chat.settle.cancel", action: cancel)
                choiceButton(String(localized: "Settle"), kind: .destructive, id: "chat.settle.confirm", action: confirm)
            }
        }
        .padding(16)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .identified("chat.settle.card", label: said)
    }
}

/// Deleting a closed agent, with what that does named first.
private struct DeleteCard: View {
    @Environment(\.design) private var design
    let name: String
    let descendants: Int
    /// What the card says goes with the workspace: checking while the
    /// agent's host is asked, then the host's answer, nil when the workspace
    /// stays. State keeps it for as long as the card stays up, so only the
    /// answer to the card's own question changes what it says and what
    /// confirming agrees to.
    @State private var warning: DeleteWarning? = .checking
    let ask: DeleteWarningAsk
    let cancel: () -> Void
    /// Handed the warning the card drew, to delete exactly as it said.
    let confirm: (DeleteWarning?) -> Void

    init(
        name: String, descendants: Int, ask: @escaping DeleteWarningAsk,
        cancel: @escaping () -> Void, confirm: @escaping (DeleteWarning?) -> Void
    ) {
        self.name = name
        self.descendants = descendants
        self.ask = ask
        self.cancel = cancel
        self.confirm = confirm
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(String(localized: "Delete \(name)?"))
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
            let lines = DeleteWords.lines(for: warning)
            if lines == nil {
                Consequence(.check, kept: true, String(localized: "Its edits stay. Nothing is reverted."))
            }
            Consequence(.x, kept: false, String(localized: "The chat is deleted on every device."))
            if descendants == 1 {
                Consequence(.x, kept: false, String(localized: "Its subagent is deleted too."))
            } else if descendants > 1 {
                Consequence(.x, kept: false, String(localized: "Its \(descendants) subagents are deleted too."))
            }
            if let lines {
                // Until the host answers, and when it could not be asked,
                // nothing is said to go, so the line is not marked as a loss.
                Consequence(lines.settled ? .x : .ellipsis, kept: !lines.settled, lines.workspace)
                    .identified("chat.delete.workspace", label: lines.workspace)
                if let branch = lines.branch {
                    Consequence(lines.branchKept ? .check : .x, kept: lines.branchKept, branch)
                }
            }
            ButtonPair {
                choiceButton(String(localized: "Cancel"), kind: .outline, id: "chat.delete.cancel", action: cancel)
                choiceButton(String(localized: "Delete"), kind: .destructive, id: "chat.delete.confirm") {
                    confirm(warning)
                }
            }
        }
        .padding(16)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .task {
            guard DeleteWords.awaitsAnswer(warning) else { return }
            let answer = await ask()
            // A card put away before its answer came has nothing to show it on.
            guard !Task.isCancelled else { return }
            warning = DeleteWords.answered(warning, with: answer)
        }
    }

}

extension DeleteWords {
    /// Answers that the host could not be asked, for a screen given no way
    /// to ask: a worktree with changes then stays on disk.
    static func unasked() async -> Result<DeleteWarning?, RuntimeFailure> {
        .failure(RuntimeFailure("nothing can be asked"))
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
