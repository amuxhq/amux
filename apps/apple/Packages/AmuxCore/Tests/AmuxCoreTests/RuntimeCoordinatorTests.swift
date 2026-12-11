import Foundation
import Network
import XCTest

@testable import AmuxCore

/// The shared runtime itself, started in this process on a scratch
/// directory: what the app does at every launch, with no machine to reach.
/// Signing in binds against an account service served on loopback, which
/// knows every account and signs its tokens in plain text.
@MainActor
final class RuntimeCoordinatorTests: XCTestCase {
    private var support: URL!

    override func setUp() async throws {
        support = FileManager.default.temporaryDirectory
            .appendingPathComponent("runtime-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: support)
    }

    private func coordinator(_ registry: AccountRegistry) -> RuntimeCoordinator {
        RuntimeCoordinator(
            registry: registry, support: support, deviceName: "Test Phone",
            signedOut: StoreBundle(account: AccountId("signed-out")),
            options: .init(discoveryScope: "unit-\(UUID().uuidString)", lanBind: "127.0.0.1:0"))
    }

    private func eventually(
        _ what: String, _ check: @MainActor () -> Bool, file: StaticString = #filePath,
        line: UInt = #line
    ) async {
        let deadline = Date().addingTimeInterval(30)
        while !check() {
            if Date() > deadline {
                XCTFail("never saw \(what)", file: file, line: line)
                return
            }
            try? await Task.sleep(for: .milliseconds(20))
        }
    }

    private func sign(
        _ coordinator: RuntimeCoordinator, in account: String, at service: FakeAccountService,
        file: StaticString = #filePath, line: UInt = #line
    ) async {
        let bound = await coordinator.bind(
            AccountId(account), cloud: service.url, sessionToken: "amux_\(account)")
        if case .failure(let why) = bound {
            XCTFail("\(account) did not sign in: \(why)", file: file, line: line)
            return
        }
        // The sign-in's answer can come before the profile list that names
        // the account, and the account goes on screen with that list.
        await eventually("\(account) on screen", {
            guard let listed = coordinator.profiles.first(where: { $0.subject == account })
            else { return false }
            return coordinator.profile?.id == listed.id
        }, file: file, line: line)
    }

    private func binding(_ coordinator: RuntimeCoordinator, _ profile: String?) -> AccountBinding? {
        coordinator.profiles.first { $0.id == profile }?.account.binding
    }

    func testTheSignedOutPhoneStartsItsOwnProfileAndListsItself() async {
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        let runtime = await coordinator.started()
        XCTAssertNotNil(runtime)
        XCTAssertNil(coordinator.storeFailure)
        XCTAssertEqual(coordinator.profiles.count, 1)
        XCTAssertEqual(coordinator.profile?.id, registry.unbound)
        let stores = coordinator.stores
        XCTAssertTrue(stores === coordinator.signedOutStores)
        await eventually("this phone listed") { stores.hosts.local != nil }
        XCTAssertEqual(stores.hosts.local?.name, "Test Phone")
        XCTAssertTrue(stores.fleet.rows.isEmpty)
        await eventually("the account read") { stores.hosts.account != nil }
        XCTAssertEqual(stores.hosts.account?.binding, .unbound)
        await eventually("the roster read") { stores.hosts.roster != nil }
        XCTAssertEqual(stores.hosts.roster?.identity.name, "Test Phone")
        XCTAssertEqual(stores.hosts.roster?.identity.fingerprint.count, 64)
        XCTAssertTrue(stores.hosts.devices.isEmpty)
        XCTAssertTrue(FileManager.default.fileExists(atPath: coordinator.directory.path))
    }

    func testTheRuntimeLendsNoBearerBeforeAnySignIn() async {
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        guard let runtime = await coordinator.started(), let profile = coordinator.profile else {
            return XCTFail("the runtime did not start")
        }
        guard case .failure = await runtime.accessToken(profile: profile.id) else {
            return XCTFail("a bearer was lent for no account")
        }
        runtime.discovered([Found(
            hostId: HostId(UUID()).bytes, name: "elsewhere", addrs: ["127.0.0.1:9"],
            scope: "another-scope", pairingOpen: false)])
        guard case .success(let trusting) = await runtime.trustingProfiles(hostId: HostId(UUID()).bytes),
              trusting.isEmpty else {
            return XCTFail("a profile trusts a machine nobody paired")
        }
    }

    /// Put away, only the chats a push opens keep a source; in front of
    /// somebody, every listed agent does.
    func testBackgroundAndForegroundSwitchTheSourcePolicy() async {
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        guard await coordinator.started() != nil, let profile = coordinator.profile else {
            return XCTFail("the runtime did not start")
        }
        XCTAssertTrue(listsSources(profile.runtime, profile.id))
        coordinator.setActive(false)
        XCTAssertFalse(listsSources(profile.runtime, profile.id))
        coordinator.setActive(true)
        XCTAssertTrue(listsSources(profile.runtime, profile.id))
    }

    func testAPushInTheBackgroundWarmsItsChatUnderTheOnDemandPolicy() async {
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        guard await coordinator.started() != nil, let profile = coordinator.profile else {
            return XCTFail("the runtime did not start")
        }
        XCTAssertTrue(listsSources(profile.runtime, profile.id))
        // No machine is paired, so no profile trusts the host and no chat is
        // opened; what matters is the policy the wake left behind.
        let agent = AgentKey(host: HostId(UUID()), agent: UUID())
        let warmed = await coordinator.warm(agent, inBackground: true, within: .milliseconds(300))
        XCTAssertEqual(warmed, .unknownHost, "no profile trusts a host nobody paired")
        XCTAssertFalse(listsSources(profile.runtime, profile.id), "a background wake opens only the chat it names")
        coordinator.setActive(true)
        XCTAssertTrue(listsSources(profile.runtime, profile.id), "the foreground lists every agent again")
    }

    /// A signed-out phone in front of somebody, linked to a desk it paired
    /// (another profile of the same installation), whose pushed chats open
    /// and never catch up, so a push waits out its whole limit.
    private func phoneLinkedToADesk() async throws -> (RuntimeCoordinator, Profile, HostId) {
        let coordinator = RuntimeCoordinator(
            registry: AccountRegistry(), support: support, deviceName: "Test Phone",
            signedOut: StoreBundle(account: AccountId("signed-out"), opener: { agent in
                let chat = CaughtUpSession(id: 1, agent: agent)
                chat.current = false
                return chat
            }),
            options: .init(discoveryScope: "unit-\(UUID().uuidString)", lanBind: "127.0.0.1:0"))
        coordinator.start()
        guard let runtime = await coordinator.started(), let phone = coordinator.profile else {
            coordinator.stop()
            throw Refused("the runtime did not start")
        }
        guard case .success(let desk) = await runtime.createProfile(),
              case .success(let link) = await runtime.offerPairing(profile: desk.id),
              case .success(let pending) = await phone.beginPair(.link(link)),
              case .success = await phone.confirmPair(token: pending.token),
              let host = HostId(bytes: pending.hostId) else {
            coordinator.stop()
            throw Refused("the desk did not pair")
        }
        await eventually("the desk reached") { online(coordinator, host) }
        return (coordinator, phone, host)
    }

    private func online(_ coordinator: RuntimeCoordinator, _ host: HostId) -> Bool {
        coordinator.stores.fleet.machines.contains { $0.hostId == host.bytes && $0.online }
    }

    /// Somebody opens the app while a push that woke it in the background
    /// is still waiting for its chat. Coming to the front finds the links
    /// already up, so the push's end must not close them: the system
    /// suspends only an app that is still in the background.
    func testComingForwardDuringAPushKeepsTheLinksUp() async throws {
        let (coordinator, phone, host) = try await phoneLinkedToADesk()
        defer { coordinator.stop() }
        let agent = AgentKey(host: host, agent: UUID())
        let pushed = Task {
            await coordinator.warm(agent, inBackground: true, within: .seconds(1))
        }
        await eventually("the pushed chat opening") { coordinator.stores.holds(agent) }
        coordinator.setActive(true)
        let warmed = await pushed.value
        XCTAssertEqual(warmed, .behind, "the chat never caught up")
        await coordinator.pushFinished()

        XCTAssertEqual(coordinator.fedLifecycles?.last, .foreground)
        XCTAssertFalse(
            coordinator.fedLifecycles?.contains(.suspending) ?? true,
            "a push that ended in front of somebody suspended the runtime")
        XCTAssertTrue(online(coordinator, host), "the desk's link closed")
        guard case .success = await phone.directories(hostId: host.bytes, query: "", limit: 1)
        else {
            return XCTFail("a call to the desk did not reach it")
        }
    }

    /// The app is put away with a preview's connection open and opened again
    /// within the wait that keeps it: nothing is suspended, and the runtime
    /// answers all along, the wait never holding its queue.
    func testComingBackWhileAPreviewIsHeldSuspendsNothing() async throws {
        let (coordinator, phone, host) = try await phoneLinkedToADesk()
        defer { coordinator.stop() }
        coordinator.previewsOpen = { true }
        coordinator.setActive(false)
        let suspending = Task { await coordinator.suspending() }
        guard case .success = await phone.directories(hostId: host.bytes, query: "", limit: 1) else {
            return XCTFail("the runtime did not answer during the wait")
        }
        coordinator.setActive(true)
        await suspending.value

        XCTAssertEqual(coordinator.fedLifecycles?.last, .foreground)
        XCTAssertFalse(coordinator.fedLifecycles?.contains(.suspending) ?? true, "the runtime was suspended in front of somebody")
        XCTAssertTrue(online(coordinator, host), "the desk's link closed")
    }

    /// A push that ends in the background suspends the runtime, as the
    /// system is about to suspend the app; somebody opening the app just
    /// after still finds every link dialled again.
    func testAForegroundJustAfterAPushSuspendsResumes() async throws {
        let (coordinator, phone, host) = try await phoneLinkedToADesk()
        defer { coordinator.stop() }
        let agent = AgentKey(host: host, agent: UUID())
        _ = await coordinator.warm(agent, inBackground: true, within: .milliseconds(300))
        let finishing = Task { await coordinator.pushFinished() }
        await eventually("the suspend decided") { coordinator.fedLifecycles?.last == .suspending }
        coordinator.setActive(true)
        await finishing.value

        XCTAssertEqual(coordinator.fedLifecycles.map { Array($0.suffix(2)) }, [.suspending, .foreground])
        // The fleet can still show the link from before the suspend while
        // the phone dials the desk again, so the call itself is what says
        // the link is back; one made while it is down is refused at once.
        let deadline = Date().addingTimeInterval(30)
        var answered = await phone.directories(hostId: host.bytes, query: "", limit: 1)
        while case .failure = answered, Date() < deadline {
            try? await Task.sleep(for: .milliseconds(100))
            answered = await phone.directories(hostId: host.bytes, query: "", limit: 1)
        }
        guard case .success = answered else {
            return XCTFail("a call to the desk never reached it: \(answered)")
        }
    }

    func testTheFirstSignInTakesOverTheProfileNobodySignedInOn() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        guard let runtime = await coordinator.started() else {
            return XCTFail("the runtime did not start")
        }
        let before = coordinator.profile?.id
        await sign(coordinator, in: "ada", at: service)
        XCTAssertEqual(registry.selected, AccountId("ada"))
        XCTAssertEqual(registry.profile, before, "ada keeps what the phone paired before")
        XCTAssertEqual(coordinator.profiles.count, 1)
        XCTAssertNil(registry.unbound)
        XCTAssertEqual(coordinator.profile?.id, before)
        XCTAssertTrue(coordinator.stores === registry.stores)
        let stores = coordinator.stores
        await eventually("ada's stores fed") { stores.hosts.local != nil }
        await eventually("ada's account read") { stores.hosts.account?.binding == .signedIn }
        XCTAssertEqual(stores.hosts.account?.email, "ada@example.com")
        guard case .success(let bearer) = await runtime.accessToken(profile: before ?? "")
        else {
            return XCTFail("ada's profile lends no bearer")
        }
        XCTAssertEqual(bearer.bearer, "amux_ada")
        let lent = await coordinator.bearer(for: AccountId("ada"))
        XCTAssertEqual(lent, "amux_ada")
    }

