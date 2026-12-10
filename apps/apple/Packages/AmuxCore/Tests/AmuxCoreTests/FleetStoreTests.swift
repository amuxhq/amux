import Foundation
import XCTest

@testable import AmuxCore

/// Cards as the runtime hands them over, built by hand.
enum Cards {
    static let desk = HostId(UUID(uuidString: "00000000-0000-0000-0000-00000000de5c")!)
    static let now = Date(timeIntervalSince1970: 1_800_000_000)

    /// The state the runtime gives an agent on a reachable host.
    static func live(_ attention: Attention) -> RowState {
        switch attention {
        case .needsYou: .needsYou
        case .working: .working
        case .starting: .starting
        case .idle: .idle
        case .exited: .exited(.ended)
        }
    }

    static func key(_ index: Int, on host: HostId = desk) -> AgentKey {
        AgentKey(host: host, agent: UUID(uuidString: String(
            format: "00000000-0000-0000-0000-%012d", index))!)
    }

    static func row(
        _ index: Int, _ name: String, attention: Attention = .idle, minutesAgo: Double = 1,
        children: UInt32 = 0, family: Attention? = nil,
        members: UInt32 = 1, memberAsks: Bool = false,
        kind: Kind = .claude, provider: String? = nil, reach: Reach = .online(.direct), host: HostId = desk,
        filing: Filing = .open, state: RowState? = nil
    ) -> FleetRow {
        FleetRow(
            card: FleetCard(
                agent: key(index, on: host),
                name: name,
                handle: name,
                kind: kind,
                provider: provider ?? (kind == .codex ? "codex" : "claude"),
                providerName: provider ?? (kind == .codex ? "Codex" : "Claude"),
                attention: attention,
                state: state ?? live(attention),
                exitCause: attention == .exited ? .ended : nil,
                branch: nil,
                folder: "/Users/pat/source/\(name)",
                repository: nil,
                phaseSinceMs: Int64(now.addingTimeInterval(-60 * minutesAgo)
                    .timeIntervalSince1970 * 1000),
                host: "desk",
                hostReach: reach,
                children: children,
                familyAttention: family ?? attention,
                members: members,
                descendants: 0,
                backgroundJobs: 0,
                closeHeld: false,
                filing: filing,
                topLevel: true,
                native: false),
            secondLine: .blank, memberAsks: memberAsks)
    }

    /// The runtime's sections for family heads: a family the person pinned
    /// or closed sits in that section, any other in the section of its
    /// loudest member, in the order given. The fleet's counts are the rows'
    /// unless given, as they are where a family's head speaks for somebody.
    static func view(
        _ rows: [FleetRow], needYou: Int? = nil, working: Int? = nil, namesDevices: Bool = false
    ) -> FleetView {
        var sections: [SectionKind: FleetSection] = [:]
        for row in rows {
            let kind: SectionKind = switch (row.card.filing, row.card.familyAttention) {
            case (.pinned, _): .pinned
            case (.closed, _): .closed
            case (_, .needsYou): .needsYou
            default: .live
            }
            sections[kind, default: section(kind)].families += 1
            sections[kind, default: section(kind)].rows.append(row)
        }
        let counted = { (wanted: Set<Attention>) in
            UInt32(rows.filter { wanted.contains($0.card.attention) }.count)
        }
        return FleetView(
            sections: [SectionKind.pinned, .needsYou, .live, .closed].compactMap { sections[$0] },
            needYou: needYou.map(UInt32.init) ?? counted([.needsYou]),
            working: working.map(UInt32.init) ?? counted([.working, .starting]),
            namesDevices: namesDevices)
    }

    private static func section(_ kind: SectionKind) -> FleetSection {
        FleetSection(kind: kind, families: 0, foldedByDefault: kind == .closed, rows: [])
    }

