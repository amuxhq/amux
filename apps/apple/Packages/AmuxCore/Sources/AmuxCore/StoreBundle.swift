import AmuxPreview
import AmuxValues
import AmuxWords
import Foundation
import Observation

/// A chat session a bundle holds open: the profile's, or one a test hands in.
public protocol OpenChat: ChatSource {
    var id: UInt64 { get }
    func close()
}

extension Chat: OpenChat {}

/// Everything one account's screens draw, over the profile that serves it.
///
/// The fleet opens whole when the profile attaches, and the profile hands
/// over what moved in it and in each open chat as deltas, which the bundle
/// applies to the store or the chat model that draws them. Acts go to the
/// profile and their answers land in the store the screen draws.
@MainActor
@Observable
public final class StoreBundle {
    public let account: AccountId
    public let fleet: FleetStore
    public let hosts: HostsStore
    public let pairing: PairingStore
    public let newAgent: NewAgentStore
    /// What is left of the provider accounts, and what the agents used.
    public let usage: UsageStore
    /// The account offered across a pairing, either way round.
    public let offers: SignInOffers
    /// How many times the fleet moved, for a driver waiting on it.
    public private(set) var applied = 0
    /// The launch's reconciliation is marked once: the first read in which
    /// every trusted host was current.
    @ObservationIgnored private var markedReconciled = false

    /// The profile serving this account, while it is on screen.
    @ObservationIgnored public private(set) var profile: Profile?
    /// The profile's previews: each workspace's web data and proxy.
    @ObservationIgnored public private(set) var previews: Previews?
    /// Previews' web data no workspace keeps was removed once this
    /// profile's fleet had loaded.
    @ObservationIgnored private var pruned = false
    /// Open chats by the id the profile's deltas name them with.
    @ObservationIgnored private var chats: [UInt64: (chat: OpenChat, moved: @MainActor (ChatDelta) -> Void)] = [:]
    /// The chat sessions held open, by agent: every chat a page shows,
    /// chats viewed within the retention, and a chat a push is bringing
    /// current. A chat still opening has its model and no session yet.
    @ObservationIgnored private var models: [AgentKey: (chat: OpenChat?, model: ChatModel)] = [:]
    /// The agents whose chat a page shows.
    @ObservationIgnored private var shown: Set<AgentKey> = []
    /// The agents whose chat a push is bringing current.
    @ObservationIgnored private var warming: Set<AgentKey> = []
    /// When a page last stopped showing each chat.
    @ObservationIgnored private var viewed: [AgentKey: Date] = [:]
    /// How long a chat nobody shows stays open after it was last viewed.
    @ObservationIgnored public let sessionRetention: Duration
    /// Opens a session; the profile's unless a test hands one in.
    @ObservationIgnored private let opener: (@MainActor (AgentKey) throws(RuntimeFailure) -> OpenChat)?
    /// Acts on an agent; the profile's unless a test hands one in.
    @ObservationIgnored private let acting: (@MainActor (AgentAct, AgentKey) async -> Result<Nothing, RuntimeFailure>)?
    /// Opens a look through a device's files; the profile's unless a test
    /// hands one in.
    @ObservationIgnored private let looking: (@MainActor (FilesPlace, @escaping @MainActor (FilesDelta) -> Void) -> FilesSource)?
    /// The looks something still shows, so two pages of one agent's files
    /// share one.
    @ObservationIgnored private var looks: [FilesPlace: Shown<FilesModel>] = [:]
    /// Says what deleting an agent does to its workspace; the profile's
    /// unless a test hands one in.
    @ObservationIgnored private let warning: (@MainActor (AgentKey) async -> Result<DeleteWarning?, RuntimeFailure>)?
    @ObservationIgnored public let now: @MainActor () -> Date
    /// Whether the app keeps an agent's chat open though no page shows it,
    /// as the Mac does while its tool window has tabs.
    @ObservationIgnored public var keeps: (@MainActor (AgentKey) -> Bool)?
    /// Told how many machines this account has paired and how many of its
    /// agents need the person, each time the fleet moves.
    @ObservationIgnored public var saw: (@MainActor (_ hosts: Int, _ attention: Int) -> Void)?
    /// Told whenever the fleet moves while this profile trusts a machine.
    @ObservationIgnored public var trusts: (@MainActor () -> Void)?
    /// Follows the pairing this person started; ending it withdraws the ask.
    @ObservationIgnored private var asking: Task<Void, Never>?
    /// What moved in the fleet while the launch's first frame was going up,
    /// applied once it is up.
    @ObservationIgnored private var held: FleetDelta?
    /// The chat the person has in front of them.
    @ObservationIgnored private var front: AgentKey?
    /// The held delta being applied after the first frame, so a test can
    /// wait for it to land rather than guess when the next turn comes.
    @ObservationIgnored private(set) var applyingHeld: Task<Void, Never>?
    /// How long what moved waits for the launch's first frame at most.
    public static let firstFrameHold: Duration = .milliseconds(250)
    /// A chooser lists every device's folders together.
    @ObservationIgnored private var listsEveryFolder = false
    /// Home's sections and the hosts as the fleet last stood.
    @ObservationIgnored private var listed: (view: FleetView, hosts: [HostView])?

