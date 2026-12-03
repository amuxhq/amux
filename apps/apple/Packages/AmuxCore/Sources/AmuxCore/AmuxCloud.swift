import Foundation

/// Where the account service is.
public struct CloudEndpoint: Sendable, Equatable {
    public var base: URL

    public init(base: URL) {
        self.base = base
    }

    /// The real account service.
    public static let production = CloudEndpoint(base: URL(string: "https://amux.sh")!)

    /// The host this app tells somebody it is sending them to. It is read off
    /// the URL rather than written twice, so the screen cannot name one place
    /// and the hand-off open another.
    public var host: String { base.host() ?? base.absoluteString }

    /// Where somebody is sent to reach a person. Public because the screen
    /// that offers it is not this adapter's, and derived from the same base as
    /// everything else so a build pointed at another service cannot offer to
    /// contact the production one's support.
    public var support: URL { base.appending(path: "support") }

    /// The account's own page on the service, which is always there.
    public var accountPage: URL { base.appending(path: "account") }
}

/// How an account call reaches the shared client: through the bridge, or in
/// a test, a script of answers.
public typealias AccountCalls = @Sendable (AccountRequest) async -> Result<AccountReply, RuntimeFailure>

/// The amux cloud as it really is.
///
/// The calls, their answers and the decisions between them are the shared
/// client's (`AccountRequest`), so the iPhone and Android apps cannot drift
/// apart. What is left here is the phone's own part: the web sign-in sheet,
/// and holding a sign-in's session token in memory until the runtime keeps
/// it. The password is typed on amux.sh, in a browser this app cannot read,
/// which is why the sign-in screen has no field of its own.
public actor AmuxCloudService: CloudService {
    private let endpoint: CloudEndpoint
    private let calls: AccountCalls
    /// Where a bearer comes from once the profile holds the account's session
    /// token (for example, across relaunches).
    private var lender: (@Sendable (AccountId) async -> String?)?
    /// The opaque session token obtained for each account signed in during
    /// this launch, held in memory until handed over to the runtime or
    /// forgotten.
    private var sessions: [AccountId: Session] = [:]

    private struct Session {
        var token: String
        var handedOver = false
    }

    public init(endpoint: CloudEndpoint = .production, calls: @escaping AccountCalls = AmuxCloudService.bridged) {
        self.endpoint = endpoint
        self.calls = calls
    }

    /// The shared client, through the bridge. A call blocks until the
    /// service answers, so it is made off the caller's thread.
    public static let bridged: AccountCalls = { request in
        await Task.detached {
            Bridge.request(.account(request), as: AccountReply.self)
        }.value
    }

    private var cloud: String { endpoint.base.absoluteString }

    public func handOver(_ account: AccountId) -> Handover? {
        guard var session = sessions[account], !session.handedOver else { return nil }
        session.handedOver = true
        sessions[account] = session
        return Handover(cloud: endpoint.base, sessionToken: session.token)
    }

    public func forgetSession(_ account: AccountId) async {
        guard let removed = sessions.removeValue(forKey: account),
              !removed.handedOver, !removed.token.isEmpty else { return }
        _ = await calls(.signOut(cloud: cloud, token: removed.token))
    }

    public func lend(from lender: @escaping @Sendable (AccountId) async -> String?) {
        self.lender = lender
    }

    // MARK: - Signing in

    public func signIn(
        _ intent: SignInIntent, presenting: any WebAuthPresenter
    ) async throws(CloudError) -> SignedInAccount {
        var hint: String?
        if case .returning(let account) = intent { hint = account.email }
        guard case .signInPage(let page) = try await ask(.startSignIn(cloud: cloud, loginHint: hint)),
              let url = URL(string: page.url) else { throw Self.error(.unreadable) }
        let returned = try await presenting.present(url, callbackScheme: page.callbackScheme)
        let finish = AccountRequest.finishSignIn(
            cloud: cloud, page: page, callback: returned.absoluteString)
        guard case .signedIn(let issued) = try await ask(finish) else {
            throw Self.error(.unreadable)
        }
        let id = AccountId(issued.account)
        // In memory and nowhere else. Whoever signed in is not always the
        // account that was asked for, and the token is written down only when
        // somebody keeps the account it belongs to.
        sessions[id] = Session(token: issued.token)
        return SignedInAccount(
            id: id, email: issued.email, displayName: issued.name,
            picture: issued.picture.flatMap(URL.init(string:)))
    }

    // MARK: - What the cloud knows

    public func entitlement(_ id: AccountId) async throws(CloudError) -> Entitlement {
        let reply = try await ask(id) { .access(cloud: cloud, token: $0, store: .appStore) }
        guard case .access(let access) = reply else { throw Self.error(.unreadable) }
        return Self.entitlement(access)
    }

    public func recordPurchase(
        _ id: AccountId, signedTransaction: String
    ) async throws(CloudError) {
        let purchase = StorePurchase.appStore(signedTransaction: signedTransaction)
        try await done(id) { .recordPurchase(cloud: cloud, token: $0, purchase: purchase) }
    }

    // MARK: - Notifications

    public func registerDevice(
        _ id: AccountId, host: HostId, device: PushDevice
    ) async throws(CloudError) {
        let registration = PushRegistration(
            transport: .apns,
            environment: device.environment == .sandbox ? .sandbox : .production,
            token: device.token)
        try await done(id) {
            .registerDevice(cloud: cloud, token: $0, host: host.description, device: registration)
        }
    }

    public func removeDevice(_ id: AccountId, host: HostId) async throws(CloudError) {
        try await done(id) { .removeDevice(cloud: cloud, token: $0, host: host.description) }
    }

    // MARK: - Leaving

    public func requestDeletion(
        _ id: AccountId, confirmedEmail: String
    ) async throws(CloudError) -> DeletionOutcome {
        let reply = try await ask(id) {
            .deleteAccount(cloud: cloud, token: $0, typedAddress: confirmedEmail, store: .appStore)
        }
        switch reply {
        case .deletion(.deleted):
            sessions.removeValue(forKey: id)
            return .deleted
        case .deletion(.blocked(let source, let manageUrl)):
            return .blockedByRenewal(
                source: Self.source(source),
                manageURL: URL(string: manageUrl) ?? endpoint.accountPage)
        default:
            throw Self.error(.unreadable)
        }
    }

    // MARK: - Talking

    /// A bearer for an account: the opaque session token its sign-in obtained
    /// in this launch, or the one borrowed from the runtime's profile.
    private func bearer(for id: AccountId) async throws(CloudError) -> String {
        if let token = sessions[id]?.token, !token.isEmpty {
            return token
        }
        guard let lender, let lent = await lender(id), !lent.isEmpty else {
            throw .unauthenticated
        }
        return lent
    }

    /// Asks as an account. A token the service no longer takes is let go of,
    /// unless a newer sign-in replaced it while the call was out.
    private func ask(
        _ id: AccountId, _ request: (String) -> AccountRequest
    ) async throws(CloudError) -> AccountReply {
        let token = try await bearer(for: id)
        do throws(CloudError) {
            return try await ask(request(token))
        } catch .unauthenticated {
            if sessions[id]?.token == token { sessions.removeValue(forKey: id) }
            throw .unauthenticated
        }
    }

    private func done(
        _ id: AccountId, _ request: (String) -> AccountRequest
    ) async throws(CloudError) {
        guard case .done = try await ask(id, request) else { throw Self.error(.unreadable) }
    }

    private func ask(_ request: AccountRequest) async throws(CloudError) -> AccountReply {
        switch await calls(request) {
        case .failure(let failure): throw .refused(failure.description)
        case .success(.failed(let failure)): throw Self.error(failure)
        case .success(let reply): return reply
        }
    }

    /// What a failure means, in the app's own words. `noSubscription` is not
    /// a failure to report but the second gate the home screen already
    /// draws, so it is said in the words that screen uses.
    static func error(_ failure: AccountFailure) -> CloudError {
        switch failure {
        case .unauthenticated: .unauthenticated
        case .timeout: .timeout
        case .network(let message): .network(message)
        case .noSubscription: .refused("this account has no subscription")
        case .notThisAccount: .refused("that is not this account’s address")
        case .otherSignIn: .refused("that sign-in answered a different request")
        case .noSignIn: .refused("amux.sh sent no sign-in back")
        case .unreadable: .refused("amux.sh answered in a shape this app does not know")
        case .refused(let reason): .refused(reason ?? "amux.sh refused the request")
        }
    }

    static func entitlement(_ access: AccountAccess) -> Entitlement {
        switch access {
        case .notEntitled: .none
        case .active(let grant, let renewsAtMs):
            .active(grant: Self.grant(grant), renews: renewsAtMs.map(Self.date))
        case .lapsed(let grant, let endedAtMs):
            .lapsed(grant: Self.grant(grant), endedAt: Self.date(endedAtMs))
        }
    }

    private static func grant(_ grant: AccountGrant) -> Grant {
        switch grant {
        case .purchased(let source): .purchased(Self.source(source))
        case .granted: .granted
        }
    }

    private static func source(_ source: PurchaseSource) -> EntitlementSource {
        switch source {
        case .appStore: .appStore
        case .playStore: .playStore
        case .web: .web
        }
    }

    private static func date(_ ms: Int64) -> Date {
        Date(timeIntervalSince1970: TimeInterval(ms) / 1000)
    }
}
