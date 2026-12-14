import AmuxCore
import AmuxValues
import Foundation
import XCTest

@MainActor
final class CrashStoreTests: XCTestCase {
    private var folder: URL!

    override func setUp() async throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: folder)
    }

    private func crash(_ name: String) throws {
        try Data(name.utf8).write(to: folder.appendingPathComponent("\(name).json"))
    }

    private var waiting: Int {
        (try? FileManager.default.contentsOfDirectory(atPath: folder.path).count) ?? 0
    }

    /// The system tells of a crash before there is a profile to hand it to.
    func testACrashWaitsForAProfileAndIsAskedAboutOnce() async throws {
        try crash("one")
        try crash("two")
        let crashes = CrashStore(folder: folder)
        await crashes.report(to: nil)
        XCTAssertNil(crashes.question)
        XCTAssertEqual(waiting, 2)

        let runtime = Reporter(ask: true)
        await crashes.report(to: runtime)
        XCTAssertEqual(crashes.question, .send, "one question, however many crashes")
        XCTAssertEqual(runtime.reported.count, 2)
        XCTAssertEqual(waiting, 0, "handed over once")
        XCTAssertTrue(runtime.sent.isEmpty, "nothing goes before the answer")

        await crashes.send().value
        XCTAssertNil(crashes.question)
        XCTAssertEqual(runtime.sent.count, 2)
    }

    func testNothingIsAskedWhenReportsGoByThemselves() async throws {
        try crash("one")
        let crashes = CrashStore(folder: folder)
        let runtime = Reporter(ask: false)
        await crashes.report(to: runtime)
        XCTAssertEqual(runtime.reported.count, 1)
        XCTAssertNil(crashes.question)
    }

    func testANoSendsNothing() async throws {
        try crash("one")
        let crashes = CrashStore(folder: folder)
        let runtime = Reporter(ask: true)
        await crashes.report(to: runtime)
        crashes.dismiss()
        await crashes.send().value
        XCTAssertNil(crashes.question)
        XCTAssertTrue(runtime.sent.isEmpty)
    }

    func testACrashThatDidNotGoSaysWhyAndGoesWhenTriedAgain() async throws {
        try crash("one")
        let crashes = CrashStore(folder: folder)
        let runtime = Reporter(ask: true)
        runtime.notSent = "offline"
        await crashes.report(to: runtime)
        await crashes.send().value
        XCTAssertEqual(crashes.question, .notSent("offline"))

        runtime.notSent = ""
        await crashes.send().value
        XCTAssertNil(crashes.question)
        XCTAssertEqual(runtime.sent, ["/reports/one", "/reports/one"])
    }
}

private final class Reporter: CrashReporting, @unchecked Sendable {
    let ask: Bool
    var notSent = ""
    private(set) var reported: [Data] = []
    private(set) var sent: [String] = []

    init(ask: Bool) {
        self.ask = ask
    }

    func reportCrash(_ diagnostic: Data) async -> Result<CrashKept, RuntimeFailure> {
        reported.append(diagnostic)
        return .success(CrashKept(reportPath: "/reports/" + String(decoding: diagnostic, as: UTF8.self), ask: ask))
    }

    func sendCrash(_ reportPath: String) async -> Result<ReportSent, RuntimeFailure> {
        sent.append(reportPath)
        return .success(ReportSent(reportPath: reportPath, id: notSent.isEmpty ? "r" : "", receivedAtMs: 0, notSent: notSent))
    }
}