    public init(
        account: AccountId, clock: @escaping @MainActor () -> Date = { Date() },
        sessionRetention: Duration = StoreBundle.sessionRetention,
        opener: (@MainActor (AgentKey) throws(RuntimeFailure) -> OpenChat)? = nil,
        acting: (@MainActor (AgentAct, AgentKey) async -> Result<Nothing, RuntimeFailure>)? = nil,
        warning: (@MainActor (AgentKey) async -> Result<DeleteWarning?, RuntimeFailure>)? = nil,
        looking: (@MainActor (FilesPlace, @escaping @MainActor (FilesDelta) -> Void) -> FilesSource)? = nil
    ) {
        self.account = account
        self.now = clock
        self.sessionRetention = sessionRetention
        self.opener = opener
        self.acting = acting
        self.warning = warning
        self.looking = looking
        self.fleet = FleetStore(now: clock())
        self.hosts = HostsStore(clock: clock)
        self.pairing = PairingStore()
        self.newAgent = NewAgentStore()
        self.usage = UsageStore()
        self.offers = SignInOffers()
        hosts.dialling = { [weak self] connecting in
            self?.profile?.dialling(connecting.map(\.bytes))
        }
        // Applied after the refresh that put the frame up, not inside it.
        fleet.presented = { [weak self] in
            guard let self, self.held != nil else { return }
            self.applyingHeld = Task { [weak self] in
                guard let self, let held = self.held else { return }
                self.held = nil
                self.apply(held)
            }
        }
    }

    /// Starts drawing from a profile, opening its fleet whole, or stops
    /// when it is gone.
    public func attach(_ profile: Profile?) {
        if profile == nil { leavePairing() }
        self.profile = profile
        usage.attach(profile)
        pruned = false
        previews = profile.map { profile in
            Previews(profile: profile, account: account.value) { [weak self] host in
                #if os(macOS)
                    self?.hosts.local?.hostId == host ? .agentsDevice : .blocked
                #else
                    // Nothing of the developer's listens on a phone.
                    .thisDevice
                #endif
            }
        }
        guard let profile else { return }
        if let front { profile.setFront(front) }
        // A profile opened afresh holds no machines as being dialled.
        if !hosts.connecting.isEmpty {
            profile.dialling(hosts.connecting.map(\.bytes))
        }
        guard case .success(let opening) = profile.fleetOpening()
        else { return }
        apply(opening)
    }

