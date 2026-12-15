import AmuxAppCore
import AmuxCore
import XCTest
@testable import AmuxTestSupport

final class ScriptedCloudTests: XCTestCase {
    func testScriptedSignInAnswersAndRecordsCalls() async {
        var script = CloudScript()
        script.token = "connect-me"
        let cloud = ScriptedSignIn(script: script)

        let went = await cloud.signIn(hint: nil) { _ in }
        guard case .signedIn(let signed) = went else {
            return XCTFail("expected signedIn, got \(went)")
        }
        XCTAssertEqual(signed.email, "ada@example.com")
        XCTAssertEqual(signed.sessionToken, "connect-me")
        XCTAssertEqual(cloud.calls, ["signIn select", "handOver ada"])
    }

    func testScriptedSignInFailureStates() async {
        var cancelScript = CloudScript()
        cancelScript.signIn = "cancelled"
        let cancelled = ScriptedSignIn(script: cancelScript)
        let r1 = await cancelled.signIn(hint: nil) { _ in }
        XCTAssertEqual(r1, .cancelled)

        var refuseScript = CloudScript()
        refuseScript.signIn = "refused"
        refuseScript.reason = "no such account"
        let refused = ScriptedSignIn(script: refuseScript)
        let r2 = await refused.signIn(hint: nil) { _ in }
        XCTAssertEqual(r2, .failed("no such account"))
    }

    func testScriptedStoreRecordsAndHoldsUnfinishedPurchases() async {
        let store = ScriptedPhoneStore()
        let plans = await store.plans()
        guard case .plans(let offered) = plans else {
            return XCTFail("expected plans")
        }
        XCTAssertEqual(offered.count, 2)

        let bought = await store.buy(product: AppStoreFront.yearlyID)
        guard case .bought(let purchase) = bought else {
            return XCTFail("expected bought")
        }
        XCTAssertEqual(store.held.count, 1)
        await store.finish(id: purchase.id)
        XCTAssertTrue(store.held.isEmpty)
        XCTAssertEqual(store.calls, ["plans", "buy \(AppStoreFront.yearlyID)", "finish \(purchase.id)"])
    }
}
