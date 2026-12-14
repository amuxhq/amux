import AmuxCore
import AmuxPreview
import AmuxDesign
import AmuxFeatures
import AmuxTerminal
import AmuxWords
import PhotosUI
import StoreKit
import SwiftUI
import UniformTypeIdentifiers
import UIKit

/// What the shell cannot do for itself and hands back to whoever assembled the
/// app: anything that reaches the cloud, the store or another account.
public enum ShellAction: Equatable, Sendable {
    case selectAccount(AccountId)
    /// Sign in to an account this phone does not list yet. It opens the
    /// system browser at once, which is the cloud's business and not the
    /// shell's.
    case addAccount
    /// Somebody pressed a Sign In with no account row behind it. Which
    /// account that is for is the composition's to say, from the accounts.
    case signIn
    /// Sign back into one account this phone already lists. Kept apart from
    /// adding one, because amux.sh is asked for that account by name and
    /// whoever comes back is checked against it.
    case signInAgain(AccountId)
    /// A sign-in was refused, and the person wants another go at the same
    /// account.
    case retrySignIn
    /// The same, and the person has read why and is leaving it.
    case dismissSignIn
    /// A sign-in came back as another account than the one asked for, and
    /// the person wants it on the phone anyway.
    case keepSignIn
    /// The same, and the person does not.
    case discardSignIn
    case subscribe
    /// Buy the plan the paywall has selected.
    case buySubscription
    /// Put back a subscription this Apple Account already has.
    case restorePurchases
    /// Send a purchase amux.sh has not confirmed to it again.
    case retryPurchase
    /// Leave an account. It stays listed with Sign In beside it.
    case signOutAccount(AccountId)
    /// Somebody asked to take an account off this phone. What that does is
    /// said first, over the page it was asked from.
    case removeAccount(AccountId)
    /// The answer to that question.
    case confirmRemoval(AccountId)
    case cancelRemoval
    /// Somebody asked to give up an account for good. What that costs is a
    /// question the app asks before anything leaves this phone.
    case deleteAccount(AccountId)
    /// The answer to that question, with the address typed. It reaches the
    /// account service, so the shell does not do it.
    case confirmDeletion
    /// Changed their mind about it.
    case cancelDeletion
    /// Light, dark, or whatever the phone is set to.
    case wear(Appearance?)
    /// Turn sending amux.sh usage events on or off.
    case shareUsage(Bool)
    /// Turn sending the dumps amux's own checks take on or off.
    case autoReports(Bool)
    /// Ask iOS to show a notification when an agent needs you.
    case turnOnNotifications
    /// Put a card above the fleet away, by its name (`CalloutKey`).
    case dismiss(String)
    /// Forget statuses put away whose cards are gone.
    case forget(Set<String>)
    /// The Notifications row in Settings was pressed.
    case notificationSettings
    /// Write this phone's diagnostic dump and offer it to share.
    case exportDump
    /// Ask the account service what the account on screen buys now: the app
    /// came back to the front, or You is on screen. A subscription bought or
    /// lapsed elsewhere reaches the phone only by asking.
    case checkSubscription
    /// The person read why amux looks at this network: the browser starts,
    /// and iOS asks for local network access.
    case lookOnNetwork
    /// An account offered across a pairing was put in front of the person.
    case signInOfferShown(OfferRole)
}

/// Leaves the app for a page somewhere else: a billing portal, the App Store's
/// own subscriptions page, a way to reach a person.
///
/// Reached from here rather than from a screen for the same reason the
/// clipboard is: a screen that opened a URL would be a screen that could not
/// be photographed or replayed away from a device.
@MainActor
private func leave(for url: URL) {
    UIApplication.shared.open(url)
}

/// This app's own page in the system's settings. A local network this phone
/// refused is granted back there and nowhere else: iOS asks once, and this
/// app has no second ask to offer.
@MainActor
private func openSystemSettings() {
    if let url = URL(string: UIApplication.openSettingsURLString) {
        UIApplication.shared.open(url)
    }
}

/// The app: three tabs, a stack under each, and a title menu on the Agents
/// tab that names the account whose fleet is on show.
///
/// Everything here is navigation and composition. The screens themselves are
/// functions of their stores and never reach for a route, which is why one can
/// be captured or replayed on its own.
public struct Shell: View {
    @Environment(\.design) private var design
    @Environment(\.colorScheme) private var scheme
    private let router: Router
    private let accounts: AccountRegistry
    private let stores: StoreBundle
    /// The one sign-in this phone has in flight. It is not an account's store
    /// because there is no account until it finishes. Its controls are on the
    /// screens that offer it; what it has to ask afterwards is asked here,
    /// over whichever surface is on top.
    private let signIn: SignInStore
    /// What is on offer and how a purchase went. One per app, not per account:
    /// the App Store sells to an Apple Account, not to an amux one.
    private let paywall: PaywallStore
    /// The account this phone is in the middle of giving up, if any. Its own
    /// store because the question outlives the page it is asked over: leaving
    /// to cancel a renewal and coming back finds the same question, with the
    /// address still typed.
    private let deletion: DeletionStore
    /// The account this phone is asking about taking off it, if any.
    private let removal: RemovalStore
    /// What the app is wearing, or nothing for whatever the phone is set to.
    private let appearance: Appearance?
    /// Whether this phone sends amux.sh usage events.
    private let shareUsage: Bool
    /// Whether the dumps amux's own checks take are sent to the account.
    private let autoReports: Bool
    /// Notifications as iOS has them, or none while this build offers none.
    private let notifications: NotificationsSetting?
    /// Whether the home offers notifications above its list.
    private let offerNotifications: Bool
    /// The cards above the fleet the person put away, by name.
    private let dismissed: Set<String>
    /// Freezes the screen and opens a report on it, from Help. The app owns
    /// the capture; the shell only knows where the row that asks for it is.
    private let report: @MainActor () -> Void
    private let actions: @MainActor (ShellAction) -> Void
    /// The new agent's first message, held here rather than in its sheet:
    /// the sheet goes as the person sends.
    @State private var firstMessage = NewAgentMessage()
    /// `firstMessage` went with an agent: the next starts from an empty one.
    @State private var firstSent = false
    /// The sheet is coming back over a refused start, its choices kept.
    @State private var returningToStart = false
    @Environment(\.scenePhase) private var scenePhase

