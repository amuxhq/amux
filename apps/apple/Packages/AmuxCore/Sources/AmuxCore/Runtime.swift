import AmuxValues
import AmuxWords
import Foundation

/// Why the library did not do what it was asked, in its own words.
public struct RuntimeFailure: Error, Sendable, Equatable, CustomStringConvertible {
    public let description: String

    public init(_ description: String) {
        self.description = description
    }
}

/// The shared Rust runtime: this phone's installation, hosted in the app's
/// own process, with one profile per account exactly as a desktop has.
///
/// Every value crosses as a typed UniFFI record or enum, so nothing here
/// encodes JSON or interprets a row, a card or a host; it only hands them over.
public final class Runtime: @unchecked Sendable {
    private let handle: AmuxRuntime
    private let loop: CoreLoop
    private let lock = NSLock()
    private var running = true

    private init(handle: AmuxRuntime, loop: CoreLoop) {
        self.handle = handle
        self.loop = loop
    }

    /// Starts the runtime; blocks, on the core queue, until every profile's
    /// store is open.
    public static func start(
        _ config: StartConfig, profilesMoved: @escaping @MainActor @Sendable ([ProfileView]) -> Void
    ) throws(RuntimeFailure) -> Runtime {
        // Nobody asks a phone to pair, so there is nothing to hear of.
        let loop = CoreLoop(profilesMoved: profilesMoved, asksMoved: { _ in })
        let started = loop.blocking { () -> Result<AmuxRuntime, RuntimeFailure> in
            do {
                let started = try runtimeStart(config: config)
                loop.run(started)
                return .success(started)
            } catch {
                return .failure(Bridge.failure(error, otherwise: "the runtime did not start"))
            }
        }
        return Runtime(handle: try started.get(), loop: loop)
    }

    #if os(macOS)
    /// Attaches to amux on this Mac: the same runtime `start` answers, with
    /// the daemon's profiles and their agents, reached over its sockets.
    public static func attach(
        _ config: AttachConfig, profilesMoved: @escaping @MainActor @Sendable ([ProfileView]) -> Void,
        asksMoved: @escaping @MainActor @Sendable ([WaitingAsk]) -> Void
    ) throws(RuntimeFailure) -> Runtime {
        let loop = CoreLoop(profilesMoved: profilesMoved, asksMoved: asksMoved)
        let attached = loop.blocking { () -> Result<AmuxRuntime, RuntimeFailure> in
            do {
                let attached = try runtimeAttach(config: config)
                loop.run(attached)
                return .success(attached)
            } catch {
                return .failure(Bridge.failure(error, otherwise: "the runtime did not attach"))
            }
        }
        return Runtime(handle: try attached.get(), loop: loop)
    }
    #endif

    /// Stops the runtime and flushes every profile's store, closing every
    /// profile opened from it first.
    public func stop() {
        let wasRunning = lock.withLock {
            defer { running = false }
            return running
        }
        guard wasRunning else { return }
        let loop = loop
        loop.blocking { loop.stop() }
    }

    private func call<T>(_ stopped: T, _ body: (AmuxRuntime) -> T) -> T {
        lock.withLock { running ? body(handle) : stopped }
    }

    deinit { stop() }

    // MARK: - Synchronous requests

    public func listSources(profile: String?) {
        call(()) { $0.listSources(profile: profile) }
    }

    public func sourcePolicyListed(profile: String) -> Bool {
        call(false) { $0.sourcePolicyListed(profile: profile) }
    }

    public func discovered(_ found: [Found]) {
        call(()) { $0.discovered(found: found) }
    }

    public func setTelemetry(_ on: Bool) {
        call(()) { $0.setTelemetry(on: on) }
    }

    public func setAutoReports(_ on: Bool) {
        call(()) { $0.setAutoReports(on: on) }
    }

    public func record(event: UsageEvent, profile: String?) {
        call(()) { $0.record(profile: profile, event: event) }
    }

    public func cancelSignIn() {
        call(()) { $0.cancelSignIn() }
    }

    // MARK: - Asynchronous acts

    public func createProfile() async -> Result<ProfileView, RuntimeFailure> {
        Bridge.expectProfile(await loop.answer { $0.createProfile() })
    }

