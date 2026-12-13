import AmuxValues
import XCTest

/// What the app tells a person who is not looking at it when a device asks
/// this Mac to pair, and an app opened only for that quitting again.
@MainActor
final class AskNotices: XCTestCase {
    private let posted = PostedNotices()
    private var inFront = false
    private var quits = 0

    private func model(openedForAsk: Bool = false) -> AppModel {
        AppModel(
            openedForAsk: openedForAsk, notices: posted, inFront: { [unowned self] in inFront },
            quit: { [unowned self] in quits += 1 })
    }

    private func ask(
        _ name: String, _ token: UInt8, of profile: String = "personal", answered: Bool = false
    ) -> WaitingAsk {
        WaitingAsk(
            profile: profile, token: [token],
            device: PairingDevice(hostId: Array(repeating: token, count: 16), name: name, platform: .macos),
            digits: "482 913", answered: answered, untilMs: 0, others: PairOthers(names: [], on: false))
    }

    func testAnAskIsToldWhileAmuxIsNotInFrontAndNoLongerOnceItIsOver() {
        let model = model()
        model.asksMoved([ask("laptop", 1)])
        XCTAssertEqual(posted.up.map(\.title), ["laptop wants to pair"])
        XCTAssertEqual(posted.up.map(\.body), ["Check that laptop shows 482 913."])

        model.asksMoved([ask("laptop", 1), ask("studio", 2)])
        XCTAssertEqual(posted.up.map(\.title), ["laptop wants to pair", "studio wants to pair"], "each is told once")

        model.asksMoved([ask("laptop", 1, answered: true), ask("studio", 2)])
        XCTAssertEqual(posted.up.map(\.title), ["studio wants to pair"], "one answered needs nobody")
        model.asksMoved([])
        XCTAssertEqual(posted.up, [])
        XCTAssertEqual(quits, 0, "the person opened this app")
    }

    func testAnAskIsNotToldToSomebodyLookingAtIt() {
        inFront = true
        model().asksMoved([ask("laptop", 1)])
        XCTAssertEqual(posted.up, [])
    }

    func testAnAppOpenedForAnAskQuitsWithItUnlessItWasOpened() {
        let quiet = model(openedForAsk: true)
        quiet.asksMoved([ask("laptop", 1)])
        XCTAssertEqual(quits, 0)
        quiet.asksMoved([])
        XCTAssertEqual(quits, 1)

        let opened = model(openedForAsk: true)
        opened.asksMoved([ask("laptop", 1)])
        opened.shown()
        opened.asksMoved([])
        XCTAssertEqual(quits, 1, "the person is in it")
    }

    /// The ask can be over before the app is up.
    func testAnAppOpenedForAnAskAlreadyOverQuits() {
        model(openedForAsk: true).asksMoved([])
        XCTAssertEqual(quits, 1)
    }

    func testANoticeNamesAnotherProfileAndClickingItOpensTheQuestionThere() async throws {
        let daemon = try ScratchDaemon()
        defer { daemon.stop() }
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        defer { unsetenv("AMUX_CONFIG") }
        daemon.run(["profile", "new", "Work"])
        let model = model()
        await model.start()
        let work = try XCTUnwrap(model.profiles.first { $0.label == "Work" }?.id)
        let other = try XCTUnwrap(model.profiles.first { $0.id != work }?.id)
        model.selected = other

        let laptop = ask("laptop", 1, of: work)
        model.asksMoved([laptop, ask("studio", 2, of: other)])
        XCTAssertEqual(
            posted.up.map(\.body),
            ["Check that laptop shows 482 913. It asks your Work profile.", "Check that studio shows 482 913."])

        let notice = try XCTUnwrap(posted.up.first)
        model.openAsk(profile: notice.profile, host: notice.host)
        XCTAssertEqual(model.selected, work)
        XCTAssertEqual(model.place.surface, .hosts)
        XCTAssertEqual(model.place.host, laptop.device.hostId)
    }
}

/// Notices kept for a test to read.
@MainActor
final class PostedNotices: Notices {
    private(set) var up: [AskNotice] = []
    private(set) var permission = 0
    func post(_ notice: AskNotice) { up.append(notice) }
    func withdraw(_ ids: [String]) { up.removeAll { ids.contains($0.id) } }
    func askPermission() { permission += 1 }
}