    public init(
        router: Router,
        accounts: AccountRegistry,
        stores: StoreBundle,
        signIn: SignInStore,
        paywall: PaywallStore,
        deletion: DeletionStore,
        removal: RemovalStore = RemovalStore(),
        appearance: Appearance? = nil,
        shareUsage: Bool = true,
        autoReports: Bool = false,
        notifications: NotificationsSetting? = nil,
        offerNotifications: Bool = false,
        dismissed: Set<String> = [],
        report: @escaping @MainActor () -> Void = {},
        actions: @escaping @MainActor (ShellAction) -> Void
    ) {
        Design.app.dressNavigationBars()
        self.appearance = appearance
        self.shareUsage = shareUsage
        self.autoReports = autoReports
        self.notifications = notifications
        self.offerNotifications = offerNotifications
        self.dismissed = dismissed
        self.deletion = deletion
        self.removal = removal
        self.router = router
        self.accounts = accounts
        self.stores = stores
        self.signIn = signIn
        self.paywall = paywall
        self.report = report
        self.actions = actions
    }

    /// A tab's name and icon, the icon filled in on the tab you are on, with
    /// a dot while something there asks for a look.
    private func tabLabel(_ tab: Tab, dot: Bool) -> some View {
        let solid = router.beneath == tab
        return Label {
            Text(tab.title)
        } icon: {
            if dot { dotted(tab.symbol, solid: solid) } else { tab.symbol.image(size: 26, solid: solid) }
        }
    }

    /// A tab's icon with the dot that says an agent needs you, or a device is
    /// new. The bar paints a template all one colour, and its own badge is a
    /// red disc as big as the icon, so this one is drawn whole in its own
    /// colours.
    private func dotted(_ icon: AmuxIcon, solid: Bool) -> Image {
        let drawn = icon.image(size: 26, solid: solid)
            .foregroundStyle(design.ink.color)
            .padding(.horizontal, 5)
            .overlay(alignment: .topTrailing) { NeedsYouDot() }
            .environment(\.design, design)
            .environment(\.colorScheme, scheme)
        let renderer = ImageRenderer(content: drawn)
        renderer.scale = AmuxIcon.pixelsPerPoint
        return Image(uiImage: (renderer.uiImage ?? UIImage()).withRenderingMode(.alwaysOriginal))
    }

    /// The two tabs, under whatever page is pushed over them.
    private var tabs: some View {
        // The system's tab bar, for the system's behaviour: it builds a tab
        // when it is first reached and keeps it.
        TabView(selection: Binding(get: { router.beneath }, set: { router.select($0) })) {
            SwiftUI.Tab(value: Tab.agents) {
                NavigationStack {
                    AgentsTab(
                        router: router, accounts: accounts, stores: stores,
                        offerNotifications: offerNotifications, dismissed: dismissed,
                        signingIn: signIn.working, actions: actions)
                }
                .tint(design.accentColor)
            } label: {
                tabLabel(.agents, dot: stores.fleet.needYou > 0)
            }
            .accessibilityValue(stores.fleet.needYou > 0 ? Text("Needs you") : Text(verbatim: ""))
            SwiftUI.Tab(value: Tab.hosts) {
                NavigationStack {
                    HostsTabRoot(router: router, stores: stores, actions: actions)
                }
                .tint(design.accentColor)
            } label: {
                // A device to pair, or one another brought along, not
                // looked at.
                tabLabel(.hosts, dot: stores.hosts.anyNew)
            }
            .accessibilityValue(stores.hosts.anyNew ? Text("New") : Text(verbatim: ""))
        }
        // A button of the app's own rather than a prominent tab: the system
        // moves the other tabs to the leading edge to make room for one.
        .overlay {
            if router.beneath == .agents && !stores.fleet.machines.isEmpty {
                NewAgentButton { router.composing = true }
            }
        }
        // The tab you are on is the filled one, in ink: the bar is always
        // there and asks for nothing.
        .tint(design.ink.color)
    }

    public var body: some View {
        @Bindable var router = router
        PageStack(
            place: router.beneath,
            title: router.beneath.title,
            path: Binding(
                get: { router.path(router.beneath) }, set: { router.setPath($0, for: router.beneath) }),
            root: tabs.page(),
            content: { page($0).tint(design.accentColor).page() }
        )
        .ignoresSafeArea()
        .surface()
        .signInQuestions(signIn, shown: asks == .tabs, answer: answer)
        // Settings are a sheet raised from the account disc rather than a
        // tab: somewhere visited now and then does not earn a place beside
        // the two that are used all day. The sheet keeps a stack of its own,
        // so subscribing from it pushes inside it.
        .sheet(isPresented: Binding(
            get: { router.tab == .you },
            set: { shown in if !shown, router.tab == .you { router.select(router.beneath) } }
        )) {
            settings
        }
        // Starting an agent is raised over whatever tab asked for it, the way
        // a new message is: the list stays beneath, and Cancel puts it away.
        .sheet(isPresented: $router.composing, onDismiss: {
            // Cleared once the sheet is down, so it does not go empty on its
            // way out.
            if firstSent { firstMessage = NewAgentMessage() }
            firstSent = false
        }) {
            NewAgentPage(
                router: self.router, stores: stores, first: firstMessage, returning: $returningToStart
            ) {
                firstSent = true
            }
            .surface()
        }
        // The host did not make the agent: its chat goes, and the sheet
        // comes back as it was sent, with why, unless the person is already
        // writing to the next one.
        .onChange(of: stores.newAgent.refused) { _, refused in
            guard let refused else { return }
            router.close(.conversation(refused.agent))
            if firstSent || firstMessage.message.parts.isEmpty {
                firstMessage = NewAgentMessage(of: refused.asked)
                firstSent = false
                stores.bringBack(refused)
            }
            if !router.composing {
                returningToStart = true
                router.composing = true
            }
        }
        // Pairing is a short task with an end, so it is raised the same way.
        // Putting it away by hand ends it; stepping aside for a subscription
        // does not, and nor does the browser a sign-in opens over it.
        .sheet(isPresented: Binding(
            get: { router.showsPairing },
            set: { shown in if !shown, router.showsPairing { router.pairing = nil } }
        )) {
            if let pairing = router.pairing {
                PairingSheet(
                    pairing: pairing, router: router, stores: stores, signingIn: signIn.working,
                    actions: actions)
                    .surface()
                    .signInQuestions(signIn, shown: asks == .pairing, answer: answer)
            }
        }
        // An account offered across a pairing is asked about on its own
        // sheet, once nothing else is up: either a paired machine offers this
        // phone its account, or this phone, signed in, may offer one it just
        // paired. Only its buttons answer it.
        .sheet(isPresented: Binding(
            get: { offering != nil },
            set: { _ in }
        )) {
            if let prompt = offering {
                SignInOfferSheet(prompt: prompt, stores: stores, actions: actions)
                    .surface()
                    .interactiveDismissDisabled()
            }
        }
        .tint(design.accentColor)
        .reported("shell", value: router.tab.rawValue)
        // What the account buys is read again as the app comes to the front
        // and as You comes on screen; the composition spaces the reads out.
        .onChange(of: scenePhase, initial: true) { _, phase in
            if phase == .active { actions(.checkSubscription) }
        }
        // A chat is in front of the person only while the app is. Asked of
        // the router rather than of the pages coming and going, which a
        // swipe back begun and given up on sets moving too.
        .onChange(of: scenePhase == .active ? router.chatOnScreen : nil, initial: true) { _, chat in
            stores.lookAt(chat)
        }
        .onChange(of: router.tab) { _, tab in
            if tab == .you && scenePhase == .active { actions(.checkSubscription) }
        }
    }