    public func deleteProfile(_ profile: String) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await loop.answer { $0.deleteProfile(profile: profile) })
    }

    public func bind(
        profile: String?, cloudUrl: String, sessionToken: String
    ) async -> Result<ProfileView, RuntimeFailure> {
        Bridge.expectProfile(
            await loop.answer { $0.bind(profile: profile, cloudUrl: cloudUrl, sessionToken: sessionToken) })
    }

    public func signIn(
        profile: String?, cloudUrl: String? = nil,
        onSignInCode: (@MainActor @Sendable (SignInCodeView) -> Void)? = nil
    ) async -> Result<ProfileView, RuntimeFailure> {
        Bridge.expectProfile(
            await loop.answer({ $0.signIn(profile: profile, cloudUrl: cloudUrl) }, onSignInCode: onSignInCode))
    }

    public func signOut(profile: String) async -> Result<ProfileView, RuntimeFailure> {
        Bridge.expectProfile(await loop.answer { $0.signOut(profile: profile) })
    }

    public func trustingProfiles(hostId: [UInt8]) async -> Result<[String], RuntimeFailure> {
        Bridge.expectStrings(await loop.answer { $0.trustingProfiles(hostId: hostId) })
    }

    /// Answers an ask to pair, on either side of it. A yes comes back once
    /// the two devices are paired, or why they are not going to be.
    public func answerAsk(
        profile: String, token: [UInt8], _ answer: AskAnswer
    ) async -> PairEnd? {
        switch await loop.answer({ $0.answerAsk(profile: profile, token: token, answer: answer) }) {
        case .unit: nil
        case .pairEnded(let end): end
        case .err(let reason): .failed(words: reason)
        default: .failed(words: Bridge.unexpectedReason)
        }
    }

    public func accessToken(profile: String) async -> Result<Bearer, RuntimeFailure> {
        Bridge.expectBearer(await loop.answer { $0.accessToken(profile: profile) })
    }

    public func hostId(profile: String) async -> Result<[UInt8], RuntimeFailure> {
        Bridge.expectBytes(await loop.answer { $0.hostId(profile: profile) })
    }

    public func wantNotifications(profile: String, key: [UInt8]?) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await loop.answer { $0.wantNotifications(profile: profile, key: key) })
    }

    public func refreshEntitlement(profile: String) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await loop.answer { $0.refreshEntitlement(profile: profile) })
    }

    public func settings() async -> Result<MachineSettings, RuntimeFailure> {
        Bridge.expectSettings(await loop.answer { $0.settings() })
    }

    public func updateSettings(_ change: SettingsChange) async -> Result<MachineSettings, RuntimeFailure> {
        Bridge.expectSettings(await loop.answer { $0.updateSettings(change: change) })
    }

    public func webSignInLink(profile: String, path: String) async -> Result<String, RuntimeFailure> {
        Bridge.expectText(await loop.answer { $0.webSignInLink(profile: profile, path: path) })
    }

    // MARK: - The app's life

    @discardableResult
    public func feed(_ input: Lifecycle) async -> Result<Nothing, RuntimeFailure> {
        await loop.later { live -> Result<Nothing, RuntimeFailure> in
            do {
                try live.feed(input: input)
                return .success(Nothing())
            } catch {
                return .failure(Bridge.failure(error, otherwise: Bridge.stoppedReason))
            }
        } ?? .failure(RuntimeFailure(Bridge.stoppedReason))
    }

    // MARK: - Profiles

    public func open(
        _ profile: String, moved: @escaping @MainActor @Sendable (Moved) -> Void
    ) throws(RuntimeFailure) -> Profile {
        let opened = loop.blocking { [self, loop] () -> Result<Profile, RuntimeFailure> in
            guard let live = loop.live else {
                return .failure(RuntimeFailure(Bridge.stoppedReason))
            }
            do {
                let opened = try live.openProfile(profile: profile)
                let open = Profile(id: profile, handle: opened, runtime: self, loop: loop)
                loop.watch(open, moved: moved)
                return .success(open)
            } catch {
                return .failure(Bridge.failure(error, otherwise: "the profile did not open"))
            }
        }
        return try opened.get()
    }
}

/// What moved in an open profile, as a step hands it over.
public enum Moved: Sendable {
    case fleet(FleetDelta)
    case chat(ChatDelta)
    case signInOffers([SignInOfferView])
    case onboarding(OnboardingState)
}

