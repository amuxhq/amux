import AmuxValues
import Foundation
import Observation

/// Starting an agent: which host, where on it, what it is called, which
/// agent it is and what that agent runs with. One screen; every choice is
/// held here and reset each time the screen opens. The agents offered are
/// the ones the chosen host lists, named as it names them, a person's own
/// among them; the models, efforts, permissions and modes offered are what
/// the host says the chosen one offers. Nothing chosen means the host's own
/// default, else the agent's.
@MainActor
@Observable
public final class NewAgentStore {
    /// What the chosen host said a provider offers.
    public enum Offer: Equatable, Sendable {
        case asking
        case offered(Catalogue)
        /// The host could not say; the agent starts on the host's defaults.
        case unavailable
    }

    public enum Listing: Equatable, Sendable {
        case none
        case asking
        case ready
        /// The host could not be asked; only the fleet's own directories and
        /// a typed path are offered.
        case unavailable
    }

    /// How many directories a host is asked for; a list that comes back
    /// this long may have more, so a search asks the host again.
    public static let limit: UInt32 = 200

    /// The folders a host offers to start an agent in.
    public struct Folders: Equatable, Sendable {
        public fileprivate(set) var listing = Listing.none
        /// The folders the host's person chose as repositories, in their order.
        public fileprivate(set) var repositories: [Directory] = []
        /// Where agents on the host worked lately, newest first.
        public fileprivate(set) var recent: [Directory] = []
        /// Where Claude Code and Codex ran on the host lately, outside amux.
        public fileprivate(set) var history: [Directory] = []
        fileprivate var capped = false

        public init() {}
    }

    public private(set) var machine: HostId?
    /// What each host asked so far offers: the chosen one, and the others
    /// where one screen lists the folders of all of them.
    public private(set) var folders: [HostId: Folders] = [:]
    private var here: Folders { machine.flatMap { folders[$0] } ?? Folders() }
    public var listing: Listing { here.listing }
    public var repositories: [Directory] { here.repositories }
    public var recent: [Directory] { here.recent }
    public var history: [Directory] { here.history }
    public var capped: Bool { here.capped }
    /// The agents the chosen host offers, in its order; empty until it has
    /// said.
    public private(set) var agents: [HostProvider] = []
    public private(set) var directory = ""
    public var query = ""
    public var typed = ""
    public var browsing = false
    /// The chosen agent's id; nil while the host lists none.
    public private(set) var provider: String?
    /// What the chosen host offers, per agent id, once asked.
    public private(set) var offers: [String: Offer] = [:]
    /// The chosen model, effort, permission and mode, by their values in
    /// the host's catalogue; nil leaves each to the host.
    public private(set) var chosen = NewAgentChoices(model: nil, effort: nil, permission: nil, mode: nil)
    public var model: String? { chosen.model }
    public var effort: String? { chosen.effort }
    public var permission: String? { chosen.permission }
    public var mode: String? { chosen.mode }
    /// Start it in a worktree of its own, made from the folder's repository.
    public var newWorktree = false
    public private(set) var typedName: String?
    /// The agent this page's press started. Its chat opens as it is sent
    /// and the page goes; a second press while it is going starts nothing.
    private var sent: AgentKey?
    public var starting: Bool { sent != nil }
    public private(set) var failure: String?
    /// The start its host last refused, for the app to bring back. Another
    /// may be on its way: a phone's sheet goes as the person sends, and
    /// they may start a second agent before the host answers the first.
    public private(set) var refused: RefusedStart?

    /// Where the fleet's agents on each host work, newest first: what the
    /// chooser offers when the host lists nothing of its own.
    @ObservationIgnored private var worked: [HostId: [Directory]] = [:]
    /// The last ask for each host's folders, by its number: an answer to an
    /// earlier one is dropped.
    @ObservationIgnored private var asked: [Int: HostId] = [:]
    @ObservationIgnored private var asks = 0
    /// Catalogue asks are numbered apart from directory listings, so asking
    /// both providers after a listing leaves the listing's answer current.
    @ObservationIgnored private var offerAsks = 0
    @ObservationIgnored private var offerAsked: [String: Int] = [:]
    /// Each provider's preview, with the catalogue ask it was built from: a
    /// picker reads a hovered provider's many times a draw, and building it
    /// crosses into the runtime. A newer ask's answer builds it again.
    @ObservationIgnored private var previews: [String: (ask: Int, view: SettingsView)] = [:]
    /// Whether the chosen machine could be reached when last told.
    @ObservationIgnored private var machineOnline: Bool?
    /// Whether the person has picked the agent since the screen opened, so
    /// the fleet arriving does not change it under them.
    @ObservationIgnored private var providerPicked = false
    /// The agent most recently at work in the fleet as the screen opened:
    /// the one to start with wherever the host offers it. It stands while
    /// the screen does, so another agent getting to work does not change
    /// what the person is about to start.
    @ObservationIgnored private var usual: String?

