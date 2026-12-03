import Foundation
import XCTest
@testable import AmuxCore

/// The shared client's answers, as the test says, and every call it was
/// asked.
///
/// The requests, the answers' shapes and the decisions between them are the
/// shared client's and are tested with it, in Rust. What is tested here is
/// the phone's own part: the sign-in sheet, which token each call carries,
/// what is let go of when, and how each answer reads in this app.
private final class Script: @unchecked Sendable {
    private let lock = NSLock()
    private var answer: (AccountRequest) -> AccountReply
    private(set) var asked: [AccountRequest] = []

    init(_ answer: @escaping (AccountRequest) -> AccountReply) {
        self.answer = answer
    }

    var calls: AccountCalls {
        { request in
            .success(self.lock.withLock {
                self.asked.append(request)
                return self.answer(request)
            })
        }
    }

    func answering(_ answer: @escaping (AccountRequest) -> AccountReply) {
        lock.withLock { self.answer = answer }
    }

    var tokens: [String] {
        lock.withLock { asked.compactMap(Self.token) }
    }

    private static func token(_ request: AccountRequest) -> String? {
        switch request {
        case .startSignIn, .finishSignIn: nil
        case .signOut(_, let token), .access(_, let token, _), .recordPurchase(_, let token, _),
             .registerDevice(_, let token, _, _), .removeDevice(_, let token, _),
             .deleteAccount(_, let token, _, _):
            token
        }
    }
}

/// A presenter that answers with the callback amux.sh would have sent, and
/// records the URL it was handed.
private final class Handed: WebAuthPresenter, @unchecked Sendable {
    private let lock = NSLock()
    private let answer: Result<URL, CloudError>
    private(set) var opened: (URL, String)?

    init(_ answer: Result<URL, CloudError>) {
        self.answer = answer
    }

    func present(_ url: URL, callbackScheme: String) async throws(CloudError) -> URL {
        lock.withLock { opened = (url, callbackScheme) }
        return try answer.get()
    }
}

final class AmuxCloudTests: XCTestCase {
    private let endpoint = CloudEndpoint(base: URL(string: "https://amux.test")!)
    private let page = SignInPage(
        url: "https://amux.test/sign-in/app?state=s1", callbackScheme: "amux",
        verifier: "v1", state: "s1")
    private let callback = URL(string: "amux://callback?code=c1&state=s1")!

    private func issued(_ token: String) -> AccountReply {
        .signedIn(IssuedSession(
            token: token, account: "ada", email: "ada@example.com", name: "Ada",
            picture: "https://amux.test/ada.png"))
    }

    /// A script that signs `ada` in with `token` and answers everything else
    /// with `rest`.
    private func signingIn(
        _ token: String = "tok-1", rest: @escaping (AccountRequest) -> AccountReply = { _ in .done }
    ) -> Script {
        Script { [page, issued] request in
            switch request {
            case .startSignIn: .signInPage(page)
            case .finishSignIn: issued(token)
            default: rest(request)
            }
        }
    }

    private func service(_ script: Script) -> AmuxCloudService {
        AmuxCloudService(endpoint: endpoint, calls: script.calls)
    }

    private func signedIn(_ cloud: AmuxCloudService) async throws -> AccountId {
        try await cloud.signIn(.adding, presenting: Handed(.success(callback))).id
    }

    func testSignInOpensThePageTheClientMadeAndHandsTheCallbackBack() async throws {
        let script = signingIn()
        let presenter = Handed(.success(callback))
        let ada = SignedInAccount(id: AccountId("ada"), email: "ada+work@example.com")
        let account = try await service(script).signIn(.returning(ada), presenting: presenter)

        XCTAssertEqual(account, SignedInAccount(
            id: AccountId("ada"), email: "ada@example.com", displayName: "Ada",
            picture: URL(string: "https://amux.test/ada.png")))
        XCTAssertEqual(presenter.opened?.0, URL(string: page.url))
        XCTAssertEqual(presenter.opened?.1, "amux")
        XCTAssertEqual(script.asked, [
            .startSignIn(cloud: "https://amux.test", loginHint: "ada+work@example.com"),
            .finishSignIn(cloud: "https://amux.test", page: page, callback: callback.absoluteString),
        ])
    }

    func testAddingAnAccountNamesNone() async throws {
        let script = signingIn()
        _ = try await signedIn(service(script))
        XCTAssertEqual(script.asked.first, .startSignIn(cloud: "https://amux.test", loginHint: nil))
    }

    func testClosingTheBrowserIsCancelledAndRedeemsNothing() async {
        let script = signingIn()
        await assert(.cancelled) {
            try await self.service(script).signIn(.adding, presenting: Handed(.failure(.cancelled)))
        }
        XCTAssertEqual(script.asked.count, 1, "only the page was asked for")
    }