    /// What moved in the profile: its fleet, or one of its chats.
    public func moved(_ moved: Moved) {
        switch moved {
        case .fleet(let delta):
            // The runtime moves the fleet as soon as it opens, for its
            // agents' sessions starting; the second lines they bring arrive
            // a moment after the remembered rows. Applied before the launch's
            // first frame is on screen, they lay the rows out again inside
            // it, so they wait for that frame, and not for long. What moves
            // while the held delta waits to be applied joins it, newest
            // last, rather than going up ahead of the older one.
            guard fleet.presenting || held != nil else {
                apply(delta)
                return
            }
            if held == nil {
                Task { [weak self] in
                    try? await Task.sleep(for: Self.firstFrameHold)
                    self?.fleet.finishPresenting()
                }
            }
            held = FleetDelta(view: delta.view ?? held?.view, hosts: delta.hosts ?? held?.hosts)
        case .chat(let delta):
            chats[delta.chat]?.moved(delta)
        case .signInOffers(let listed):
            offers.listed(listed)
        case .onboarding:
            // The phone sets up on its own, and does not follow it.
            break
        }
    }

    private func apply(_ delta: FleetDelta) {
        guard let view = delta.view ?? listed?.view, let views = delta.hosts ?? listed?.hosts
        else { return }
        listed = (view, views)
        fleet.show(view, hosts: views)
        if !pruned, fleet.loaded, let previews {
            pruned = true
            Task { await previews.prune() }
        }
        if delta.hosts != nil {
            hosts.show(views)
            sawDevices()
            usage.read()
            if !hosts.hosts.isEmpty { trusts?() }
            if !markedReconciled {
                if !hosts.hosts.isEmpty, hosts.hosts.allSatisfy(\.current) {
                    markedReconciled = true
                    Signposts.emitWhenPresented(.reconciled)
                }
            }
        }
        newAgent.remember(fleet.rows)
        if let machine = newAgent.machine {
            newAgent.machineOffers(hosts.host(machine)?.providers ?? [])
            askOffers(on: machine)
            // The host's entry carries its folders: a pin, or an agent made
            // somewhere new, moves them.
            if delta.hosts != nil, !listsEveryFolder {
                listDirectories(on: machine, quietly: true)
            }
        }
        if delta.hosts != nil, listsEveryFolder { listEveryFolder() }
        saw?(fleet.machines.count, fleet.needYou)
        applied += 1
        keepSessions()
        if delta.hosts != nil, hosts.rosterBehind { Task { await refreshRoster() } }
    }

    /// The account and its relay link, as the profile list carries them.
    public func show(account: AccountView) {
        hosts.show(account)
        fleet.relay(account.relay)
    }

    /// Reads this phone's identity and the machines it trusts again.
    public func refreshRoster() async {
        guard let profile, case .success(let roster) = await profile.roster()
        else { return }
        hosts.show(roster)
    }

    /// The person has `agent`'s chat in front of them, or none: on screen,
    /// in the app they are using.
    public func lookAt(_ agent: AgentKey?) {
        guard agent != front else { return }
        front = agent
        profile?.setFront(agent)
    }

    /// Narrows the list to what `filter` keeps.
    public func filterFleet(_ filter: FleetFilter) {
        fleet.filter = filter
        profile?.filter(filter)
    }

    // MARK: - Chats

    /// A viewed chat stays open this long after its page leaves: long
    /// enough that going back to it is instant, short enough that the
    /// sessions a phone holds follow what the person is looking at.
    public static let sessionRetention: Duration = .seconds(300)

    /// Opens an agent's chat and routes what moves in it to `moved`.
    public func openChat(
        _ agent: AgentKey, moved: @escaping @MainActor (ChatDelta) -> Void
    ) throws(RuntimeFailure) -> OpenChat {
        let chat: OpenChat
        if let opener {
            chat = try opener(agent)
        } else {
            guard let profile else { throw RuntimeFailure("nothing is running for this account") }
            chat = try profile.openChat(agent)
        }
        chats[chat.id] = (chat, moved)
        return chat
    }

    public func closeChat(_ chat: OpenChat) {
        chats.removeValue(forKey: chat.id)
        chat.close()
    }

    /// The chat these stores already hold for `agent`, as a new agent's is
    /// from the press: a page draws it from its first frame.
    public func heldChat(_ agent: AgentKey) -> ChatModel? {
        models[agent]?.model
    }