    /// The settings sheet's content: its page in a stack of its own. Public
    /// so a picture of the sheet can be taken without presenting it.
    public var settings: some View {
        @Bindable var router = router
        return NavigationStack(path: $router.youPath) {
            YouTabRoot(
                router: self.router, accounts: accounts, stores: stores,
                deletion: deletion, removal: removal, appearance: appearance,
                shareUsage: shareUsage, autoReports: autoReports,
                notifications: notifications, signingIn: signIn.pending, report: report,
                actions: actions)
                .navigationDestination(for: Route.self) { page($0) }
        }
        .tint(design.accentColor)
        .surface()
        .signInQuestions(signIn, shown: asks == .settings, answer: answer)
    }

    /// The account offered across a pairing to ask about now, once no other
    /// sheet is up.
    private var offering: SignInPrompt? {
        guard router.pairing == nil, !router.composing, router.tab != .you else { return nil }
        return stores.offers.prompt(hosts: stores.hosts)
    }

    /// The surfaces a sign-in's question can be asked over.
    private enum Surface {
        case tabs, settings, pairing
    }

    /// The one on top, which is the only one that can show an alert: one
    /// raised from beneath a sheet never appears. Every Sign In is on one of
    /// these, and the browser closes back onto the surface it opened over.
    private var asks: Surface {
        if router.tab == .you { return .settings }
        if router.showsPairing { return .pairing }
        return .tabs
    }

    private func answer(_ answer: AmuxFeatures.SignInAnswer) {
        switch answer {
        case .retry: actions(.retrySignIn)
        case .dismiss: actions(.dismissSignIn)
        case .keep: actions(.keepSignIn)
        case .discard: actions(.discardSignIn)
        }
    }

    /// One page per route, every route with a built screen: the switch has
    /// no default, so a new route does not compile until it has one.
    @ViewBuilder
    private func page(_ route: Route) -> some View {
        switch route {
        case .conversation(let agent):
            ChatPage(agent: agent, router: router, stores: stores)
        case .message(let agent):
            ChatPage(agent: agent, writing: true, router: router, stores: stores)
        case .changes(let agent, let path):
            ChangesPage(agent: agent, path: path, router: router, stores: stores)
        case .terminal(let agent, let id, _):
            TerminalPageHost(agent: agent, terminal: id, router: router, stores: stores).id(route)
        case .folder(let place, let path):
            FolderPageHost(place: place, path: path, router: router, stores: stores)
        case .file(let place, let link, let fromTop):
            FilePageHost(place: place, link: link, fromTop: fromTop, router: router, stores: stores)
        case .browser(let agent, let opening):
            BrowserPageHost(agent: agent, opening: opening, router: router, stores: stores)
        case .paywall(let from):
            PaywallPage(from: from, router: router, model: paywall, actions: actions)
        case .closed:
            AgentsTab(
                router: router, accounts: accounts, stores: stores, offerNotifications: false,
                signingIn: false, scope: .closed, actions: actions)
        case .usage(let account):
            UsagePageHost(account: account, router: router, stores: stores)
        case .host(let host):
            HostPage(
                model: stores.hosts, host: host, unpair: { await stores.unpair($0, othersToo: $1)?.description }
            ) { action in
                switch action {
                case .back: router.pop()
                case .pair(let host): router.pairing = .device(host)
                case .ignore(let host, let ignored):
                    stores.ignore(host, ignored)
                    router.pop()
                case .subscribe: actions(.subscribe)
                case .browse: router.open(.folder(.device(host), ""))
                }
            }
        }
    }
}

/// An agent's review, pushed over the chat from the changes chip, the
/// overview or the composer's review chip. It is the agent's review on its
/// device, read and written there, and stays open under the files and the
/// message opened from it, until the page leaves the stack.
private struct ChangesPage: View {
    let agent: AgentKey
    /// The file to open at.
    let path: String?
    let router: Router
    let stores: StoreBundle
    @State private var session: ReviewSession?

    var body: some View {
        Group {
            if let session {
                ReviewScreen(
                    session: session, opening: path,
                    actions: ReviewActions(
                        writeMessage: { router.open(.message(agent)) },
                        wholeFile: { path, line in
                            router.open(.file(.agent(agent), FileLink(path: path, line: line), fromTop: true))
                        }))
            } else {
                PagePlaceholder(.waiting(ChatWords.reviewOpening), identifier: "review")
            }
        }
        .task { if session == nil { session = (try? stores.chat(agent))?.openReviewPage() } }
    }
}

/// A folder of an agent's or of a device's own, and what its rows open.
private struct FolderPageHost: View {
    let place: FilesPlace
    let path: String
    let router: Router
    let stores: StoreBundle
    @State private var files: FilesModel?

    var body: some View {
        Group {
            if let files {
                FolderScreen(files: files, path: path, subject: stores.subject(of: place)) { act($0, files) }
            } else {
                PagePlaceholder(.waiting(FilesWords.loading), identifier: "folder")
            }
        }
        .onAppear { if files == nil { files = stores.files(place) } }
    }

    private func act(_ action: FilesAction, _ files: FilesModel) {
        switch action {
        case .folder(let path): router.open(.folder(place, path))
        case .above(let path): router.goUp(to: place.folder(path, in: files))
        case .file(let link): router.open(Route.opening(link, in: place))
        case .newAgent(let path, let inRepository):
            guard case .device(let host) = place else { return }
            router.compose(in: FolderOnDevice(host: host, path: path, inRepository: inRepository))
        }
    }
}

extension FilesPlace {
    /// The page of the folder at `path`: the one the files start at was
    /// asked for by no path at all.
    @MainActor fileprivate func folder(_ path: String, in files: FilesModel) -> Route {
        .folder(self, files.folders[""]?.path == path ? "" : path)
    }
}

