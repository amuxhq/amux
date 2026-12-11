import AmuxCore
import AmuxMacScreens
import AmuxValues
import Foundation
import Observation
import os

/// Setting up a profile, as the Mac app runs it: the daemon's steps, one
/// screen a step, each with Later.
///
/// The daemon keeps which steps are done or skipped, and the shared rules
/// (`StatelessRequest.onboardingNext`, `OnboardingState.view`) say where a run opens, what
/// follows a step and how many are left; this model holds what a screen
/// has chosen so far and carries out what the person does. A step the
/// daemon sees happen elsewhere (a phone paired from the terminal, a
/// sign-in from the phone) moves the screen on by itself.
///
/// While the pairing step shows, the daemon holds one pairing window that
/// takes the PIN or the QR code's secret, renewed before it ends and closed
/// when the step is left. Pairing ends on the next step still to do, or the
/// main window when there is none; a phone that is signed out is first
/// offered this Mac's account when it has one.
@MainActor
@Observable
final class Setup {
    /// How long a pairing window is asked for. Long, so the PIN does not
    /// change while somebody types it; the screen renews it before it ends.
    static let windowSeconds: UInt64 = 10 * 60
    /// How long before a window ends the screen renews it.
    private static let renewBefore: TimeInterval = 30
    /// How long a run that could offer a phone this Mac's account waits for
    /// the phone just paired to say whether it is signed in. It says so as
    /// it connects, right after pairing; past this it is asked about
    /// anyway, and the daemon lets the offer go if the phone turns out to be
    /// signed in.
    private static let phoneWait: Duration = .seconds(3)

    /// The pairing window as the screen holds it.
    struct Pairing {
        var window: PairingWindowView?
        var openedAt = Date()
        var status: PairingStatusView?
        /// A fresh window was asked for: the old one closing is not an end.
        var renewing = false
        /// A window was seen open since the step showed. The first status
        /// can be the last window's outcome, a pairing made long ago.
        var seenOpen = false
        /// Why no window opened.
        var failed: String?

        var joining: Bool { status?.joining ?? false }
        var lockedOut: Bool { status.map { $0.lockedOut && !$0.active } ?? false }
    }

    @ObservationIgnored private unowned let app: AppModel
    let profile: Profile

    /// The steps as the daemon last served them.
    private(set) var state: OnboardingState?
    /// The step on screen; nil while setting up is not.
    private(set) var step: SetupStep?
    /// Opened from "Finish Setting Up": skipped steps are walked too.
    private(set) var finishing = false
    private(set) var pairing = Pairing()
    /// The phone this run paired, for the screens after.
    private(set) var paired: PairedDevice?
    /// Ends the wait for the phone just paired to say whether it is signed
    /// in; nil when there is no such wait.
    @ObservationIgnored private var waitingForPhone: Task<Void, Never>?

    /// What the screens have chosen so far.
    var choices = SetupChoices()

    /// The phone just paired, still signed out, to offer the account too.
    private(set) var also: PairedDevice?
    /// This Mac is signed in already: the sign-in screen only asks whether
    /// to offer `also` its account.
    private(set) var offering = false
    private(set) var signingIn = false
    /// A paired machine's offer of its account is being accepted.
    private(set) var accepting = false
    /// The offers paired machines make this profile of their account.
    private(set) var offers: [SignInOfferView] = []
    @ObservationIgnored private var offerCounted: [UInt8]?

    private(set) var repositoriesLoaded = false
    /// This Mac's repositories already pinned when the step opened.
    private var pinned: Set<String> = []

