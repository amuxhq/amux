import AmuxValues
import Foundation
import Observation

/// The machines this phone knows: the ones it trusts, the ones it has found
/// on this network and not paired, and this phone itself.
@MainActor
@Observable
public final class HostsStore {
    /// Trusted machines, in the runtime's order: nearest route first, then
    /// away, then offline, by name within each.
    public private(set) var hosts: [HostView] = []
    /// Found or announced and never paired, nearest first, in the
    /// runtime's order.
    public private(set) var discovered: [HostView] = []
    /// This phone, as the runtime lists it.
    public private(set) var local: HostView?
    /// This phone's identity and the machines it trusts, by fingerprint.
    public private(set) var roster: Roster?
    public private(set) var localNetwork: LocalNetworkPermission = .unknown
    /// Whether the person has been told why amux looks at this network.
    /// iOS asks for local network access the moment the phone first looks,
    /// so until this is said the phone does not look.
    public private(set) var networkExplained = true
    /// The account this profile is bound to, as the profile list carries it.
    public private(set) var account: AccountView?
    /// The machines whose pairing window the person already put away: the
    /// phone does not raise the same window again while it stays open.
    public private(set) var declinedWindows: Set<HostId> = []

    /// The machines last read away, kept until each is reached or no longer
    /// listed: putting the app away drops every link, and coming back reads
    /// a machine unreached until the first dials end, which is no news about
    /// the plan.
    public private(set) var heldAway: Set<HostId> = []

    /// The machines still being dialled since the app came forward, none of
    /// whose dials has failed yet: out of reach so far only because nothing
    /// has had time to answer. The runtime is told them (`dialling`) and
    /// lists them as connecting, among the reachable machines, rather than
    /// away or offline: a launch that said every machine was away and then
    /// took it back a moment later was the app saying it had not connected
    /// yet.
    public private(set) var connecting: Set<HostId> = []

    /// Told `connecting` each time it changes, to hand to the runtime, which
    /// groups and orders the machines by it.
    @ObservationIgnored public var dialling: (@MainActor (Set<HostId>) -> Void)?

    /// What `connecting` is drawn from: the machines not yet linked, failed
    /// or known for some other reason to be out of reach since the app came
    /// forward. Nil until a listing fills it with every trusted machine:
    /// the last one, as the app comes forward, or the first one there is.
    @ObservationIgnored private var unsettled: Set<HostId>?
    /// The machines read linked as the app came forward, with the link each
    /// was read on. Those links went while the app was away, but a listing
    /// can still say they are up until the runtime has heard them go, so a
    /// machine is settled by being read linked only on a newer link. The
    /// listings in between are not all seen, so one saying the old link
    /// went may never be read.
    @ObservationIgnored private var linkedBefore: [HostId: UInt64] = [:]
    @ObservationIgnored private var patience: Task<Void, Never>?
    @ObservationIgnored private var departures: [HostId: Date] = [:]
    @ObservationIgnored private let clock: @MainActor () -> Date

    /// How long a machine can read as connecting with no dial ending: past
    /// the daemon's ten-second deadline for one attempt, so a machine only
    /// outlasts it when nothing was dialled at all.
    public static let connectingPatience: Duration = .seconds(12)

    public init(clock: @escaping @MainActor () -> Date = { Date() }) {
        self.clock = clock
        cameForward()
    }

    /// The app came forward: its links were dropped while it was away, so
    /// every machine is dialled afresh. A machine whose last dial failed
    /// before then still has that failure, and is out of reach at once.
    /// The machines listed last are settled again at once, so what is drawn
    /// as connecting never waits on the next listing: a machine stopped
    /// while the app was away changes nothing the phone hears until its
    /// dial fails, and nothing else may be listed before then. Whether a
    /// machine stopped then reads connecting or away so depends on neither
    /// the order the app heard its link go and came forward in, nor whether
    /// anything is listed after.
    public func cameForward() {
        unsettled = nil
        linkedBefore = Dictionary(
            hosts.filter(\.online).compactMap { host in host.id.map { ($0, host.link) } },
            uniquingKeysWith: { _, last in last })
        if !hosts.isEmpty { settle(hosts) }
        patience?.cancel()
        patience = Task { [weak self] in
            try? await Task.sleep(for: Self.connectingPatience)
            guard !Task.isCancelled else { return }
            self?.stopWaiting()
        }
    }

    /// Nothing more is drawn as connecting until the app next comes forward.
    public func stopWaiting() {
        patience?.cancel()
        unsettled = []
        linkedBefore = [:]
        setConnecting([])
    }

    /// Settles every machine a listing says is linked or out of reach for a
    /// known reason: a failed dial, a revoked trust, a signed-out phone or
    /// a free plan. Settled stays settled until the app next comes forward,
    /// so a machine whose dial failed reads away while it is retried.
    private func settle(_ trusted: [HostView]) {
        let ids = trusted.compactMap(\.id)
        var unsettled = self.unsettled ?? Set(ids)
        for host in trusted {
            guard let id = host.id else { continue }
            if host.online, let before = linkedBefore[id], host.link <= before { continue }
            linkedBefore[id] = nil
            let waiting = host.reach == .offline(.plain) && host.lastDialError == nil
            if !waiting { unsettled.remove(id) }
        }
        unsettled.formIntersection(ids)
        let listed = Set(ids)
        linkedBefore = linkedBefore.filter { listed.contains($0.key) }
        self.unsettled = unsettled
        // One still read linked is drawn linked, whatever settles it.
        let shown = unsettled.subtracting(linkedBefore.keys)
        setConnecting(shown)
    }