extension StoreBundle {
    /// Whose the files at `place` are, as their pages say it.
    fileprivate func subject(of place: FilesPlace) -> FilesSubject {
        switch place {
        case .agent(let agent):
            let row = fleet.row(agent)
            return FilesSubject(
                device: PlaceNames.host(fleet.host(agent.hostId)?.name ?? row?.hostName ?? ""), agent: true,
                branch: row?.card.branch)
        case .device(let host):
            return FilesSubject(device: PlaceNames.host(hosts.host(host)?.name ?? ""), agent: false)
        }
    }
}

extension Router {
    /// Opens a web link from an agent's pages: in its preview when the link
    /// means the agent's machine, else in the system's browser.
    fileprivate func open(web url: URL, of agent: AgentKey, _ previews: Previews?, else openURL: OpenURLAction) {
        if previews?.means(agent, url) == true {
            open(.browser(agent, .link(url)))
        } else {
            openURL(url)
        }
    }
}

/// A terminal of the agent's workspace, pushed over its chat, which stays
/// open under it and carries its screen.
private struct TerminalPageHost: View {
    let agent: AgentKey
    let terminal: String?
    let router: Router
    let stores: StoreBundle
    @State private var chat: ChatModel?
    @Environment(\.openURL) private var openURL

    var body: some View {
        Group {
            if let chat {
                TerminalPage(surface: chat, terminal: terminal, openLink: open) { router.pop() }
            } else {
                PagePlaceholder(.waiting(String(localized: "Opening a terminal")), identifier: "terminal")
            }
        }
        .onAppear { if chat == nil { chat = try? stores.chat(agent) } }
    }

    private func open(_ link: TerminalLink) {
        switch link.kind {
        case .url:
            if let url = URL(string: link.target) { router.open(web: url, of: agent, stores.previews, else: openURL) }
        case .path: router.open(Route.opening(FileLink(path: link.target, line: link.line), of: agent))
        }
    }
}

/// A file on a device, pushed over the folder it is in, the chat that named
/// it or the file that linked to it.
private struct FilePageHost: View {
    let place: FilesPlace
    let link: FileLink
    var fromTop = false
    let router: Router
    let stores: StoreBundle
    @State private var files: FilesModel?
    @State private var file: OpenFile?

    var body: some View {
        Group {
            if let file, let files {
                FileScreen(
                    file: file, marks: file.page.flatMap { files.marks[$0.path] }, subject: stores.subject(of: place),
                    actions: actions(files))
            } else {
                PagePlaceholder(.waiting(FilesWords.loading), identifier: "file")
            }
        }
        .onAppear {
            guard file == nil, let model = stores.files(place) else { return }
            files = model
            // A review's file opens at the line being read there, with
            // nothing picked.
            file = fromTop
                ? model.open(FileLink(path: link.path), fromTop: true, top: link.line.map(Int.init))
                : model.open(link)
        }
    }

    private func actions(_ files: FilesModel) -> FileActions {
        let open = { (link: FileLink) in router.open(Route.opening(link, in: place)) }
        let folder = { (path: String) in router.goUp(to: place.folder(path, in: files)) }
        guard case .agent(let agent) = place, let chat = try? stores.chat(agent) else {
            return FileActions(open: open, folder: folder)
        }
        // A provider's subagent works in its parent's folder, whose changes
        // are the parent's to review.
        let native = (stores.fleet.row(agent)?.card ?? stores.profile?.card(agent))?.native == true
        let add = { (page: FilePage, lines: ClosedRange<Int>) in
            chat.addReference(to: page, lines: lines, typing: false)
            file?.unpick()
            router.open(.message(agent))
        }
        return FileActions(
            open: open, folder: folder, addToMessage: chat.takesReplies ? add : nil,
            review: native ? nil : { router.open(.changes(agent, at: $0.place)) })
    }
}

/// A browser page over an agent's chat: a page of its workspace through
/// the profile's previews, or an `.html` file read through its chat. A
/// file that cannot be read opens as a file instead, which says why.
private struct BrowserPageHost: View {
    let agent: AgentKey
    let opening: BrowserOpening
    let router: Router
    let stores: StoreBundle
    @State private var page: PreviewPage?
    @State private var unreadable: FileLink?
    /// The agent's pages cannot be previewed now.
    @State private var unavailable = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        Group {
            if let page {
                BrowserScreen(page: page)
            } else if let unreadable {
                FilePageHost(place: .agent(agent), link: unreadable, router: router, stores: stores)
            } else if unavailable {
                PagePlaceholder(
                    .failed(
                        title: String(localized: "This page can’t be previewed"),
                        reason: String(
                            localized: "Previews need Workspaces and Tunnels switched on in the device’s experiments.")),
                    identifier: "browser")
            } else {
                PagePlaceholder(.waiting(String(localized: "Opening the page")), identifier: "browser")
            }
        }
        .task {
            guard page == nil, unreadable == nil else { return }
            page = await opened()
            page?.openElsewhere = { url in
                // A link in a file can mean the agent's machine, as one in
                // its chat can.
                router.open(web: url, of: agent, stores.previews, else: openURL)
            }
            unavailable = page == nil && unreadable == nil
        }
        // The page's connections close with it; coming back opens it again.
        .onDisappear {
            page?.close()
            page = nil
        }
    }

    private func opened() async -> PreviewPage? {
        guard let previews = stores.previews else { return nil }
        switch opening {
        case .link(let url): return previews.page(for: agent, link: url.absoluteString)
        case .asWritten(let url): return previews.page(for: agent, asWritten: url)
        case .file(let link):
            guard let chat = try? stores.chat(agent), let files = stores.files(.agent(agent)),
                case .page(let read) = await files.source.read(link, fromTop: false)
            else {
                unreadable = link
                return nil
            }
            let device = PlaceNames.host(stores.fleet.rows.first { $0.card.agent == agent }?.hostName ?? "")
            return previews.page(file: read.path, name: read.name, agent: agent, device: device) { chat.source }
        }
    }
}

/// What the fleet says about a chat's agent: who it is and where, the family
/// it belongs to, and whether it is listed at all.
private struct Standing: Equatable {
    let subject: ChatSubject
    let family: FamilyHeader?
    let listed: Bool
}

/// Reads the fleet for a page and hands on what it read only when that
/// changed, so the fleet's reads land on this view rather than the page.
private struct FleetReading: View {
    let read: () -> Standing
    let changed: (Standing) -> Void

    var body: some View {
        Color.clear.onChange(of: read(), initial: true) { _, now in changed(now) }
    }
}