    /// A second account is a profile of its own and goes on screen; the
    /// first stays signed in, its relay link up. Switching back does not
    /// stop the runtime, and each account's fleet is its own.
    func testASecondAccountGetsItsOwnProfileAndBothStaySignedIn() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        guard let runtime = await coordinator.started() else {
            return XCTFail("the runtime did not start")
        }
        await sign(coordinator, in: "ada", at: service)
        let ada = registry.profile
        let adaStores = coordinator.stores
        await eventually("ada's phone listed") { adaStores.hosts.local != nil }
        let adaHost = adaStores.hosts.local?.hostId

        await sign(coordinator, in: "bob", at: service)
        XCTAssertEqual(registry.selected, AccountId("bob"))
        let bob = registry.profile
        XCTAssertNotNil(bob)
        XCTAssertNotEqual(bob, ada)
        XCTAssertEqual(coordinator.profile?.id, bob)
        XCTAssertEqual(registry.accounts.map(\.profile).sorted(), [ada, bob].compactMap { $0 }.sorted())
        XCTAssertEqual(binding(coordinator, ada), .signedIn)
        XCTAssertEqual(binding(coordinator, bob), .signedIn)
        XCTAssertTrue(listsSources(runtime, bob ?? ""))
        XCTAssertFalse(listsSources(runtime, ada ?? ""), "only the profile on screen lists")
        let bobStores = coordinator.stores
        await eventually("bob's phone listed") { bobStores.hosts.local != nil }
        XCTAssertNotEqual(bobStores.hosts.local?.hostId, adaHost, "each account's fleet is its own")

