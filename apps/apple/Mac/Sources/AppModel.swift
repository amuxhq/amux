import AmuxCore
import AmuxMacScreens
import AmuxPreview
import AmuxValues
import AmuxWords
import AppKit
import Foundation
import Observation
import UniformTypeIdentifiers
import os

/// The Mac app's whole state: amux installed and attached, the daemon's
/// profiles, the one on screen and its agents, the installation's settings
/// and the profile's setting up.
///
/// Everything is amux's. The app installs nothing of its own beyond amux,
/// keeps no store, and signs in through the daemon, which holds the session
/// token from then on.
@MainActor
@Observable
final class AppModel {
    enum Phase: Equatable {
        case installing
        case attaching
        case attached
        case failed(String)
    }

    private(set) var phase: Phase = .installing
    private(set) var profiles: [ProfileView] = []
    /// The profile on screen.
    var selected: String? {
        didSet { if selected != oldValue { open(selected) } }
    }
    /// What the open profile's screens draw: its fleet, hosts, chats and
    /// the New Agent page, in the stores the phone draws from too.
    private(set) var stores: StoreBundle?
    /// Where the main window is: its surface, the agent or host open, and
    /// which panes show.
    var place = Place() {
        didSet {
            // "Paired with studio" is about the page it was said on.
            if place.host != oldValue.host || place.surface != oldValue.surface { note = nil }
            lookAtChat()
            guard place.agent != oldValue.agent else { return }
            // The person has gone elsewhere before the chat to resume came.
            resuming = nil
            // A note says why an agent opened; another agent makes it old.
            note = nil
            showChat(place.agent, leaving: oldValue.agent)
            closeGoneTools()
            showIfWaiting()
            if place.agent != justSent { justSent = nil }
            if place.agent == nil {
                stores?.refreshNewAgent()
                takeReturned()
            }
        }
    }
    /// The open agent's chat, while one is open.
    private(set) var chat: MacChat?
    /// The open chat's feed, its rows laid out.
    private(set) var feed: ChatFeedView?
    /// The chats opened lately, newest last, each with its feed: going back
    /// to one while its session is held hands the pane the same feed, laid
    /// out and with the reader's place where they left it. One with tabs in
    /// its tool window stays for as long as they do, with what they show.
    @ObservationIgnored private var recent: [(agent: AgentKey, chat: MacChat, feed: ChatFeedView)] = []
    /// How many chats without tabs keep their feed.
    static let keptFeeds = 6
    /// The editors on this Mac, looked for again each time the app comes
    /// forward: one may have been installed or deleted since.
    private var editors = FolderApps.installed()
    /// The app the person last picked to open a folder in.
    private var pickedApp = UserDefaults.standard.string(forKey: pickedAppKey)
    private static let pickedAppKey = "folderApp"
    /// The profile's New Agent page: one, there whatever is open, holding
    /// what is written on it until it is sent.
    private(set) var starting: MacNewAgent?
    /// Keeps what is written there across launches.
    @ObservationIgnored private var draft: NewAgentDraft?
    /// Starts their hosts refused while something else was written on the
    /// page, waiting for it to be free.
    @ObservationIgnored private var returned: [RefusedStart] = []
    /// The agent whose chat took the New Agent page's place as it was sent.
    private(set) var justSent: AgentKey?
    /// The installation's settings, as the daemon last answered them.
    private(set) var settings: MachineSettings?
    /// Setting up the open profile.
    private(set) var setup: Setup?
    /// Said once about something that just happened, such as the agent the
    /// phone started.
    private(set) var note: String?
    /// The devices asking this Mac to pair, whichever profile they asked.
    private(set) var asks: [WaitingAsk] = []
    /// The app was opened only to say that a device is asking: it shows no
    /// window, and quits once nobody waits, unless the person opens it.
    private(set) var openedForAsk: Bool
    @ObservationIgnored private let notices: Notices?
    /// Whether a window of the app's is in front of the person, where an ask
    /// is on screen already.
    @ObservationIgnored private let inFront: @MainActor () -> Bool
    @ObservationIgnored private let quit: @MainActor () -> Void
    /// The pairing this Mac started, by the device asked.
    private var asked: HostId?
    /// The code "Add a device" shows.
    private let code = CodeOnShow()
    private let overSsh = MachinesOverSsh()
    private(set) var signingIn = false
    /// The browser device-flow code while a sign-in is waiting for approval.
    private(set) var signInCode: SignInCodeView?
    private(set) var problem: String?
    /// The app's own crashes, told by the system at the launch after one.
    let crashes = CrashStore(folder: AppModel.crashFolder)
    /// A newer version of the app, staged and swapped in when the app quits.
    private(set) var update: AppUpdate?

    /// The browser tabs open for any agent, by id: the place names them,
    /// the model holds their pages.
    private(set) var pages: [UUID: PreviewPage] = [:]
    /// The open profile's previews: each workspace's web data and proxy.
    private var previews: Previews? { stores?.previews }

