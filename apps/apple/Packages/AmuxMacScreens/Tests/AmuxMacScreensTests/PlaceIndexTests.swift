import AmuxValues
import XCTest

@testable import AmuxMacScreens

/// What the place picker lists: recent folders wherever they are, and what
/// a search or a typed path comes to on each device.
@MainActor
final class PlaceIndexTests: XCTestCase {
    func testRecentSpansTheDevicesInReachNewestFirst() {
        XCTAssertEqual(index.recent.map(\.directory.path), ["/srv/amux", "/Users/ada/src/amux", "/Users/ada/notes"])
        XCTAssertEqual(index.recent.first?.host, [2])
    }

    func testASearchFindsFoldersOnEveryDeviceNearestFirst() {
        let found = index.found("amux")
        XCTAssertEqual(found.map(\.title), ["This Mac", "box", "away"])
        XCTAssertEqual(
            found[0].rows.map(\.directory.path), ["/Users/ada/src/amux", "/Users/ada/src/amux-web", "/Users/ada/amux.old/site"],
            "its name, then names it starts, then paths it is in")
        XCTAssertEqual(found[2].rows.map(\.online), [false], "an offline device's is shown, not for taking")
        XCTAssertTrue(index.found("zebra").isEmpty)
    }

    func testAPathNoDeviceListsCanBeUsedOnEachThatCouldHoldIt() {
        let found = index.found("/opt/new")
        XCTAssertEqual(found.map(\.title), ["This Mac", "box"], "not on Windows, nor out of reach")
        XCTAssertEqual(found.flatMap(\.rows).map(\.typed), [true, true])
        XCTAssertEqual(found[0].rows[0].directory.name, "new")

        XCTAssertEqual(index.found("C:\\src\\new").map(\.title), ["pc"])
        XCTAssertEqual(index.found("~/src/new").map(\.title), ["This Mac", "box", "pc"])
    }

    func testAPathTypedWholeIsTheFolderListedThere() {
        let mac = index.found("~/src/amux")[0]
        XCTAssertEqual(mac.rows.first?.directory.path, "/Users/ada/src/amux")
        XCTAssertFalse(mac.rows.contains(where: \.typed))
        // Part of one: what is listed first, then the path as typed.
        XCTAssertEqual(index.found("~/src/am")[0].rows.map(\.typed), [false, false, true])
    }

    private let index = PlaceIndex(devices: [
        DevicePlaces(
            host: host(1, "mac", .macos, local: true),
            repositories: [folder("/Users/ada/amux.old/site"), folder("/Users/ada/src/amux-web"), folder("/Users/ada/src/amux", at: 20)],
            recent: [folder("/Users/ada/notes", at: 10)]),
        DevicePlaces(host: host(2, "box", .linux), repositories: [folder("/srv/amux", at: 30)]),
        DevicePlaces(host: host(3, "pc", .windows), history: [folder("D:\\work")]),
        DevicePlaces(host: host(4, "away", .macos, reach: .offline(.plain)), recent: [folder("/Users/ada/amux", at: 40)]),
    ])

    private static func folder(_ path: String, at: Int64? = nil) -> Directory {
        Directory(
            path: path, name: path.split { $0 == "/" || $0 == "\\" }.last.map(String.init) ?? path, repository: nil,
            lastUsedMs: at)
    }

    private static func host(
        _ id: UInt8, _ name: String, _ platform: Platform, reach: Reach = .online(.direct), local: Bool = false
    ) -> HostView {
        HostView(
            hostId: [id], name: name, local: local, trusted: true, candidate: false, reach: reach,
            group: local ? .thisDevice : reach == .online(.direct) ? .direct : .offline, link: 0, platform: platform,
            version: "", lastDialError: nil, addrs: [], through: nil, relayOnly: false, pairingOpen: false, signedIn: true,
            current: true, providers: [])
    }
}