    /// The person chose "Pair Through My Account": signing in comes next,
    /// then pairing through the account.
    private(set) var throughAccount = false
    /// Long enough on the pairing screen without a phone that the way round
    /// shows.
    private(set) var wayRound = false
    /// What can keep a phone from finding this Mac is open.
    private(set) var helpOpen = false
    @ObservationIgnored private var wayRoundTimer: Task<Void, Never>?
    /// How long the pairing screen waits for a phone before offering the
    /// way round: long enough that most people never see it.
    static let cantFindAfter: Duration = .seconds(30)
    /// Why the last thing the person asked for did not happen.
    private(set) var error: String?
    /// A confirmation is on its way.
    private(set) var busy = false
    /// Whether to open setting up was decided, on the first steps heard.
    @ObservationIgnored private var decided = false
    @ObservationIgnored private var renewal: Task<Void, Never>?
    /// The pairing window's calls to the daemon, each made after the one
    /// before has answered: two opens in flight together (a renewal and New
    /// Code) could land in either order, and the code shown would be the
    /// one the later landing cancelled.
    @ObservationIgnored private var pairingCalls: Task<Void, Never>?
    /// Counts what was asked of the window; only the latest ask's answer is
    /// shown, and an ask overtaken before its turn is not made.
    @ObservationIgnored private var pairingAsk = 0
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "setup")

    init(app: AppModel, profile: Profile) {
        self.app = app
        self.profile = profile
    }

    /// How many steps the main window offers to finish.
    var toFinish: UInt32 { step == nil ? state?.view.toFinish ?? 0 : 0 }

    private func open(_ step: SetupStep) -> Bool { state?.open.contains(step) ?? false }

    // MARK: - What the screens draw

    /// The screen on show; nil while setting up is not.
    var content: SetupContent? {
        guard let step else { return nil }
        return SetupContent(
            step: step, order: state?.order ?? .phoneFirst, throughAccount: throughAccount,
            wayRound: wayRound, helpOpen: helpOpen, machineName: app.settings?.hostName,
            readiness: app.localProviders,
            canStartAtLogin: app.settings?.startAtLogin != nil, error: error, busy: busy,
            signingIn: signingIn, signInCode: app.signInCode?.userCode, accepting: accepting,
            pairing: PairingContent(
                window: pairing.window, failed: pairing.failed, joining: pairing.joining,
                lockedOut: pairing.lockedOut),
            paired: paired, also: also, offering: offering ? account : nil, offer: offers.first,
            account: app.current?.account == nil ? nil : account,
            repositoriesLoaded: repositoriesLoaded, recentChats: recentChats)
    }

    /// The recent chats there are to bring in from the repositories ticked
    /// and those pinned already.
    private var recentChats: Int {
        guard let state else { return 0 }
        let ticked = choices.repositories.filter(\.ticked).map(\.path)
        return Int(Bridge.recentChats(in: ticked + pinned, setup: state))
    }

    /// The account this Mac is signed in to, as people know it; empty when
    /// it has no name to show.
    private var account: String {
        guard let account = app.current?.account else { return "" }
        return account.email.isEmpty ? account.name : account.email
    }

    var actions: SetupActions {
        SetupActions(
            later: later, confirmWelcome: confirmWelcome, confirmReachable: confirmReachable,
            confirmRepositories: confirmRepositories,
            signIn: signIn, cancelSignIn: { [weak app] in app?.cancelSignIn() },
            declineOffer: declineOffer, newCode: newCode,
            rename: rename, addFolders: { $0.forEach(self.add) }, pairingShown: pairingShown,
            pairingHidden: pairingHidden, help: { self.helpOpen = $0 },
            pairThroughAccount: pairThroughAccount)
    }

    // MARK: - Opening and walking

    /// The daemon's steps moved. The first time, setting up opens at the
    /// first step still needed; afterwards a step seen done elsewhere moves
    /// the screen on.
    func stepsMoved(_ now: OnboardingState) {
        // The first agent a phone starts opens selected, said where it came
        // from; only when it arrives now, not on an older one.
        if let before = state, before.firstAgent == nil, let first = now.firstAgent,
           let local = app.localHost
        {
            app.show(AgentKey(host: local, agent: Array(first.agentId)), saying: "Started from \(first.deviceName)")
        }
        state = now
        if let step {
            let done = !open(step)
            switch step {
            case .signIn where done && !signingIn && !accepting && !offering: advance()
            default: break
            }
            return
        }
        guard !decided else { return }
        decided = true
        if let at = now.view.opensAt {
            begin(at, finishing: false)
        }
    }

    /// "Finish Setting Up": the first step left, skipped ones included.
    func finishSettingUp() {
        guard let state, let next = Self.next(
            in: state, after: nil,
            run: SetupRun(
                finishing: true, paired: false, phoneSignedOut: false, order: state.order,
                throughAccount: false)) else {
            return
        }
        begin(next, finishing: true)
    }

    /// "Finish Setting Up" dismissed: what was skipped stays skipped.
    func dismissFinishing() {
        answer(.dismiss)
    }

    private func begin(_ at: SetupStep, finishing: Bool) {
        self.finishing = finishing
        enter(at)
    }

    private func enter(_ step: SetupStep) {
        self.step = step
        error = nil
        busy = false
        answer(.shown(step))
        switch step {
        case .welcome:
            choices.autoReports = app.settings?.autoReports ?? false
        case .pairPhone:
            // The screen opens the window when it appears; the way round
            // shows if no phone has come by the time it is due.
            helpOpen = false
            wayRound = false
            wayRoundTimer?.cancel()
            wayRoundTimer = Task { [weak self] in
                try? await Task.sleep(for: Self.cantFindAfter)
                guard let self, !Task.isCancelled, self.step == .pairPhone else { return }
                self.wayRound = true
            }
        case .keepReachable:
            // Both on until the person has answered; after that, what they
            // chose.
            let confirmed = !open(step)
            choices.startAtLogin = !confirmed || app.settings?.startAtLogin == true
            choices.keepAwake = !confirmed || app.settings?.keepAwake == true
        case .signIn:
            also = phoneSignedIn == true ? nil : paired
            choices.alsoTicked = also != nil
            offering = also != nil && !open(step)
            countOffer()
        case .repositories:
            if !repositoriesLoaded { suggest() }
        case .firstAgent:
            break
        }
    }

    /// What leaving the step on screen undoes.
    private func leave() {
        if step == .pairPhone {
            closePairing()
            wayRoundTimer?.cancel()
        }
        if step == .signIn && signingIn { app.cancelSignIn() }
    }

    /// On to the step after the one on screen, or the main window after
    /// the last.
    private func advance() {
        leave()
        let run = SetupRun(
            finishing: finishing, paired: paired != nil,
            phoneSignedOut: paired != nil && phoneSignedIn != true,
            order: state?.order ?? .phoneFirst, throughAccount: throughAccount)
        if let next = state.flatMap({ Self.next(in: $0, after: step, run: run) }) {
            enter(next)
            return
        }
        let justPaired = step == .pairPhone ? paired : nil
        home(nil)
        if let justPaired { app.say("Paired with \(justPaired.name)") }
    }

    /// Whether the phone this run paired is signed in; nil until it says,
    /// and when the run paired none.
    private var phoneSignedIn: Bool? {
        guard let paired else { return nil }
        return app.hosts.first { $0.hostId == paired.hostId }?.signedIn
    }

    /// "Later": the step is skipped and the next one shows.
    func later() {
        guard let step, !busy else { return }
        // A step just done by pairing is not put off, though the daemon's
        // word of it may still be on its way.
        if waitingForPhone == nil, open(step) { answer(.skip(step)) }
        advance()
    }

    /// Setting up is over: the main window.
    private func home(_ agent: AgentKey?) {
        step = nil
        throughAccount = false
        if let agent { app.show(agent, saying: "") }
    }

    /// "Pair Through My Account": sign in first when this Mac is not, then
    /// pairing again, this time through the account.
    func pairThroughAccount() {
        guard step == .pairPhone else { return }
        throughAccount = true
        helpOpen = false
        if open(.signIn) {
            advance()
        }
    }

    /// Closes what the screen holds open, as the profile closes or the app
    /// quits.
    func close() {
        leave()
    }

    /// Closes what the screen holds open and waits until the daemon has
    /// heard, as the app quits: a pairing window left open would let a
    /// phone pair until it timed out.
    func closeForQuit() async {
        if signingIn { app.cancelSignIn() }
        guard step == .pairPhone else { return }
        closePairing()
        await pairingCalls?.value
    }

    func answer(_ answer: OnboardingAnswer) {
        let profile = profile
        Task {
            if case .failure(let error) = await profile.answerOnboarding(answer) {
                Self.log.error("answer: \(error.description, privacy: .public)")
            }
        }
    }

    // MARK: - Confirming

    /// Applies the screen's choices, then confirms the step while it is
    /// still to do, and moves on once both are taken.
    private func confirm(_ change: SettingsChange) {
        guard let step, !busy else { return }
        busy = true
        error = nil
        let confirming = open(step)
        Task {
            if let failed = await app.apply(change) {
                busy = false
                error = failed
                return
            }
            if confirming {
                switch await profile.answerOnboarding(.done(step)) {
                case .success(let now): state = now
                case .failure(let failed):
                    busy = false
                    error = failed.description
                    return
                }
            }
            busy = false
            if self.step == step { advance() }
        }
    }

    /// Continue on the keep-reachable step.
    func confirmReachable() {
        let canStart = app.settings?.startAtLogin != nil
        confirm(.with(startAtLogin: canStart ? choices.startAtLogin : nil, keepAwake: choices.keepAwake))
    }

    /// Get Started on "Welcome".
    func confirmWelcome() {
        confirm(.with(autoReports: choices.autoReports))
    }

    // MARK: - Pairing

    /// The pairing screen is on screen: a window opens, or a fresh one
    /// replaces the last.
    func pairingShown() {
        guard step == .pairPhone, pairing.window == nil else { return }
        openPairing()
    }

    /// The pairing screen left the screen without the step changing (the
    /// window closed): the window closes with it.
    func pairingHidden() {
        if step == .pairPhone { closePairing() }
    }

    /// Makes `call` once every pairing call before it has answered.
    private func queuePairing(_ call: @escaping @MainActor () async -> Void) {
        let before = pairingCalls
        pairingCalls = Task { @MainActor in
            await before?.value
            await call()
        }
    }

    private func openPairing() {
        pairing.failed = nil
        pairingAsk += 1
        let ask = pairingAsk
        let profile = profile
        queuePairing { [weak self] in
            // Overtaken before its turn: the newer ask opens or closes it.
            guard let self, ask == self.pairingAsk else { return }
            let opened = await profile.openPairing(ttlSeconds: Self.windowSeconds)
            guard ask == self.pairingAsk else { return }
            // Left meanwhile: the window is not wanted.
            guard self.step == .pairPhone else {
                if case .success = opened { _ = await profile.closePairing() }
                return
            }
            self.opened(opened)
        }
    }

    private func opened(_ opened: Result<PairingWindowView, RuntimeFailure>) {
        switch opened {
        case .success(let window):
            pairing.window = window
            pairing.openedAt = Date()
            pairing.status = nil
            pairing.renewing = false
            scheduleRenewal()
        case .failure(let failed):
            pairing.failed = failed.description
            pairing.renewing = false
        }
    }

    private func closePairing() {
        renewal?.cancel()
        renewal = nil
        waitingForPhone?.cancel()
        waitingForPhone = nil
        let held = pairing.window != nil
        pairing = Pairing()
        // Closed even when the window already ended with a pairing: the
        // watch on it stops too.
        if held || step == .pairPhone {
            // An open still on its way is not shown, and is closed here
            // once it has answered.
            pairingAsk += 1
            let profile = profile
            queuePairing { _ = await profile.closePairing() }
        }
    }

    /// Renews the window before it ends, unless a phone is joining it then.
    private func scheduleRenewal() {
        renewal?.cancel()
        guard let window = pairing.window else { return }
        let ttl = TimeInterval(window.ttlSeconds)
        let due = pairing.openedAt.addingTimeInterval(max(ttl - Self.renewBefore, ttl / 2))
        renewal = Task { [weak self] in
            try? await Task.sleep(for: .seconds(max(0, due.timeIntervalSinceNow)))
            while let self, !Task.isCancelled, self.pairing.joining {
                try? await Task.sleep(for: .seconds(1))
            }
            guard let self, !Task.isCancelled, self.step == .pairPhone else { return }
            self.pairing.renewing = true
            self.openPairing()
        }
    }

    /// Too many wrong codes closed the window: a new code.
    func newCode() {
        pairing.renewing = true
        openPairing()
    }

    /// The pairing window's status moved: a phone proving the code, then
    /// paired, which ends the step.
    func pairingMoved(_ status: PairingStatusView) {
        guard step == .pairPhone, waitingForPhone == nil else { return }
        if status.active {
            pairing.seenOpen = true
        } else if !pairing.seenOpen {
            return
        }
        if !status.active, let phone = status.paired {
            paired = phone
            // The window closed with the pairing.
            renewal?.cancel()
            // Signed in here, what follows depends on whether the phone is:
            // the screen goes on saying it is pairing until the phone says.
            if !open(.signIn), phoneSignedIn == nil {
                pairing.status = PairingStatusView(active: false, joining: true, lockedOut: false, paired: nil)
                waitingForPhone = Task { [weak self] in
                    try? await Task.sleep(for: Self.phoneWait)
                    guard let self, !Task.isCancelled, self.step == .pairPhone else { return }
                    self.advance()
                }
                return
            }
            advance()
            return
        }
        if pairing.renewing && !status.active { return }
        pairing.status = status
    }

    /// Renames this Mac, as every paired device will see it.
    func rename(_ name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard name != app.settings?.hostName else { return }
        Task {
            if let failed = await app.apply(.with(hostName: name)) { error = failed }
        }
    }

    // MARK: - Signing in

    /// The paired machines' offers of their account moved.
    func offersMoved(_ offers: [SignInOfferView]) {
        self.offers = offers
        if step == .signIn { countOffer() }
    }

    /// The offer on screen, counted once as shown; or, with none, the
    /// choice to offer the paired phone, counted the same way.
    private func countOffer() {
        let shown: ([UInt8], OfferRole)? =
            if let offer = offers.first {
                (offer.hostId, .receiver)
            } else if let also {
                (also.hostId, .offerer)
            } else {
                nil
            }
        guard let (key, role) = shown, offerCounted != key else { return }
        offerCounted = key
        answer(.signInOfferShown(role))
    }

    /// Sign In: a paired machine's offer when it made one, else the
    /// browser.
    func signIn() {
        guard !signingIn, !accepting else { return }
        error = nil
        if offering {
            offerAccount()
            advance()
            return
        }
        if let offer = offers.first {
            accept(offer)
            return
        }
        signingIn = true
        Task {
            let outcome = await app.signIn()
            signingIn = false
            switch outcome {
            case .signedIn: signedIn()
            case .cancelled: break
            case .failed(let why): error = why
            }
        }
    }

    /// Offers the phone just paired this Mac's account: the phone asks the
    /// person to confirm.
    private func offerAccount() {
        guard let also else { return }
        let profile = profile
        Task {
            if case .failure(let failed) = await profile.offerSignIn(hostId: also.hostId) {
                Self.log.error("offer: \(failed.description, privacy: .public)")
            }
        }
    }

    /// Signed in: the phone ticked is offered the account, and the screen
    /// moves on.
    private func signedIn() {
        if choices.alsoTicked { offerAccount() }
        if step == .signIn { advance() }
    }

    private func accept(_ offer: SignInOfferView) {
        accepting = true
        Task {
            let answered = await profile.answerSignInOffer(
                SignInAnswer(hostId: offer.hostId, accept: true))
            accepting = false
            switch answered {
            case .success(.signedIn):
                if step == .signIn { advance() }
            case .success(.declined):
                offers.removeAll { $0.hostId == offer.hostId }
            case .success(.unreachable):
                error = "\(offer.hostName) is offline. Open amux there, then try again."
            case .failure(let failed):
                error = failed.description
            }
        }
    }

    /// Use Another Account on a paired machine’s offer: the browser sign-in is offered
    /// instead.
    func declineOffer() {
        guard let offer = offers.first, !accepting else { return }
        offers.removeFirst()
        let profile = profile
        Task {
            _ = await profile.answerSignInOffer(SignInAnswer(hostId: offer.hostId, accept: false))
        }
    }

    // MARK: - Repositories

    /// Where Claude Code and Codex ran lately, ticked. A first run's daemon
    /// finds them only once it has started, so this runs again as this
    /// Mac's entry moves: a folder already listed keeps its place and the
    /// person's tick, and the list only grows.
    private func suggest() {
        Task {
            let folders = await app.folders()
            repositoriesLoaded = true
            // Repositories already pinned stay; they are not asked about again.
            pinned = Set(folders?.repositories.map(\.path) ?? [])
            for folder in folders?.history ?? []
            where !pinned.contains(folder.path)
                && !choices.repositories.contains(where: { $0.path == folder.path }) {
                choices.repositories.append(
                    SetupRepository(path: folder.path, ticked: true, repository: folder.repository))
            }
        }
    }

    /// A folder the person picked, ticked. Its path is the canonical one,
    /// which the daemon counts recent chats under.
    func add(_ folder: URL) {
        let resolved = realpath(folder.path, nil)
        defer { free(resolved) }
        let path = resolved.map { String(cString: $0) } ?? folder.standardizedFileURL.path
        if let at = choices.repositories.firstIndex(where: { $0.path == path }) {
            choices.repositories[at].ticked = true
        } else {
            choices.repositories.append(SetupRepository(path: path, ticked: true))
        }
    }

    /// Continue on "Repositories": the ticked folders are pinned beside
    /// those already pinned.
    func confirmRepositories() {
        guard let step, !busy else { return }
        busy = true
        error = nil
        let confirming = open(step)
        let paths = choices.repositories.filter { $0.ticked && !pinned.contains($0.path) }.map(\.path)
        let bringIn = choices.bringIn && recentChats > 0
        Task {
            for path in paths {
                if let failed = await app.pin(path, pinned: true) {
                    busy = false
                    error = failed
                    return
                }
            }
            if confirming {
                switch await profile.answerOnboarding(.repositoriesKept(bringInRecentChats: bringIn)) {
                case .success(let now): state = now
                case .failure(let failed):
                    busy = false
                    error = failed.description
                    return
                }
            }
            busy = false
            if self.step == step { advance() }
        }
    }

    // MARK: - Moves elsewhere

    /// Folders found after the repositories step opened join it. The phone
    /// just paired saying whether it is signed in ends the wait for it, and
    /// one that signed in by itself needs no offer.
    func fleetMoved() {
        if (waitingForPhone != nil && phoneSignedIn != nil)
            || (step == .signIn && offering && phoneSignedIn == true)
        {
            advance()
            return
        }
        if step == .repositories {
            suggest()
        }
    }

    /// The step a run shows after `after` (from the start when nil), by the
    /// shared rule; nil ends the run.
    private static func next(in state: OnboardingState, after: SetupStep?, run: SetupRun) -> SetupStep? {
        Bridge.onboardingNext(onboarding: state, after: after, run: run)
    }
}