/// One profile's fleet and chats, open while it is on screen.
public final class Profile: @unchecked Sendable {
    public let id: String
    private let handle: AmuxProfile
    let fleet: UInt64
    public let runtime: Runtime
    private let loop: CoreLoop
    private let lock = NSRecursiveLock()
    private var open = true

    fileprivate init(id: String, handle: AmuxProfile, runtime: Runtime, loop: CoreLoop) {
        self.id = id
        self.handle = handle
        self.fleet = handle.fleetId()
        self.runtime = runtime
        self.loop = loop
    }

    public func close() {
        let wasOpen = lock.withLock {
            defer { open = false }
            if open { handle.shutdown() }
            return open
        }
        if wasOpen { loop.forget(self) }
    }

    deinit { close() }

    private func call<T>(_ closed: T, _ body: (AmuxProfile) -> T) -> T {
        lock.withLock { open ? body(handle) : closed }
    }

    // MARK: - Synchronous requests

    public func fleetOpening() -> Result<FleetDelta, RuntimeFailure> {
        call(.failure(RuntimeFailure(Bridge.stoppedReason))) { live in
            do {
                return .success(try live.fleetOpening())
            } catch {
                return .failure(Bridge.failure(error))
            }
        }
    }

    public func card(_ agent: AgentKey) -> FleetCard? {
        call(nil) { $0.card(agent: agent) }
    }

    public func family(_ agent: AgentKey) -> FamilyHeader? {
        call(nil) { $0.family(agent: agent) }
    }

    // MARK: - Previews

    /// Where the agent's pages are previewed, when they can be.
    public func previewTarget(_ agent: AgentKey) -> PreviewTarget? {
        call(nil) { $0.previewTarget(agent: agent) }
    }

    /// Opens a preview's proxy to the device `hostId`.
    public func openPreview(hostId: [UInt8]) async -> Result<PreviewProxy, RuntimeFailure> {
        Bridge.expectPreview(await ticketed { $0.openPreview(hostId: hostId) })
    }

    public func closePreview(_ preview: UInt64) {
        call(()) { $0.closePreview(preview: preview) }
    }

    /// Whether a suspension cut the preview's open connections since this
    /// was last asked.
    public func previewCut(_ preview: UInt64) -> Bool {
        call(false) { $0.previewCut(preview: preview) }
    }

    /// Why the preview's last connection failed, while no later one opened.
    public func previewProblem(_ preview: UInt64) -> PreviewProblem? {
        call(nil) { $0.previewProblem(preview: preview) }
    }

    /// Every workspace id a fleet row carries; nil once the profile shut.
    public func previewWorkspaces() -> [String]? {
        call(nil) { $0.previewWorkspaces() }
    }

    public func settleWarning(_ agent: AgentKey) -> SettleWarning? {
        call(nil) { $0.settleWarning(agent: agent) }
    }

    public func filter(_ filter: FleetFilter) {
        call(()) { $0.filter(filter: filter) }
    }

    public func setForeground(_ foreground: Bool) {
        call(()) { $0.setForeground(foreground: foreground) }
    }

    /// The chat the person has in front of them, or none: what its agent
    /// finishes there is seen, on every device.
    public func setFront(_ agent: AgentKey?) {
        call(()) { $0.setFront(agent: agent) }
    }

    public func dialling(_ hosts: [[UInt8]]) {
        call(()) { $0.dialling(hosts: hosts) }
    }

    public func watchOnboarding() {
        call(()) { $0.watchOnboarding() }
    }

    // MARK: - Asynchronous acts

    public func dump(reason: String) async -> Result<String, RuntimeFailure> {
        Bridge.expectText(await ticketed { $0.dump(reason: reason) })
    }

    /// Asks a device to pair, and says where it stands until the two are
    /// paired or are not going to be. Ending the stream early withdraws the
    /// ask.
    public func pair(_ target: PairTarget) -> AsyncStream<PairProgress> {
        loop.follow(
            in: \.pairings, opening: .connecting,
            otherwise: .ended(.failed(words: Bridge.stoppedReason))
        ) { [self] in
            call(nil) { $0.pair(target: target) }
        } stop: { [self] ticket in
            call(()) { $0.stopPairing(ticket: ticket) }
        }
    }

