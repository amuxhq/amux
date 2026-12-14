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
/// The pairing step shows a code for as long as it is up, and a phone that
/// asks to pair in the code's place. Pairing ends on the next step still to
/// do, or the main window when there is none; a phone that is signed out is
/// first offered this Mac's account when it has one.
@MainActor
@Observable
final class Setup {
    @ObservationIgnored private unowned let app: AppModel
    let profile: Profile

    /// The steps as the daemon last served them.
    private(set) var state: OnboardingState?
    /// The step on screen; nil while setting up is not.
    private(set) var step: SetupStep?
    /// Opened from "Finish Setting Up": skipped steps are walked too.
    private(set) var finishing = false
    private let pairing = CodeOnShow()
    /// The phone this run paired, for the screens after.
    private(set) var paired: PairingDevice?
    /// The person's other devices that will pair with it too, by name.
    private var introducing: [String] = []

    /// What the screens have chosen so far.
    var choices = SetupChoices()

    /// The phone just paired, still signed out, to offer the account too.
    private(set) var also: PairingDevice?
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
    /// What can keep a phone from finding this Mac is open.
    private(set) var helpOpen = false
    /// Why the last thing the person asked for did not happen.
    private(set) var error: String?
    /// A confirmation is on its way.
    private(set) var busy = false
    /// Whether to open setting up was decided, on the first steps heard.
    @ObservationIgnored private var decided = false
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
            helpOpen: helpOpen, machineName: app.settings?.hostName,
            readiness: app.localProviders,
            canStartAtLogin: app.settings?.startAtLogin != nil, error: error, busy: busy,
            signingIn: signingIn, signInCode: app.signInCode?.userCode, accepting: accepting,
            code: pairing.code, ask: app.asks.first { $0.profile == app.selected },
            paired: paired, introducing: introducing, also: also, offering: offering ? account : nil, offer: offers.first,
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
            declineOffer: declineOffer, showCode: showCode,
            answer: { [weak app] ask, answer in app?.answer(ask, answer) }, confirmPaired: advance,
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
            // The screen shows a code when it appears.
            helpOpen = false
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
        if step == .pairPhone { pairing.hide() }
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
        home(nil)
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
        if open(step) { answer(.skip(step)) }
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

    /// The pairing screen is on screen.
    func pairingShown() {
        if step == .pairPhone, pairing.code == nil, paired == nil { showCode(introduce: true) }
    }

    /// The pairing screen left the screen without the step changing (the
    /// window closed): the code goes with it.
    func pairingHidden() {
        if step == .pairPhone { pairing.hide() }
    }

    func showCode(introduce: Bool) {
        pairing.show(profile, introduce: introduce) { [weak self] in self?.phonePaired($0, introducing: $1) }
    }

    /// A phone paired, with the code or by asking: the screen says so until
    /// the person goes on.
    func phonePaired(_ phone: PairingDevice, introducing: [String]) {
        guard step == .pairPhone else { return }
        pairing.hide()
        paired = phone
        self.introducing = introducing
        app.offerNotices(after: phone)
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

    /// Where the person's chats outside amux ran lately, ticked. A first run's daemon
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

    /// Folders found after the repositories step opened join it. A phone
    /// that signed in by itself needs no offer.
    func fleetMoved() {
        if step == .signIn && offering && phoneSignedIn == true {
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
