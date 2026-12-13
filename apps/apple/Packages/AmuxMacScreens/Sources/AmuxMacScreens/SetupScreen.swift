import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// A folder offered as a repository, ticked to keep.
public struct SetupRepository: Identifiable, Equatable, Sendable {
    public let path: String
    public var ticked: Bool
    /// The repository it is a checkout of, as its agents will be marked.
    public var repository: Repository?
    public var id: String { path }

    public init(path: String, ticked: Bool, repository: Repository? = nil) {
        self.path = path
        self.ticked = ticked
        self.repository = repository
    }
}

/// What the person has chosen so far on the setting-up screens.
public struct SetupChoices: Sendable {
    public var startAtLogin: Bool
    public var keepAwake: Bool
    public var alsoTicked: Bool
    public var repositories: [SetupRepository]
    public var autoReports: Bool
    /// "Bring in 7 recent chats", ticked until the person says otherwise.
    public var bringIn: Bool

    public init(
        startAtLogin: Bool = true, keepAwake: Bool = true, alsoTicked: Bool = false,
        repositories: [SetupRepository] = [], autoReports: Bool = false, bringIn: Bool = true
    ) {
        self.startAtLogin = startAtLogin
        self.keepAwake = keepAwake
        self.alsoTicked = alsoTicked
        self.repositories = repositories
        self.autoReports = autoReports
        self.bringIn = bringIn
    }
}

/// What a setting-up screen shows.
public struct SetupContent {
    public var step: SetupStep
    /// Which comes first, the phone or the account.
    public var order: SetupOrder
    /// The person chose to pair through the account: the phone, signed in,
    /// lists this Mac and asks.
    public var throughAccount: Bool
    /// What can keep a phone from finding this Mac, and the way round it.
    public var helpOpen: Bool
    /// This Mac's name; nil until the daemon has said.
    public var machineName: String?
    /// The agent programs this Mac offers, to say whether one can start.
    public var readiness: [HostProvider]
    /// Whether this installation can start at login.
    public var canStartAtLogin: Bool
    public var error: String?
    public var busy: Bool
    public var signingIn: Bool
    public var signInCode: String?
    public var accepting: Bool
    /// The pairing code on show.
    public var code: ShownCode?
    /// A device asking to pair, shown in place of the code.
    public var ask: WaitingAsk?
    /// The phone this run paired.
    public var paired: PairingDevice?
    /// The person's other devices that will pair with it too, by name.
    public var introducing: [String]
    /// The phone just paired, still signed out, to offer the account too.
    public var also: PairingDevice?
    /// This Mac is signed in already, and the sign-in step only asks whether
    /// to sign `also` in to this account (empty when it has no name to show).
    public var offering: String?
    /// A paired machine's offer of its account.
    public var offer: SignInOfferView?
    /// The account this Mac is signed in to, as people know it; nil when
    /// signed out.
    public var account: String?
    public var repositoriesLoaded: Bool
    /// How many recent chats started outside amux the repositories kept
    /// have to bring in; 0 hides the line.
    public var recentChats: Int
    /// The name being typed when the screen opens renaming this Mac.
    public var renaming: String?

    public init(
        step: SetupStep, order: SetupOrder = .phoneFirst, throughAccount: Bool = false,
        helpOpen: Bool = false, machineName: String? = nil,
        readiness: [HostProvider] = [], canStartAtLogin: Bool = true,
        error: String? = nil, busy: Bool = false, signingIn: Bool = false,
        signInCode: String? = nil, accepting: Bool = false,
        code: ShownCode? = nil, ask: WaitingAsk? = nil, paired: PairingDevice? = nil,
        introducing: [String] = [],
        also: PairingDevice? = nil, offering: String? = nil, offer: SignInOfferView? = nil,
        account: String? = nil, repositoriesLoaded: Bool = true, recentChats: Int = 0,
        renaming: String? = nil
    ) {
        self.step = step
        self.order = order
        self.throughAccount = throughAccount
        self.helpOpen = helpOpen
        self.machineName = machineName
        self.readiness = readiness
        self.canStartAtLogin = canStartAtLogin
        self.error = error
        self.busy = busy
        self.signingIn = signingIn
        self.signInCode = signInCode
        self.accepting = accepting
        self.code = code
        self.ask = ask
        self.paired = paired
        self.introducing = introducing
        self.also = also
        self.offering = offering
        self.offer = offer
        self.account = account
        self.repositoriesLoaded = repositoriesLoaded
        self.recentChats = recentChats
        self.renaming = renaming
    }