    /// Shows a code to pair by, with its link and who takes it up, until one
    /// device has paired, which with `introduce` is paired with this person's
    /// other devices too. Ending the stream puts the code away.
    public func showCode(introduce: Bool) -> AsyncStream<InviteProgress> {
        loop.follow(in: \.invites, opening: nil, otherwise: nil) { [self] in
            call(nil) { $0.showCode(introduce: introduce) }
        } stop: { [self] ticket in
            call(()) { $0.stopPairing(ticket: ticket) }
        }
    }

    /// The machines SSH reaches from here that are not paired; none when they
    /// could not be read.
    public func sshMachines() async -> SshMachines? {
        if case .sshMachines(let machines) = await ticketed({ $0.sshMachines() }) { machines } else { nil }
    }

    /// Adds a machine over SSH, and says where it stands until it is added
    /// or has failed. Ending the stream early stops it after the step under
    /// way.
    public func addOverSsh(_ machine: AddMachine) -> AsyncStream<AddProgress> {
        loop.follow(
            in: \.additions, opening: nil,
            otherwise: AddProgress(steps: [], question: nil, added: nil, failed: Bridge.stoppedReason)
        ) { [self] in
            call(nil) { $0.addOverSsh(machine: machine) }
        } stop: { [self] ticket in
            call(()) { $0.stopPairing(ticket: ticket) }
        }
    }

    /// Answers what ssh asks of the machine being added.
    public func answerSsh(_ reply: String) {
        call(()) { $0.answerSsh(reply: reply) }
    }