    @ObservationIgnored private(set) var runtime: Runtime?
    @ObservationIgnored private var profile: Profile?
    @ObservationIgnored private var checking: Task<Void, Never>?
    /// The window the app is in, once it has one.
    @ObservationIgnored weak var window: NSWindow? { didSet { lookAtChat() } }
    /// How long the app has gone untouched, and where, for restarting into
    /// a staged update.
    @ObservationIgnored private var idle = IdleRestart(at: .now, active: true)
    /// Whether ``watchIdle()`` has set up its watching, which a retried
    /// start must not do twice.
    @ObservationIgnored private var watchingIdle = false
    /// Where an app restarting into its update was: the profile to open
    /// first, and the agent whose chat to open once the profile knows it.
    /// Dropped as soon as the person does anything, so a chat arriving
    /// late never pulls them off what they started meanwhile.
    @ObservationIgnored private var resuming = AppModel.takeResume()
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "app")

    /// The account service the daemon signs in at when `AMUX_CLOUD` points a
    /// development build at another one; nil lets the daemon use its own
    /// configured service.
    private static var cloudURL: URL? {
        environment("AMUX_CLOUD").flatMap(URL.init(string:))
    }

    /// The installation's config file: the default one unless `AMUX_CONFIG`
    /// names another, as it does for every amux command.
    private static var config: String? { environment("AMUX_CONFIG") }

    private static func environment(_ name: String) -> String? {
        ProcessInfo.processInfo.environment[name].flatMap { $0.isEmpty ? nil : $0 }
    }

    /// `notices` is the system's in the app, and none in a test that does
    /// not look at them.
    init(
        openedForAsk: Bool = false, notices: Notices? = nil,
        inFront: @escaping @MainActor () -> Bool = { AppModel.windowInFront() },
        quit: @escaping @MainActor () -> Void = { NSApplication.shared.terminate(nil) }
    ) {
        self.openedForAsk = openedForAsk
        self.notices = notices
        self.inFront = inFront
        self.quit = quit
    }

    private static func windowInFront() -> Bool {
        let app = NSApplication.shared
        return app.isActive && app.windows.contains { $0.isVisible && $0.canBecomeMain }
    }

    /// Set by the daemon on the app it opens for a device asking to pair.
    /// Taken out of the environment, so nothing the app starts inherits it.
    static func takeOpenedForAsk() -> Bool {
        defer { unsetenv("AMUX_OPENED_FOR_ASK") }
        return environment("AMUX_OPENED_FOR_ASK") != nil
    }

    /// Installs amux when this Mac has none, starts it when it is stopped,
    /// and attaches to it.
    func start() async {
        guard runtime == nil else { return }
        watchIdle()
        // Before anything that can fail: an app that cannot install or
        // attach to the amux it finds may be the one a newer app fixes.
        checkForUpdates()
        phase = .installing
        do {
            // An installation `AMUX_CONFIG` names is a checkout's or a
            // test's, run by its own build: the app attaches to it or says it
            // is down, and never installs the default amux for it or starts
            // the installed one on its root.
            if Self.config == nil {
                // Blocks for as long as a download takes, off the main actor.
                let installed = try await Task.detached {
                    Bridge.install(InstallOptions(config: nil))
                }.value.get()
                Self.log.notice("amux: \(String(describing: installed), privacy: .public)")
            }
            phase = .attaching
            let config = AttachConfig(config: Self.config)
            let attached = try await Task.detached { () throws(RuntimeFailure) -> Runtime in
                try Runtime.attach(
                    config, profilesMoved: { [weak self] listed in self?.show(listed) },
                    asksMoved: { [weak self] asks in self?.asksMoved(asks) })
            }.value
            runtime = attached
            phase = .attached
            tickAges()
            // The first profile list reaches the main actor while attaching,
            // before there was a runtime to open its first profile from.
            open(selected)
        } catch {
            let reason = (error as? RuntimeFailure)?.description ?? String(describing: error)
            Self.log.error("attach failed: \(reason, privacy: .public)")
            phase = .failed(reason)
            // Nothing to say without amux, and no window to say it in.
            if openedForAsk { quit() }
        }
    }

    /// What the usage popover and page draw.
    var usage: UsagePage {
        guard let stores else { return UsagePage() }
        let usage = stores.usage
        return UsagePage(
            usage: usage.usage, range: usage.range, activity: usage.activity, asking: usage.asking,
            now: stores.fleet.orderedAt)
    }

    /// Moves the fleet's clock on, so how long ago reads right in a row's
    /// tooltip and beside a device, and a limit that has reset since reads
    /// so. Nothing counts seconds, so it is not read every one.
    private func tickAges() {
        Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                guard let self else { return }
                self.stores?.fleet.refreshOrder(now: Date())
                self.stores?.usage.read()
            }
        }
    }

    /// The daemon's profile list moved.
    private func show(_ listed: [ProfileView]) {
        profiles = listed
        Self.log.notice("profiles: \(listed.count, privacy: .public)")
        if let stores, let account = listed.first(where: { $0.id == selected })?.account {
            stores.show(account: account)
        }
        if selected == nil, let profile = resuming?.profile, listed.contains(where: { $0.id == profile }) {
            selected = profile
        }
        if selected.map({ id in !listed.contains { $0.id == id } }) ?? true {
            selected = listed.first?.id
        }
    }

    /// Puts a profile's fleet on screen in place of the one there.
    private func open(_ id: String?) {
        if signingIn { cancelSignIn() }
        setup?.close()
        setup = nil
        code.hide()
        overSsh.stop()
        leavePairing()
        chat = nil
        feed = nil
        recent = []
        draft?.save()
        draft = nil
        returned = []
        starting = nil
        for page in pages.values { page.close() }
        pages = [:]
        deviceFiles = nil
        stores?.closeChats()
        stores?.attach(nil)
        stores = nil
        profile?.close()
        profile = nil
        Task { await crashes.report(to: nil) }
        place.agent = nil
        place.forgetHistory()
        place.host = nil
        place.account = nil
        place.settled = false
        guard let id, let runtime else { return }
        let stores = StoreBundle(account: AccountId(id))
        // The daemon keeps this Mac's links whether or not a window is in
        // front, so a machine out of reach is never one still being dialled
        // since the app came forward, as on a phone.
        stores.hosts.stopWaiting()
        if let account = profiles.first(where: { $0.id == id })?.account {
            stores.show(account: account)
        }
        // Told each time the fleet lands, which can be a moment after it
        // moved while the window's first frame goes up.
        stores.saw = { [weak self] _, _ in
            self?.setup?.fleetMoved()
            self?.resume()
            self?.placeNewAgent()
        }
        stores.keeps = { [weak self] agent in self?.place.withTools.contains(agent) == true }
        self.stores = stores
        prepareNewAgent(id)
        Task {
            let opened = await Task.detached { () -> Result<Profile, RuntimeFailure> in
                Result { () throws(RuntimeFailure) in
                    try runtime.open(id) { [weak self] moved in self?.moved(moved, in: id) }
                }
            }.value
            switch opened {
            case .success(let opened):
                // Another profile was picked while this one opened.
                guard selected == id else { opened.close(); return }
                profile = opened
                stores.attach(opened)
                Task { await crashes.report(to: opened) }
                lookAtChat()
                Self.log.notice("agents: \(stores.fleet.rows.count, privacy: .public)")
                setup = Setup(app: self, profile: opened)
                // The steps arrive with a later step; the screens they open
                // name this Mac by its settings.
                await loadSettings()
                opened.watchOnboarding()
            case .failure(let error):
                Self.log.error("open failed: \(error.description, privacy: .public)")
                problem = error.description
            }
        }
    }

    private func moved(_ moved: Moved, in id: String) {
        guard selected == id else { return }
        switch moved {
        case .fleet:
            stores?.moved(moved)
            closeGoneTools()
        case .chat:
            stores?.moved(moved)
        case .signInOffers(let offers):
            stores?.moved(moved)
            setup?.offersMoved(offers)
        case .onboarding(let state): setup?.stepsMoved(state)
        }
    }

    /// The open profile's agents, in the order its fleet lists them.
    var agents: [FleetCard] { stores?.fleet.rows.map(\.card) ?? [] }

    /// The machines the open profile trusts, this Mac apart.
    var hosts: [HostView] { stores?.hosts.hosts ?? [] }

    /// This Mac's host id, once the host list has it.
    var localHost: [UInt8]? { stores?.hosts.local?.hostId }

    /// The agents on this Mac.
    var localAgents: [AgentKey] {
        guard let local = stores?.hosts.local?.hostId else { return [] }
        return agents.map(\.agent).filter { $0.host == local }
    }

    /// The agent programs this Mac offers.
    var localProviders: [HostProvider] { stores?.hosts.local?.providers ?? [] }

    /// What home offers, one at a time. The trial comes last and is what
    /// shows once it is offered, so leaving the phone's card alone never
    /// keeps it away.
    var offer: HomeCard? { setup?.step == nil ? setup?.state?.cards.last : nil }

    /// An offer dismissed, for good, here and on every other device.
    func dismiss(_ card: HomeCard) {
        guard let setup else { return }
        switch card {
        case .tryFromPhone: setup.answer(.done(.firstAgent))
        case .trial: setup.answer(.dismissTrialOffer)
        }
    }

    /// The account's page that starts the trial, signed in.
    func openTrial() {
        guard let id = current?.id else { return }
        Task { await openAccountPage("/offer", for: id) }
    }

    /// The profile on screen, as the daemon lists it.
    var current: ProfileView? { profiles.first { $0.id == selected } }

    /// Selects an agent in the list, saying why.
    func show(_ agent: AgentKey, saying note: String?) {
        place.surface = .agents
        place.agent = agent
        self.note = note
    }

    /// Says something that just happened on the main window.
    func say(_ note: String) { self.note = note }

    /// Opens the agent's chat in the centre, leaving the one there: its
    /// session stays open a while, so going back to it is instant.
    private func showChat(_ agent: AgentKey?, leaving old: AgentKey?) {
        if let old { stores?.leave(old) }
        // A kept chat must not come back with its attachment preview open.
        chat?.previewed = nil
        chat = nil
        feed = nil
        guard let agent, let stores else { return }
        do {
            let model = try stores.chat(agent)
            // A chat whose session closed meanwhile has a new model, and
            // draws anew.
            let kept = recent.firstIndex { $0.agent == agent && $0.chat.model === model }
            let entry = kept.map { recent.remove(at: $0) } ?? {
                let host = self.row(agent).map { PlaceNames.host($0.hostName) } ?? "its device"
                let files: @MainActor () -> FilesModel? = { [weak stores] in stores?.files(.agent(agent)) }
                return (agent, MacChat(model: model, host: host, look: files), ChatFeedView())
            }()
            recent.removeAll { $0.agent == agent }
            recent.append(entry)
            let tabbed = place.withTools
            for old in recent.filter({ !tabbed.contains($0.agent) }).dropLast(Self.keptFeeds) {
                recent.removeAll { $0.agent == old.agent }
            }
            chat = entry.chat
            feed = entry.feed
        } catch {
            problem = error.description
        }
    }

    /// The open agent's parent and children.
    func family(_ agent: AgentKey) -> FamilyHeader? {
        _ = stores?.applied
        return profile?.family(agent)
    }

    /// An agent's row: the sidebar's, or for a family's member, which the
    /// sidebar leaves to its head, one made from its card.
    func row(_ agent: AgentKey) -> FleetRow? {
        stores?.fleet.row(agent) ?? member(agent)
    }

    /// A member of a family, as a row: the runtime lists only heads.
    func member(_ agent: AgentKey) -> FleetRow? {
        _ = stores?.applied
        guard let card = profile?.card(agent) else {
            return nil
        }
        return FleetRow(card: card, secondLine: .blank, memberAsks: false)
    }

    /// The head of the family an agent is in: its eldest ancestor this Mac
    /// knows, whose row stands for it in the sidebar.
    func head(of agent: AgentKey) -> AgentKey? {
        _ = stores?.applied
        var at = agent
        var seen: Set<AgentKey> = [agent]
        while let parent = family(at)?.parent?.agent, seen.insert(parent).inserted {
            at = parent
        }
        return at == agent ? nil : at
    }

    /// Opens the New Agent page as it was left, its field taking the keys.
    func newAgent() {
        place.surface = .agents
        place.open(nil, browsing: false)
        takeReturned()
        starting?.summon()
    }

    /// The same, for an agent on a device, in a folder of it when one is
    /// given.
    func newAgent(on host: [UInt8], in folder: String? = nil) {
        if let id = HostId(bytes: host) { stores?.point(at: id) }
        if let folder {
            let inRepository = deviceFiles.flatMap { $0.host == host ? $0.tab.model.isInRepository(folder) : nil }
            stores?.newAgent.choose(directory: folder, inRepository: inRepository)
        }
        newAgent()
    }

    /// Readies the profile's New Agent page with what was written there when
    /// the app last quit, if anything was.
    private func prepareNewAgent(_ profile: String) {
        guard let stores else { return }
        stores.startNewAgent(on: stores.hosts.local?.id)
        stores.listEveryFolder()
        let page = MacNewAgent(stores: stores)
        // Its agent's chat opens as it is sent, the first message drawn as
        // sent while the host makes the agent.
        page.sent = { [weak self] agent in
            guard let self else { return }
            self.justSent = agent
            self.openChat(agent)
            self.takeReturned()
        }
        draft = NewAgentDraft(page, in: Self.drafts.appending(path: profile))
        starting = page
    }

    /// The page is on this Mac until the person picks another device, and
    /// again once the one they picked is unpaired. It is drawn with the
    /// window's first frame, which can be before the daemon has listed this
    /// Mac.
    private func placeNewAgent() {
        guard starting != nil, let stores, let local = stores.hosts.local?.id else { return }
        let machine = stores.newAgent.machine
        if machine == nil || (stores.fleet.loaded && machine.flatMap(stores.hosts.host) == nil) {
            stores.point(at: local)
        }
    }

    /// Whether the agent open now has tools to show.
    var offersTools: Bool {
        guard let agent = place.agent, let row = row(agent) else { return false }
        return place.offersTools(
            native: row.native, previews: previewDevice(agent) != nil, terminals: offersTerminals)
    }

    /// Whether the open agent's device opens terminals in its workspace.
    var offersTerminals: Bool { chat?.model.terminals?.offered == true }

    // MARK: - Previews

    /// The device the agent's pages are previewed on, when they can be.
    func previewDevice(_ agent: AgentKey) -> String? { previews?.target(agent)?.device }

    /// Opens a web link from the agent's chat or its terminal: in a browser tab when it
    /// means the agent's machine, else in the system's browser.
    func openWeb(_ url: URL, from agent: AgentKey) {
        guard let page = previews?.page(for: agent, link: url.absoluteString) else {
            NSWorkspace.shared.open(url)
            return
        }
        show(page, from: agent)
    }

    /// Opens a link as written in a browser tab, its host sent to the
    /// agent's device.
    func openAsPreview(_ url: URL, from agent: AgentKey) {
        if let page = previews?.page(for: agent, asWritten: url) { show(page, from: agent) }
    }

    /// Opens a blank browser tab, to type a port or an address into.
    func openBrowser(for agent: AgentKey) {
        if let page = previews?.blankPage(for: agent) { show(page, from: agent) }
    }

    /// Opens an `.html` file the agent named as a page read from its
    /// device, the files beside it loading with it.
    func openPage(_ link: FileLink, from agent: AgentKey) async {
        guard let chat, let row = row(agent) else { return }
        guard let files = chat.files else { return }
        let read = await files.source.read(link, fromTop: false)
        // Another chat was opened while the file was read: its tab would
        // open there.
        guard place.agent == agent, self.chat === chat else { return }
        guard case .page(let read) = read else {
            // Unreadable: the Files tab says why.
            openFile(link)
            return
        }
        let device = PlaceNames.host(row.hostName)
        guard let previews else { return }
        let page = previews.page(file: read.path, name: read.name, agent: agent, device: device) { chat.model.source }
        show(page, from: agent)
    }

    // MARK: - Files

    /// Shows the open agent's folders: the Files tab looked at last, or a
    /// new one.
    func openFiles() {
        guard let chat, let tab = filesTab ?? chat.openFiles() else { return }
        place.show(.files(tab))
    }

    /// Opens a file of the open agent's in the Files tab there is, in place
    /// of the one it shows, or `aside` in a tab of its own. `top` is the
    /// line to open it at when the link names none.
    func openFile(_ link: FileLink, aside: Bool = false, fromTop: Bool = false, top: UInt32? = nil) {
        guard let chat, let tab = (aside ? nil : filesTab) ?? chat.openFiles() else { return }
        chat.filesTabs[tab]?.open(link, fromTop: fromTop, top: top)
        place.show(.files(tab))
    }

    /// Shows a folder of the open agent's in its Files tab.
    func showFolder(_ path: String) {
        openFiles()
        guard let tab = filesTab, let files = chat?.filesTabs[tab] else { return }
        files.look(path)
        files.floating = files.file != nil
    }

    /// The Files tab showing, else the last opened.
    private var filesTab: UUID? {
        func id(_ tab: Tool?) -> UUID? { if case .files(let id)? = tab { id } else { nil } }
        return id(place.tab) ?? id(place.tabs.last(where: \.isFiles))
    }

    func closeFiles(_ id: UUID) {
        chat?.closeFiles(id)
        place.close(.files(id))
    }

    /// Names a file's lines in the open agent's message, and leaves the
    /// person writing it.
    func addToMessage(_ page: FilePage, _ lines: ClosedRange<Int>?) {
        place.toolsWide = false
        chat?.model.addReference(to: page, lines: lines)
    }

    /// Shows what the open agent changed in a file.
    func showInReview(_ page: FilePage) {
        place.show(.review)
        chat?.openReviewPage()
        chat?.model.reviewPage?.include(page.place)
        chat?.reviewPage?.reading.go(to: page.place)
    }

    /// The files of the device whose page is open, kept while it is.
    @ObservationIgnored private var deviceFiles: (host: [UInt8], tab: FilesTab)?

    func files(of host: [UInt8]) -> FilesTab? {
        if let deviceFiles, deviceFiles.host == host { return deviceFiles.tab }
        guard let id = HostId(bytes: host), let model = stores?.files(.device(id)) else { return nil }
        let tab = FilesTab(model)
        deviceFiles = (host, tab)
        return tab
    }

    /// Makes the text of the tool showing larger or smaller: a page's own
    /// in a browser tab, and the code's everywhere else.
    func resizeText(_ step: CodeSize.Step) {
        if place.showsTools, case .browser(let id)? = place.tab {
            pages[id]?.zoom(larger: step == .reset ? nil : step == .larger)
        } else {
            UserDefaults.standard.set(CodeSize.stepped(CodeSize.current, step), forKey: CodeSize.key)
        }
    }

    func closeBrowser(_ id: UUID) {
        drop(id)
        place.close(.browser(id))
    }

    private func drop(_ id: UUID) { pages.removeValue(forKey: id)?.close() }

    /// Closes the tabs of agents settled or deleted since, once they are off
    /// the screen: nobody is coming back to them.
    private func closeGoneTools() {
        guard stores?.fleet.loaded == true else { return }
        for agent in place.withTools where agent != place.agent && row(agent)?.closed != false {
            closeTools(of: agent)
        }
    }

    private func closeTools(of agent: AgentKey) {
        for case .browser(let id) in place.tabs(of: agent) { drop(id) }
        if let chat = recent.first(where: { $0.agent == agent })?.chat {
            for tab in chat.terminalTabs.keys { close(terminal: tab, in: chat) }
            chat.closeReviewPage()
            for tab in chat.filesTabs.keys { chat.closeFiles(tab) }
        }
        place.forgetTools(of: agent)
    }

    // MARK: - Terminals

    /// Opens one of the workspace's terminals in the tab it has, or in a
    /// new one; with none named, a new terminal.
    func openTerminal(_ terminal: String? = nil) {
        guard let chat else { return }
        place.show(.terminal(chat.terminalTab(of: terminal, new: terminal == nil)))
    }

    /// Shows the terminal open last, in its tab if any has one.
    func showTerminal() {
        guard let chat else { return }
        let tab = place.tab.flatMap { $0.isTerminal ? $0 : nil } ?? place.tabs.last(where: \.isTerminal)
        place.show(tab ?? .terminal(chat.terminalTab(of: nil, new: false)))
    }

    func closeTerminal(_ tab: UUID) {
        if let chat { close(terminal: tab, in: chat) }
        place.close(.terminal(tab))
    }

    /// Two agents in one folder share its terminals, so a terminal closed
    /// in one chat may still be in a tab of the other's.
    private func close(terminal tab: UUID, in chat: MacChat) {
        let terminal = chat.terminalTabs[tab]?.terminal
        let kept = terminal != nil && recent.contains { other in
            other.chat !== chat && other.chat.terminalTabs.values.contains { $0.terminal == terminal }
        }
        chat.closeTerminal(tab, kept: kept)
    }

    /// What each of the open agent's browser tabs is called.
    var browserTitles: [UUID: String] {
        var titles: [UUID: String] = [:]
        for case .browser(let id) in place.tabs {
            guard let page = pages[id] else { continue }
            titles[id] = page.blank ? "Browser"
                : page.title.isEmpty ? (page.address.isEmpty ? page.label : page.address) : page.title
        }
        return titles
    }

    private func show(_ page: PreviewPage, from agent: AgentKey) {
        let id = UUID()
        page.openElsewhere = { [weak self] in self?.openWeb($0, from: agent) }
        pages[id] = page
        place.show(.browser(id))
    }

    /// Opens an agent's chat from elsewhere: the host page, a relative on
    /// the card, or the New Agent page once its agent started.
    func openChat(_ agent: AgentKey) {
        place.surface = .agents
        place.agent = agent
        showIfWaiting()
    }

    /// What the card beside the open agent's chat says; nil when there is
    /// nothing to.
    func card(_ agent: AgentKey) -> ChatCard? {
        guard let chat = chat?.model, let frame = chat.frame else { return nil }
        let row = row(agent)
        let titles = browserTitles
        return ChatCard(
            git: frame.git, folder: row?.workingDirectory ?? "", here: isLocal(agent),
            native: row?.native == true, changes: frame.changes, overview: chat.overview,
            family: family(agent), terminals: chat.terminals?.terminals ?? [],
            previews: place.tabs.compactMap { tab in
                guard case .browser(let id) = tab, let title = titles[id] else { return nil }
                return (id, title)
            }).worthShowing
    }

    /// Tools left at full width hide the chat, so an agent opened while it
    /// waits on the person has its chat shown: the question is there.
    private func showIfWaiting() {
        guard place.toolsWide, let agent = place.agent, row(agent)?.waitsOnYou == true else { return }
        place.toolsWide = false
    }

    /// The host did not make the agent: what was sent is back on the New
    /// Agent page with why, and so is the person if they were in its chat.
    /// It never takes the place of something written there since: it waits
    /// for that to be sent or cleared. One who is elsewhere is told.
    func startFailed(_ refused: RefusedStart) {
        closeTools(of: refused.agent)
        recent.removeAll { $0.agent == refused.agent }
        // The page says why only beside the message it was about.
        stores?.newAgent.refusalSaid()
        returned.append(refused)
        if place.agent == refused.agent { place.agent = nil }
        takeReturned()
        let why = "Could not start the agent: \(refused.reason.hasSuffix(".") ? refused.reason : refused.reason + ".")"
        if !returned.isEmpty {
            note = "\(why) Its message comes back to New Agent once the one there is sent or cleared."
        } else if place.agent != nil || place.surface != .agents {
            note = "\(why) Its message is back on New Agent."
        }
    }

    /// Brings back the oldest start refused, once nothing is written on the
    /// New Agent page.
    private func takeReturned() {
        guard let starting, starting.message.isBlank, !returned.isEmpty else { return }
        starting.bringBack(returned.removeFirst())
    }

    /// The agent's folder, when it is on this Mac, for Show in Finder. An
    /// agent elsewhere has none here.
    func local(_ agent: AgentKey) -> String? {
        guard let local = stores?.hosts.local?.hostId, agent.host == local,
            let row = self.row(agent), !row.workingDirectory.isEmpty
        else { return nil }
        return row.workingDirectory
    }

    func reveal(_ path: String) {
        NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
    }

    /// Whether the agent runs on this Mac, so its files are here.
    func isLocal(_ agent: AgentKey) -> Bool {
        stores?.hosts.local?.hostId == agent.host
    }

    /// What an agent's folder here opens in.
    var folderApps: FolderApps {
        FolderApps(
            editors: editors, picked: pickedApp,
            open: { [weak self] folder, app in self?.open(folder, in: app) },
            pick: { [weak self] app in
                self?.pickedApp = app.id
                UserDefaults.standard.set(app.id, forKey: Self.pickedAppKey)
            })
    }

    /// Opens the agent's folder in the app the person uses.
    func openFolder(_ agent: AgentKey) {
        if let folder = local(agent) { open(folder, in: folderApps.chosen) }
    }

    private func open(_ path: String, in app: FolderApp) {
        NSWorkspace.shared.open(
            [URL(filePath: path)], withApplicationAt: app.url, configuration: NSWorkspace.OpenConfiguration())
    }

    /// Opens a text file here in the editor the person opens folders in.
    /// With none, the app they chose for its kind, when that app edits text,
    /// and their text editor otherwise: a script's own app may be a terminal,
    /// which would run what an agent wrote.
    func openInEditor(_ path: String) {
        if let editor = folderApps.editor { return open(path, in: editor) }
        let workspace = NSWorkspace.shared
        let file = URL(filePath: path)
        let editors = workspace.urlsForApplications(toOpen: .plainText)
        let own = workspace.urlForApplication(toOpen: file).flatMap { editors.contains($0) ? $0 : nil }
        guard let editor = own ?? workspace.urlForApplication(toOpen: .plainText) else { return reveal(path) }
        workspace.open([file], withApplicationAt: editor, configuration: NSWorkspace.OpenConfiguration())
    }

    func dismissProblem() { problem = nil }

    func dismissNote() { note = nil }

    /// Stops trusting a paired device and leaves its page, or answers why it
    /// is still paired; with `othersToo` the person's others forget it as
    /// well.
    func unpair(_ host: [UInt8], othersToo: Bool) async -> String? {
        guard let id = HostId(bytes: host), let stores else { return "amux isn’t running" }
        let others = othersToo ? stores.hosts.known(id)?.unpairOthers ?? [] : []
        if let why = await stores.unpair(id, othersToo: othersToo) { return why.description }
        if place.host == host { place.host = nil }
        // A note that it was paired would be untrue now.
        note = nil
        if !others.isEmpty { say(OthersWords.unpair.will(others)) }
        return nil
    }

    // MARK: - Pairing

    var shownCode: ShownCode? { code.code }

    /// The pairing this Mac started, as the window shows it.
    var started: StartedPairing? {
        guard let asked, let phase = stores?.pairing.phase else { return nil }
        return StartedPairing(device: asked.bytes, phase: phase)
    }

    /// Asks a device to pair, its page saying where that stands. One whose
    /// own ask waits here has its question opened instead.
    func pair(_ host: [UInt8]) {
        guard let id = HostId(bytes: host), let stores else { return }
        place.surface = .hosts
        place.host = host
        guard !asks.contains(where: { $0.device.hostId == host && $0.profile == selected }) else { return }
        asked = id
        stores.pair(id)
        watchPairing()
    }

    /// Once the two are paired the device's own page takes over.
    private func watchPairing() {
        guard let pairing = stores?.pairing else { return }
        withObservationTracking { _ = pairing.phase } onChange: { [weak self] in
            Task { @MainActor in
                guard let self, self.asked != nil, self.stores?.pairing === pairing else { return }
                if case .paired(let device) = pairing.phase {
                    self.say(PairingWords.paired(PlaceNames.host(device.name), will: pairing.introducing))
                    self.leavePairing()
                } else {
                    self.watchPairing()
                }
            }
        }
    }

    func leavePairing() {
        asked = nil
        stores?.leavePairing()
    }

    /// The asks waiting here moved: a new one is told to a person not looking
    /// at amux, and one over or answered is told no longer.
    func asksMoved(_ now: [WaitingAsk]) {
        let before = waiting
        asks = now
        let over = Set(before.map(AskNotice.id)).subtracting(waiting.map(AskNotice.id))
        if !over.isEmpty { notices?.withdraw(over.sorted()) }
        for ask in waiting where !inFront() && !before.contains(where: { $0.token == ask.token }) {
            let other = profiles.first { $0.id == ask.profile && $0.id != selected }
            notices?.post(AskNotice(ask, profile: other))
        }
        if openedForAsk, waiting.isEmpty { quit() }
    }

    /// The asks nobody has said yes to.
    private var waiting: [WaitingAsk] { asks.filter { !$0.answered } }

    /// Opens what a notice was about: the question while it waits, else the
    /// page of the device that asked.
    func openAsk(profile: String, host: [UInt8]) {
        if profiles.contains(where: { $0.id == profile }) { selected = profile }
        place.surface = .hosts
        place.host = host
    }

    /// Asks whether amux may notify the person, once a phone has paired: from
    /// then on a device can ask while nobody looks at this Mac. The system
    /// asks only the first time.
    func offerNotices(after device: PairingDevice) {
        if device.platform == .ios || device.platform == .android { notices?.askPermission() }
    }

    /// A window is opening, so the app is the person's from here on.
    func shown() { openedForAsk = false }

    /// Takes back what it told the person, which nobody would once it quit.
    func withdrawNotices() { notices?.withdraw(waiting.map(AskNotice.id)) }

    /// Answers a device asking this Mac, for the profile it asked.
    func answer(_ ask: WaitingAsk, _ answer: AskAnswer) {
        guard let runtime else { return }
        Task {
            let ended = await runtime.answerAsk(profile: ask.profile, token: ask.token, answer)
            guard case .pair(let introduce) = answer else { return }
            if let ended {
                problem = PairingWords.ended(ended, with: PlaceNames.host(ask.device.name))
            } else {
                paired(ask.device, in: ask.profile, introducing: introduce ? ask.others.names : [])
            }
        }
    }

    /// Shows a code on "Add a device".
    func showCode(introduce: Bool) {
        guard let profile, let id = selected else { return }
        code.show(profile, introduce: introduce) { [weak self] device, others in
            self?.paired(device, in: id, introducing: others)
        }
    }

    func hideCode() { code.hide() }

    /// A device paired here by asking or scanning.
    private func paired(_ device: PairingDevice, in profile: String, introducing: [String]) {
        if profile == selected, setup?.step == .pairPhone {
            setup?.phonePaired(device, introducing: introducing)
            return
        }
        offerNotices(after: device)
        if profile == selected, place.surface == .hosts { place.host = device.hostId }
        say(PairingWords.paired(PlaceNames.host(device.name), will: introducing))
    }

    func ignore(_ host: [UInt8], _ ignored: Bool) {
        if let id = HostId(bytes: host) { stores?.ignore(id, ignored) }
    }

    /// Says which chat the person has in front of them: the one on screen,
    /// while its window is the one they are using, not closed, minimised or
    /// behind Settings, and the screen is not locked.
    private func lookAtChat() {
        let looking =
            idle.active && !idle.locked && window?.isMainWindow == true && place.surface == .agents
            && !place.showsToolsWide
        stores?.lookAt(looking ? place.agent : nil)
    }

    func lookAtDevices(_ looking: Bool) {
        stores?.lookAtDevices(looking)
        if looking, let profile { overSsh.look(profile) }
    }

    // MARK: - Machines over SSH

    var ssh: SshContent { overSsh.content }

    /// Adds a machine over SSH, its steps shown where devices are added and
    /// its own page once it is paired.
    func addOverSsh(_ machine: AddMachine) {
        guard let profile else { return }
        leavePairing()
        place.surface = .hosts
        place.host = nil
        overSsh.add(machine, to: profile) { [weak self] added in
            guard let self else { return }
            if self.place.surface == .hosts, self.place.host == nil { self.place.host = added.hostId }
            var said = PairingWords.paired(PlaceNames.host(added.name), will: added.others)
            if let account = added.ownAccount { said += " It stays signed in as \(account)." }
            self.say(said)
        }
    }

    func answerSsh(_ reply: String) { profile?.answerSsh(reply) }

    func stopAdding() { overSsh.stop() }

    /// An agent the person asked to settle when settling it cuts work short
    /// or ends a conversation nothing can reopen, so settling it waits for
    /// them to say yes.
    var settling: AgentKey?

    /// What settling `agent` costs, as its question says it, by the
    /// fleet's shared rule; nil when settling it goes at once.
    func settleQuestion(_ agent: AgentKey) -> String? {
        guard let warning = stores?.settleWarning(agent), warning.asks else { return nil }
        let row = row(agent)
        let cuts = ChatWords.closeCuts(name: row?.name ?? agent.description, warning)
        let after = ChatWords.settleEndsForGood(provider: row?.card.providerName ?? "", warning)
            ?? "Its chat and edits stay, and a message resumes it."
        return [cuts, "Settling stops it now.", after].compactMap { $0 }.joined(separator: " ")
    }

    /// Acts as the person asked, except that settling is asked about first
    /// when it cuts work short or ends the conversation for good.
    func request(_ act: AgentAct, on agent: AgentKey) async {
        if act == .close, settleQuestion(agent) != nil {
            settling = agent
            return
        }
        await self.act(act, on: agent)
    }

    /// Pins, settles, renames or deletes an agent; a refusal is said on the
    /// window.
    func act(_ act: AgentAct, on agent: AgentKey) async {
        guard let stores else { return }
        let outcome: Result<Nothing, RuntimeFailure> =
            switch act {
            case .rename(let name): await stores.rename(name, of: agent)
            case .close: await stores.close(agent)
            case .cancelClose: await stores.cancelClose(agent)
            case .pin: await stores.pin(agent)
            case .unfile: await stores.unfile(agent)
            case .delete: await stores.delete(agent)
            case .deleteDiscardingChanges: await stores.delete(agent, discardingChanges: true)
            }
        switch outcome {
        case .success:
            if act == .delete || act == .deleteDiscardingChanges, place.agent == agent { place.agent = nil }
        case .failure(let error): problem = error.description
        }
    }

    // MARK: - Settings

    /// Reads the installation's settings again.
    func loadSettings() async {
        guard let runtime else { return }
        switch await runtime.settings() {
        case .success(let settings): self.settings = settings
        case .failure(let error):
            Self.log.error("settings: \(error.description, privacy: .public)")
        }
    }

    /// Changes the installation's settings, each in force at once; answers
    /// why it did not, or nil once it did.
    @discardableResult
    func apply(_ change: SettingsChange) async -> String? {
        guard let runtime else { return "amux isn’t running" }
        switch await runtime.updateSettings(change) {
        case .success(let settings):
            self.settings = settings
            return nil
        case .failure(let error):
            Self.log.error("settings change: \(error.description, privacy: .public)")
            return error.description
        }
    }

    /// The folders this Mac's entry offers: its pinned repositories, and
    /// those the person's chats outside amux ran in lately. Nil before a profile and
    /// this Mac's entry are on hand.
    func folders() async -> Directories? {
        guard let profile, let local = stores?.hosts.local?.hostId else { return nil }
        return try? await profile.directories(hostId: local, query: "", limit: 200).get()
    }

    /// Pins a folder among this Mac's repositories, or unpins it; answers
    /// why it did not take, or nil once it did. The entry says the change.
    @discardableResult
    func pin(_ path: String, pinned: Bool) async -> String? {
        guard let profile, let local = stores?.hosts.local?.hostId else { return "amux isn’t running" }
        switch await profile.pinFolder(hostId: local, path: path, pinned: pinned) {
        case .success: return nil
        case .failure(let error):
            Self.log.error("pin: \(error.description, privacy: .public)")
            return error.description
        }
    }

    /// Opens a page of the profile's account service in the browser,
    /// already signed in, so the browser needs no sign-in of its own.
    func openAccountPage(_ path: String, for profile: String) async {
        guard let runtime else { return }
        switch await runtime.webSignInLink(profile: profile, path: path) {
        case .success(let link):
            if let url = URL(string: link) { NSWorkspace.shared.open(url) }
        case .failure(let error):
            Self.log.error("account page: \(error.description, privacy: .public)")
            problem = error.description
        }
    }

    /// What a browser sign-in came to.
    enum SignedIn: Equatable {
        case signedIn
        /// The person closed the browser without finishing.
        case cancelled
        case failed(String)
    }

    /// Signs the profile on screen in through the daemon's device flow,
    /// opening the approval page in the person's default browser. The profile
    /// is the one the person is setting up or looking at, so what it already
    /// holds, such as the phone just paired, is theirs and stays with it.
    @discardableResult
    func signIn() async -> SignedIn {
        guard let runtime, let selected, !signingIn else { return .cancelled }
        signingIn = true
        signInCode = nil
        problem = nil
        defer {
            signingIn = false
            signInCode = nil
        }
        let outcome = await runtime.signIn(
            profile: selected, cloudUrl: Self.cloudURL?.absoluteString
        ) { [weak self] code in
            self?.signInCode = code
            let link = code.verificationUriComplete.isEmpty
                ? code.verificationUri
                : code.verificationUriComplete
            if let url = URL(string: link) {
                NSWorkspace.shared.open(url)
            }
        }
        switch outcome {
        case .success:
            return .signedIn
        case .failure(let error) where error.description == "cancelled":
            return .cancelled
        case .failure(let error):
            return .failed(error.description)
        }
    }

    /// Cancels any in-flight device-flow sign-in, closing the daemon stream
    /// so polling stops immediately.
    func cancelSignIn() {
        signInCode = nil
        runtime?.cancelSignIn()
    }

    /// Signs in from the main window or Settings, where a failure is said
    /// on the window.
    func signInFromMenu() async {
        if case .failed(let why) = await signIn() { problem = why }
    }

    /// How often the app looks for a newer version of itself, as often as
    /// amux's supervisor looks for one of amux.
    private static let updateInterval: Duration = .seconds(60 * 60)

    /// Looks for a newer app now and every hour after, while there is
    /// nothing staged. An app that could not replace its own bundle (opened
    /// from its disk image, or moved by Gatekeeper's App Translocation)
    /// looks for none.
    private func checkForUpdates() {
        guard checking == nil, Self.replaceable else { return }
        let check = UpdateCheck(config: Self.config, current: Self.version, dir: Self.updates.path)
        checking = Task { [weak self] in
            while !Task.isCancelled {
                do {
                    // Blocks for as long as a download takes, off the main
                    // actor.
                    let found = try await Task.detached {
                        Bridge.checkForUpdate(check)
                    }.value.get()
                    if let found {
                        Self.log.notice("update staged: \(found.version, privacy: .public)")
                        self?.update = found
                        self?.restartWhenIdle()
                        return
                    }
                } catch {
                    let reason = (error as? RuntimeFailure)?.description ?? String(describing: error)
                    Self.log.error("update check failed: \(reason, privacy: .public)")
                }
                try? await Task.sleep(for: Self.updateInterval)
            }
        }
    }

    /// Quits and opens the updated app once this one has gone, on the chat
    /// this one has open. `quietly`, it opens behind the app in front, as
    /// this one was.
    func restartToUpdate(quietly: Bool = false) {
        guard update != nil else { return }
        // The new app opens with the installation and account service this
        // one was given, so a checkout's app relaunches onto the checkout's
        // daemon rather than the default installation.
        let carried = ["AMUX_CONFIG", "AMUX_CLOUD"].compactMap { name in
            Self.environment(name).map { ["--env", "\(name)=\($0)"] }
        }.flatMap(\.self)
        let chat = place.agent.map { "\(Self.hex($0.host)):\(Self.hex($0.agent))" } ?? ""
        let resume = [
            "--env", "\(Self.resumeProfile)=\(selected ?? "")",
            "--env", "\(Self.resumeChat)=\(chat)",
        ] + (quietly ? ["-g"] : [])
        let relaunch = Process()
        relaunch.executableURL = URL(filePath: "/bin/sh")
        relaunch.arguments = [
            "-c",
            #"pid=$1; app=$2; shift 2; while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open "$@" "$app""#,
            "relaunch", String(ProcessInfo.processInfo.processIdentifier),
            Bundle.main.bundleURL.path,
        ] + carried + resume
        do {
            try relaunch.run()
        } catch {
            Self.log.error("relaunch failed: \(error.localizedDescription, privacy: .public)")
        }
        NSApplication.shared.terminate(nil)
    }

    /// Set by an app restarting into its update, for the new one: the open
    /// profile's id, and the open agent's device and id in hex joined by a
    /// colon, each empty for none. Best effort: a profile or agent the new
    /// app cannot find leaves it where it opens anyway.
    private static let resumeProfile = "AMUX_RESUME_PROFILE"
    private static let resumeChat = "AMUX_RESUME_CHAT"

    /// Where the restart that started this app left off, taken out of the
    /// environment so nothing the app starts (amux among them) inherits it.
    private static func takeResume() -> (profile: String, agent: AgentKey?)? {
        let profile = environment(resumeProfile)
        let chat = environment(resumeChat)
        unsetenv(resumeProfile)
        unsetenv(resumeChat)
        guard let profile else { return nil }
        let parts = chat?.split(separator: ":", omittingEmptySubsequences: false) ?? []
        guard parts.count == 2, let host = unhex(parts[0]), let agent = unhex(parts[1]) else {
            return (profile, nil)
        }
        return (profile, AgentKey(host: host, agent: agent))
    }

    private static func hex(_ bytes: [UInt8]) -> String {
        bytes.map { String(format: "%02x", $0) }.joined()
    }

    private static func unhex(_ text: Substring) -> [UInt8]? {
        guard !text.isEmpty, text.count.isMultiple(of: 2) else { return nil }
        var bytes: [UInt8] = []
        var at = text.startIndex
        while at < text.endIndex {
            let next = text.index(at, offsetBy: 2)
            guard let byte = UInt8(text[at..<next], radix: 16) else { return nil }
            bytes.append(byte)
            at = next
        }
        return bytes
    }

    /// Opens the chat to resume, once the profile it was in is open and
    /// knows its agent, a family's member as well as a head.
    private func resume() {
        guard let resuming, let agent = resuming.agent, selected == resuming.profile, row(agent) != nil else {
            return
        }
        self.resuming = nil
        show(agent, saying: nil)
    }

    /// Follows what idle restarting asks: the person's presses, clicks and
    /// scrolls in the app, the app coming to the front or going behind,
    /// and the screen locking.
    private func watchIdle() {
        guard !watchingIdle else { return }
        watchingIdle = true
        _ = NSEvent.addLocalMonitorForEvents(
            matching: [.keyDown, .leftMouseDown, .rightMouseDown, .otherMouseDown, .scrollWheel]
        ) { [weak self] event in
            MainActor.assumeIsolated {
                self?.idle.touch(at: .now)
                self?.resuming = nil
            }
            return event
        }
        let center = NotificationCenter.default
        _ = center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) {
            [weak self] _ in
            MainActor.assumeIsolated {
                self?.idle.front(true, at: .now)
                self?.lookAtChat()
                self?.editors = FolderApps.installed()
            }
        }
        _ = center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) {
            [weak self] _ in
            MainActor.assumeIsolated {
                self?.idle.front(false, at: .now)
                self?.lookAtChat()
            }
        }
        let screen = DistributedNotificationCenter.default()
        _ = screen.addObserver(forName: .init("com.apple.screenIsLocked"), object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.idle.lock(true, at: .now)
                self?.lookAtChat()
            }
        }
        _ = screen.addObserver(forName: .init("com.apple.screenIsUnlocked"), object: nil, queue: .main) {
            [weak self] _ in
            MainActor.assumeIsolated {
                self?.idle.lock(false, at: .now)
                self?.lookAtChat()
            }
        }
        for moved in [NSWindow.didBecomeMainNotification, NSWindow.didResignMainNotification] {
            _ = center.addObserver(forName: moved, object: nil, queue: .main) { [weak self] _ in
                // Once the window has finished changing.
                Task { @MainActor in self?.lookAtChat() }
            }
        }
        idle.front(NSApplication.shared.isActive, at: .now)
        lookAtChat()
    }

    /// Restarts into the staged update once the app has gone untouched
    /// long enough, out of the person's way (``IdleRestart``).
    private func restartWhenIdle() {
        Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                guard let self else { return }
                if self.idle.due(at: .now) {
                    Self.log.notice("restarting into the update, idle")
                    self.restartToUpdate(quietly: !self.idle.active)
                    return
                }
            }
        }
    }

    /// Saves what is written to a new agent as it stands. Called as the app
    /// quits.
    func keepDraft() { draft?.save() }

    /// Puts the staged app in place of this one, which keeps running from
    /// the files it has open until it exits. Called as the app quits.
    func applyUpdate() {
        guard let update else { return }
        do {
            _ = try FileManager.default.replaceItemAt(
                Bundle.main.bundleURL, withItemAt: URL(filePath: update.app))
            Self.log.notice("updated to \(update.version, privacy: .public)")
        } catch {
            Self.log.error("update failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// The running app's version, as its bundle carries it.
    private static var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
    }

    /// Where what is written to new agents is kept, a folder a profile:
    /// beside the config of an installation `AMUX_CONFIG` names, so a
    /// checkout's or a test's stays apart from the person's own.
    private static var drafts: URL {
        guard let config else { return URL.applicationSupportDirectory.appending(path: "sh.amux.desktop/New Agent") }
        return URL(filePath: config).deletingLastPathComponent().appending(path: "mac-new-agent")
    }

    /// Where the app's own crashes wait for a profile to open.
    private static var crashFolder: URL {
        guard let config else { return URL.applicationSupportDirectory.appending(path: "sh.amux.desktop/Crashes") }
        return URL(filePath: config).deletingLastPathComponent().appending(path: "mac-crashes")
    }

    /// Where updates are staged.
    private static var updates: URL {
        URL.applicationSupportDirectory.appending(path: "sh.amux.desktop/Updates")
    }

    /// Whether this app can replace its own bundle.
    private static var replaceable: Bool {
        let bundle = Bundle.main.bundleURL
        return !bundle.path.contains("/AppTranslocation/")
            && FileManager.default.isWritableFile(atPath: bundle.deletingLastPathComponent().path)
    }

    /// Signs the profile on screen out; it stays tied to its account.
    func signOut() async {
        guard let runtime, let selected else { return }
        if case .failure(let error) = await runtime.signOut(profile: selected) {
            problem = error.description
        }
    }
}