    /// The chat a page shows, opened the first time it is asked for and kept
    /// while a page shows it: a child's chat pushed on top keeps the
    /// parent's draft and place.
    public func chat(_ agent: AgentKey) throws(RuntimeFailure) -> ChatModel {
        shown.insert(agent)
        return try model(agent)
    }

    /// The model at once, its chat opened away from the main actor: opening
    /// waits on the core queue, and a page draws the model straight away
    /// and fills as the opening lands. A test's opener opens in place.
    private func model(_ agent: AgentKey) throws(RuntimeFailure) -> ChatModel {
        if let open = models[agent] { return open.model }
        if opener != nil {
            let chat = try openChat(agent) { [weak self] in self?.models[agent]?.model.apply($0) }
            let model = ChatModel(source: chat, openingInBackground: true)
            hold(chat, model, for: agent)
            return model
        }
        guard profile != nil else { throw RuntimeFailure("nothing is running for this account") }
        let model = ChatModel()
        models[agent] = (nil, model)
        connect(model, to: agent)
        return model
    }

    /// Opens `agent`'s chat away from the main actor and hands it to
    /// `model`, which a page may already draw.
    private func connect(_ model: ChatModel, to agent: AgentKey) {
        if opener != nil {
            do throws(RuntimeFailure) {
                let chat = try openChat(agent) { [weak self] in self?.models[agent]?.model.apply($0) }
                hold(chat, model, for: agent)
                model.connect(chat)
            } catch {
                model.failedToOpen(error)
            }
            return
        }
        guard let profile else { return }
        Task { [weak self] in
            let opened = await Task.detached { () -> Result<Chat, RuntimeFailure> in
                do throws(RuntimeFailure) {
                    return .success(try profile.openChat(agent))
                } catch {
                    return .failure(error)
                }
            }.value
            switch opened {
            case .success(let chat):
                // Left and closed while it opened: nobody draws it.
                guard let self, self.models[agent]?.model === model else {
                    chat.close()
                    return
                }
                self.chats[chat.id] = (chat, { [weak self] in self?.models[agent]?.model.apply($0) })
                self.hold(chat, model, for: agent)
                model.connect(chat)
            case .failure(let failure):
                model.failedToOpen(failure)
            }
        }
    }

    private func hold(_ chat: OpenChat, _ model: ChatModel, for agent: AgentKey) {
        if let kept = chat.keptDraft() { model.reopen(kept) }
        model.keeping = { chat.keep($0) }
        models[agent] = (chat, model)
    }

    /// Whether a session is open on an agent's chat, shown or not.
    public func holds(_ agent: AgentKey) -> Bool { models[agent] != nil }

    /// The page showing this chat is gone. The session stays for the
    /// retention, so coming back to it is instant, then closes.
    public func leave(_ agent: AgentKey) {
        shown.remove(agent)
        viewed[agent] = now()
        Task { [weak self, retention = sessionRetention] in
            try? await Task.sleep(for: retention)
            self?.keepSessions()
        }
    }

    /// Which chat sessions exist, after every move of the fleet. A shown
    /// chat keeps its own; a chat viewed within the retention keeps its
    /// own; a chat a push is bringing current keeps its own until it is; and
    /// one the app says it keeps does, until it no longer says so;
    /// nothing else is opened or kept, not even for an agent that
    /// needs the person, because the runtime keeps every listed agent's
    /// rows current without a session and a chat opens from those rows.
    func keepSessions() {
        let at = now()
        let retention = Double(sessionRetention.components.seconds)
            + Double(sessionRetention.components.attoseconds) / 1e18
        for (agent, open) in models
        where !shown.contains(agent) && !warming.contains(agent) {
            if let last = viewed[agent], at.timeIntervalSince(last) < retention { continue }
            if keeps?(agent) == true { continue }
            models.removeValue(forKey: agent)
            viewed.removeValue(forKey: agent)
            if let chat = open.chat { closeChat(chat) }
        }
    }