        registry.select(AccountId("ada"))
        XCTAssertTrue(coordinator.runtime === runtime, "switching never restarts the runtime")
        XCTAssertEqual(coordinator.profile?.id, ada)
        XCTAssertEqual(binding(coordinator, ada), .signedIn)
        XCTAssertEqual(binding(coordinator, bob), .signedIn)
        let shown = coordinator.stores
        await eventually("ada's fleet shown again") { shown.hosts.local?.hostId == adaHost }
    }

    func testSigningOutKeepsTheProfileTiedToItsAccount() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        _ = await coordinator.started()
        await sign(coordinator, in: "ada", at: service)
        let ada = registry.profile
        await coordinator.signOut(AccountId("ada"))
        XCTAssertEqual(registry.selected, AccountId("ada"), "it stays on screen")
        XCTAssertEqual(registry.selectedAccount?.signedIn, false)
        XCTAssertEqual(registry.selectedAccount?.account.email, "ada@example.com")
        XCTAssertEqual(binding(coordinator, ada), .signedOut)
        await sign(coordinator, in: "ada", at: service)
        XCTAssertEqual(registry.profile, ada, "signing back in finds the same profile")
        XCTAssertEqual(registry.selectedAccount?.signedIn, true)
    }

    func testRemovingTheOnlyAccountLeavesAFreshProfileNobodySignedInOn() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        _ = await coordinator.started()
        await sign(coordinator, in: "ada", at: service)
        let ada = registry.profile
        await coordinator.remove(AccountId("ada"))
        XCTAssertNil(registry.selected)
        XCTAssertTrue(registry.accounts.isEmpty)
        XCTAssertEqual(coordinator.profiles.count, 1)
        XCTAssertNotNil(registry.unbound)
        XCTAssertNotEqual(registry.unbound, ada)
        XCTAssertEqual(coordinator.profile?.id, registry.unbound)
        XCTAssertTrue(coordinator.stores === coordinator.signedOutStores)
    }

    func testTheAccountOnScreenSurvivesARelaunch() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let file = support.appendingPathComponent("accounts.json")
        let first = AccountRegistry(file: file)
        let coordinator = coordinator(first)
        coordinator.start()
        _ = await coordinator.started()
        await sign(coordinator, in: "ada", at: service)
        await sign(coordinator, in: "bob", at: service)
        first.select(AccountId("ada"))
        let ada = first.profile
        coordinator.stop()

        let again = AccountRegistry(file: file)
        let relaunched = self.coordinator(again)
        defer { relaunched.stop() }
        relaunched.start()
        _ = await relaunched.started()
        XCTAssertEqual(again.selected, AccountId("ada"))
        XCTAssertEqual(again.profile, ada)
        XCTAssertEqual(relaunched.profile?.id, ada)
        XCTAssertEqual(Set(again.accounts.map(\.id)), [AccountId("ada"), AccountId("bob")])
        await eventually("both signed in") {
            binding(relaunched, ada) == .signedIn
                && relaunched.profiles.filter { $0.account.binding == .signedIn }.count == 2
        }
    }

    /// A push names a host and an agent only. The account it is for is the
    /// one whose profile trusts that host: off screen, it goes on screen,
    /// under the on-demand policy; on screen, nothing moves; a host nobody
    /// trusts is left alone.
    /// A coordinator whose stores open every pushed chat caught up, with ada
    /// and then bob signed in: bob is on screen.
    private func twoAccounts(
        _ service: FakeAccountService
    ) async throws -> (RuntimeCoordinator, AccountRegistry, Runtime, ada: String, bob: String) {
        let registry = AccountRegistry(makeStores: { account in
            StoreBundle(account: account, opener: { agent in CaughtUpSession(id: 1, agent: agent) })
        })
        let coordinator = coordinator(registry)
        coordinator.start()
        guard let runtime = await coordinator.started() else {
            coordinator.stop()
            throw Refused("the runtime did not start")
        }
        await sign(coordinator, in: "ada", at: service)
        let ada = try XCTUnwrap(registry.profile)
        await sign(coordinator, in: "bob", at: service)
        let bob = try XCTUnwrap(registry.profile)
        return (coordinator, registry, runtime, ada, bob)
    }

    /// A machine the named profiles trust: another profile of this
    /// installation, which each pairs with by a link it offers.
    private func desk(
        _ coordinator: RuntimeCoordinator, _ runtime: Runtime, trustedBy profiles: [String]
    ) async throws -> HostId {
        guard case .success(let desk) = await runtime.createProfile() else {
            throw Refused("no desk profile")
        }
        var host: HostId?
        for profile in profiles {
            guard case .success(let link) = await runtime.offerPairing(profile: desk.id)
            else {
                throw Refused("no pairing link offered")
            }
            let fleet = try runtime.open(profile) { _ in }
            defer { fleet.close() }
            guard case .success(let pending) = await fleet.beginPair(.link(link)),
                  case .success = await fleet.confirmPair(token: pending.token) else {
                throw Refused("\(profile) did not pair")
            }
            host = HostId(bytes: pending.hostId)
        }
        return try XCTUnwrap(host)
    }

    func testAPushWakesTheAccountWhoseProfileTrustsItsHost() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let (coordinator, registry, runtime, ada, bob) = try await twoAccounts(service)
        defer { coordinator.stop() }
        let host = try await desk(coordinator, runtime, trustedBy: [ada])
        XCTAssertEqual(registry.selected, AccountId("bob"))
        var changed = 0
        coordinator.accountChanged = { changed += 1 }
        let live = { coordinator.profiles.filter { $0.account.binding == .signedIn }.map(\.id).sorted() }
        let both = [ada, bob].sorted()

        // The host of an account off screen, pushed in the background.
        let work = AgentKey(host: host, agent: UUID())
        let offScreen = await coordinator.warm(work, inBackground: true, within: .seconds(5))
        XCTAssertEqual(offScreen, .current)
        XCTAssertEqual(registry.selected, AccountId("ada"))
        XCTAssertEqual(coordinator.profile?.id, ada)
        XCTAssertEqual(changed, 1, "the pages of the account left are dropped")
        XCTAssertEqual(live(), both, "every bound profile keeps its relay link")
        XCTAssertFalse(listsSources(runtime, ada), "a background wake opens only its chat")

        // The host of the account on screen: nothing moves.
        let again = AgentKey(host: host, agent: UUID())
        let onScreen = await coordinator.warm(again, inBackground: true, within: .seconds(5))
        XCTAssertEqual(onScreen, .current)
        XCTAssertEqual(registry.selected, AccountId("ada"))
        XCTAssertEqual(changed, 1)
        XCTAssertEqual(live(), both)

        // A host nobody here trusts.
        let stranger = AgentKey(host: HostId(UUID()), agent: UUID())
        let unknown = await coordinator.warm(stranger, inBackground: true, within: .seconds(5))
        XCTAssertEqual(unknown, .unknownHost)
        XCTAssertEqual(registry.selected, AccountId("ada"))
        XCTAssertEqual(live(), both)
        XCTAssertFalse(coordinator.stores.holds(stranger))
    }

    /// A host the account on screen trusts keeps it there, even when an
    /// older account's profile trusts it too.
    func testAPushKeepsTheAccountOnScreenWhenItsProfileTrustsTheHost() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let (coordinator, registry, runtime, ada, bob) = try await twoAccounts(service)
        defer { coordinator.stop() }
        let host = try await desk(coordinator, runtime, trustedBy: [ada, bob])
        guard case .success(let trusting) = await runtime.trustingProfiles(hostId: host.bytes)
        else {
            return XCTFail("the runtime did not answer")
        }
        XCTAssertEqual(trusting, [ada, bob], "oldest first")
        var changed = 0
        coordinator.accountChanged = { changed += 1 }

        let work = AgentKey(host: host, agent: UUID())
        let warmed = await coordinator.warm(work, inBackground: true, within: .seconds(5))
        XCTAssertEqual(warmed, .current)
        XCTAssertEqual(registry.selected, AccountId("bob"))
        XCTAssertEqual(coordinator.profile?.id, bob)
        XCTAssertEqual(changed, 0)
        XCTAssertEqual(binding(coordinator, ada), .signedIn)
    }

    /// In front of somebody, a push for another account's host changes
    /// nothing; the tap on its notification brings that account forward.
    func testAForegroundPushNeverChangesTheAccountOnScreen() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let (coordinator, registry, runtime, ada, bob) = try await twoAccounts(service)
        defer { coordinator.stop() }
        let host = try await desk(coordinator, runtime, trustedBy: [ada])
        var changed = 0
        coordinator.accountChanged = { changed += 1 }

        let work = AgentKey(host: host, agent: UUID())
        let warmed = await coordinator.warm(work, inBackground: false, within: .seconds(5))
        XCTAssertEqual(warmed, .offScreen)
        XCTAssertEqual(registry.selected, AccountId("bob"))
        XCTAssertEqual(coordinator.profile?.id, bob)
        XCTAssertEqual(changed, 0)
        XCTAssertEqual(binding(coordinator, ada), .signedIn)
        XCTAssertTrue(listsSources(runtime, bob), "still in front of somebody")

        let tapped = await coordinator.bringForward(host)
        XCTAssertTrue(tapped)
        XCTAssertEqual(registry.selected, AccountId("ada"))
        XCTAssertEqual(changed, 1)
    }

    /// The keys and tokens under the installation never reach a backup;
    /// the mark is on the directory before the runtime writes anything.
    func testTheInstallationIsKeptOutOfBackups() async throws {
        let coordinator = RuntimeCoordinator(
            registry: AccountRegistry(), support: support, deviceName: "Test Phone",
            signedOut: StoreBundle(account: AccountId("signed-out")),
            starter: { _, _ throws(RuntimeFailure) in throw RuntimeFailure("not started") })
        coordinator.start()
        _ = await coordinator.started()
        let values = try coordinator.directory.resourceValues(forKeys: [.isExcludedFromBackupKey])
        XCTAssertEqual(values.isExcludedFromBackup, true)
        let beside = try support.resourceValues(forKeys: [.isExcludedFromBackupKey])
        XCTAssertEqual(beside.isExcludedFromBackup, false)
    }

    func testAStoreThatCannotOpenStopsTheApp() async {
        let registry = AccountRegistry()
        let coordinator = RuntimeCoordinator(
            registry: registry, support: support, deviceName: "Test Phone",
            signedOut: StoreBundle(account: AccountId("signed-out")),
            starter: { _, _ throws(RuntimeFailure) in throw RuntimeFailure("the store is damaged") })
        var told: [String?] = []
        coordinator.storeFailureChanged = { told.append($0) }
        coordinator.start()
        _ = await coordinator.started()
        XCTAssertEqual(coordinator.storeFailure, "the store is damaged")
        XCTAssertEqual(told, ["the store is damaged"])
    }

    func testDeviceSignInDeliversCodeCancelsAndCompletesWhenApproved() async throws {
        let service = try await FakeAccountService.start()
        defer { service.stop() }
        let registry = AccountRegistry()
        let coordinator = coordinator(registry)
        defer { coordinator.stop() }
        coordinator.start()
        guard let runtime = await coordinator.started(), let profileId = coordinator.profile?.id else {
            return XCTFail("the runtime did not start")
        }

        // First attempt: receives the device code, then cancels cleanly.
        var firstCode: SignInCodeView?
        let cancelledTask = Task {
            await runtime.signIn(profile: profileId, cloudUrl: service.url.absoluteString) { code in
                firstCode = code
            }
        }
        await eventually("first device code") { firstCode != nil }
        XCTAssertEqual(firstCode?.userCode, "BCDF-GHJK")
        XCTAssertTrue(firstCode?.verificationUriComplete.contains("userCode=BCDF-GHJK") ?? false)
        runtime.cancelSignIn()
        let cancelledResult = await cancelledTask.value
        guard case .failure(let cancelledError) = cancelledResult else {
            return XCTFail("expected cancelled failure, got \(cancelledResult)")
        }
        XCTAssertEqual(cancelledError.description, "cancelled")

        // Second attempt: approves in the fake cloud, signs the profile in.
        var secondCode: SignInCodeView?
        let approvedTask = Task {
            await runtime.signIn(profile: profileId, cloudUrl: service.url.absoluteString) { code in
                secondCode = code
            }
        }
        await eventually("second device code") { secondCode != nil }
        service.approve("ada")
        let signedInResult = await approvedTask.value
        guard case .success(let view) = signedInResult else {
            return XCTFail("device sign-in did not complete: \(signedInResult)")
        }
        XCTAssertEqual(view.id, profileId)
        XCTAssertEqual(view.account.binding, .signedIn)
        XCTAssertEqual(view.account.email, "ada@example.com")
    }
}