    private func setConnecting(_ now: Set<HostId>) {
        guard connecting != now else { return }
        connecting = now
        dialling?(now)
    }

    public var now: Date { clock() }

    /// What the runtime lists now.
    public func show(_ views: [HostView]) {
        local = views.first(where: \.local)
        let trusted = views.filter { $0.trusted && !$0.local }
        let known = Dictionary(
            hosts.compactMap { host in host.id.map { ($0, host.online) } },
            uniquingKeysWith: { _, last in last })
        for host in trusted {
            guard let id = host.id else { continue }
            if host.online {
                departures[id] = nil
            } else if known[id] == true {
                // Only a departure this phone watched has a time.
                departures[id] = clock()
            }
        }
        settle(trusted)
        let listed = Set(trusted.compactMap(\.id))
        departures = departures.filter { listed.contains($0.key) }
        hosts = trusted
        discovered = views.filter { $0.candidate && !$0.local }
        let unreached = Set(trusted.filter { !$0.online }.compactMap(\.id))
        heldAway = heldAway.intersection(unreached)
            .union(trusted.filter { $0.group == .away }.compactMap(\.id))
        // A window that closed is forgotten, so the next one the machine
        // opens is offered again.
        let open = Set(discovered.filter(\.windowOpen).compactMap(\.id))
        declinedWindows.formIntersection(open)
    }

    /// The first machine, in the list's order, the relay would reach if
    /// this account paid for it, as last read.
    public var awayHost: HostView? {
        hosts.first { host in host.id.map(heldAway.contains) ?? false }
    }

    /// The machine found nearby with a pairing window open that the phone
    /// offers to pair with by itself, if there is one the person has not
    /// put away.
    public var windowToOffer: HostView? {
        discovered.first { host in
            guard host.windowOpen, let id = host.id else { return false }
            return !declinedWindows.contains(id)
        }
    }

    /// The person put away the pairing a machine's open window raised, or
    /// one they opened for it: the phone does not raise it again until that
    /// window closes and another opens.
    public func declineWindow(_ id: HostId) {
        guard discovered.contains(where: { $0.id == id && $0.windowOpen }) else { return }
        declinedWindows.insert(id)
    }

    public func explainedNetwork(_ explained: Bool) {
        networkExplained = explained
    }

    public func show(_ roster: Roster) {
        self.roster = roster
    }

    public func show(_ account: AccountView?) {
        self.account = account
    }

    public var online: [HostView] { hosts.filter(\.online) }
    public var offline: [HostView] { hosts.filter { !$0.online } }

    public func hosts(_ group: HostGroup) -> [HostView] {
        hosts.filter { $0.group == group }
    }

    public func candidates(_ group: HostGroup) -> [HostView] {
        discovered.filter { $0.group == group }
    }

    /// Trusted machines discovery can see that no route reaches.
    public var foundButUnreachable: Set<HostId> {
        let seen = Set(hosts.filter { !$0.addrs.isEmpty }.compactMap(\.id))
        return Set(hosts.filter { $0.group == .offline && seen.contains($0.id!) }.compactMap(\.id))
    }

    public func wentOffline(_ id: HostId) -> Date? { departures[id] }

    public var devices: [PairedPeer] { roster?.peers ?? [] }

    /// Whether the roster is older than the machines: unread, or missing a
    /// machine this phone has since come to trust, whose page would otherwise
    /// have no key to show.
    public var rosterBehind: Bool {
        guard let roster else { return true }
        let known = Set(roster.peers.map(\.hostId))
        return hosts.contains { $0.trusted && !known.contains($0.hostId) }
    }

    public func sawLocalNetwork(_ permission: LocalNetworkPermission) {
        localNetwork = permission
    }

    /// A trusted host, this device among them where it is one (the Mac), so
    /// starting an agent here reads this machine's own settings.
    public func host(_ id: HostId) -> HostView? {
        hosts.first { $0.id == id } ?? local.flatMap { $0.id == id ? $0 : nil }
    }

    /// A trusted host, or one found on this network.
    public func known(_ id: HostId) -> HostView? {
        hosts.first { $0.id == id } ?? discovered.first { $0.id == id }
    }
}

extension HostView {
    /// Found on this network with a pairing window open: a code typed now
    /// can work. Only a machine's own advertisement says so, so one reached
    /// through the relay or a paired machine never reads open.
    public var windowOpen: Bool { candidate && pairingOpen && !addrs.isEmpty }

    /// Found on this network with no pairing window open: a code typed now
    /// can only fail, so the person is told to open amux there instead.
    public var windowClosed: Bool { candidate && !pairingOpen && !addrs.isEmpty }
}

extension PairedPeer: Identifiable {
    public var id: [UInt8] { hostId }
    /// The machine, as the bridge names it.
    public var host: HostId? { HostId(bytes: hostId) }
}