    /// Brings one agent's chat current, for a push that woke the app in the
    /// background: the ordinary open, which asks the agent's host for what
    /// this phone missed, then a wait for it to catch up. Nothing else is
    /// brought current. Afterwards the chat is kept or closed like any
    /// other; its rows stay in the store, so tapping the notification opens
    /// it at once.
    @discardableResult
    public func warm(_ agent: AgentKey, within limit: Duration = .seconds(25)) async -> Bool {
        guard let model = try? model(agent) else { return false }
        // Every move of the fleet asks which sessions to keep; the one
        // catching up must survive them until it is current.
        warming.insert(agent)
        let deadline = ContinuousClock.now + limit
        while model.frame?.caughtUp != true, ContinuousClock.now < deadline {
            try? await Task.sleep(for: .milliseconds(100))
        }
        let current = model.frame?.caughtUp == true
        warming.remove(agent)
        keepSessions()
        return current
    }

    /// Closes every chat, before the profile under them closes.
    public func closeChats() {
        for open in chats.values { open.chat.close() }
        chats.removeAll()
        models.removeAll()
        shown.removeAll()
        viewed.removeAll()
    }

    // MARK: - Files

    /// A look through the files at `place`, shared by everything that shows
    /// them and open while something does; nil while nothing runs for this
    /// account.
    public func files(_ place: FilesPlace) -> FilesModel? {
        if let shown = looks[place]?.value { return shown }
        looks = looks.filter { $0.value.value != nil }
        let heard = Shown<FilesModel>(nil)
        let source: FilesSource
        if let looking {
            source = looking(place) { heard.value?.apply($0) }
        } else {
            guard let profile else { return nil }
            source = switch place {
            case .agent(let agent):
                profile.files(hostId: agent.host, agent: agent) { heard.value?.apply($0) }
            case .device(let host):
                profile.files(hostId: host.bytes, agent: nil) { heard.value?.apply($0) }
            }
        }
        let model = FilesModel(source: source)
        heard.value = model
        looks[place] = Shown(model)
        return model
    }

    // MARK: - Pairing

    /// Asks a device on the list to pair.
    @discardableResult
    public func pair(_ host: HostId) -> Bool {
        ask(.device(host.bytes), named: hosts.known(host)?.name)
    }

    /// Takes up the link a device's code holds, which says which device.
    @discardableResult
    public func pair(link: String, named device: String? = nil) -> Bool {
        ask(.link(link), named: device)
    }

    private func ask(_ target: PairTarget, named device: String?) -> Bool {
        guard let profile else { return false }
        asking?.cancel()
        pairing.ask(target, named: device)
        asking = Task {
            for await progress in profile.pair(target) {
                guard !Task.isCancelled else { return }
                pairing.moved(progress)
                if case .paired(let device) = progress {
                    if let host = HostId(bytes: device.hostId) { offers.paired(host) }
                    await refreshRoster()
                }
            }
        }
        return true
    }

    /// The person said yes to the device, and with `introduce` to pairing it
    /// with their other devices too. What it comes to arrives with the ask.
    public func agreeToPair(introduce: Bool) {
        guard let profile, let token = pairing.agree(introduce: introduce) else { return }
        Task {
            _ = await profile.runtime.answerAsk(profile: profile.id, token: token, .pair(introduce: introduce))
        }
    }

    /// Leaves the pairing, withdrawing an ask still waiting.
    public func leavePairing() {
        asking?.cancel()
        asking = nil
        pairing.leave()
    }

    // MARK: - Offering the account across a pairing

    /// Answers a paired machine's offer of its account: accepting signs
    /// this profile in to it, and the profile list moving puts the account
    /// on screen; declining ends the offer there too.
    public func answer(_ offer: SignInOfferView, accept: Bool) {
        guard let profile, offers.answering == nil else { return }
        offers.answers(offer.hostId)
        Task {
            let outcome = await profile.answerSignInOffer(
                SignInAnswer(hostId: offer.hostId, accept: accept))
            offers.answered(outcome, from: offer.hostId)
        }
    }