/// An agent's chat. The page asks the account's stores for it, which keep
/// it open until the page leaves the stack; photos and files are picked
/// here, and everything that reaches the agent's lifecycle or the clipboard
/// goes through the stores and the router.
private struct ChatPage: View {
    let agent: AgentKey
    /// The page is the message over a file or a review, with the keyboard
    /// up.
    let writing: Bool
    let router: Router
    let stores: StoreBundle
    /// A chat the stores already hold, as a new agent's is from the press,
    /// is drawn from the page's first frame rather than after a placeholder.
    @State private var model: ChatModel?
    @State private var opened = false
    @State private var failure: String?
    /// The composer's field, where what is picked goes in at the caret.
    @State private var field = DraftFieldHandle()
    @State private var picking: AttachChoice?
    @State private var photo: PhotosPickerItem?
    /// Photos attached from this page, so each takes its own name.
    @State private var photos = 0
    @State private var speech = SpeechDictation()
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL
    /// Whether the fleet has listed this agent since the page opened, so its
    /// leaving the fleet reads as deleted rather than as not yet listed.
    @State private var listed = false
    /// What the fleet says about this agent, as the page last drew it.
    @State private var standing: Standing?

    var body: some View {
        Group {
            if let model {
                chat(model)
            } else {
                PagePlaceholder(
                    failure.map { .failed(title: String(localized: "Couldn’t open this chat"), reason: $0) }
                        ?? .waiting(String(localized: "Opening this chat")),
                    identifier: "chat")
            }
        }
        .photosPicker(
            isPresented: Binding(
                get: { picking == .photo }, set: { if !$0 { picking = nil } }),
            selection: $photo, matching: .images)
        .fileImporter(
            isPresented: Binding(get: { picking == .file }, set: { if !$0 { picking = nil } }),
            allowedContentTypes: [.item]
        ) { result in
            guard case .success(let url) = result else { return }
            attach(file: url)
        }
        .onChange(of: photo) { _, item in
            guard let item else { return }
            photo = nil
            Task { await attach(photo: item) }
        }
        // The fleet is read several times a second while any agent works,
        // and nearly every read changes nothing this page shows. Read in the
        // page, each one would rebuild the chat and the items it hands the
        // system bar, enough to drop frames from a streaming turn; read
        // beside it, the page is drawn again only when what it shows changes.
        .background { FleetReading(read: read) { standing = $0 } }
        .onAppear {
            open()
        }
        .onChange(of: standing?.listed) { _, present in
            guard let present else { return }
            if present { listed = true } else if listed { router.close(route) }
        }
        .onChange(of: model?.frame?.ended != nil) { _, ended in
            if ended { router.close(route) }
        }
        // Dictation stops when the chat ends it (a send, an edit, the
        // composer going away), when the page leaves, and in the background.
        .onChange(of: model?.dictation.active == true) { _, active in
            if !active { speech.stop() }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { speech.stop() }
        }
        .onDisappear {
            speech.stop()
        }
    }

    private func chat(_ model: ChatModel) -> some View {
        let now = standing ?? read()
        return ChatScreen(
            model: model, subject: now.subject, family: now.family,
            deleteWarning: { [agent, stores] in await stores.deleteWarning(agent) }, field: field,
            writing: writing, actions: act)
    }

    init(agent: AgentKey, writing: Bool = false, router: Router, stores: StoreBundle) {
        self.agent = agent
        self.writing = writing
        self.router = router
        self.stores = stores
        _model = State(initialValue: stores.heldChat(agent))
    }

    private func open() {
        guard !opened else { return }
        opened = true
        listed = stores.fleet.row(agent) != nil
        do {
            model = try stores.chat(agent)
            // The menu offers a terminal where the agent's device does.
            model?.followTerminals()
        } catch {
            failure = error.description
        }
    }

    private var route: Route { writing ? .message(agent) : .conversation(agent) }

    private var subject: ChatSubject { standing?.subject ?? read().subject }

    /// This agent as the fleet lists it now.
    private func read() -> Standing {
        let row = stores.fleet.row(agent)
        let host = stores.fleet.host(agent.hostId)
        // An agent still being made has no name yet anywhere.
        let unlisted = model?.frame.map { $0.name.isEmpty ? String(localized: "New agent") : $0.name }
        let name = row?.name ?? unlisted ?? agent.description
        // The card counts what a close cuts on hosts this phone cannot see; a
        // subagent has one though home lists no row for it.
        let card = row?.card ?? stores.profile?.card(agent)
        let subject = ChatSubject(
            agent: agent,
            name: name.isEmpty ? agent.description : name,
            host: host?.name ?? row?.hostName ?? "",
            directory: row?.workingDirectory ?? card?.folder ?? "",
            cardPlace: card?.placeAndDevice ?? "",
            workplace: card?.place ?? "",
            reach: host?.reach ?? row?.hostReach ?? .offline(.plain),
            connecting: host?.line == .connecting,
            descendants: Int(card?.descendants ?? 0),
            backgroundJobs: Int(card?.backgroundJobs ?? 0),
            closeHeld: card?.closeHeld ?? false,
            filing: card?.filing ?? .open,
            topLevel: card?.topLevel ?? true,
            native: card?.native ?? false,
            settle: stores.settleWarning(agent),
            provider: card?.providerName ?? "",
            previewDevice: stores.previews?.target(agent)?.device)
        let family = stores.profile?.family(agent)
        return Standing(subject: subject, family: family, listed: row != nil)
    }

    private func act(_ action: ChatAction) {
        switch action {
        case .back: router.pop()
        case .attach(let choice): picking = choice
        case .rename(let name): Task { _ = await stores.rename(name, of: agent) }
        // Done with it, so back to the list it is filed away from.
        case .close:
            Task { _ = await stores.close(agent) }
            router.pop()
        case .cancelClose: Task { _ = await stores.cancelClose(agent) }
        case .pin: Task { _ = await stores.pin(agent) }
        case .unpin, .reopen: Task { _ = await stores.unfile(agent) }
        case .delete, .deleteDiscardingChanges:
            let discarding = action == .deleteDiscardingChanges
            Task {
                if case .success = await stores.delete(agent, discardingChanges: discarding) {
                    router.close(route)
                }
            }
        case .open(let other): router.open(.conversation(other))
        case .openFile(let link): router.open(Route.opening(link, of: agent))
        case .openWeb(let url): router.open(web: url, of: agent, stores.previews, else: openURL)
        case .openAsPreview(let url): router.open(.browser(agent, .asWritten(url)))
        case .review: router.open(.changes(agent))
        case .files: router.open(.folder(.agent(agent), ""))
        case .terminal(let id): router.open(.terminal(agent, id))
        case .dictate:
            if let model { speech.toggle(model) }
        case .dictationSettings:
            if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
        }
    }