    public func offerSignIn(hostId: [UInt8]) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.offerSignIn(hostId: hostId) })
    }

    public func answerSignInOffer(_ answer: SignInAnswer) async -> Result<SignInOfferOutcome, RuntimeFailure> {
        Bridge.expectSignInOfferOutcome(await ticketed { $0.answerSignInOffer(answer: answer) })
    }

    public func answerOnboarding(_ answer: OnboardingAnswer) async -> Result<OnboardingState, RuntimeFailure> {
        Bridge.expectOnboarding(await ticketed { $0.answerOnboarding(answer: answer) })
    }

    public func unpair(hostId: [UInt8], othersToo: Bool) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.unpair(hostId: hostId, othersToo: othersToo) })
    }

    public func setIgnored(hostId: [UInt8], _ ignored: Bool) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.setIgnored(hostId: hostId, ignored: ignored) })
    }

    public func devicesSeen() async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.devicesSeen() })
    }

    public func roster() async -> Result<Roster, RuntimeFailure> {
        Bridge.expectRoster(await ticketed { $0.roster() })
    }

    /// Starts an agent and answers the key it is made under, which
    /// `openChat` opens at once, its first message drawn as sent.
    public func startAgent(_ agent: NewAgent) throws(RuntimeFailure) -> AgentKey {
        let started = loop.blocking { [self] () -> Result<AgentKey, RuntimeFailure> in
            call(.failure(RuntimeFailure(Bridge.stoppedReason))) { live in
                do {
                    return .success(try live.startAgent(agent: agent))
                } catch {
                    return .failure(Bridge.failure(error, otherwise: "the agent did not start"))
                }
            }
        }
        return try started.get()
    }

    /// What the host answered the start of `agent`, once it has.
    public func startAnswer(_ agent: AgentKey) async -> Result<StartOutcome, RuntimeFailure> {
        Bridge.expectStarted(await ticketed { $0.startAnswer(agent: agent) })
    }

    public func directories(
        hostId: [UInt8], query: String, limit: UInt32
    ) async -> Result<Directories, RuntimeFailure> {
        Bridge.expectDirectories(await ticketed { $0.directories(hostId: hostId, query: query, limit: limit) })
    }

    public func pinFolder(
        hostId: [UInt8], path: String, pinned: Bool
    ) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.pinFolder(hostId: hostId, path: path, pinned: pinned) })
    }

    public func removeFolder(hostId: [UInt8], path: String) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.removeFolder(hostId: hostId, path: path) })
    }

    public func agentAct(agent: AgentKey, act: AgentAct) async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.agentAct(agent: agent, act: act) })
    }

    public func deleteWarning(_ agent: AgentKey) async -> Result<DeleteWarning?, RuntimeFailure> {
        Bridge.expectDeleteWarning(await ticketed { $0.deleteWarning(agent: agent) })
    }

    public func hostCatalogue(
        hostId: [UInt8], provider: String
    ) async -> Result<Catalogue, RuntimeFailure> {
        Bridge.expectCatalogue(await ticketed { $0.hostCatalogue(hostId: hostId, provider: provider) })
    }

    public func submitReport(_ upload: ReportUpload) async -> Result<ReportSent, RuntimeFailure> {
        Bridge.expectReportSent(
            await ticketed { $0.submitReport(dumpPath: upload.path, header: upload.header, frame: upload.frame) })
    }

    public func reportCrash(_ diagnostic: Data) async -> Result<CrashKept, RuntimeFailure> {
        Bridge.expectCrashKept(await ticketed { $0.reportCrash(diagnostic: diagnostic) })
    }

    public func sendCrash(_ reportPath: String) async -> Result<ReportSent, RuntimeFailure> {
        Bridge.expectReportSent(await ticketed { $0.sendCrash(reportPath: reportPath) })
    }

    // MARK: - Usage

    /// The provider accounts as they stand now; nil once the profile closed.
    public func usage() -> UsageView? {
        call(nil) { $0.usage() }
    }

    public func activity(_ range: ActivityRange, zone: String) async -> Result<ActivityView, RuntimeFailure> {
        Bridge.expectActivity(await ticketed { $0.activity(range: range, zone: zone) })
    }

    public func refreshLimits() async -> Result<Nothing, RuntimeFailure> {
        Bridge.expectUnit(await ticketed { $0.refreshLimits() })
    }

    public func redeemReset(account: [UInt8], credit: String) async -> Result<ResetRedeemed, RuntimeFailure> {
        Bridge.expectResetRedeemed(await ticketed { $0.redeemReset(account: account, credit: credit) })
    }

    // MARK: - Chats

    public func openChat(_ agent: AgentKey) throws(RuntimeFailure) -> Chat {
        let opened = Intervals.measure(.chatOpen) {
            loop.blocking { [self] () -> Result<AmuxChat, RuntimeFailure> in
                call(.failure(RuntimeFailure(Bridge.stoppedReason))) { live in
                    do {
                        return .success(try live.openChat(agent: agent))
                    } catch {
                        return .failure(Bridge.failure(error, otherwise: "the chat did not open"))
                    }
                }
            }
        }
        return Chat(handle: try opened.get(), loop: loop)
    }

    // MARK: - Files

    /// A look through the files of a device: `agent`'s folder there, or with
    /// no agent the device's own from its home. What it finds comes to
    /// `moved`.
    @MainActor
    public func files(
        hostId: [UInt8], agent: AgentKey?, moved: @escaping @MainActor @Sendable (FilesDelta) -> Void
    ) -> Files {
        Files(loop: loop, moved: moved) { [self] in
            call(nil) { try? $0.openFiles(hostId: hostId, agent: agent) }
        }
    }

    private func ticketed(_ start: @escaping @Sendable (AmuxProfile) -> UInt64) async -> ActResult {
        await loop.answer { [self] _ in call(nil) { start($0) } }
    }
}

/// An act that answers nothing but whether it happened.
public struct Nothing: Decodable, Sendable, Equatable {
    public init() {}
    public init(from decoder: any Decoder) throws {}
}

/// The one serial queue the library's cores step on.
final class CoreLoop: @unchecked Sendable {
    private let queue = DispatchQueue(label: "amux.core", qos: .userInitiated)
    private let onQueue = DispatchSpecificKey<Bool>()
    private let profilesMoved: @MainActor @Sendable ([ProfileView]) -> Void
    private let asksMoved: @MainActor @Sendable ([WaitingAsk]) -> Void

    private(set) var live: AmuxRuntime?
    private var source: DispatchSourceRead?
    private var waiting: [UInt64: CheckedContinuation<ActResult, Never>] = [:]
    private var signInCodeHandlers: [UInt64: @MainActor @Sendable (SignInCodeView) -> Void] = [:]
    /// The asks this app made, the codes it shows and the machines it adds,
    /// by ticket.
    fileprivate var pairings: [UInt64: AsyncStream<PairProgress>.Continuation] = [:]
    fileprivate var invites: [UInt64: AsyncStream<InviteProgress>.Continuation] = [:]
    fileprivate var additions: [UInt64: AsyncStream<AddProgress>.Continuation] = [:]
    /// Who draws each look through a device's files.
    private var looks: [UInt64: @MainActor @Sendable (FilesDelta) -> Void] = [:]