/// Whether every listed agent of a profile keeps a source open now.
private func listsSources(_ runtime: Runtime, _ profile: String) -> Bool {
    runtime.sourcePolicyListed(profile: profile)
}

private struct Refused: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

/// An account service on loopback that knows every account: an opaque session
/// token `amux_<name>` authenticates that account at `/api/me`. Anything else
/// it is asked is not found.
final class FakeAccountService: @unchecked Sendable {
    let url: URL
    private let listener: NWListener
    private let state: State
    private static let queue = DispatchQueue(label: "fake-account-service")

    private final class State: @unchecked Sendable {
        private let lock = NSLock()
        private var approvedAccount: String?

        var approved: String? {
            get { lock.withLock { approvedAccount } }
            set { lock.withLock { approvedAccount = newValue } }
        }
    }

    private init(url: URL, listener: NWListener, state: State) {
        self.url = url
        self.listener = listener
        self.state = state
    }

    static func start() async throws -> FakeAccountService {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        let listener = try NWListener(using: parameters)
        let state = State()
        let port: UInt16 = try await withCheckedThrowingContinuation { continuation in
            let once = Once()
            listener.stateUpdateHandler = { listenerState in
                switch listenerState {
                case .ready: once.run { continuation.resume(returning: listener.port?.rawValue ?? 0) }
                case .failed(let error): once.run { continuation.resume(throwing: error) }
                default: break
                }
            }
            listener.newConnectionHandler = { connection in
                connection.start(queue: queue)
                read(connection, Data(), port: listener.port?.rawValue ?? 0, state: state)
            }
            listener.start(queue: queue)
        }
        return FakeAccountService(
            url: URL(string: "http://127.0.0.1:\(port)")!, listener: listener, state: state)
    }

