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

    var hosts: [HostView] { [stores.hosts.local].compactMap { $0 } + stores.hosts.hosts }
    var machine: [UInt8]? { model.machine?.bytes }
    func point(at host: [UInt8]) {
        if let id = HostId(bytes: host) { stores.point(at: id) }
    }
    func reached(_ online: Bool) { model.machineReached(online) }

    var listing: ListingState {
        switch model.listing {
        case .none: .none
        case .asking: .asking
        case .ready: .ready
        case .unavailable: .unavailable
        }
    }

    var repositories: [Directory] { model.repositories }
    var recent: [Directory] { model.recent }
    var history: [Directory] { model.history }
    func isPinned(_ path: String) -> Bool { model.isPinned(path) }
    func pin(_ directory: Directory, _ on: Bool) { stores.pin(directory, on) }
    func remove(_ directory: Directory) { stores.remove(directory) }
    var likely: [Directory] { model.likely }
    var directory: String { model.directory }
    func choose(directory: String) { model.choose(directory: directory) }

    var query: String {
        get { model.query }
        set {
            model.query = newValue
            stores.searchDirectories()
        }
    }

    var searching: Bool { model.searching }
    var found: [Directory] { model.found }

    var typed: String {
        get { model.typed }
        set { model.typed = newValue }
    }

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

    var name: String {
        get { model.name }
        set { model.choose(name: newValue) }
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

    /// Takes back the first message a refused start was sent with.
    func bringBack(_ asked: NewAgent) {
        if let first = asked.first { message = first }
        files = Dictionary(asked.files.map { ($0.hash, $0.bytes) }, uniquingKeysWith: { $1 })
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

    var starting: Bool { model.starting }
    var failure: String? { model.failure }
    var ready: Bool { model.ready }
    func start() {
        if let agent = stores.startAgent(first: message, files: files) { sent(agent) }
    }
}