    /// Pairing goes through the account: chosen on the pairing screen, or
    /// the order when no phone nearby could reach this Mac.
    var pairsThroughAccount: Bool {
        if throughAccount { return true }
        if case .accountFirst = order { return true }
        return false
    }

    /// The pairing code is shown even through the account:
    /// a phone on the same Tailscale network reaches it directly.
    var directQr: Bool {
        if case .accountFirst(let direct) = order { return direct }
        return false
    }

    /// Which of setup's four parts the step is, for the dots: the account
    /// before the phone when the order puts it first. Pairing through the
    /// account from the pairing screen stays the phone's part.
    var part: Int {
        var accountFirst = false
        if case .accountFirst = order { accountFirst = true }
        switch step {
        case .welcome: return 0
        case .pairPhone, .keepReachable: return accountFirst ? 2 : 1
        case .signIn: return accountFirst ? 1 : 2
        case .repositories, .firstAgent: return 3
        }
    }

    /// What the drawing on the right shows.
    var scene: SetupScene {
        switch step {
        case .welcome: .welcome
        case .pairPhone:
            if paired != nil { .paired } else if ask != nil { .pair } else if helpOpen { .pairHelp } else if pairsThroughAccount { .pairAccount } else { .pair }
        case .keepReachable: .paired
        case .signIn: .signIn
        case .repositories, .firstAgent: .repositories
        }
    }
}

/// What the setting-up screens can ask for.
public struct SetupActions {
    public var later: @MainActor () -> Void
    public var confirmWelcome: @MainActor () -> Void
    public var confirmReachable: @MainActor () -> Void
    public var confirmRepositories: @MainActor () -> Void
    public var signIn: @MainActor () -> Void
    public var cancelSignIn: @MainActor () -> Void
    public var declineOffer: @MainActor () -> Void
    /// Shows another code; true also pairs whoever scans it with the
    /// person's other computers.
    public var showCode: @MainActor (Bool) -> Void
    /// Answers the device asking to pair.
    public var answer: @MainActor (WaitingAsk, AskAnswer) -> Void
    /// Goes on from the phone just paired.
    public var confirmPaired: @MainActor () -> Void
    public var rename: @MainActor (String) -> Void
    public var addFolders: @MainActor ([URL]) -> Void
    public var pairingShown: @MainActor () -> Void
    public var pairingHidden: @MainActor () -> Void
    /// "Phone can't find this Mac?" opened, or closed by "Show the Code Again".
    public var help: @MainActor (Bool) -> Void
    /// "Pair Through My Account".
    public var pairThroughAccount: @MainActor () -> Void
    public var open: @MainActor (URL) -> Void

    public init(
        later: @escaping @MainActor () -> Void = {},
        confirmWelcome: @escaping @MainActor () -> Void = {},
        confirmReachable: @escaping @MainActor () -> Void = {},
        confirmRepositories: @escaping @MainActor () -> Void = {},
        signIn: @escaping @MainActor () -> Void = {},
        cancelSignIn: @escaping @MainActor () -> Void = {},
        declineOffer: @escaping @MainActor () -> Void = {},
        showCode: @escaping @MainActor (Bool) -> Void = { _ in },
        answer: @escaping @MainActor (WaitingAsk, AskAnswer) -> Void = { _, _ in },
        confirmPaired: @escaping @MainActor () -> Void = {},
        rename: @escaping @MainActor (String) -> Void = { _ in },
        addFolders: @escaping @MainActor ([URL]) -> Void = { _ in },
        pairingShown: @escaping @MainActor () -> Void = {},
        pairingHidden: @escaping @MainActor () -> Void = {},
        help: @escaping @MainActor (Bool) -> Void = { _ in },
        pairThroughAccount: @escaping @MainActor () -> Void = {},
        open: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.open($0) }
    ) {
        self.later = later
        self.confirmWelcome = confirmWelcome
        self.confirmReachable = confirmReachable
        self.confirmRepositories = confirmRepositories
        self.signIn = signIn
        self.cancelSignIn = cancelSignIn
        self.declineOffer = declineOffer
        self.showCode = showCode
        self.answer = answer
        self.confirmPaired = confirmPaired
        self.rename = rename
        self.addFolders = addFolders
        self.pairingShown = pairingShown
        self.pairingHidden = pairingHidden
        self.help = help
        self.pairThroughAccount = pairThroughAccount
        self.open = open
    }
}