    private let lock = NSLock()
    private var moves: [UInt64: @MainActor @Sendable (Moved) -> Void] = [:]
    private let opened = NSHashTable<Profile>.weakObjects()

    init(
        profilesMoved: @escaping @MainActor @Sendable ([ProfileView]) -> Void,
        asksMoved: @escaping @MainActor @Sendable ([WaitingAsk]) -> Void
    ) {
        self.profilesMoved = profilesMoved
        self.asksMoved = asksMoved
        queue.setSpecific(key: onQueue, value: true)
    }

    func blocking<T>(_ body: @escaping @Sendable () -> T) -> T {
        if DispatchQueue.getSpecific(key: onQueue) == true { return body() }
        let done = Done<T>()
        queue.async {
            done.value = body()
            done.signal.signal()
        }
        done.signal.wait()
        return done.value!
    }

    /// Runs `body` on the queue after everything already asked of it.
    func next(_ body: @escaping @Sendable () -> Void) {
        queue.async(execute: body)
    }

    /// Hands what moves in `files` to `moved`, from the next step on.
    func follow(_ files: AmuxFiles, moved: @escaping @MainActor @Sendable (FilesDelta) -> Void) {
        dispatchPrecondition(condition: .onQueue(queue))
        looks[files.id()] = moved
    }

    func shut(_ files: AmuxFiles) {
        dispatchPrecondition(condition: .onQueue(queue))
        looks[files.id()] = nil
        files.shutdown()
    }

    func later<T: Sendable>(_ body: @escaping @Sendable (AmuxRuntime) -> T) async -> T? {
        await withCheckedContinuation { continuation in
            queue.async { [self] in continuation.resume(returning: live.map(body)) }
        }
    }

    func answer(
        _ start: @escaping @Sendable (AmuxRuntime) -> UInt64?,
        onSignInCode: (@MainActor @Sendable (SignInCodeView) -> Void)? = nil
    ) async -> ActResult {
        await withCheckedContinuation { continuation in
            queue.async { [self] in
                guard let live, let ticket = start(live), ticket != 0 else {
                    continuation.resume(returning: .err(Bridge.stoppedReason))
                    return
                }
                waiting[ticket] = continuation
                if let onSignInCode {
                    signInCodeHandlers[ticket] = onSignInCode
                }
            }
        }
    }

    /// What `start` began, as later steps move it under its ticket. Nothing
    /// to say is ever lost: the ticket is kept on the queue the steps run
    /// on, before the next one.
    func follow<Progress: Sendable>(
        in followed: ReferenceWritableKeyPath<CoreLoop, [UInt64: AsyncStream<Progress>.Continuation]>,
        opening: Progress?, otherwise stopped: Progress?,
        start: @escaping @Sendable () -> UInt64?, stop: @escaping @Sendable (UInt64) -> Void
    ) -> AsyncStream<Progress> {
        // A key path is immutable and safe to hand to the queue; the
        // compiler does not say so for one of a class with its own locking.
        nonisolated(unsafe) let followed = followed
        return AsyncStream { continuation in
            queue.async { [self] in
                guard live != nil, let ticket = start(), ticket != 0 else {
                    if let stopped { continuation.yield(stopped) }
                    continuation.finish()
                    return
                }
                self[keyPath: followed][ticket] = continuation
                let forget: @Sendable () -> Void = { [weak self] in
                    self?.queue.async {
                        self?[keyPath: followed][ticket] = nil
                        stop(ticket)
                    }
                }
                continuation.onTermination = { _ in forget() }
                // Left before it began, which set off no handler.
                if let opening, case .terminated = continuation.yield(opening) { forget() }
            }
        }
    }

    func run(_ runtime: AmuxRuntime) {
        dispatchPrecondition(condition: .onQueue(queue))
        live = runtime
        let source = DispatchSource.makeReadSource(
            fileDescriptor: runtime.wakeFd(), queue: queue)
        source.setEventHandler { [weak self] in self?.step() }
        source.resume()
        self.source = source
        step()
    }

