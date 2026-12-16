import AmuxCore
import Foundation
import XCTest
@testable import AmuxFeatures
@testable import AmuxWords

/// What a device's row and its page say about it.
@MainActor
final class HostsWordingTests: XCTestCase {
    private var calendar = Calendar(identifier: .gregorian)
    private let now = Date(timeIntervalSince1970: 1_797_000_000)  // 11 Dec 2026

    private func host(
        _ line: DeviceLine? = nil, place: DevicePlace = .paired, fresh: Bool = false, seen: Int64? = nil,
        introducedBy: String? = nil, reach: Reach = .online(.direct), platform: Platform? = .macos,
        addrs: [String] = []
    ) -> HostView {
        let resolvedLine: DeviceLine = if let line {
            line
        } else {
            switch place {
            case .thisDevice: .thisDevice
            case .ready: addrs.isEmpty ? .onAccount : .nearby
            case .ignored: addrs.isEmpty ? .notAround : .nearby
            case .paired:
                switch reach {
                case .online(.local): .local
                case .online(.direct): .direct
                case .online(.relay): .relayed
                case .online(.ssh): .ssh
                case .online(.unspecified): .online
                case .away: .away
                case .offline(.revoked): .unpaired
                case .offline(.signedOut): .signedOut
                case .offline(.plain): .offline
                }
            }
        }
        return HostView(
            hostId: [UInt8](repeating: 6, count: 16), name: "studio", place: place, line: resolvedLine,
            fresh: fresh, pairedAtMs: nil, lastSeenMs: seen, introducedBy: introducedBy, unpairOthers: [],
            reach: reach, link: 0, platform: platform, version: nil, lastDialError: nil, addrs: addrs,
            signedIn: nil, current: true, providers: [])
    }

    private func ago(days: Double) -> Int64 {
        Int64((now.timeIntervalSince1970 - days * 86_400) * 1000)
    }

    /// One device and several each read as a sentence, without the `.local`
    /// a Mac adds to its own name.
    func testTheOthersAreNamedInOneSentence() {
        let (one, two) = (["studio.local"], ["iPhone", "winvm"])
        XCTAssertEqual(OthersWords.pair.offer(one), "Also pair it with studio")
        XCTAssertEqual(OthersWords.pair.offer(two), "Also pair it with iPhone and winvm")
        XCTAssertEqual(OthersWords.unpair.offer(one), "Unpair it from studio too")
        XCTAssertEqual(OthersWords.when(one), "When studio is next on")
        XCTAssertEqual(OthersWords.when(two), "Each when it’s next on")
        XCTAssertEqual(OthersWords.unpair.will(two), "iPhone and winvm will unpair it too when they’re next on.")
        XCTAssertEqual(PairingWords.paired("nova", will: []), "Paired with nova")
        XCTAssertEqual(
            PairingWords.paired("nova", will: one), "Paired with nova. studio will pair with it when it’s next on.")
    }

    /// A paired device's row says what it is and how this phone reaches it,
    /// or since when it has been gone.
    func testARowSaysWhatItIsAndHowItStands() {
        XCTAssertEqual(DeviceWords.line(host(), now: now), "macOS · Direct")
        XCTAssertEqual(DeviceWords.line(host(reach: .online(.local)), now: now), "macOS · Local")
        XCTAssertEqual(DeviceWords.line(host(reach: .online(.relay), platform: nil), now: now), "Relayed")
        let gone = host(seen: ago(days: 1), reach: .offline(.plain), platform: .windows)
        XCTAssertEqual(DeviceWords.line(gone, now: now), "Windows · seen yesterday")
        XCTAssertEqual(DeviceWords.status(gone, now: now), "Offline · seen yesterday")
        XCTAssertEqual(DeviceWords.status(host(), now: now), "Connected · Direct")
        XCTAssertEqual(DeviceWords.line(host(reach: .offline(.plain)), now: now), "macOS · Offline")
        XCTAssertEqual(
            DeviceWords.status(host(.notYet, reach: .offline(.plain)), now: now), "Hasn’t connected yet")
        XCTAssertEqual(
            DeviceWords.status(host(reach: .offline(.revoked)), now: now), "Unpaired this phone")
    }

    /// One nobody paired says where it was found; what it runs is on its
    /// page.
    func testADeviceToPairSaysWhereItWasFound() {
        XCTAssertEqual(DeviceWords.line(host(place: .ready, addrs: ["10.0.0.9:7"]), now: now), "Nearby")
        XCTAssertEqual(DeviceWords.line(host(place: .ready), now: now), "On your account")
        XCTAssertEqual(
            DeviceWords.line(host(.through(name: "desk.local"), place: .ready), now: now), "Through desk")
    }

    /// One another device brought along says which, until it is looked at.
    func testAnIntroducedDeviceSaysWhoAddedItWhileItIsNew() {
        let new = host(fresh: true, introducedBy: "laptop", reach: .online(.relay), platform: .linux)
        XCTAssertEqual(DeviceWords.line(new, now: now), "Added by laptop · Relayed")
        XCTAssertEqual(DeviceWords.status(new, now: now), "Added by laptop · Relayed")
        let known = host(introducedBy: "laptop", reach: .online(.relay), platform: .linux)
        XCTAssertEqual(DeviceWords.line(known, now: now), "Linux · Relayed")
    }

    func testADayIsSaidAsAPersonWould() {
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let day = { DeviceWords.day($0, now: self.now, calendar: self.calendar) }
        XCTAssertEqual(day(ago(days: 0)), "today")
        XCTAssertEqual(day(ago(days: -1)), "today", "a clock running ahead is not the future")
        XCTAssertEqual(day(ago(days: 1)), "yesterday")
        XCTAssertTrue(day(ago(days: 35)).contains("Nov"), day(ago(days: 35)))
        XCTAssertFalse(day(ago(days: 35)).contains("2026"))
        XCTAssertTrue(day(ago(days: 400)).contains("2025"))
    }

    /// Unpairing leads with what it takes from the other device, and only a
    /// computer's agents leave the list.
    func testUnpairingSaysWhatTheOtherDeviceLoses() {
        let phone = host(seen: ago(days: 1), reach: .offline(.plain), platform: .ios)
        XCTAssertEqual(
            DeviceWords.unpairing(phone, now: now),
            "Seen yesterday. studio can no longer reach this phone. To undo this, pair again.")
        XCTAssertEqual(
            DeviceWords.unpairing(host(), now: now),
            "Connected now. studio can no longer reach this phone, and its agents leave your list. To undo this, pair again.")
    }

    func testAnAwayDeviceNamesTheFreePlan() {
        XCTAssertEqual(DeviceWords.status(host(reach: .away), now: now), "Online, needs Pro")
    }

    /// One still being dialled as the app comes forward reads as it did when
    /// the app was put away.
    func testADeviceStillBeingDialledIsConnecting() {
        XCTAssertEqual(
            DeviceWords.line(host(.connecting, reach: .offline(.plain)), now: now), "macOS · Connecting")
    }
}