    static func host(
        _ id: HostId = desk, name: String = "desk", reach: Reach = .online(.direct), link: UInt64 = 0,
        trusted: Bool = true, candidate: Bool = false, local: Bool = false, addrs: [String] = [],
        relayOnly: Bool = false, through: String? = nil, pairingOpen: Bool = false,
        signedIn: Bool? = nil, group: HostGroup? = nil
    ) -> HostView {
        HostView(
            hostId: id.bytes,
            name: name,
            local: local,
            trusted: trusted,
            candidate: candidate,
            reach: reach,
            group: group ?? standInGroup(reach, candidate: candidate, nearby: !addrs.isEmpty),
            link: link,
            platform: nil,
            version: nil,
            lastDialError: nil,
            addrs: addrs,
            through: through,
            relayOnly: relayOnly,
            pairingOpen: pairingOpen,
            signedIn: signedIn,
            current: true,
            providers: [])
    }
}

@MainActor
final class FleetStoreTests: XCTestCase {
    func testRowsFollowTheRuntimesSectionsAndOrder() {
        let fleet = FleetStore(now: Cards.now)
        fleet.show(Cards.view([Cards.row(1, "one"), Cards.row(2, "two")]), hosts: [Cards.host()])
        XCTAssertEqual(fleet.sections.map(\.kind), [.live])
        XCTAssertEqual(fleet.rows.map(\.name), ["one", "two"])

        // Two asks for the person now: it moves to the section that says so,
        // which every client draws first.
        fleet.show(
            Cards.view([Cards.row(1, "one"), Cards.row(2, "two", attention: .needsYou)]),
            hosts: [Cards.host()])
        XCTAssertEqual(fleet.sections.map(\.kind), [.needsYou, .live])
        XCTAssertEqual(fleet.sections.map { $0.rows.map(\.name) }, [["two"], ["one"]])
        XCTAssertEqual(fleet.rows.map(\.name), ["two", "one"])
    }

    func testTheListsClockIsNeverOlderThanTheRowsItShows() {
        // Ages are read against the moment the list was last ordered. A row
        // whose state changed after that, as every row of a list left open
        // does, reads "0s" until the person pulls the list again: a phone left
        // on its Agents tab said "0s" for minutes while the terminal counted.
        let fleet = FleetStore(now: Cards.now)
        fleet.show(Cards.view([Cards.row(1, "pa", minutesAgo: -3)]), hosts: [Cards.host()])
        let row = fleet.rows[0]
        XCTAssertGreaterThanOrEqual(
            fleet.orderedAt, row.lastActivity,
            "ages are read against \(fleet.orderedAt), before the row's own change at \(row.lastActivity), so it reads \(row.age(at: fleet.orderedAt))")
    }

    /// An agent that exited and nobody closed is an ordinary row; a
    /// closed one is put away in its own section, which the subtitle does
    /// not count.
    func testOnlyClosedAgentsArePutAway() {
        let fleet = FleetStore(now: Cards.now)
        fleet.show(
            Cards.view([
                Cards.row(1, "live"), Cards.row(2, "done", attention: .exited),
                Cards.row(3, "put-away", attention: .exited, filing: .closed),
            ], needYou: 1), hosts: [])
        XCTAssertEqual(fleet.sections.map(\.kind), [.live, .closed])
        XCTAssertEqual(fleet.sections[0].rows.map(\.name), ["live", "done"])
        XCTAssertEqual(fleet.closed?.rows.map(\.name), ["put-away"])
        XCTAssertEqual(fleet.subtitle, "1 need you · 2 agents")
    }

    /// Pinned agents sit in their own section, above what needs the person.
    func testPinnedAgentsLeadTheList() {
        let fleet = FleetStore(now: Cards.now)
        fleet.show(
            Cards.view([
                Cards.row(1, "kept", filing: .pinned), Cards.row(2, "asks", attention: .needsYou),
            ]), hosts: [])
        XCTAssertEqual(fleet.sections.map(\.kind), [.pinned, .needsYou])
        XCTAssertTrue(fleet.rows[0].pinned)
    }