    func stop() {
        dispatchPrecondition(condition: .onQueue(queue))
        for profile in lock.withLock({ opened.allObjects }) { profile.close() }
        source?.cancel()
        source = nil
        live?.stop()
        live = nil
        let unanswered = waiting
        waiting = [:]
        signInCodeHandlers = [:]
        for continuation in pairings.values { continuation.finish() }
        for continuation in invites.values { continuation.finish() }
        for continuation in additions.values { continuation.finish() }
        pairings = [:]
        invites = [:]
        additions = [:]
        looks = [:]
        for continuation in unanswered.values {
            continuation.resume(returning: .err(Bridge.stoppedReason))
        }
    }

    func watch(_ profile: Profile, moved: @escaping @MainActor @Sendable (Moved) -> Void) {
        lock.withLock {
            opened.add(profile)
            moves[profile.fleet] = moved
        }
    }

    func forget(_ profile: Profile) {
        lock.withLock {
            opened.remove(profile)
            moves[profile.fleet] = nil
        }
    }

    private func step() {
        dispatchPrecondition(condition: .onQueue(queue))
        guard let live, let stepped = live.step() else { return }
        let signInCode: (SignInCodeView, @MainActor @Sendable (SignInCodeView) -> Void)? =
            stepped.signInCode.flatMap { code in
                signInCodeHandlers[code.ticket].map { (code, $0) }
            }
        let files = stepped.files.compactMap { moved in looks[moved.files].map { ($0, moved.delta) } }
        if stepped.profiles != nil || !stepped.fleets.isEmpty || !stepped.chats.isEmpty
            || !files.isEmpty || !stepped.signInOffers.isEmpty || !stepped.onboarding.isEmpty
            || stepped.asks != nil || signInCode != nil {
            DispatchQueue.main.async { [self] in
                MainActor.assumeIsolated {
                    for moved in stepped.fleets {
                        lock.withLock { moves[moved.fleet] }?(.fleet(moved.delta))
                    }
                    for moved in stepped.chats {
                        lock.withLock { moves[moved.fleet] }?(.chat(moved.delta))
                    }
                    for (moved, delta) in files { moved(delta) }
                    for moved in stepped.signInOffers {
                        lock.withLock { moves[moved.fleet] }?(.signInOffers(moved.offers))
                    }
                    for moved in stepped.onboarding {
                        lock.withLock { moves[moved.fleet] }?(.onboarding(moved.onboarding))
                    }
                    if let asks = stepped.asks { asksMoved(asks) }
                    if let (code, handler) = signInCode { handler(code) }
                    if let profiles = stepped.profiles { profilesMoved(profiles) }
                }
            }
        }
        for moved in stepped.pairing {
            pairings[moved.ticket]?.yield(moved.progress)
            switch moved.progress {
            case .paired, .ended: pairings[moved.ticket]?.finish()
            case .connecting, .compare: break
            }
        }
        for moved in stepped.invites {
            invites[moved.ticket]?.yield(moved.progress)
            if case .paired = moved.progress { invites[moved.ticket]?.finish() }
        }
        for moved in stepped.adding {
            additions[moved.ticket]?.yield(moved.progress)
            if moved.progress.added != nil || moved.progress.failed != nil { additions[moved.ticket]?.finish() }
        }
        for answer in stepped.answers {
            signInCodeHandlers.removeValue(forKey: answer.ticket)
            waiting.removeValue(forKey: answer.ticket)?.resume(returning: answer.result)
        }
    }

    private final class Done<T>: @unchecked Sendable {
        var value: T?
        let signal = DispatchSemaphore(value: 0)
    }
}

/// Bridge helpers and typed `ActResult` extractors.
public enum Bridge {
    static let stoppedReason = "the runtime has stopped"
    static let unexpectedReason = "the runtime answered what this build cannot read"

    static func failure(_ error: any Error, otherwise: String? = nil) -> RuntimeFailure {
        if let bridgeError = error as? BridgeError {
            switch bridgeError {
            case .Message(let message):
                return RuntimeFailure(message)
            }
        }
        return RuntimeFailure(otherwise ?? String(describing: error))
    }

