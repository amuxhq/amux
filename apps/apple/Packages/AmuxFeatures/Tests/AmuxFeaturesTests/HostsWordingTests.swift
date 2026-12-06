import AmuxCore
import Foundation
import XCTest
@testable import AmuxFeatures

/// What a Hosts row and a host's page say about a machine.
@MainActor
final class HostsWordingTests: XCTestCase {
    private let studio = HostId(UUID(uuidString: "00000000-0000-0000-0000-000000000601")!)

    private func host(
        reach: Reach = .online(.direct), sameNetwork: Bool = false, addrs: [String] = [],
        platform: Platform? = .macos, group: HostGroup? = nil
    ) -> HostView {
        HostView(
            hostId: studio.bytes,
            name: "studio",
            local: false,
            trusted: true,
            candidate: false,
            reach: reach,
            group: group ?? (sameNetwork && reach == .online(.direct) ? .local : standInGroup(reach)),
            link: 0,
            platform: platform,
            version: nil,
            lastDialError: nil,
            addrs: addrs,
            through: nil,
            relayOnly: false,
            pairingOpen: false,
            signedIn: nil,
            current: true,
            providers: [])
    }

    /// The tab listing `hosts` as the runtime hands them over.
    private func tab(
        _ hosts: [HostView], clock: @escaping @MainActor () -> Date = { Date() }
    ) -> (HostsTab, HostsStore) {
        let model = HostsStore(clock: clock)
        model.show(hosts)
        return (HostsTab(model: model, actions: { _ in }), model)
    }

    private func page(_ hosts: [HostView]) -> HostPage {
        let model = HostsStore()
        model.show(hosts)
        return HostPage(model: model, host: studio, actions: { _ in })
    }

    /// The row says what the machine is and the route this phone takes.
    func testALiveRowNamesItsRoute() {
        let direct = host()
        XCTAssertEqual(tab([direct]).0.status(direct), "macOS · Direct")
        let relayed = host(reach: .online(.relay), platform: nil)
        XCTAssertEqual(tab([relayed]).0.status(relayed), "Relayed")
        let away = host(reach: .away)
        XCTAssertEqual(tab([away]).0.status(away), "macOS · away on the free plan")
    }

    /// A paired machine reached directly on the network both are on reads
    /// Local wherever its route is said; one reached directly across
    /// networks still reads Direct.
    func testAPairedMachineOnThisNetworkReadsLocal() {
        let here = host(sameNetwork: true)
        XCTAssertEqual(tab([here]).0.status(here), "macOS · Local")
        XCTAssertEqual(HostPage.reach(here), "Connected · Local")
        let across = host()
        XCTAssertEqual(HostPage.reach(across), "Connected · Direct")
    }

    /// A host is away only when the relay alone sees it on the free plan,
    /// which relays nothing between hosts: every place that says it is away
    /// names the plan as the reason.
    func testAnAwayHostNamesTheFreePlan() {
        let away = host(reach: .away)
        XCTAssertEqual(HostPage.reach(away), "Away on the free plan")
        XCTAssertEqual(
            page([away]).meaning(away),
            "It’s online, but only a relayed connection reaches it, and relayed connections need Pro.")
        XCTAssertEqual(
            ChatSubject(name: "a", host: "studio", directory: "~/src", reach: .away).place,
            "studio · away on the free plan")
    }

    /// An offline row says the one cause this phone knows, most telling first.
    func testAnOfflineRowSaysTheCauseThisPhoneKnows() {
        let revoked = host(reach: .offline(.revoked), addrs: ["10.0.0.2:7"])
        XCTAssertEqual(
            tab([revoked]).0.status(revoked), "macOS · unpaired this phone")
        let found = host(reach: .offline(.plain), addrs: ["10.0.0.2:7"])
        XCTAssertEqual(tab([found]).0.status(found), "macOS · found, not answering")
        let signedOut = host(reach: .offline(.signedOut))
        XCTAssertEqual(
            tab([signedOut]).0.status(signedOut),
            "macOS · offline, this phone is signed out")
        let gone = host(reach: .offline(.plain))
        XCTAssertEqual(tab([gone]).0.status(gone), "macOS · offline")
    }

    /// A machine the runtime lists as still being dialled since the app
    /// came forward reads connecting, not offline, wherever it is said, and
    /// its page says nothing yet about its agents being unknown.
    func testAMachineStillBeingDialledIsConnecting() {
        let dialling = host(reach: .offline(.plain), group: .connecting)
        XCTAssertEqual(tab([dialling]).0.status(dialling), "macOS · connecting")
        XCTAssertEqual(HostPage.reach(dialling), "Connecting")
        XCTAssertNil(page([dialling]).meaning(dialling))
        XCTAssertEqual(
            ChatSubject(name: "a", host: "studio", directory: "~/src", reach: .offline(.plain), connecting: true).place,
            ChatSubject(name: "a", host: "studio", directory: "~/src", reach: .online(.direct)).place)
    }

    /// Only a departure this phone watched has an age.
    func testAWatchedDepartureSaysHowLongAgo() {
        var now = Date(timeIntervalSince1970: 1_000)
        let (view, model) = tab([host()], clock: { now })
        let gone = host(reach: .offline(.plain))
        model.show([gone])
        now = Date(timeIntervalSince1970: 1_000 + 3 * 86_400)
        XCTAssertEqual(view.status(gone), "macOS · offline for 3d")
    }