    /// Each failure the client names reads in this app's words, and a refusal
    /// keeps the service's own where it gave any.
    func testFailuresReadInTheAppsWords() async throws {
        let cases: [(AccountFailure, CloudError)] = [
            (.unauthenticated, .unauthenticated),
            (.timeout, .timeout),
            (.network(message: "offline"), .network("offline")),
            (.noSubscription, .refused("this account has no subscription")),
            (.notThisAccount, .refused("that is not this account’s address")),
            (.otherSignIn, .refused("that sign-in answered a different request")),
            (.noSignIn, .refused("amux.sh sent no sign-in back")),
            (.unreadable, .refused("amux.sh answered in a shape this app does not know")),
            (.refused(reason: "that transaction belongs to another account"),
             .refused("that transaction belongs to another account")),
            (.refused(reason: nil), .refused("amux.sh refused the request")),
        ]
        for (failure, expected) in cases {
            let cloud = service(signingIn(rest: { _ in .failed(failure) }))
            let account = try await signedIn(cloud)
            await assert(expected) {
                try await cloud.recordPurchase(account, signedTransaction: "jws")
            }
        }
    }

    func testAPurchaseCarriesTheSignedTransactionWholeAsTheAccount() async throws {
        let script = signingIn()
        let cloud = service(script)
        let account = try await signedIn(cloud)
        try await cloud.recordPurchase(account, signedTransaction: "signed.jws.one")
        XCTAssertEqual(script.asked.last, .recordPurchase(
            cloud: "https://amux.test", token: "tok-1",
            purchase: .appStore(signedTransaction: "signed.jws.one")))
    }

    func testAPhonesDeviceIsRegisteredWithTheBearerTheRuntimeLends() async throws {
        let host = HostId(UUID(uuidString: "AAAAAAAA-1111-1111-1111-111111111111")!)
        let script = Script { _ in .done }
        let cloud = service(script)
        await cloud.lend { _ in "lent-1" }
        try await cloud.registerDevice(
            AccountId("ada"), host: host,
            device: PushDevice(token: Data([0xab, 0x01]), environment: .sandbox))
        try await cloud.removeDevice(AccountId("ada"), host: host)
        XCTAssertEqual(script.asked, [
            .registerDevice(
                cloud: "https://amux.test", token: "lent-1",
                host: "aaaaaaaa-1111-1111-1111-111111111111",
                device: PushRegistration(transport: .apns, environment: .sandbox, token: "ab01")),
            .removeDevice(
                cloud: "https://amux.test", token: "lent-1",
                host: "aaaaaaaa-1111-1111-1111-111111111111"),
        ])
    }

    func testTheAccessReadIsTheEntitlementWithItsDates() async throws {
        let renews: Int64 = 1_701_004_800_000
        let script = signingIn(rest: { _ in
            .access(.active(grant: .purchased(.playStore), renewsAtMs: renews))
        })
        let cloud = service(script)
        let account = try await signedIn(cloud)
        let entitlement = try await cloud.entitlement(account)
        XCTAssertEqual(entitlement, .active(
            grant: .purchased(.playStore), renews: Date(timeIntervalSince1970: 1_701_004_800)))
        XCTAssertEqual(script.asked.last, .access(
            cloud: "https://amux.test", token: "tok-1", store: .appStore))

        script.answering { _ in .access(.lapsed(grant: .granted, endedAtMs: 1_699_881_600_000)) }
        let lapsed = try await cloud.entitlement(account)
        XCTAssertEqual(lapsed, .lapsed(
            grant: .granted, endedAt: Date(timeIntervalSince1970: 1_699_881_600)))
        script.answering { _ in .access(.notEntitled) }
        let none = try await cloud.entitlement(account)
        XCTAssertEqual(none, .none)
    }

    func testADeletionSendsWhatWasTypedAndLetsTheSessionGoOnceDone() async throws {
        let script = signingIn(rest: { _ in .deletion(.deleted) })
        let cloud = service(script)
        let account = try await signedIn(cloud)
        let outcome = try await cloud.requestDeletion(account, confirmedEmail: " ADA@example.com ")
        XCTAssertEqual(outcome, .deleted)
        XCTAssertEqual(script.asked.last, .deleteAccount(
            cloud: "https://amux.test", token: "tok-1",
            typedAddress: " ADA@example.com ", store: .appStore))
        let handedOver = await cloud.handOver(account)
        XCTAssertNil(handedOver, "a deleted account's session is gone")
    }

    func testABlockedDeletionOpensThePageTheClientNamed() async throws {
        let script = signingIn(rest: { _ in
            .deletion(.blocked(source: .web, manageUrl: "https://billing.test/session/1"))
        })
        let cloud = service(script)
        let account = try await signedIn(cloud)
        let outcome = try await cloud.requestDeletion(account, confirmedEmail: "ada@example.com")
        XCTAssertEqual(outcome, .blockedByRenewal(
            source: .web, manageURL: URL(string: "https://billing.test/session/1")!))
    }