    static func expectUnit(_ result: ActResult) -> Result<Nothing, RuntimeFailure> {
        switch result {
        case .unit: .success(Nothing())
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectText(_ result: ActResult) -> Result<String, RuntimeFailure> {
        switch result {
        case .text(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectBytes(_ result: ActResult) -> Result<[UInt8], RuntimeFailure> {
        switch result {
        case .bytes(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectStrings(_ result: ActResult) -> Result<[String], RuntimeFailure> {
        switch result {
        case .strings(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectProfile(_ result: ActResult) -> Result<ProfileView, RuntimeFailure> {
        switch result {
        case .profile(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectBearer(_ result: ActResult) -> Result<Bearer, RuntimeFailure> {
        switch result {
        case .bearer(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectSettings(_ result: ActResult) -> Result<MachineSettings, RuntimeFailure> {
        switch result {
        case .settings(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectSignInOfferOutcome(_ result: ActResult) -> Result<SignInOfferOutcome, RuntimeFailure> {
        switch result {
        case .signInOfferOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectOnboarding(_ result: ActResult) -> Result<OnboardingState, RuntimeFailure> {
        switch result {
        case .onboarding(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectRoster(_ result: ActResult) -> Result<Roster, RuntimeFailure> {
        switch result {
        case .roster(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectStarted(_ result: ActResult) -> Result<StartOutcome, RuntimeFailure> {
        switch result {
        case .started(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectDirectories(_ result: ActResult) -> Result<Directories, RuntimeFailure> {
        switch result {
        case .directories(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectDeleteWarning(_ result: ActResult) -> Result<DeleteWarning?, RuntimeFailure> {
        switch result {
        case .deleteWarning(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectCatalogue(_ result: ActResult) -> Result<Catalogue, RuntimeFailure> {
        switch result {
        case .catalogue(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectActivity(_ result: ActResult) -> Result<ActivityView, RuntimeFailure> {
        switch result {
        case .activity(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectResetRedeemed(_ result: ActResult) -> Result<ResetRedeemed, RuntimeFailure> {
        switch result {
        case .resetRedeemed(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectReportSent(_ result: ActResult) -> Result<ReportSent, RuntimeFailure> {
        switch result {
        case .reportSent(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectCrashKept(_ result: ActResult) -> Result<CrashKept, RuntimeFailure> {
        switch result {
        case .crashKept(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectSendOutcome(_ result: ActResult) -> Result<SendOutcome, RuntimeFailure> {
        switch result {
        case .sendOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectOptionalSendOutcome(_ result: ActResult) -> Result<SendOutcome?, RuntimeFailure> {
        switch result {
        case .optionalSendOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectCommandOutcome(_ result: ActResult) -> Result<CommandOutcome, RuntimeFailure> {
        switch result {
        case .commandOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectActOutcome(_ result: ActResult) -> Result<ActOutcome, RuntimeFailure> {
        switch result {
        case .actOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectPageOutcome(_ result: ActResult) -> Result<PageOutcome, RuntimeFailure> {
        switch result {
        case .pageOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectMessages(_ result: ActResult) -> Result<[MessageCard], RuntimeFailure> {
        switch result {
        case .messages(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectPreview(_ result: ActResult) -> Result<PreviewProxy, RuntimeFailure> {
        switch result {
        case .preview(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectPageFile(_ result: ActResult) -> Result<PageFile, RuntimeFailure> {
        switch result {
        case .pageFile(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectFile(_ result: ActResult) -> FileAnswer {
        switch result {
        case .file(let page): .page(page)
        case .fileProblem(let problem): .problem(problem)
        case .err(let reason): .problem(.failed(reason: reason))
        default: .problem(.failed(reason: unexpectedReason))
        }
    }

    static func expectReviewOutcome(_ result: ActResult) -> Result<ReviewOutcome, RuntimeFailure> {
        switch result {
        case .reviewOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectTerminalOutcome(_ result: ActResult) -> Result<TerminalOutcome, RuntimeFailure> {
        switch result {
        case .terminalOutcome(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectReviewPage(_ result: ActResult) -> Result<ReviewPage?, RuntimeFailure> {
        switch result {
        case .reviewPage(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }

    static func expectBlobRef(_ result: ActResult) -> Result<BlobRef, RuntimeFailure> {
        switch result {
        case .blobRef(let value): .success(value)
        case .err(let reason): .failure(RuntimeFailure(reason))
        default: .failure(RuntimeFailure(unexpectedReason))
        }
    }
}

extension Profile: ReportSubmitting {}
extension Profile: CrashReporting {}