    /// Offers a machine just paired this phone's account, as the person
    /// here consented.
    public func offerAccount(to host: HostView) {
        guard let profile, let id = host.id, offers.answering == nil else { return }
        offers.answers(host.hostId)
        Task {
            offers.offered(await profile.offerSignIn(hostId: id.bytes), to: id)
        }
    }

    // MARK: - The device list

    /// Stops trusting a device, and with `othersToo` has the person's other
    /// devices forget it as each is next connected. Its row leaves the list when the profile
    /// says so; what went wrong comes back to be said, since a person who
    /// unpairs a lost phone has to know whether it worked.
    public func unpair(_ host: HostId, othersToo: Bool) async -> RuntimeFailure? {
        guard let profile else { return RuntimeFailure(Bridge.stoppedReason) }
        let outcome = await profile.unpair(hostId: host.bytes, othersToo: othersToo)
        await refreshRoster()
        if case .failure(let why) = outcome { return why }
        return nil
    }

    /// Keeps a device nobody paired out of what is offered, or offers it
    /// again.
    public func ignore(_ host: HostId, _ ignored: Bool = true) {
        guard let profile else { return }
        Task { _ = await profile.setIgnored(hostId: host.bytes, ignored) }
    }

    /// The list came in front of somebody, or left: while it is, nothing on
    /// it is new.
    public func lookAtDevices(_ looking: Bool) {
        hosts.look(looking)
        sawDevices()
    }

    private func sawDevices() {
        guard let profile, hosts.looking, hosts.anyNew else { return }
        Task { _ = await profile.devicesSeen() }
    }

    // MARK: - Starting an agent

    public func startNewAgent(on host: HostId?) {
        newAgent.open(on: host)
        newAgent.remember(fleet.rows)
        guard let host else { return }
        newAgent.machineOffers(hosts.host(host)?.providers ?? [])
        listDirectories(on: host)
        askOffers(on: host)
    }

    public func point(at host: HostId) {
        guard newAgent.machine != host else { return }
        newAgent.point(at: host)
        newAgent.machineOffers(hosts.host(host)?.providers ?? [])
        listDirectories(on: host, quietly: newAgent.listing != .none)
        askOffers(on: host)
    }

    /// New Agent is back in front of the person, as they left it: what its
    /// host offers to run is asked again, since it stays open for days.
    public func refreshNewAgent() {
        guard let host = newAgent.machine else { return }
        askOffers(on: host, again: true)
    }

    /// Asks the host what each agent it lists offers there, for the
    /// screen's model, effort, permission and mode choices: each once, as
    /// the host lists it.
    private func askOffers(on host: HostId, again: Bool = false) {
        for provider in again ? newAgent.agents.map(\.provider) : newAgent.unasked {
            let asked = newAgent.askingOffer(for: provider)
            guard let profile else {
                newAgent.offered(
                    .failure(RuntimeFailure("nothing is running")), for: provider, asked: asked)
                continue
            }
            Task {
                let offered = await profile.hostCatalogue(hostId: host.bytes, provider: provider)
                newAgent.offered(offered, for: provider, asked: asked)
            }
        }
    }

    /// Pins a folder among the chosen host's repositories, or `host`'s, or
    /// unpins it.
    public func pin(_ directory: Directory, _ on: Bool, at host: HostId? = nil) {
        guard let host = host ?? newAgent.machine, let profile else { return }
        newAgent.pinned(directory, on, at: host)
        Task { took(await profile.pinFolder(hostId: host.bytes, path: directory.path, pinned: on), on: host) }
    }

    /// Takes a folder off the recent ones of the chosen host, or `host`,
    /// until an agent starts there again.
    public func remove(_ directory: Directory, at host: HostId? = nil) {
        guard let host = host ?? newAgent.machine, let profile else { return }
        newAgent.removed(directory, at: host)
        Task { took(await profile.removeFolder(hostId: host.bytes, path: directory.path), on: host) }
    }