    func approve(_ account: String) {
        state.approved = account
    }

    func stop() { listener.cancel() }

    /// Reads one request whole, answers it and closes.
    private static func read(
        _ connection: NWConnection, _ held: Data, port: UInt16, state: State
    ) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, done, error in
            var held = held
            if let data { held.append(data) }
            if let request = Request(held) {
                answer(request, on: connection, port: port, state: state)
            } else if done || error != nil {
                connection.cancel()
            } else {
                read(connection, held, port: port, state: state)
            }
        }
    }

    private static func answer(
        _ request: Request, on connection: NWConnection, port: UInt16, state: State
    ) {
        let (status, body): (Int, String)
        switch request.path {
        case "/api/auth/device":
            let base = "http://127.0.0.1:\(port)"
            (status, body) = (200, """
                {"device_code":"dev-1","user_code":"BCDF-GHJK",\
                "verification_uri":"\(base)/device",\
                "verification_uri_complete":"\(base)/device?userCode=BCDF-GHJK",\
                "expires_in":600,"interval":1}
                """)
        case "/api/auth/device/poll":
            if let name = state.approved {
                (status, body) = (200, """
                    {"token":"amux_\(name)","expires_at":"2027-03-01T22:00:00Z",\
                    "session_id":"sess-\(name)",\
                    "user":{"id":"\(name)","email":"\(name)@example.com","name":"\(name)"}}
                    """)
            } else {
                (status, body) = (400, #"{"error":"authorization_pending"}"#)
            }
        case "/api/me":
            if let bearer = request.headers["authorization"], bearer.hasPrefix("Bearer amux_") {
                let name = bearer.dropFirst("Bearer amux_".count)
                (status, body) = (200, """
                    {"sub":"\(name)","name":"\(name)","email":"\(name)@example.com","tier":"pro"}
                    """)
            } else {
                (status, body) = (401, "{}")
            }
        case "/api/auth/logout":
            (status, body) = (204, "")
        default:
            (status, body) = (404, "{}")
        }
        let response = "HTTP/1.1 \(status) Answer\r\nContent-Type: application/json\r\n"
            + "Content-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
        connection.send(content: Data(response.utf8), completion: .contentProcessed { _ in
            connection.cancel()
        })
    }

    /// One HTTP request, once all of it has arrived.
    private struct Request {
        var path: String
        var headers: [String: String]
        var body: String

        init?(_ data: Data) {
            guard let end = data.range(of: Data("\r\n\r\n".utf8)) else { return nil }
            let head = String(decoding: data[..<end.lowerBound], as: UTF8.self)
            var lines = head.components(separatedBy: "\r\n")
            let start = lines.removeFirst().split(separator: " ")
            guard start.count >= 2 else { return nil }
            path = String(start[1].split(separator: "?").first ?? "")
            headers = [:]
            for line in lines {
                guard let colon = line.firstIndex(of: ":") else { continue }
                headers[line[..<colon].lowercased()] =
                    line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            }
            let length = Int(headers["content-length"] ?? "0") ?? 0
            let rest = data[end.upperBound...]
            guard rest.count >= length else { return nil }
            body = String(decoding: rest.prefix(length), as: UTF8.self)
        }
    }

    private final class Once: @unchecked Sendable {
        private let lock = NSLock()
        private var done = false

        func run(_ body: () -> Void) {
            let first = lock.withLock {
                defer { done = true }
                return !done
            }
            if first { body() }
        }
    }
}