    /// The opaque session token goes to the runtime once and is handed over
    /// no second time.
    func testTheSessionTokenIsHandedOverOnce() async throws {
        let cloud = service(signingIn())
        let account = try await signedIn(cloud)
        let first = await cloud.handOver(account)
        let second = await cloud.handOver(account)
        XCTAssertEqual(
            first, Handover(cloud: URL(string: "https://amux.test")!, sessionToken: "tok-1"))
        XCTAssertNil(second)
    }

    /// Forgetting a session nothing kept revokes it and drops it; once handed
    /// over, the runtime's own sign-out revokes it, so forgetting sends
    /// nothing a second time.
    func testForgetSessionRevokesOnlyBeforeHandOver() async throws {
        let script = signingIn()
        let cloud = service(script)
        let account = try await signedIn(cloud)
        await cloud.forgetSession(account)
        XCTAssertEqual(script.asked.last, .signOut(cloud: "https://amux.test", token: "tok-1"))
        await assert(.unauthenticated) { try await cloud.entitlement(account) }

        let handed = signingIn("tok-2")
        let handedCloud = service(handed)
        let handedAccount = try await signedIn(handedCloud)
        _ = await handedCloud.handOver(handedAccount)
        await handedCloud.forgetSession(handedAccount)
        XCTAssertEqual(handed.tokens, [], "no sign-out was sent")
    }

    /// A token the service no longer takes is let go of, but a delayed refusal
    /// of an older token must not evict a newer session that signed in while
    /// it was out.
    func testAStaleUnauthorizedDoesNotEvictANewerSession() async throws {
        let gate = Gate()
        let script = Script { _ in .done }
        var issuedTokens = ["tok-1", "tok-2"]
        script.answering { [page, issued] request in
            switch request {
            case .startSignIn: return .signInPage(page)
            case .finishSignIn: return issued(issuedTokens.removeFirst())
            default: return .failed(.unauthenticated)
            }
        }
        let stale: AccountCalls = { request in
            if case .access(_, "tok-1", _) = request { await gate.wait() }
            return await script.calls(request)
        }
        let cloud = AmuxCloudService(endpoint: endpoint, calls: stale)
        let account = try await signedIn(cloud)
        let staleCall = Task { try? await cloud.entitlement(account) }
        await gate.reached()

        _ = try await signedIn(cloud)
        await gate.open()
        _ = await staleCall.value

        let handover = await cloud.handOver(account)
        XCTAssertEqual(handover?.sessionToken, "tok-2")

        // A refusal of the token in use lets it go.
        await assert(.unauthenticated) { try await cloud.entitlement(account) }
        let gone = await cloud.handOver(account)
        XCTAssertNil(gone)
    }

    func testAnAccountThisPhoneHasNotSignedIntoIsUnauthenticated() async {
        let script = signingIn()
        await assert(.unauthenticated) {
            try await self.service(script).entitlement(AccountId("nobody"))
        }
        XCTAssertEqual(script.asked, [], "nothing was asked without a token")
    }

    /// The bridge answers a page of its own making, with nothing sent.
    func testTheBridgedClientMakesASignInPage() async throws {
        let reply = await AmuxCloudService.bridged(
            .startSignIn(cloud: "https://amux.test", loginHint: nil))
        guard case .success(.signInPage(let page)) = reply else {
            return XCTFail("expected a page, got \(reply)")
        }
        XCTAssertTrue(page.url.hasPrefix("https://amux.test/sign-in/app?"), page.url)
        XCTAssertEqual(page.callbackScheme, "amux")
        XCTAssertFalse(page.verifier.isEmpty)
    }

    private func assert<Value>(
        _ expected: CloudError, _ act: () async throws -> Value,
        file: StaticString = #filePath, line: UInt = #line
    ) async {
        do {
            _ = try await act()
            XCTFail("expected \(expected)", file: file, line: line)
        } catch let error as CloudError {
            XCTAssertEqual(error, expected, file: file, line: line)
        } catch {
            XCTFail("expected \(expected), got \(error)", file: file, line: line)
        }
    }
}

/// Holds one call until the test lets it go, and says when it got there.
private actor Gate {
    private var arrived: CheckedContinuation<Void, Never>?
    private var hasArrived = false
    private var release: CheckedContinuation<Void, Never>?

    func wait() async {
        hasArrived = true
        arrived?.resume()
        arrived = nil
        await withCheckedContinuation { release = $0 }
    }

    func reached() async {
        if hasArrived { return }
        await withCheckedContinuation { arrived = $0 }
    }

    func open() {
        release?.resume()
        release = nil
    }
}