    /// A change to the host's folders, drawn before the host made it: one it
    /// refused says why, and the host's own list comes back.
    private func took(_ change: Result<Nothing, RuntimeFailure>, on host: HostId) {
        guard case .failure(let failure) = change else { return }
        newAgent.foldersRefused(failure.description)
        listDirectories(on: host, quietly: true)
    }

    /// Lists the folders of every device, for a chooser that offers them
    /// together, and keeps them listed as the devices' entries move.
    public func listEveryFolder() {
        listsEveryFolder = true
        for host in [hosts.local].compactMap({ $0 }) + hosts.hosts {
            guard let id = host.id else { continue }
            listDirectories(on: id, quietly: true)
        }
    }

    /// Lists the host's folders. Quietly keeps what is shown until the
    /// answer, for a list moved under a chooser already open.
    private func listDirectories(on host: HostId, quietly: Bool = false) {
        let asked = newAgent.asking(host, quietly: quietly)
        guard let profile else {
            newAgent.listed(.failure(RuntimeFailure("nothing is running")), asked: asked)
            return
        }
        Task {
            let listed = await profile.directories(
                hostId: host.bytes, query: "", limit: NewAgentStore.limit)
            newAgent.listed(listed, asked: asked)
        }
    }

    /// Starts the agent New Agent describes, with `first` as its first
    /// message and `files` the bytes of the photos and files in it, by
    /// hash. The message goes with the agent from here, whatever becomes of
    /// the screen that wrote it: what of it cannot go comes back in the
    /// agent's chat, as any message the agent refused does.
    ///
    /// The agent's chat is open on the key answered, its first message
    /// drawn as sent while the host makes the agent. An agent the host
    /// refuses loses its chat, and the New Agent store says why
    /// (`NewAgentStore.refused`).
    @discardableResult
    public func startAgent(first: Draft? = nil, files: [[UInt8]: Data] = [:]) -> AgentKey? {
        guard var request = newAgent.request, let profile else { return nil }
        if let first = first?.trimmed, !first.isBlank {
            request.first = first
            request.files = (first.attachments ?? []).compactMap { attachment in
                guard let blob = attachment.blob, let bytes = files[blob.hash] else { return nil }
                return HeldFile(hash: blob.hash, bytes: bytes)
            }
        }
        let agent: AgentKey
        do throws(RuntimeFailure) {
            agent = try profile.startAgent(request)
        } catch {
            newAgent.notStarted(error.description)
            return nil
        }
        newAgent.starts(agent)
        // Opened in place, unlike another chat: it holds the first message
        // and nothing else, and draws it from its first frame. Kept as one
        // just viewed is until its page shows it.
        if let chat = try? openChat(agent, moved: { [weak self] in self?.models[agent]?.model.apply($0) }) {
            hold(chat, ChatModel(source: chat), for: agent)
            viewed[agent] = now()
        }
        Task { await hear(startOf: agent, asked: request, from: profile) }
        return agent
    }

    /// Waits for the host's answer to the start of `agent`. One whose answer
    /// was lost keeps its chat, which says so. One the host refused
    /// has no chat, and the New Agent store holds what was asked for.
    private func hear(startOf agent: AgentKey, asked: NewAgent, from profile: Profile) async {
        let refused: RefusedStart
        switch await profile.startAnswer(agent) {
        case .success(.started): return
        case .success(.refused(_, let reason, let asked)):
            refused = RefusedStart(agent: agent, reason: reason, asked: asked)
        // The runtime stopped before the host answered.
        case .failure(let failure):
            refused = RefusedStart(agent: agent, reason: failure.description, asked: asked)
        }
        if let chat = models.removeValue(forKey: agent)?.chat { closeChat(chat) }
        newAgent.refuse(refused)
    }

    /// New Agent as a start its host refused described it, for the person
    /// to change and start again: its host, folder, agent and choices, and
    /// why it was refused.
    public func bringBack(_ refused: RefusedStart) {
        if let host = HostId(bytes: refused.asked.hostId) { point(at: host) }
        newAgent.bringBack(refused)
    }