    private func attach(photo item: PhotosPickerItem) async {
        guard let data = try? await item.loadTransferable(type: Data.self) else { return }
        photos += 1
        let picked = PickedAttachment.photo(data, types: item.supportedContentTypes, index: photos)
        guard let model else { return }
        field.attach(picked.data, name: picked.name, mime: picked.mime, image: picked.image, to: model)
    }

    private func attach(file url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        // A file the shared layer refuses by its size or kind is refused
        // before it is read.
        let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
        if let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize,
           model?.refuses(name: url.lastPathComponent, mime: mime, size: size) == true {
            return
        }
        guard let data = try? Data(contentsOf: url) else { return }
        let picked = PickedAttachment.file(data, name: url.lastPathComponent)
        guard let model else { return }
        field.attach(picked.data, name: picked.name, mime: picked.mime, image: picked.image, to: model)
    }
}

private struct AgentsTab: View {
    let router: Router
    let accounts: AccountRegistry
    let stores: StoreBundle
    let offerNotifications: Bool
    var dismissed: Set<String> = []
    let signingIn: Bool
    var scope: HomeScope = .fleet
    let actions: @MainActor (ShellAction) -> Void

    var body: some View {
        AgentsHome(
            model: stores.fleet, accounts: accounts, hosts: stores.hosts,
            offerNotifications: offerNotifications, dismissed: dismissed, signingIn: signingIn, scope: scope,
            deleteWarning: { [stores] in await stores.deleteWarning($0) },
            settleWarning: { [stores] in stores.settleWarning($0) }
        ) { action in
            switch action {
            case .close(let agent): Task { _ = await stores.close(agent) }
            case .cancelClose(let agent): Task { _ = await stores.cancelClose(agent) }
            case .pin(let agent): Task { _ = await stores.pin(agent) }
            case .unfile(let agent): Task { _ = await stores.unfile(agent) }
            case .delete(let agent): Task { _ = await stores.delete(agent) }
            case .deleteDiscardingChanges(let agent): Task { _ = await stores.delete(agent, discardingChanges: true) }
            case .rename(let agent, let name): Task { _ = await stores.rename(name, of: agent) }
            case .showClosed: router.open(.closed)
            case .open(let agent):
                router.open(.conversation(agent))
            case .newAgent: router.composing = true
            case .openUsage: router.open(.usage(nil))
            case .openExceptions: router.select(.hosts)
            case .switchAccount(let id): actions(.selectAccount(id))
            case .addAccount: actions(.addAccount)
            case .signIn: actions(.signIn)
            case .signInAgain(let id): actions(.signInAgain(id))
            case .subscribe: actions(.subscribe)
            case .openSettings: router.select(.you)
            case .pair(let host): router.pairing = .device(host)
            case .openSystemSettings: openSystemSettings()
            case .turnOnNotifications: actions(.turnOnNotifications)
            case .dismiss(let key): actions(.dismiss(key))
            case .forget(let keys): actions(.forget(keys))
            // The one place the list is allowed to regroup. Data arriving
            // never reorders what a thumb is already travelling towards.
            case .refresh: stores.fleet.refreshOrder(now: stores.now())
            case .filter(let filter): stores.filterFleet(filter)
            case .lookOnNetwork: actions(.lookOnNetwork)
            }
        }
    }
}

/// The Usage screen over the stores: what was used is asked of the devices
/// only while one is on screen.
private struct UsagePageHost: View {
    let account: [UInt8]?
    let router: Router
    let stores: StoreBundle

    var body: some View {
        let usage = stores.usage
        UsageScreen(
            page: UsagePage(
                usage: usage.usage, range: usage.range, activity: usage.activity, asking: usage.asking,
                now: stores.fleet.orderedAt),
            account: account,
            opens: { stores.fleet.row($0) != nil },
            redeem: { reset, account in
                switch await usage.redeem(reset, of: account) {
                case .success(let outcome): UsageWords.redeemed(outcome)
                case .failure(let failure): failure.description
                }
            }
        ) { action in
            switch action {
            case .range(let range): usage.range = range
            case .openAccount(let key): router.open(.usage(key))
            case .openAgent(let agent): router.open(.conversation(agent))
            }
        }
        .onAppear { usage.opened() }
        .onDisappear { usage.closed() }
        // A window resets with the clock alone, and its pace moves with it.
        .task {
            while !Task.isCancelled {
                stores.fleet.refreshOrder(now: stores.now())
                usage.read()
                try? await Task.sleep(for: .seconds(30))
            }
        }
    }
}

/// Subscribing.
///
/// Choosing a plan is the screen's own state and is settled here; buying and
/// restoring leave the shell, because both are the App Store's and the shell
/// reaches nothing.
private struct PaywallPage: View {
    let from: Tab
    let router: Router
    let model: PaywallStore
    let actions: @MainActor (ShellAction) -> Void
    @State private var managing = false

    var body: some View {
        Paywall(model: model) { action in
            switch action {
            case .cancel: router.pop()
            case .choose(let period): model.choose(period)
            case .buy: actions(.buySubscription)
            case .restore: actions(.restorePurchases)
            case .retry: actions(.retryPurchase)
            case .manage: managing = true
            }
        }
        .managesAppStoreSubscription(isPresented: $managing, actions: actions)
    }
}

extension View {
    /// The App Store's own sheet for this app's subscription, the one place
    /// a subscription bought there is changed or cancelled, raised over the
    /// page rather than sending the person out of the app: the App Store's
    /// subscriptions page lists every subscription the Apple account has,
    /// and none bought through TestFlight. What the sheet changed reaches
    /// the phone only by asking, so the account is asked as it closes.
    func managesAppStoreSubscription(
        isPresented: Binding<Bool>, actions: @escaping @MainActor (ShellAction) -> Void
    ) -> some View {
        manageSubscriptionsSheet(isPresented: isPresented)
            .onChange(of: isPresented.wrappedValue) { _, open in
                if !open { actions(.checkSubscription) }
            }
    }
}

private struct HostsTabRoot: View {
    let router: Router
    let stores: StoreBundle
    let actions: @MainActor (ShellAction) -> Void

    var body: some View {
        HostsTab(model: stores.hosts) { action in
            switch action {
            case .open(let host): router.open(.host(host))
            case .pair(let host): router.pairing = .device(host)
            case .ignore(let host, let ignored): stores.ignore(host, ignored)
            case .looking(let looking): stores.lookAtDevices(looking)
            case .openSystemSettings: openSystemSettings()
            case .subscribe: actions(.subscribe)
            case .lookOnNetwork: actions(.lookOnNetwork)
            }
        }
    }
}

/// An account offered across a pairing, on a sheet of its own.
private struct SignInOfferSheet: View {
    @Environment(\.design) private var design
    let prompt: SignInPrompt
    let stores: StoreBundle
    let actions: @MainActor (ShellAction) -> Void

