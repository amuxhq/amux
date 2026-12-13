import Foundation
import XCTest

@testable import AmuxCore

@MainActor
final class HostsStoreTests: XCTestCase {
    private let studio = HostId(UUID(uuidString: "00000000-0000-0000-0000-000000000501")!)
    private let mini = HostId(UUID(uuidString: "00000000-0000-0000-0000-000000000502")!)
    private let found = HostId(UUID(uuidString: "00000000-0000-0000-0000-000000000503")!)
    private let phone = HostId(UUID(uuidString: "00000000-0000-0000-0000-000000000504")!)

    /// Coming forward, a machine is connecting until a listing says it is
    /// linked or why it is not; one whose dial fails stays out of reach
    /// while it is retried, and only coming forward again waits on it anew.
    /// The runtime, which lists the machines by it, is told each change.
    func testAMachineIsConnectingUntilItsFirstDialEnds() {
        let hosts = HostsStore()
        var told: [Set<HostId>] = []
        hosts.dialling = { told.append($0) }
        var failed = Cards.host(mini, name: "mini", reach: .offline(.plain))
        failed.lastDialError = "connection refused"
        hosts.show([
            Cards.host(studio, name: "studio", reach: .offline(.plain)),
            failed,
            Cards.host(found, name: "nova", reach: .away),
        ])
        XCTAssertEqual(hosts.connecting, [studio], "a failed dial and a free plan are known already")

        hosts.show([Cards.host(studio, name: "studio", reach: .online(.direct)), failed])
        XCTAssertEqual(hosts.connecting, [])
        hosts.show([Cards.host(studio, name: "studio", reach: .offline(.plain)), failed])
        XCTAssertEqual(hosts.connecting, [], "a machine that answered and went is gone, not connecting")

        hosts.cameForward()
        hosts.show([Cards.host(studio, name: "studio", reach: .offline(.plain)), failed])
        XCTAssertEqual(hosts.connecting, [studio])
        XCTAssertEqual(told, [[studio], [], [studio]], "only a change is told")
    }

    /// Coming forward, a machine the last listing read out of reach with no
    /// failed dial is connecting at once: the next listing may not come
    /// until its dial ends, as for a machine stopped while the app was away.
    func testComingForwardWaitsOnTheMachinesListedLast() {
        let hosts = HostsStore()
        var failed = Cards.host(mini, name: "mini", reach: .offline(.plain))
        failed.lastDialError = "connection refused"
        let listed = [
            Cards.host(studio, name: "studio", reach: .offline(.plain)),
            failed,
            Cards.host(found, name: "nova", reach: .online(.direct)),
        ]
        hosts.show(listed)
        hosts.stopWaiting()
        XCTAssertEqual(hosts.connecting, [])

        hosts.cameForward()
        XCTAssertEqual(hosts.connecting, [studio], "a failed dial is known already")
        hosts.show(listed)
        XCTAssertEqual(hosts.connecting, [studio], "the same listing again changes nothing")
    }

    /// A machine read linked as the app comes forward lost that link while
    /// the app was away, though a listing may say it is linked until the
    /// runtime hears it go: whichever comes first, the app coming forward or
    /// the listing that says the link went, the machine is connecting after
    /// both, and a link read after it went settles it.
    func testALinkFromBeforeComingForwardSettlesNothing() {
        let linked = [Cards.host(studio, name: "studio", reach: .online(.direct))]
        let unlinked = [Cards.host(studio, name: "studio", reach: .offline(.plain))]

        let first = HostsStore()
        first.show(linked)
        first.show(unlinked)
        first.cameForward()
        XCTAssertEqual(first.connecting, [studio], "the link went first")

        let later = HostsStore()
        later.show(linked)
        later.cameForward()
        later.show(linked)
        XCTAssertEqual(later.connecting, [], "drawn linked while it is read so")
        later.show(unlinked)
        XCTAssertEqual(later.connecting, [studio], "the app came forward first")

        later.show(linked)
        XCTAssertEqual(later.connecting, [], "linked again since")
        later.show(unlinked)
        XCTAssertEqual(later.connecting, [], "a machine that answered and went is gone")
    }

    /// The listing that says a link from before coming forward went can be
    /// skipped, the runtime listing the machine linked again by the next one
    /// the phone reads: a newer link settles it all the same, and when that
    /// link goes the machine is gone, not connecting.
    func testANewerLinkSettlesAMachineWhoseUnlinkedReadWasSkipped() {
        let hosts = HostsStore()
        hosts.show([Cards.host(studio, name: "studio", reach: .online(.direct), link: 1)])
        hosts.cameForward()
        hosts.show([Cards.host(studio, name: "studio", reach: .online(.direct), link: 1)])
        XCTAssertEqual(hosts.connecting, [], "drawn linked while it is read so")

        hosts.show([Cards.host(studio, name: "studio", reach: .online(.direct), link: 2)])
        XCTAssertEqual(hosts.connecting, [])
        hosts.show([Cards.host(studio, name: "studio", reach: .offline(.plain), link: 2)])
        XCTAssertEqual(hosts.connecting, [], "a machine that answered since and went is gone")
    }

