import AmuxCore
import AmuxMacScreens
import AmuxValues
import Foundation
import Observation

/// The shared new-agent store as the Mac's New Agent page reads it, with what
/// leaves the Mac — asking a host for its directories and offers, starting
/// the agent — sent through the stores.
/// Observable for the one thing it holds itself, the first message and its
/// files: the store's own fields are observed through it.
@MainActor
@Observable
final class MacNewAgent: NewAgentSurface {
    @ObservationIgnored let stores: StoreBundle
    /// Its agent is on its way, on this key: the app opens its chat.
    @ObservationIgnored var sent: (AgentKey) -> Void = { _ in }
    private var model: NewAgentStore { stores.newAgent }

    init(stores: StoreBundle) {
        self.stores = stores
    }

    var places: [DevicePlaces] {
        ([stores.hosts.local].compactMap { $0 } + stores.hosts.hosts).filter(\.runsAgents).map { host in
            let folders = host.id.flatMap { model.folders[$0] } ?? NewAgentStore.Folders()
            return DevicePlaces(
                host: host, listing: Self.listing(folders.listing), repositories: folders.repositories,
                recent: folders.recent, history: folders.history)
        }
    }

    private static func listing(_ listing: NewAgentStore.Listing) -> ListingState {
        switch listing {
        case .none: .none
        case .asking: .asking
        case .ready: .ready
        case .unavailable: .unavailable
        }
    }

    var machine: [UInt8]? { model.machine?.bytes }
    var directory: String { model.directory }
    func choose(directory: String, on host: [UInt8]) {
        if let id = HostId(bytes: host) { stores.point(at: id) }
        model.choose(directory: directory)
    }
    func reached(_ online: Bool) { model.machineReached(online) }
    func pin(_ directory: Directory, _ on: Bool, on host: [UInt8]) {
        stores.pin(directory, on, at: HostId(bytes: host))
    }
    func remove(_ directory: Directory, on host: [UInt8]) { stores.remove(directory, at: HostId(bytes: host)) }

    var agents: [HostProvider] { model.agents }
    var provider: String? { model.provider }
    func choose(provider: String) { model.choose(provider: provider) }

    var offer: OfferState? {
        switch model.offer {
        case .asking?: .asking
        case .offered?: .offered
        case .unavailable?: .unavailable
        case nil: nil
        }
    }

    var settings: SettingsView? { model.settings }
    func preview(provider: String) -> SettingsView? { model.preview(provider: provider) }
    func choose(_ pick: NewAgentPick) { model.choose(pick) }

    var newWorktree: Bool {
        get { model.newWorktree }
        set { model.newWorktree = newValue }
    }

    /// The first message, which goes with the agent when it starts.
    var message = Draft(parts: []) {
        // Said until the person writes on, not until the files taken along
        // with the refused one are in.
        didSet { if message.attachments == oldValue.attachments { refusal = nil } }
    }
    /// The bytes of what is attached to it, by hash: an agent's files are
    /// kept with it on its host, so they wait here until it is there.
    @ObservationIgnored private(set) var files: [[UInt8]: Data] = [:]
    private(set) var refusal: String?

    /// The page as it stands, its message and files with it; nil while
    /// nothing is written.
    var written: NewAgent? {
        guard !message.isBlank, var written = model.written else { return nil }
        written.first = message
        written.files = (message.attachments ?? []).compactMap { attachment in
            guard let blob = attachment.blob, let bytes = files[blob.hash] else { return nil }
            return HeldFile(hash: blob.hash, bytes: bytes)
        }
        return written
    }

    /// Puts back a page kept from before the app last quit.
    func bringBack(_ written: NewAgent) {
        stores.restore(written)
        take(back: written)
    }

    /// Puts back a start its host refused, saying why.
    func bringBack(_ refused: RefusedStart) {
        stores.bringBack(refused)
        take(back: refused.asked)
    }

    private func take(back asked: NewAgent) {
        files = Dictionary(asked.files.map { ($0.hash, $0.bytes) }, uniquingKeysWith: { $1 })
        message = asked.first ?? Draft(parts: [])
    }

    /// Whether the agent takes the file at all is known only once it runs;
    /// its chat says so then.
    func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? {
        let limit = Bridge.attachmentLimit
        guard data.count <= limit else {
            refusal = "\(name) is not attached because it is over the \(limit / (1024 * 1024)) MB limit for attachments."
            return nil
        }
        let blob = BlobRef(naming: data, name: name, mime: mime)
        files[blob.hash] = data
        return image ? .image(blob) : .file(blob)
    }

    func pastesAsAttachment(_ words: String) -> Bool { Bridge.pastesAsAttachment(words) }
    func bytes(of blob: BlobRef) -> Data? { files[blob.hash] }

    /// Asked for again: its field takes the keys.
    func summon() { summoned += 1 }
    private(set) var summoned = 0

    var failure: String? { model.failure }
    var ready: Bool { model.ready }
    /// Starts the agent and leaves the page empty for the next one.
    func start() {
        guard let agent = stores.startAgent(first: message, files: files) else { return }
        message = Draft(parts: [])
        files = [:]
        model.next()
        sent(agent)
    }
}