    var body: some View {
        NavigationStack {
            SignInOfferPanel(
                prompt: prompt, working: stores.offers.answering == prompt.host,
                failure: prompt.role == .receiver ? stores.offers.failure : nil
            ) { action in
                switch (prompt, action) {
                case (.offered(let offer), .accept): stores.answer(offer, accept: true)
                case (.offered(let offer), .decline): stores.answer(offer, accept: false)
                case (.offering(let host, _), .accept): stores.offerAccount(to: host)
                case (.offering(let host, _), .decline):
                    if let id = host.id { stores.offers.notOffering(id) }
                }
            }
        }
        .tint(design.accentColor)
        .presentationDetents([.medium])
        .onAppear {
            if stores.offers.firstShown(prompt) { actions(.signInOfferShown(prompt.role)) }
        }
    }
}

/// Starting an agent on one of this phone's machines.
///
/// The page opens the attempt rather than the screen doing it, and asks the
/// machine it opened on what it has to offer straight away: the answer takes a
/// round trip and the screen is useful before it arrives, so nothing waits on
/// it.
private struct NewAgentPage: View {
    @Environment(\.design) private var design
    let router: Router
    let stores: StoreBundle
    /// The agent's first message, held by the shell until the agent exists.
    let first: NewAgentMessage
    /// Back over a refused start: the choices and the reason stay.
    @Binding var returning: Bool
    /// `first` went with an agent.
    let sent: () -> Void
    @State private var field = DraftFieldHandle()
    @State private var picking: AttachChoice?
    @State private var photo: PhotosPickerItem?
    @State private var photos = 0

    var body: some View {
        NavigationStack {
            NewAgent(
                model: stores.newAgent, hosts: stores.hosts, first: first, field: field,
                folders: { stores.files(.device($0)).map { FolderWalk($0) } }
            ) { action in
                switch action {
                // A different machine means a different set of directories,
                // so pointing at one asks it what it has.
                case .point(let host): stores.point(at: host)
                case .pin(let directory, let on): stores.pin(directory, on)
                case .remove(let directory): stores.remove(directory)
                case .attach(let choice): picking = choice
                // The conversation opens on the press, the first message
                // drawn as sent while the machine makes the agent: sending
                // reads as sent at once, as it does in a chat. A refusal
                // brings the sheet back (the shell's onChange).
                case .start:
                    if let agent = stores.startAgent(first: first.message, files: first.files) {
                        sent()
                        router.started(agent)
                    }
                case .cancel: router.composing = false
                }
            }
        }
        .tint(design.accentColor)
        .photosPicker(
            isPresented: Binding(get: { picking == .photo }, set: { if !$0 { picking = nil } }),
            selection: $photo, matching: .images)
        .fileImporter(
            isPresented: Binding(get: { picking == .file }, set: { if !$0 { picking = nil } }),
            allowedContentTypes: [.item]
        ) { result in
            guard case .success(let url) = result else { return }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { return }
            let picked = PickedAttachment.file(data, name: url.lastPathComponent)
            field.attach(picked.data, name: picked.name, mime: picked.mime, image: picked.image, to: first)
        }
        .onChange(of: photo) { _, item in
            guard let item else { return }
            photo = nil
            Task {
                guard let data = try? await item.loadTransferable(type: Data.self) else { return }
                photos += 1
                let picked = PickedAttachment.photo(data, types: item.supportedContentTypes, index: photos)
                field.attach(picked.data, name: picked.name, mime: picked.mime, image: picked.image, to: first)
            }
        }
        .onAppear {
            if returning {
                returning = false
            } else if let folder = router.composingIn {
                stores.startNewAgent(on: folder.host)
                stores.newAgent.choose(directory: folder.path, inRepository: folder.inRepository)
            } else {
                stores.startNewAgent(on: stores.hosts.online.first?.id)
            }
        }
        // Opened before any machine answered, as a reopened app can be: the
        // first one to come back is chosen, as it would have been had it
        // answered sooner.
        .onChange(of: stores.hosts.online.first?.id) { _, first in
            if stores.newAgent.machine == nil, let first { stores.point(at: first) }
        }
    }
}

/// Pairing, raised as a sheet: one device asked, or the one a link names.
/// Putting the sheet away withdraws a pairing still going on.
private struct PairingSheet: View {
    @Environment(\.design) private var design
    let pairing: Pairing
    let router: Router
    let stores: StoreBundle
    let signingIn: Bool
    let actions: @MainActor (ShellAction) -> Void

    var body: some View {
        NavigationStack {
            switch pairing {
            case .device(let host):
                screen(stores.hosts.known(host), invited: nil) { stores.pair(host) }
                    .onAppear { stores.pair(host) }
            case .link(let invitation):
                PairLinkPage(
                    invitation: invitation, router: router, stores: stores, signingIn: signingIn,
                    actions: actions
                ) { again in
                    screen(stores.hosts.known(invitation.host), invited: invitation.name, again: again)
                }
            }
        }
        .tint(design.accentColor)
        .sensoryFeedback(.success, trigger: paired)
        .onDisappear { stores.leavePairing() }
    }

    private var paired: Bool {
        if case .paired = stores.pairing.phase { true } else { false }
    }

    private func screen(
        _ device: HostView?, invited: String?, again: @escaping @MainActor () -> Void
    ) -> some View {
        PairScreen(model: stores.pairing, device: device, invited: invited) { action in
            switch action {
            case .agree(let introduce): stores.agreeToPair(introduce: introduce)
            case .again: again()
            case .close: router.pairing = nil
            case .signIn: actions(.signIn)
            case .subscribe: actions(.subscribe)
            // The device is paired from Devices once this phone is signed
            // in to the same account, where it shows as Relayed.
            case .throughAccount:
                router.pairing = nil
                router.select(.hosts)
                if stores.hosts.account?.binding != .signedIn { actions(.signIn) }
            }
        }
    }
}

/// Where a pairing link lands.
///
/// The device is asked to prove it made the link and to say who it is; the
/// two pair only when the person presses Pair.
///
/// It is asked whenever this page has something to ask with, which is what
/// carries a link across a cold start and a sign-in: a launch that opened on
/// this page with no account yet asks again the moment an account arrives,
/// rather than stranding the person on a screen that can never say who it is
/// pairing with.
private struct PairLinkPage<Screen: View>: View {
    let invitation: PairingInvitation
    let router: Router
    let stores: StoreBundle
    let signingIn: Bool
    let actions: @MainActor (ShellAction) -> Void
    /// The pairing screen, given what Try Again does.
    @ViewBuilder let screen: (@escaping @MainActor () -> Void) -> Screen
    @State private var asked = LinkAsked()