/// The size of the window while setting up: compact, the words on the left
/// and the drawing on the right.
public enum SetupWindowSize {
    public static let size = CGSize(width: 960, height: 580)
}

/// Setting up, one step a screen: the step's words and choices on the left
/// with Later, four dots for where the run is and the step's own action
/// along the bottom; on the right one line drawing that builds across the
/// steps. Escape is Later and Return the step's action, as on the
/// terminal.
public struct SetupScreen: View {
    let content: SetupContent
    @Binding var choices: SetupChoices
    let actions: SetupActions

    public init(content: SetupContent, choices: Binding<SetupChoices>, actions: SetupActions = SetupActions()) {
        self.content = content
        _choices = choices
        self.actions = actions
    }

    public var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                ScrollView {
                    words
                        .padding(.horizontal, 44)
                        .padding(.top, 64)
                        .padding(.bottom, 24)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .id(content.step)
                        .transition(.opacity)
                }
                .scrollBounceBehavior(.basedOnSize)
                Buttons(content: content, actions: actions)
            }
            .frame(minWidth: 440, maxWidth: .infinity)
            SetupDrawing(scene: content.scene)
                .padding(.horizontal, 8)
                .frame(width: 420)
                .frame(maxHeight: .infinity)
                .background(Palette.sidebar)
                .overlay(alignment: .leading) { Rectangle().fill(Palette.line).frame(width: 1) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // The page runs under the title bar, as the traffic lights sit on it.
        .ignoresSafeArea(.container, edges: .top)
        .font(.ui(.body))
        .textTiers()
        .background(Palette.content.ignoresSafeArea())
        .windowChrome()
        .animation(.easeOut(duration: 0.25), value: content.step)
    }

    @ViewBuilder private var words: some View {
        VStack(alignment: .leading, spacing: 0) {
            switch content.step {
            case .welcome: Welcome(content: content, choices: $choices, actions: actions)
            case .pairPhone: PairPhone(content: content, actions: actions)
            case .keepReachable: KeepReachable(content: content, choices: $choices)
            case .signIn: SignIn(content: content, choices: $choices)
            case .repositories, .firstAgent:
                Repositories(content: content, choices: $choices, actions: actions)
            }
            if let error = content.error {
                Text(error)
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.failure)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(.top, 14)
            }
        }
        .frame(maxWidth: 460, alignment: .leading)
    }
}

/// A step's title and what it is for.
private struct Heading: View {
    let title: String
    let sub: String?