    public init() {}

    /// The chosen machine's reach as the host list says it now. A refusal
    /// given while the machine could not be reached goes once it can be:
    /// what it said is no longer so, and starting again is the next step.
    public func machineReached(_ online: Bool) {
        defer { machineOnline = online }
        if online, machineOnline == false, failure != nil { failure = nil }
    }

    public func open(on host: HostId?) {
        machine = host
        machineOnline = nil
        folders = [:]
        agents = []
        directory = ""
        query = ""
        typed = ""
        typedName = nil
        browsing = false
        provider = nil
        providerPicked = false
        usual = nil
        offers = [:]
        offerAsked = [:]
        startAfresh()
        newWorktree = false
        sent = nil
        failure = nil
        refused = nil
        asked = [:]
    }

    /// The same screen for the next agent, once this one is on its way: it
    /// stays on the host and folder with the agent chosen there, and the
    /// model, effort, permission and mode go back to the host's own.
    public func next() {
        sent = nil
        failure = nil
        typedName = nil
        query = ""
        typed = ""
        usual = provider
        startAfresh()
    }

    /// Chooses a host. What the last one offers to run goes; the folders
    /// each host listed stay.
    public func point(at host: HostId) {
        guard machine != host else { return }
        machine = host
        machineOnline = nil
        agents = []
        if !providerPicked { provider = nil }
        directory = likely.first?.path ?? ""
        query = ""
        failure = nil
        offers = [:]
        offerAsked = [:]
        startAfresh()
    }

    /// The agents the chosen host offers. Told whenever the host list moves,
    /// since a host lists each agent once it has asked it. Until the person
    /// picks one, the agent is the one most recently at work, where the
    /// host offers it, else the host's first; a pick the host stops
    /// offering gives way the same way. A host that lists none has not said
    /// yet, so what is chosen stands.
    public func machineOffers(_ offered: [HostProvider]) {
        agents = offered
        guard !offered.isEmpty else { return }
        let ids = offered.map(\.provider)
        let offering = { (id: String?) in id.flatMap { ids.contains($0) ? $0 : nil } }
        let wanted = providerPicked
            ? offering(provider) ?? offering(usual) ?? ids.first
            : offering(usual) ?? offering(provider) ?? ids.first
        guard wanted != provider else { return }
        provider = wanted
        startAfresh()
    }

    /// What the fleet lists, for names and directories per host, and the
    /// agent to start with: the one most recently at work, since with
    /// several to choose from that is the one most often wanted again.
    public func remember(_ rows: [FleetRow]) {
        if usual == nil, let latest = rows.filter(\.readable).max(by: { $0.lastActivity < $1.lastActivity }) {
            usual = latest.card.provider
            if !providerPicked, agents.contains(where: { $0.provider == latest.card.provider }),
                provider != latest.card.provider
            {
                provider = latest.card.provider
                startAfresh()
            }
        }
        var places: [HostId: [Directory]] = [:]
        for row in rows.sorted(by: { $0.lastActivity > $1.lastActivity }) {
            guard let host = row.hostId else { continue }
            let path = row.workingDirectory
            guard !path.isEmpty, !(places[host] ?? []).contains(where: { $0.path == path })
            else { continue }
            let name = path.split(separator: "/").last.map(String.init) ?? path
            places[host, default: []].append(Directory(path: path, name: name, repository: nil))
        }
        worked = places
    }

    /// Marks a listing of the chosen host's folders, or `host`'s, under way
    /// and answers its number. `quietly` keeps what is shown until it
    /// answers.
    public func asking(_ host: HostId? = nil, quietly: Bool = false) -> Int {
        asks += 1
        guard let host = host ?? machine else { return asks }
        asked = asked.filter { $0.value != host }
        asked[asks] = host
        if !quietly { folders[host, default: Folders()].listing = .asking }
        return asks
    }