    func testARowCarriesItsSecondLine() {
        var row = Cards.row(1, "fixer")
        row.secondLine = .lastSaid("Done: the tests pass.")
        let fleet = FleetStore(now: Cards.now)
        fleet.show(Cards.view([row]), hosts: [])
        XCTAssertEqual(fleet.rows[0].secondLine, .lastSaid("Done: the tests pass."))
    }

    func testTheStoreKeepsWhetherRowsNameTheirDevice() {
        let fleet = FleetStore(now: Cards.now)
        fleet.show(Cards.view([Cards.row(1, "a")]), hosts: [])
        XCTAssertFalse(fleet.namesDevices)
        fleet.show(Cards.view([Cards.row(1, "a")], namesDevices: true), hosts: [])
        XCTAssertTrue(fleet.namesDevices)
        XCTAssertTrue(fleet.still().namesDevices)
    }

    func testTheSubtitleCountsWhoNeedsYou() {
        let fleet = FleetStore(now: Cards.now)
        fleet.show(Cards.view([Cards.row(1, "a", attention: .working), Cards.row(2, "b")]), hosts: [])
        XCTAssertEqual(fleet.subtitle, "Nothing needs you · 1 working")
        // The counts are the runtime's, whatever the rows show.
        fleet.show(Cards.view([Cards.row(1, "a", attention: .starting)], working: 3), hosts: [])
        XCTAssertEqual(fleet.subtitle, "Nothing needs you · 3 working")
        XCTAssertEqual(fleet.working, 3)
        fleet.show(Cards.view([Cards.row(1, "a", attention: .needsYou), Cards.row(2, "b")]), hosts: [])
        XCTAssertEqual(fleet.subtitle, "1 need you · 2 agents")
    }

    func testAFamilyCountsTheMembersItStandsFor() {
        let fleet = FleetStore(now: Cards.now)
        // The lead stands for itself and the helper that needs you.
        let lead = Cards.row(1, "lead", children: 1, family: .needsYou, members: 2, memberAsks: true)
        fleet.show(Cards.view([lead, Cards.row(3, "other")], needYou: 1), hosts: [])
        XCTAssertEqual(fleet.subtitle, "1 need you · 3 agents")
        XCTAssertEqual(fleet.needYou, 1)
    }

    func testOnlyARelayLinkThePersonMustMendIsTrouble() {
        let fleet = FleetStore(now: Cards.now)
        fleet.show(Cards.view([Cards.row(1, "a")]), hosts: [Cards.host(reach: .offline(.plain))])
        XCTAssertEqual(fleet.unreachableHost, "desk")
        XCTAssertNil(fleet.relayTrouble, "an offline machine is its rows' to show")
        fleet.relay(.signInAgain)
        XCTAssertEqual(fleet.relayTrouble, "Sign in again for relayed connections")
        fleet.relay(.versionMismatch)
        XCTAssertEqual(fleet.relayTrouble, "Update amux for relayed connections")
        fleet.relay(.connecting)
        XCTAssertNil(fleet.relayTrouble, "a link coming up is not trouble")
        fleet.relay(.retrying)
        XCTAssertNil(fleet.relayTrouble, "nor is one coming back")
    }

    func testAKindThisBuildCannotOpenIsListedButNotReadable() {
        let fleet = FleetStore(now: Cards.now)
        fleet.show(Cards.view([Cards.row(1, "a", kind: .unspecified)]), hosts: [])
        XCTAssertFalse(fleet.rows[0].readable)
    }
}

/// The group the runtime gives a host reached as `reach`, for fixtures: a
/// host nobody paired reads Local when found nearby, else Relayed.
func standInGroup(_ reach: Reach, candidate: Bool = false, nearby: Bool = false) -> HostGroup {
    if candidate { return nearby ? .local : .relayed }
    switch reach {
    case .online(.local): return .local
    case .online(.direct): return .direct
    case .online(.relay): return .relayed
    case .online(.ssh): return .ssh
    case .online(.unspecified): return .online
    case .away: return .away
    case .offline: return .offline
    }
}