    /// A machine nothing dials at all is not connecting for ever.
    func testWaitingStopsAfterItsPatience() {
        let hosts = HostsStore()
        var told: [Set<HostId>] = []
        hosts.dialling = { told.append($0) }
        hosts.show([Cards.host(studio, name: "studio", reach: .offline(.plain))])
        XCTAssertEqual(hosts.connecting, [studio])
        hosts.stopWaiting()
        XCTAssertEqual(hosts.connecting, [])
        XCTAssertEqual(told, [[studio], []], "the runtime stops listing it as connecting")
        hosts.show([Cards.host(studio, name: "studio", reach: .offline(.plain))])
        XCTAssertEqual(hosts.connecting, [], "not again until the app comes forward")
    }

    func testDevicesAreSplitByTheirPlace() {
        let hosts = HostsStore()
        hosts.show([
            Cards.host(phone, name: "phone", place: .thisDevice),
            Cards.host(studio, name: "studio"),
            Cards.host(found, name: "found", place: .ready, addrs: ["10.0.0.9:7"]),
            Cards.host(mini, name: "mini", place: .ignored),
        ])
        XCTAssertEqual(hosts.local?.name, "phone")
        XCTAssertEqual(hosts.hosts.map(\.name), ["studio"])
        XCTAssertEqual(hosts.ready.map(\.name), ["found"])
        XCTAssertEqual(hosts.ignored.map(\.name), ["mini"])
        XCTAssertEqual(hosts.known(found)?.addrs, ["10.0.0.9:7"])
    }

    /// Looking at the list clears the dot once the runtime has heard, and
    /// what was new stays marked until the person leaves: a mark that went
    /// with the dot could never be read.
    func testWhatIsNewStaysMarkedWhileTheListIsOnScreen() {
        let hosts = HostsStore()
        hosts.show([Cards.host(studio, name: "studio"), Cards.host(found, name: "found", place: .ready, fresh: true)])
        XCTAssertTrue(hosts.anyNew)

        hosts.look(true)
        hosts.show([Cards.host(studio, name: "studio"), Cards.host(found, name: "found", place: .ready)])
        XCTAssertFalse(hosts.anyNew)
        XCTAssertEqual(hosts.ready.map(\.fresh), [true])

        // One that turns up meanwhile is marked too, and stays so.
        hosts.show([
            Cards.host(studio, name: "studio", introducedBy: "mini", fresh: true),
            Cards.host(found, name: "found", place: .ready),
        ])
        XCTAssertTrue(hosts.anyNew)
        hosts.show([
            Cards.host(studio, name: "studio", introducedBy: "mini"), Cards.host(found, name: "found", place: .ready),
        ])
        XCTAssertEqual(hosts.hosts.map(\.fresh), [true])

        // One the person pairs from the list is no news to them.
        hosts.show([Cards.host(studio, name: "studio", introducedBy: "mini"), Cards.host(found, name: "found")])
        XCTAssertEqual(hosts.known(studio)?.fresh, true)
        XCTAssertEqual(hosts.known(found)?.fresh, false)

        hosts.look(false)
        hosts.show([Cards.host(studio, name: "studio"), Cards.host(found, name: "found", place: .ready)])
        XCTAssertEqual(hosts.ready.map(\.fresh), [false])
    }

    /// The runtime decides each device's place and the list's order; the
    /// store keeps that order rather than sorting again.
    func testHostsKeepTheRuntimesOrder() {
        let hosts = HostsStore()
        hosts.show([
            Cards.host(found, name: "mid"),
            Cards.host(studio, name: "Zed", reach: .offline(.plain)),
            Cards.host(mini, name: "alpha", reach: .offline(.plain)),
        ])
        XCTAssertEqual(hosts.hosts.map(\.name), ["mid", "Zed", "alpha"])
        XCTAssertTrue(Cards.host(reach: .online(.direct)).online)
        XCTAssertFalse(Cards.host(reach: .away).online)
    }

    func testTheRosterAndThePermissionAreHeld() {
        let hosts = HostsStore()
        let roster = Roster(
            identity: Identity(hostId: phone.bytes, name: "phone", fingerprint: "ab"),
            peers: [PairedPeer(hostId: studio.bytes, name: "studio", fingerprint: "cd")])
        hosts.show(roster)
        hosts.sawLocalNetwork(.denied)
        XCTAssertEqual(hosts.devices.map(\.name), ["studio"])
        XCTAssertEqual(hosts.localNetwork, .denied)
    }

    /// A host's page shows its key from the roster, so the roster is read
    /// again until it has one for every trusted machine.
    func testTheRosterIsBehindUntilItKnowsEveryTrustedMachine() {
        let hosts = HostsStore()
        hosts.show([Cards.host(studio), Cards.host(found, place: .ready)])
        XCTAssertTrue(hosts.rosterBehind, "never read")
        let identity = Identity(hostId: phone.bytes, name: "phone", fingerprint: "ab")
        hosts.show(Roster(
            identity: identity, peers: [PairedPeer(hostId: studio.bytes, name: "studio", fingerprint: "cd")]))
        XCTAssertFalse(hosts.rosterBehind, "a found machine has no key to show")
        hosts.show([Cards.host(studio), Cards.host(mini, name: "mini")])
        XCTAssertTrue(hosts.rosterBehind, "mini was paired since")
    }
}