    /// New Agent as `asked` describes it: where and with what it was left.
    public func restore(_ asked: NewAgent) {
        if let host = HostId(bytes: asked.hostId) { point(at: host) }
        newAgent.restore(asked)
    }

    // MARK: - Agents

    public func rename(_ name: String, of agent: AgentKey) async -> Result<Nothing, RuntimeFailure> {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let profile else {
            return .failure(RuntimeFailure("a name cannot be empty"))
        }
        return await profile.agentAct(agent: agent, act: .rename(trimmed))
    }

    /// Files an agent as done with, stopping it when live. One whose host
    /// cannot be reached is held, and goes when the host is back.
    public func close(_ agent: AgentKey) async -> Result<Nothing, RuntimeFailure> {
        await act(.close, on: agent)
    }

    /// Takes back a close held while the agent's host could not be reached.
    public func cancelClose(_ agent: AgentKey) async -> Result<Nothing, RuntimeFailure> {
        await act(.cancelClose, on: agent)
    }

    /// Keeps an agent with no parent at the top of home.
    public func pin(_ agent: AgentKey) async -> Result<Nothing, RuntimeFailure> {
        await act(.pin, on: agent)
    }

    /// Files an agent back as open: its pin taken away, or reopened
    /// without resuming it.
    public func unfile(_ agent: AgentKey) async -> Result<Nothing, RuntimeFailure> {
        await act(.unfile, on: agent)
    }

    /// Deletes an agent. Its draft goes with it: the daemon forgets it, and
    /// nothing typed into its chat while the page leaves is kept.
    ///
    /// A workspace that goes with the agent keeps its uncommitted changes on
    /// disk unless `discardingChanges`, which only a confirmation that named
    /// those changes asks for.
    public func delete(_ agent: AgentKey, discardingChanges: Bool = false) async -> Result<Nothing, RuntimeFailure> {
        let outcome = await act(discardingChanges ? .deleteDiscardingChanges : .delete, on: agent)
        if case .success = outcome {
            models[agent]?.model.keeping = nil
        }
        return outcome
    }

    /// What settling an agent costs, by the fleet's shared rule; nil when
    /// nothing is running or the fleet does not hold it.
    public func settleWarning(_ agent: AgentKey) -> SettleWarning? {
        profile?.settleWarning(agent)
    }

    /// What deleting an agent does to its workspace, for its confirmation
    /// to say before anyone agrees to it: nil when the workspace stays. It
    /// may wait on the agent's host, which alone knows what an agent with no
    /// process left uncommitted.
    public func deleteWarning(_ agent: AgentKey) async -> Result<DeleteWarning?, RuntimeFailure> {
        if let warning { return await warning(agent) }
        guard let profile else { return .failure(RuntimeFailure("nothing is running")) }
        return await profile.deleteWarning(agent)
    }

    private func act(_ act: AgentAct, on agent: AgentKey) async -> Result<Nothing, RuntimeFailure> {
        if let acting { return await acting(act, agent) }
        guard let profile else { return .failure(RuntimeFailure("nothing is running")) }
        return await profile.agentAct(agent: agent, act: act)
    }

    // MARK: - Diagnostics

    /// Writes a dump of this account's profile and answers its directory.
    public func dump(reason: String) async -> Result<URL, RuntimeFailure> {
        guard let profile else { return .failure(RuntimeFailure("nothing is running")) }
        return await profile.dump(reason: reason).map { URL(fileURLWithPath: $0) }
    }
}

/// Whose files are looked through: an agent's folder, with its changes
/// marked, or a device's own.
public enum FilesPlace: Hashable, Sendable {
    case agent(AgentKey)
    case device(HostId)
}

/// Something held for as long as somebody else holds it.
@MainActor
private final class Shown<Value: AnyObject> {
    weak var value: Value?
    init(_ value: Value?) { self.value = value }
}