    var body: some View {
        page
            .onAppear { ask() }
            .onChange(of: stores.account) { _, _ in ask() }
            .onChange(of: stores.fleet.relay) { _, _ in ask() }
            // A link that opened the app arrives before its runtime has
            // started; it is asked again once the runtime first answers.
            .onChange(of: stores.applied > 0) { _, _ in ask() }
    }

    /// A machine only the relay has seen, reached by a phone with no relay, is
    /// one missing piece rather than a failed invitation. The invitation is
    /// kept — this page is still the route, and signing in makes it ask — so
    /// nothing is spent by saying so.
    @ViewBuilder
    private var page: some View {
        if unreachable {
            PairNeedsAnAccount(signingIn: signingIn) { action in
                switch action {
                case .signIn: actions(.signIn)
                case .close: router.pairing = nil
                case .agree, .again, .subscribe, .throughAccount: break
                }
            }
        } else {
            screen { stores.pair(link: invitation.link, named: invitation.name) }
        }
    }

    /// Whether this invitation has nothing this phone can act on: no address
    /// to dial, the machine not found on this network under its id, and no
    /// account to reach a relay with. The code names at most two IPv4
    /// addresses, so a machine on an IPv6-only network sends none, and
    /// discovery is what finds it.
    private var unreachable: Bool {
        invitation.needsAnAccount
            && stores.hosts.known(invitation.host)?.addrs.isEmpty ?? true
            && stores.hosts.account?.binding != .signedIn
    }

    /// Takes the invitation up, once there is anything to take it up with.
    ///
    /// One with no addresses is taken up over the relay, so a phone with no
    /// account and a phone whose connection has not finished opening are the
    /// same thing here: there is nobody to ask. Asking anyway comes back as
    /// unreachable within the second, which is a verdict about the machine —
    /// saying it about a connection that was still being made would send
    /// somebody back to a machine that is fine.
    private func ask() {
        // An invitation carrying addresses is dialled on the network this
        // phone is already on: there is no relay in the way of it, so waiting
        // for one would strand a machine standing on the same desk behind an
        // account nobody needs.
        guard !invitation.needsAnAccount || stores.fleet.relay == .connected,
              !unreachable,
              asked.shouldAsk(stores.account)
        else { return }
        if stores.pair(link: invitation.link, named: invitation.name) {
            asked.asked(stores.account)
        }
    }
}

/// Which account a pairing invitation has been put to.
///
/// A link can arrive before this phone has an account at all: a cold start
/// hands the URL over before the first frame, and the person may sign in
/// afterwards. That does not spend the invitation — it was never asked about —
/// so it is put to whichever account is on show, once each. Signing in asks;
/// an ordinary redraw does not; and switching to a second account asks again,
/// because trust is per account and the first account's answer is not the
/// second's.
struct LinkAsked {
    private var account: AccountId?

    func shouldAsk(_ current: AccountId) -> Bool { account != current }

    mutating func asked(_ current: AccountId) { account = current }
}

/// Settings, in the sheet raised from the account disc.
///
/// The screen decides nothing: switching account, signing in and out, buying
/// and deleting all leave here, because each of them either changes what the
/// whole app is pointed at or reaches something outside it.
private struct YouTabRoot: View {
    let router: Router
    let accounts: AccountRegistry
    let stores: StoreBundle
    let deletion: DeletionStore
    let removal: RemovalStore
    let appearance: Appearance?
    let shareUsage: Bool
    let autoReports: Bool
    let notifications: NotificationsSetting?
    /// Which account a sign-in in flight is for.
    let signingIn: SignInIntent?
    /// Freezes the screen behind this page and opens the report on it.
    let report: @MainActor () -> Void
    let actions: @MainActor (ShellAction) -> Void
    @State private var managing = false

    var body: some View {
        DeleteAccountOverlay(
            entry: accounts.selectedAccount, model: deletion,
            actions: { asked in
                switch asked {
                case .cancel: actions(.cancelDeletion)
                case .confirm: actions(.confirmDeletion)
                // The only place a renewal can be stopped is where it was
                // bought: for an App Store subscription the system's sheet,
                // for one bought on Google Play Google's own page, and for one
                // bought on amux.sh its billing page.
                //
                // The question is asked again on the way out, so that coming
                // back finds the address still typed and Delete one press away.
                case .manageBilling(let source, let url):
                    deletion.askAgain()
                    switch source {
                    case .appStore: managing = true
                    case .playStore, .web: leave(for: url)
                    }
                }
            }
        ) {
            you
        }
        .managesAppStoreSubscription(isPresented: $managing, actions: actions)
        .navigationTitle(Tab.you.title)
        .toolbarTitleDisplayMode(.inline)
        .toolbar {
            // The app's own circle in ink, as New Agent's and pairing's: the
            // system's role button takes the sheet's accent tint.
            ToolbarItem(placement: .topBarTrailing) {
                BarButton(.x, label: String(localized: "Close"), identifier: "you.close") {
                    router.select(router.beneath)
                }
            }
        }
    }

    private var you: some View {
        YouScreen(
            accounts: accounts, appearance: appearance, shareUsage: shareUsage,
            autoReports: autoReports, notifications: notifications,
            // This phone's own name and key, read off the machine store:
            // absent until a connection has said what this device's identity
            // is, rather than guessed at.
            identity: stores.hosts.roster?.identity,
            removing: removal.account,
            signingIn: signingIn
        ) { action in
            switch action {
            case .select(let id): actions(.selectAccount(id))
            case .add: actions(.addAccount)
            case .signIn(let id): actions(.signInAgain(id))
            case .signOut(let id): actions(.signOutAccount(id))
            case .remove(let id): actions(.removeAccount(id))
            case .confirmRemoval(let id): actions(.confirmRemoval(id))
            case .cancelRemoval: actions(.cancelRemoval)
            case .subscription: actions(.subscribe)
            case .appearance(let wanted): actions(.wear(wanted))
            case .shareUsage(let on): actions(.shareUsage(on))
            case .autoReports(let on): actions(.autoReports(on))
            case .notifications: actions(.notificationSettings)
            case .delete(let id): actions(.deleteAccount(id))
            // Reaching a person happens on the web, where the people are.
            // There is no form in here to fill in: a message written into this
            // app would have to be carried by the same account service the
            // person may be writing about because they cannot reach it.
            case .support: leave(for: CloudEndpoint.production.support)
            // Writing a report freezes the frame that was on show before any
            // of the report's own UI appears — otherwise the picture would be
            // of the report rather than of what was wrong.
            case .report: report()
            case .exportDump: actions(.exportDump)
            }
        }
    }
}