    public func listed(_ result: Result<Directories, RuntimeFailure>, asked number: Int) {
        guard let host = asked[number] else { return }
        var folders = Folders()
        switch result {
        case .success(let directories):
            folders.repositories = directories.repositories
            // As the host says it, though it be none: its person can have
            // taken every folder off, where the fleet's agents still are.
            let lately = directories.recent
            // A folder that is a repository is listed once, among the repositories.
            let chosen = Set(directories.repositories.map(\.path))
            folders.recent = lately.filter { !chosen.contains($0.path) }
            let shown = chosen.union(folders.recent.map(\.path))
            folders.history = directories.history.filter { !shown.contains($0.path) }
            folders.capped = UInt32(
                directories.recent.count + directories.repositories.count
                    + directories.history.count) >= Self.limit
            folders.listing = .ready
        case .failure:
            folders.recent = worked[host] ?? []
            folders.listing = .unavailable
        }
        self.folders[host] = folders
        if host == machine, directory.isEmpty, let first = likely.first {
            directory = first.path
        }
    }

    /// Whether the host keeps the folder among its repositories.
    public func isPinned(_ path: String) -> Bool {
        repositories.contains { $0.path == path }
    }

    /// Moves a folder in or out of the repositories at once, the chosen
    /// host's or `host`'s, ahead of the host's entry saying so, which then
    /// lists it where the host puts it.
    public func pinned(_ directory: Directory, _ on: Bool, at host: HostId? = nil) {
        edit(host) { folders in
            let path = directory.path
            if on {
                folders.recent.removeAll { $0.path == path }
                folders.history.removeAll { $0.path == path }
                if !folders.repositories.contains(where: { $0.path == path }) { folders.repositories.append(directory) }
            } else {
                folders.repositories.removeAll { $0.path == path }
                if !folders.recent.contains(where: { $0.path == path }) { folders.recent.insert(directory, at: 0) }
            }
        }
    }

    /// Takes a folder off the recent ones at once, ahead of the host's entry
    /// saying so.
    public func removed(_ directory: Directory, at host: HostId? = nil) {
        edit(host) { folders in
            folders.recent.removeAll { $0.path == directory.path }
            folders.history.removeAll { $0.path == directory.path }
        }
    }

    private func edit(_ host: HostId?, _ change: (inout Folders) -> Void) {
        guard let host = host ?? machine else { return }
        change(&folders[host, default: Folders()])
    }

    /// The host refused a change to its folders: says why, until the next
    /// change.
    public func foldersRefused(_ why: String) {
        failure = why
    }

    public func choose(directory path: String) {
        directory = path
        failure = nil
    }

    /// Another agent starts its model, effort, permission and mode afresh:
    /// they do not carry across agents.
    public func choose(provider chosen: String) {
        providerPicked = true
        guard provider != chosen else { return }
        provider = chosen
        startAfresh()
        failure = nil
    }

    /// The chosen agent as the host lists it.
    public var chosenAgent: HostProvider? {
        agents.first { $0.provider == provider }
    }

    private func startAfresh() {
        chosen = NewAgentChoices(model: nil, effort: nil, permission: nil, mode: nil)
    }

    // MARK: - What the host offers

    /// Marks a provider's catalogue as asked for on the chosen host and
    /// answers the ask's number. What the host offered before stands until
    /// it answers again.
    public func askingOffer(for provider: String) -> Int {
        offerAsks += 1
        offerAsked[provider] = offerAsks
        if case .offered? = offers[provider] { return offerAsks }
        offers[provider] = .asking
        return offerAsks
    }

    public func offered(
        _ result: Result<Catalogue, RuntimeFailure>, for provider: String, asked number: Int
    ) {
        guard offerAsked[provider] == number else { return }
        switch result {
        case .success(let catalogue): offers[provider] = .offered(catalogue)
        case .failure:
            if case .offered? = offers[provider] { return }
            offers[provider] = .unavailable
        }
    }

    /// The chosen provider's catalogue on the chosen host, once it said.
    public var catalogue: Catalogue? {
        if let provider, case .offered(let catalogue)? = offers[provider] { return catalogue }
        return nil
    }

    /// What the host said the chosen agent offers; nil before it was asked.
    public var offer: Offer? {
        provider.flatMap { offers[$0] }
    }

    /// The agents the host lists that have not been asked what they offer
    /// since the host was chosen.
    public var unasked: [String] {
        agents.map(\.provider).filter { offerAsked[$0] == nil }
    }

    /// What the chosen provider offers on the chosen host, with each choice
    /// marked, as the shared settings view builds it; nil until the host
    /// says.
    public var settings: SettingsView? {
        guard let catalogue else { return nil }
        return Bridge.newAgentSettings(catalogue: catalogue, chosen: chosen)
    }