    init(_ title: String, _ sub: String? = nil) {
        self.title = title
        self.sub = sub
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.ui(.heading, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
            if let sub {
                Text(sub)
                    .font(.ui(.callout))
                    .foregroundStyle(Palette.textSecondary)
                    .lineSpacing(3)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// Later at the left, the four dots, the step's own action at the right.
private struct Buttons: View {
    let content: SetupContent
    let actions: SetupActions

    var body: some View {
        HStack(spacing: 8) {
            // Welcome asks nothing to put off, and a phone asking to pair has
            // a Not Now of its own.
            if content.step != .welcome, !justPaired, !asked {
                Button("Not now") { actions.later() }
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                    .disabled(content.busy)
            }
            Dots(at: content.part)
                .padding(.leading, content.step == .welcome || justPaired || asked ? 0 : 10)
            Spacer()
            if content.busy {
                ProgressView().controlSize(.small).padding(.trailing, 4)
            }
            primary
        }
        .padding(.horizontal, 20)
        .frame(height: 60)
        .overlay(alignment: .top) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    private var justPaired: Bool { content.step == .pairPhone && content.paired != nil }
    private var asked: Bool { content.step == .pairPhone && content.ask?.answered == false }

    @ViewBuilder
    private var primary: some View {
        switch content.step {
        case .pairPhone where justPaired:
            Button("Continue") { actions.confirmPaired() }
                .buttonStyle(PillButtonStyle(prominent: true))
                .keyboardShortcut(.defaultAction)
        case .welcome:
            Button("Get Started") { actions.confirmWelcome() }
                .buttonStyle(PillButtonStyle(prominent: true))
                .keyboardShortcut(.defaultAction)
                .disabled(content.busy)
        case .pairPhone, .firstAgent:
            EmptyView()
        case .keepReachable:
            Button("Continue") { actions.confirmReachable() }
                .buttonStyle(PillButtonStyle(prominent: true))
                .keyboardShortcut(.defaultAction)
                .disabled(content.busy)
        case .signIn:
            if let phone = content.also, content.offering != nil {
                Button("Sign in \(phone.name)") { actions.signIn() }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            } else if content.signingIn {
                Button("Cancel") { actions.cancelSignIn() }
                    .buttonStyle(PillButtonStyle())
            } else if let offer = content.offer {
                // An offered account can be turned down for another one.
                Button("Use Another Account") { actions.declineOffer() }
                    .buttonStyle(PillButtonStyle())
                    .disabled(content.accepting)
                Button("Continue") { actions.signIn() }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
                    .disabled(content.accepting)
            } else {
                Button("Sign In…") { actions.signIn() }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            }
        case .repositories:
            Button("Continue") { actions.confirmRepositories() }
                .buttonStyle(PillButtonStyle(prominent: true))
                .keyboardShortcut(.defaultAction)
                .disabled(content.busy || !content.repositoriesLoaded)
        }
    }
}

/// Where the run is among setup's four parts.
private struct Dots: View {
    let at: Int

    var body: some View {
        HStack(spacing: 6) {
            ForEach(0..<4, id: \.self) { part in
                Capsule()
                    .fill(part == at ? Palette.text : part < at ? Palette.textSecondary : Palette.textQuaternary)
                    .frame(width: part == at ? 18 : 6, height: 6)
            }
        }
        .animation(.easeOut(duration: 0.3), value: at)
        .accessibilityElement()
        .accessibilityLabel("Part \(at + 1) of 4")
    }
}

/// A note under a step's choices: the quietest words on the page.
private struct Note: View {
    let words: String

    init(_ words: String) { self.words = words }

    var body: some View {
        Text(words)
            .font(.ui(.meta))
            .foregroundStyle(Palette.textTertiary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// Checkboxes in a box.
private struct Choices<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) { content }
            .toggleStyle(AccentCheckbox())
            .font(.ui(.body))
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
            .frame(maxWidth: 400, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
            .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
    }
}

/// A checkbox's own words with a quieter line under them.
struct Choice: View {
    let title: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
            Text(detail).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}

// MARK: - Welcome

private struct Welcome: View {
    let content: SetupContent
    @Binding var choices: SetupChoices
    let actions: SetupActions

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading(
                "Welcome to amux",
                "Agents run on this Mac. Follow them, answer them and start new ones from your phone.")
            VStack(spacing: 0) {
                MachineName(content: content, actions: actions)
                ForEach(shown, id: \.provider) { provider in
                    ReadyRow(provider: provider, actions: actions)
                }
            }
            .overlay(alignment: .top) { Rectangle().fill(Palette.line).frame(height: 1) }
            .padding(.top, 24)
            Toggle(isOn: $choices.autoReports) {
                Text("Send a report automatically when something goes wrong")
            }
            .toggleStyle(AccentCheckbox())
            .padding(.top, 20)
            HStack(spacing: 4) {
                Note("amux counts how it’s used, never what you write.")
                if let page = URL(string: "https://amux.sh/docs/understand/what-amux-sends") {
                    InlineLink("What amux sends") { actions.open(page) }.font(.ui(.meta))
                }
            }
            .padding(.leading, 24)
            .padding(.top, 6)
        }
    }

    /// The agents setup can send a person to install, Claude and Codex,
    /// which most people start with: the host lists them installed or not.
    private var shown: [HostProvider] {
        content.readiness.filter { !$0.installUrl.isEmpty }
    }
}

/// One agent program, and whether an agent of it can start here.
private struct ReadyRow: View {
    let provider: HostProvider
    let actions: SetupActions

    var body: some View {
        HStack(spacing: 12) {
            Icon(ProviderMark.glyph(provider.provider) ?? .icon(.agent), size: 18, brand: true, optical: false)
                .foregroundStyle(Palette.textSecondary)
                .opacity(provider.installed ? 1 : 0.5)
                .frame(width: 20)
            VStack(alignment: .leading, spacing: 1) {
                Text(name)
                Text(detail).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            }
            Spacer()
            state.font(.ui(.meta))
        }
        .padding(.vertical, 11)
        .padding(.horizontal, 2)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    private var name: String { provider.name }

    private var detail: String {
        if !provider.installed { return "Optional" }
        return provider.version.isEmpty ? "Installed" : provider.version
    }

    @ViewBuilder private var state: some View {
        if !provider.installed {
            HStack(spacing: 0) {
                Text("Not installed").foregroundStyle(Palette.textTertiary)
                if let url = URL(string: provider.installUrl), !provider.installUrl.isEmpty {
                    Text(" · ").foregroundStyle(Palette.textTertiary)
                    InlineLink("Install…") { actions.open(url) }
                }
            }
        } else if provider.signedIn == false {
            Text("Not signed in")
                .foregroundStyle(Palette.caution)
                .help(provider.signInHint)
        } else if provider.signedIn == true {
            HStack(spacing: 5) {
                Icon(.check, size: 12)
                Text("Signed in")
            }
            .foregroundStyle(Palette.textSecondary)
        } else {
            Text("Checking…").foregroundStyle(Palette.textTertiary)
        }
    }
}

/// This Mac and its name, the one every paired device sees, with Rename.
/// Renaming swaps the name for a field of the same height in place.
private struct MachineName: View {
    let content: SetupContent
    let actions: SetupActions
    @State private var editing: String?
    @FocusState private var focused: Bool

    init(content: SetupContent, actions: SetupActions) {
        self.content = content
        self.actions = actions
        _editing = State(initialValue: content.renaming)
    }

    var body: some View {
        HStack(spacing: 12) {
            Icon(.laptop, size: 16)
                .foregroundStyle(Palette.textSecondary)
                .frame(width: 20)
            if let binding = Binding($editing) {
                TextField("Name", text: binding)
                    .textFieldStyle(.plain)
                    .font(.ui(.body, weight: .semibold))
                    .padding(.horizontal, 8)
                    .frame(height: 28)
                    .background(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).fill(Palette.well))
                    .overlay(
                        RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                            .strokeBorder(Palette.accent.opacity(focused ? 0.6 : 0)))
                    .focused($focused)
                    .onSubmit(save)
                    .onExitCommand { editing = nil }
                    .onAppear { focused = true }
                Button("Save", action: save)
                    .buttonStyle(PillButtonStyle(small: true))
            } else {
                VStack(alignment: .leading, spacing: 1) {
                    Text(content.machineName ?? "This Mac")
                    Text("The name your phone will see").font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
                Spacer()
                InlineLink("Rename…") { editing = content.machineName ?? "" }
                    .font(.ui(.meta))
            }
        }
        .frame(minHeight: 34)
        .padding(.vertical, 8)
        .padding(.horizontal, 2)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    private func save() {
        if let name = editing { actions.rename(name) }
        editing = nil
    }
}

// MARK: - Connect your phone

private struct PairPhone: View {
    let content: SetupContent
    let actions: SetupActions

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let phone = content.paired {
                Heading("Paired with \(phone.name)", "Your agents are on your phone now.")
                if !content.introducing.isEmpty {
                    Note(OthersWords.pair.will(content.introducing)).padding(.top, 12)
                }
            } else if let ask = content.ask {
                Asked(ask: ask, answer: actions.answer)
            } else if content.pairsThroughAccount {
                ThroughAccount(content: content, actions: actions)
            } else {
                Heading("Connect your phone", "Answer and start agents from your iPhone or Android phone.")
                if content.helpOpen {
                    help.padding(.top, 20)
                } else {
                    PairingCodeRow(
                        code: content.code ?? .getting(nil), size: 150,
                        detail: "It gets amux. Scan again once it’s installed, or press Pair in the app.",
                        again: actions.showCode)
                    .padding(.top, 22)
                    InlineLink("Phone can’t find this Mac?") { actions.help(true) }
                        .font(.ui(.meta))
                        .padding(.top, 18)
                }
            }
        }
        .onAppear { actions.pairingShown() }
        .onDisappear { actions.pairingHidden() }
    }

    /// What keeps a phone from finding this Mac, and the way round it.
    private var help: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Your phone needs to reach this Mac on the same network.")
                .fontWeight(.medium)
            VStack(alignment: .leading, spacing: 4) {
                Text("•  Is it on the same Wi-Fi? Guest and office networks often keep devices apart.")
                Text("•  A VPN on either device can hide it.")
            }
            .foregroundStyle(Palette.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
            Text("Or pair through your amux account, from any network: sign in here and on your phone. That needs Pro.")
                .foregroundStyle(Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Button("Pair Through My Account") { actions.pairThroughAccount() }
                    .buttonStyle(PillButtonStyle(prominent: true))
                Button("Show the Code Again") { actions.help(false) }
                    .buttonStyle(PillButtonStyle())
            }
            .padding(.top, 4)
        }
        .padding(16)
        .frame(maxWidth: 440, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
    }
}

/// The phone asks to pair: the number it shows, in place of the code.
private struct Asked: View {
    let ask: WaitingAsk
    let answer: @MainActor (WaitingAsk, AskAnswer) -> Void
    @State private var introduce: Bool?

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(AskWords.wants(ask.device.name)).font(.ui(.display, weight: .semibold))
            PairingNumber(digits: ask.digits)
            Text("Does \(ask.device.name) show the same number? Confirm on both.")
                .font(.ui(.title))
                .foregroundStyle(Palette.textSecondary)
            if ask.answered {
                WaitingWords("Waiting for \(ask.device.name)")
            } else {
                AskTick(ask: ask, introduce: $introduce)
                HStack(spacing: 8) {
                    Button("They Match") { answer(ask, ask.yes(introduce)) }
                        .buttonStyle(PillButtonStyle(prominent: true))
                    Button("Not Now") { answer(ask, .notNow) }
                        .buttonStyle(PillButtonStyle())
                        .keyboardShortcut(.cancelAction)
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// Pairing through the account: the phone, signed in, lists this Mac under
/// Devices, and asks. The code too when a phone on the same Tailscale
/// network could reach it directly.
private struct ThroughAccount: View {
    let content: SetupContent
    let actions: SetupActions

    var body: some View {
        let name = content.machineName ?? "This Mac"
        let signIn = content.account.map { "sign in as \($0)" } ?? "sign in to the same account"
        VStack(alignment: .leading, spacing: 18) {
            Heading(
                "Pair through your account",
                "On your phone, open amux and \(signIn). Press Pair beside \(name) under Devices, and both show a number to compare."
            )
            WaitingWords("Waiting for your phone")
            if content.directQr {
                PairingCodeRow(
                    code: content.code ?? .getting(nil), size: 104, detail: "That works on the same Tailscale network.",
                    again: actions.showCode)
            }
            Note("From another network, your phone reaches this Mac through amux’s relay, encrypted end to end. That needs Pro.")
        }
    }
}

// MARK: - Keep it ready

private struct KeepReachable: View {
    let content: SetupContent
    @Binding var choices: SetupChoices

    var body: some View {
        let name = content.machineName ?? "this Mac"
        VStack(alignment: .leading, spacing: 0) {
            Heading("Keep \(name) ready", "So your phone can reach it whenever you need it.")
            Choices {
                if content.canStartAtLogin {
                    Toggle("Start amux when you log in", isOn: $choices.startAtLogin)
                }
                Toggle(isOn: $choices.keepAwake) {
                    Choice(
                        title: "Keep this Mac awake while it’s plugged in",
                        detail: "On battery, only while an agent is working.")
                }
            }
            .padding(.top, 18)
        }
    }
}

// MARK: - Reach it from anywhere

private struct SignIn: View {
    let content: SetupContent
    @Binding var choices: SetupChoices

    var body: some View {
        let name = content.machineName ?? "this Mac"
        VStack(alignment: .leading, spacing: 0) {
            if let phone = content.also, let account = content.offering {
                Heading(
                    "Sign in \(phone.name) too",
                    account.isEmpty
                        ? "Sign \(phone.name) in to this Mac’s account, so with Pro it can reach \(name) from any network."
                        : "Sign \(phone.name) in as \(account), so with Pro it can reach \(name) from any network.")
                Note("Your phone will ask you to confirm.").padding(.top, 12)
            } else if let offer = content.offer {
                Heading(
                    "Reach it from anywhere",
                    "You’re signed in to amux on \(offer.hostName). Use the same account here, and with Pro your phone can reach \(name) on any network.")
                HStack(spacing: 12) {
                    Text(String((offer.email.isEmpty ? offer.accountName : offer.email).prefix(1)).uppercased())
                        .font(.ui(.body, weight: .semibold))
                        .frame(width: 28, height: 28)
                        .background(Circle().fill(Palette.well))
                    VStack(alignment: .leading, spacing: 1) {
                        Text(offer.email.isEmpty ? offer.accountName : offer.email)
                        Text("Offered by \(offer.hostName)").font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    }
                }
                .padding(14)
                .frame(maxWidth: 400, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
                .padding(.top, 20)
                if content.accepting {
                    WaitingWords("Signing in…").padding(.top, 12)
                }
            } else {
                Heading(
                    content.pairsThroughAccount ? "Sign in to pair from anywhere" : "Reach it from anywhere",
                    content.pairsThroughAccount
                        ? "Sign in here and on your phone, and they can find each other on any network. That needs Pro."
                        : "Optional. \(content.paired?.name ?? "Your phone") connects on this network without an account. With Pro, signing in lets it connect from anywhere else too, through amux’s relay.")
                if content.signingIn {
                    // The code is what to look at, and the wait is all there
                    // is to do: both in the middle, where the eye rests.
                    VStack(spacing: 14) {
                        VStack(spacing: 10) {
                            Text("Continue in your browser. Check the code matches:")
                                .font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                            if let code = content.signInCode, !code.isEmpty {
                                Text(code)
                                    .font(.mono(.title, weight: .semibold))
                                    .tracking(1.5)
                                    .textSelection(.enabled)
                            }
                        }
                        .padding(.horizontal, 20)
                        .padding(.vertical, 18)
                        .frame(maxWidth: 400)
                        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
                        .overlay(
                            RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text("Waiting for the browser…")
                        }
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.textSecondary)
                    }
                    .frame(maxWidth: 400)
                    .padding(.top, 20)
                } else if let phone = content.also {
                    Choices {
                        Toggle(isOn: $choices.alsoTicked) {
                            Choice(
                                title: "Also sign in \(phone.name)",
                                detail: "Your phone asks you to confirm. No second trip through the browser.")
                        }
                    }
                    .padding(.top, 20)
                } else {
                    Note("Signing in opens your browser.").padding(.top, 14)
                }
                if !content.signingIn {
                    Note("The relay carries encrypted traffic. It can’t read your chats or code.").padding(.top, 12)
                }
            }
        }
    }
}

// MARK: - Where should agents work?

private struct Repositories: View {
    let content: SetupContent
    @Binding var choices: SetupChoices
    let actions: SetupActions
    @State private var dropping = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading("Where should agents work?", "Where Claude Code and Codex ran lately. New agents offer these first.")
            if !content.repositoriesLoaded {
                WaitingWords("Looking for recent repositories…").padding(.top, 18)
            } else {
                list.padding(.top, 18)
                drop.padding(.top, 10)
                if content.recentChats > 0 {
                    Toggle(isOn: $choices.bringIn) {
                        Choice(
                            title: content.recentChats == 1
                                ? "Bring in 1 recent chat" : "Bring in \(content.recentChats) recent chats",
                            detail: "From Claude Code and Codex in these repositories, over the last two weeks. Write to one to continue a copy here or on your phone.")
                    }
                    .toggleStyle(AccentCheckbox())
                    .padding(.top, 16)
                }
            }
        }
    }

    private var list: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if choices.repositories.isEmpty {
                    Text("Nothing yet. Drop a folder below.")
                        .foregroundStyle(Palette.textSecondary)
                        .padding(14)
                }
                ForEach($choices.repositories) { $row in
                    Toggle(isOn: $row.ticked) {
                        HStack(spacing: 10) {
                            DirectoryMark(
                                directory: Directory(path: row.path, name: "", repository: row.repository),
                                size: 22)
                            VStack(alignment: .leading, spacing: 1) {
                                Text((row.path as NSString).lastPathComponent).lineLimit(1)
                                Text(tilde((row.path as NSString).deletingLastPathComponent))
                                    .font(.ui(.meta))
                                    .foregroundStyle(Palette.textSecondary)
                                    .lineLimit(1)
                                    .truncationMode(.head)
                            }
                            Spacer(minLength: 0)
                        }
                        .help(row.path)
                    }
                    .toggleStyle(TrailingCheckbox())
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .overlay(alignment: .bottom) {
                        if row.id != choices.repositories.last?.id {
                            Rectangle().fill(Palette.line).frame(height: 1)
                        }
                    }
                }
            }
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(maxHeight: 200)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: 440)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
    }

    /// Folders dropped from Finder join the list, ticked.
    private var drop: some View {
        HStack(spacing: 8) {
            Icon(.folder, size: 14)
            Text("Drop folders here, or")
            InlineLink("Choose…", action: addFolder)
        }
        .font(.ui(.meta))
        .foregroundStyle(Palette.textSecondary)
        .frame(maxWidth: 440)
        .padding(.vertical, 11)
        .background(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .fill(dropping ? Palette.hover : Color.clear))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .strokeBorder(
                    dropping ? Palette.textSecondary : Palette.textQuaternary,
                    style: StrokeStyle(lineWidth: 1.5, dash: [5, 4])))
        .dropDestination(for: URL.self) { urls, _ in
            let folders = urls.filter(\.hasDirectoryPath)
            guard !folders.isEmpty else { return false }
            actions.addFolders(folders)
            return true
        } isTargeted: { dropping = $0 }
    }

    private func addFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Add"
        panel.message = "Choose folders for agents to work in."
        guard panel.runModal() == .OK else { return }
        actions.addFolders(panel.urls)
    }
}