    /// The page explains what a host's state means for its agents only where
    /// there is something to say.
    func testThePageSaysWhatTheStateMeans() {
        let direct = host()
        XCTAssertNil(page([direct]).meaning(direct))
        let relayed = host(reach: .online(.relay))
        XCTAssertNil(page([relayed]).meaning(relayed))
        let gone = host(reach: .offline(.plain))
        XCTAssertEqual(
            page([gone]).meaning(gone), "Its agents report their state as unknown until it is back.")
        let found = host(reach: .offline(.plain), addrs: ["10.0.0.2:7"])
        XCTAssertNotEqual(
            page([found]).meaning(found),
            "Its agents report their state as unknown until it is back.",
            "a host found here that no link reaches points at the network")
        XCTAssertNil(page([host(reach: .offline(.revoked))]).meaning(host(reach: .offline(.revoked))))
    }

    private func candidate(
        addrs: [String] = [], relayOnly: Bool = false, through: String? = nil, open: Bool = false
    ) -> HostView {
        HostView(
            hostId: studio.bytes,
            name: "nova",
            local: false,
            trusted: false,
            candidate: true,
            reach: .online(.unspecified),
            group: addrs.isEmpty ? .relayed : .local,
            link: 0,
            platform: .linux,
            version: nil,
            lastDialError: nil,
            addrs: addrs,
            through: through,
            relayOnly: relayOnly,
            pairingOpen: open,
            signedIn: nil,
            current: false,
            providers: [])
    }

    /// The pairing sheet says Local only for a machine discovery found on
    /// this network: one only the relay reaches, or a signed-out phone needs
    /// an account for, is Relayed, and one a paired machine announced is
    /// neither.
    func testThePairingSheetSaysLocalOnlyForAMachineFoundHere() {
        XCTAssertEqual(pairingRoute(candidate(addrs: ["10.0.0.9:7"])), "Local")
        XCTAssertEqual(pairingRoute(candidate(relayOnly: true)), "Relayed")
        XCTAssertEqual(pairingRoute(candidate(addrs: ["10.0.0.9:7"], relayOnly: true)), "Relayed")
        XCTAssertEqual(pairingRoute(candidate()), "Relayed")
        XCTAssertNil(pairingRoute(candidate(through: "studio")))
        XCTAssertEqual(pairingRoute(host()), "Direct")
        XCTAssertEqual(pairingRoute(host(reach: .online(.relay))), "Relayed")
    }

    /// A machine nobody paired is offered by how the phone reaches it, and
    /// only one the relay alone reaches on the free plan is sold a
    /// subscription in place of a pairing.
    func testAPairingCardSaysHowTheMachineIsReachedAndSellsOnlyWhatPairsIt() {
        // Nearby with no pairing window: no keypad, only where to start.
        let nearby = PairOffer(candidate(addrs: ["10.0.0.9:7"]), pro: false)
        XCTAssertEqual(nearby.title, "nova is nearby")
        XCTAssertEqual(nearby.detail, "Open amux on nova to pair")
        XCTAssertNil(nearby.button)
        XCTAssertTrue(nearby.waiting)
        XCTAssertFalse(nearby.subscribe)
        XCTAssertEqual(nearby.identifier("hosts", "nova"), "hosts.found.nova")

        // Nearby with its window open: a code typed now works.
        let open = PairOffer(candidate(addrs: ["10.0.0.9:7"], open: true), pro: false)
        XCTAssertEqual(open.title, "Pair with nova?")
        XCTAssertEqual(open.detail, "Enter the code amux shows there")
        XCTAssertEqual(open.button, "Pair")
        XCTAssertFalse(open.waiting)
        XCTAssertEqual(open.identifier("hosts", "nova"), "hosts.pair.nova")

        // Only its own advertisement says a window is open: one the relay
        // announces is offered the keypad as before.
        let announced = PairOffer(candidate(relayOnly: true, open: true), pro: true)
        XCTAssertEqual(announced.title, "nova is online")
        XCTAssertFalse(announced.waiting)

        let through = PairOffer(candidate(through: "studio"), pro: false)
        XCTAssertEqual(through.title, "nova is online")
        XCTAssertEqual(through.detail, "Pair it through studio")
        XCTAssertEqual(through.button, "Pair")
        XCTAssertFalse(through.subscribe, "a paired machine forwards on any plan")

        let free = PairOffer(candidate(relayOnly: true), pro: false)
        XCTAssertEqual(free.title, "nova is online")
        XCTAssertEqual(free.detail, "Relayed connections need Pro")
        XCTAssertEqual(free.button, "Subscribe")
        XCTAssertTrue(free.subscribe)
        XCTAssertEqual(free.identifier("home", "nova"), "home.subscribe.nova")

        let paid = PairOffer(candidate(relayOnly: true), pro: true)
        XCTAssertEqual(paid.button, "Pair")
        XCTAssertEqual(paid.detail, "Pair it over a relayed connection")
        XCTAssertFalse(paid.subscribe)

        let unheard = PairOffer(candidate(relayOnly: true), pro: nil)
        XCTAssertFalse(unheard.subscribe, "a plan not heard yet is no reason to sell one")
    }
}

/// The group the runtime gives a host reached as `reach`, for fixtures: a
/// host nobody paired reads Local when found nearby, else Relayed.
private func standInGroup(_ reach: Reach, candidate: Bool = false, nearby: Bool = false) -> HostGroup {
    if candidate { return nearby ? .local : .relayed }
    switch reach {
    case .online(.direct): return .direct
    case .online(.relay): return .relayed
    case .online(.ssh): return .ssh
    case .online(.unspecified): return .online
    case .away: return .away
    case .offline: return .offline
    }
}