    /// What `provider` would offer if it were chosen now, starting afresh
    /// as a newly chosen agent does; the chosen one's own settings for it.
    /// Nil until the host has said what it offers.
    public func preview(provider candidate: String) -> SettingsView? {
        if candidate == provider { return settings }
        guard case .offered(let catalogue)? = offers[candidate], let ask = offerAsked[candidate] else { return nil }
        if let kept = previews[candidate], kept.ask == ask { return kept.view }
        let view = Bridge.newAgentSettings(
            catalogue: catalogue, chosen: NewAgentChoices(model: nil, effort: nil, permission: nil, mode: nil))
        previews[candidate] = (ask, view)
        return view
    }

    public func choose(_ pick: NewAgentPick) {
        let offered = catalogue ?? Catalogue(models: [], commands: [], permissions: [], modes: [], skills: [], newAgent: nil)
        chosen = Bridge.newAgentPick(catalogue: offered, chosen: chosen, pick: pick)
    }

    /// Whether a search is typed: the chooser then lists what matches it
    /// in place of its repositories and recent folders.
    public var searching: Bool {
        !query.trimmingCharacters(in: .whitespaces).isEmpty
    }

    /// What the chooser shows for the search typed so far: the repositories and
    /// recent folders that match it, repositories first.
    public var found: [Directory] {
        let wanted = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !wanted.isEmpty else { return [] }
        return (repositories + recent + history).filter {
            $0.name.lowercased().contains(wanted) || $0.path.lowercased().contains(wanted)
        }
    }

    /// Where an agent is most likely wanted, for the directory to start on
    /// and the chips under it: where agents were started lately, a
    /// repository or not, then the repositories none was.
    public var likely: [Directory] {
        let all = recent + repositories
        return all.filter { $0.lastUsedMs != nil }.sorted { ($0.lastUsedMs ?? 0) > ($1.lastUsedMs ?? 0) }
            + all.filter { $0.lastUsedMs == nil }
    }

    /// Whether a search has to ask the host, because the list it gave was cut.
    public var searchesTheMachine: Bool {
        capped && !query.trimmingCharacters(in: .whitespaces).isEmpty
    }

    public var typedPath: String {
        typed.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// What the person typed. Left empty, the host names the agent and its
    /// provider titles it.
    public var name: String { typedName ?? "" }

    public func choose(name written: String) {
        typedName = written
        failure = nil
    }

    public var chosenName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    public var ready: Bool {
        machine != nil && chosenAgent != nil && !directory.isEmpty && !starting
    }

    /// What starting asks the host for.
    public var request: NewAgent? { ready ? written : nil }

    /// The screen as it stands, whether or not it could start yet; nil
    /// before a host is chosen.
    public var written: NewAgent? {
        guard let machine else { return nil }
        // Only what the person picked from what the agent offers: anything
        // else is the host's remembered pick or the agent's own default.
        return NewAgent(
            hostId: machine.bytes, provider: provider ?? "", folder: directory,
            name: chosenName,
            model: model, effort: effort, permission: permission, mode: mode,
            newWorktree: newWorktree)
    }

    public func starts(_ agent: AgentKey) {
        sent = agent
        failure = nil
    }

    /// Why a start was refused has been said elsewhere: the screen is on
    /// another agent by now, which nothing refused.
    public func refusalSaid() { failure = nil }

    /// Nothing was started: says why, until the next change.
    public func notStarted(_ why: String) {
        failure = why
    }

    /// The host refused a start, this page's or one sent before it.
    public func refuse(_ start: RefusedStart) {
        if sent == start.agent { sent = nil }
        failure = start.reason
        refused = start
    }

    /// The page as a refused start described it, on the host it named, with
    /// why it was refused. The host's remembered picks stand where it made
    /// none of its own.
    public func bringBack(_ start: RefusedStart) {
        restore(start.asked)
        failure = start.reason
    }

    /// The page as `asked` describes it, on the host it is on.
    public func restore(_ asked: NewAgent) {
        sent = nil
        provider = asked.provider
        providerPicked = true
        directory = asked.folder
        typedName = asked.name.isEmpty ? nil : asked.name
        chosen = NewAgentChoices(
            model: asked.model, effort: asked.effort, permission: asked.permission, mode: asked.mode)
        newWorktree = asked.newWorktree
    }
}

/// An agent its host did not make: why, and what was asked for, with the
/// first message and its files, for New Agent to bring back.
public struct RefusedStart: Equatable, Sendable {
    public let agent: AgentKey
    public let reason: String
    public let asked: NewAgent

    public init(agent: AgentKey, reason: String, asked: NewAgent) {
        self.agent = agent
        self.reason = reason
        self.asked = asked
    }
}

extension Directory: @retroactive Identifiable {
    public var id: String { path }
}