/// A checkbox in ink whether or not the window is in front; the
/// system's goes grey in a background window.
struct AccentCheckbox: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            CheckSquare(on: configuration.isOn)
                .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 3 }
            configuration.label
        }
        .contentShape(Rectangle())
        .onTapGesture { configuration.isOn.toggle() }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(configuration.isOn ? "On" : "Off")
        .accessibilityAction { configuration.isOn.toggle() }
    }
}

/// The same checkbox at the end of a row, for a list of things to keep.
struct TrailingCheckbox: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 8) {
            configuration.label
            CheckSquare(on: configuration.isOn)
        }
        .contentShape(Rectangle())
        .onTapGesture { configuration.isOn.toggle() }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(configuration.isOn ? "On" : "Off")
        .accessibilityAction { configuration.isOn.toggle() }
    }
}

private struct CheckSquare: View {
    let on: Bool

    var body: some View {
        RoundedRectangle(cornerRadius: 4, style: .continuous)
            .fill(on ? Palette.text : Color.clear)
            .overlay(
                RoundedRectangle(cornerRadius: 4, style: .continuous)
                    .strokeBorder(on ? Color.clear : Color.primary.opacity(0.3)))
            .overlay {
                if on {
                    Icon(.check, size: 11).foregroundStyle(Palette.content)
                }
            }
            .frame(width: 16, height: 16)
    }
}
