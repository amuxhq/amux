import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import CoreImage.CIFilterBuiltins
import SwiftUI

/// The size of the window while setting up: compact, the words on the left
/// and the drawing on the right.
public enum SetupWindowSize {
    public static let size = CGSize(width: 960, height: 580)
}

/// Setting up, one step a screen, as the core has the step on show: the
/// step's words and choices on the left with Not Now, four dots for where
/// the run is and the step's own action along the bottom; on the right one
/// line drawing that builds across the steps. Escape is Not Now and Return
/// the step's action, as on the terminal.
public struct SetupScreen: View {
    let step: SetupStepView
    let profile: ByteKey
    /// The account in front, for signing in and the address it is known by.
    let account: AmuxAppCore.AccountView?

    public init(step: SetupStepView, profile: ByteKey, account: AmuxAppCore.AccountView?) {
        self.step = step
        self.profile = profile
        self.account = account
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
                        .id(step.step)
                        .transition(.opacity)
                }
                .scrollBounceBehavior(.basedOnSize)
                Buttons(step: step, account: account)
            }
            .frame(minWidth: 440, maxWidth: .infinity)
            SetupDrawing(scene: SetupScene(step))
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
        .animation(.easeOut(duration: 0.25), value: step.step)
    }

    @ViewBuilder private var words: some View {
        VStack(alignment: .leading, spacing: 0) {
            switch step.screen {
            case .welcome(let welcome): Welcome(welcome: welcome, profile: profile)
            case .pairPhone(let pairing): PairPhone(pairing: pairing, paired: step.paired, account: account)
            case .keepReachable(let reachable): KeepReachable(reachable: reachable)
            case .signIn(let signIn): SignIn(signIn: signIn, order: step.order, paired: step.paired, account: account)
            case .repositories(let repositories): Repositories(repositories: repositories, profile: profile)
            }
            if let problem = step.problem {
                Problem(problem: problem).padding(.top, 14)
            }
        }
        .frame(maxWidth: 460, alignment: .leading)
    }
}

extension SetupScene {
    /// The moment of the run a step shows.
    init(_ step: SetupStepView) {
        switch step.screen {
        case .welcome: self = .welcome
        case .pairPhone(let pairing):
            if step.paired != nil {
                self = .paired
            } else if pairing.ask != nil {
                self = .pair
            } else if case .throughAccount = pairing.way {
                self = .pairAccount
            } else if pairing.wayRound {
                self = .pairHelp
            } else {
                self = .pair
            }
        case .keepReachable: self = .paired
        case .signIn: self = .signIn
        case .repositories: self = .repositories
        }
    }
}

/// Why the last thing asked on the step did not happen, and its cross.
private struct Problem: View {
    let problem: SetupProblem
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(NoticeWords.notTaken(problem.why))
                .foregroundStyle(Palette.failure)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            ActButton(problem.putAway) { Icon(.x, size: 11).foregroundStyle(Palette.textSecondary) }
                .buttonStyle(.plain)
                .help("Dismiss")
                .accessibilityLabel("Dismiss")
        }
        .font(.ui(.meta))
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

/// Not Now at the left, the four dots, the step's own action at the right.
private struct Buttons: View {
    let step: SetupStepView
    let account: AmuxAppCore.AccountView?
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(spacing: 8) {
            if step.later.shown, !asked {
                Button("Not now") { desk.press(step.later) }
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                    .disabled(step.later.ready == nil)
                    .whyNot(step.later.why)
            }
            Dots(at: Int(step.part) - 1)
                .padding(.leading, step.later.shown && !asked ? 10 : 0)
            Spacer()
            if step.next.working || step.later.working {
                ProgressView().controlSize(.small).padding(.trailing, 4)
            }
            primary
        }
        .padding(.horizontal, 20)
        .frame(height: 60)
        .overlay(alignment: .top) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    /// A device asking to pair has a Not Now of its own.
    private var asked: Bool {
        if case .pairPhone(let pairing) = step.screen, let ask = pairing.ask { !ask.waiting } else { false }
    }

    @ViewBuilder private var primary: some View {
        switch step.screen {
        case .welcome: next("Get Started")
        case .keepReachable, .repositories: next("Continue")
        case .pairPhone: EmptyView()
        case .signIn(let signIn): signInButtons(signIn)
        }
    }

    private func next(_ title: String) -> some View {
        ActButton(step.next) { Text(title) }
            .buttonStyle(PillButtonStyle(prominent: true))
            .keyboardShortcut(.defaultAction)
    }

    @ViewBuilder private func signInButtons(_ signIn: SetupSignIn) -> some View {
        if let signing = account?.signingIn {
            ActButton("Cancel", signing.cancel).buttonStyle(PillButtonStyle())
        } else {
            switch signIn.offer {
            case .received(_, _, _, _, _, let accept, let decline)?:
                // An offered account can be turned down for another one.
                ActButton("Use Another Account", decline).buttonStyle(PillButtonStyle())
                ActButton(accept) { Text("Continue") }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            case .mayMake(_, let device, _, let make, _)?:
                ActButton(make) { Text("Sign in \(device)") }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            case nil:
                ActButton(signIn.signIn) { Text("Sign In…") }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            }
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
    let welcome: SetupWelcome
    let profile: ByteKey
    @Environment(\.desk) private var desk
    @Environment(\.openURL) private var openURL

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading(
                "Welcome to amux",
                "Agents run on this Mac. Follow them, answer them and start new ones from your phone.")
            VStack(spacing: 0) {
                MachineName(name: welcome.name, keep: welcome.keepName, profile: profile)
                ForEach(welcome.agents, id: \.provider) { agent in
                    ReadyRow(agent: agent)
                }
            }
            .overlay(alignment: .top) { Rectangle().fill(Palette.line).frame(height: 1) }
            .padding(.top, 24)
            Toggle(isOn: desk.flip(welcome.reports.on, welcome.reports.turn)) {
                Text("Send a report automatically when something goes wrong")
            }
            .toggleStyle(AccentCheckbox())
            .disabled(welcome.reports.turn.ready == nil)
            .whyNot(welcome.reports.turn.why)
            .padding(.top, 20)
            HStack(spacing: 4) {
                Note("amux counts how it’s used, never what you write.")
                if let page = URL(string: "https://amux.sh/docs/understand/what-amux-sends") {
                    InlineLink("What amux sends") { openURL(page) }.font(.ui(.meta))
                }
            }
            .padding(.leading, 24)
            .padding(.top, 6)
        }
    }
}

/// One agent program, and whether an agent of it can start here.
private struct ReadyRow: View {
    let agent: SetupReadiness
    @Environment(\.openURL) private var openURL

    var body: some View {
        HStack(spacing: 12) {
            Icon(ProviderMark.glyph(agent.provider) ?? .icon(.agent), size: 18, brand: true, optical: false)
                .foregroundStyle(Palette.textSecondary)
                .opacity(installed ? 1 : 0.5)
                .frame(width: 20)
            VStack(alignment: .leading, spacing: 1) {
                Text(agent.name)
                Text(detail).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            }
            Spacer()
            state.font(.ui(.meta))
        }
        .padding(.vertical, 11)
        .padding(.horizontal, 2)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }

    private var installed: Bool {
        if case .notInstalled = agent.state { false } else { true }
    }

    private var detail: String {
        if !installed { return "Optional" }
        return agent.version.isEmpty ? "Installed" : agent.version
    }

    @ViewBuilder private var state: some View {
        switch agent.state {
        case .notInstalled(let url):
            HStack(spacing: 0) {
                Text("Not installed").foregroundStyle(Palette.textTertiary)
                if let url = URL(string: url), !url.absoluteString.isEmpty {
                    Text(" · ").foregroundStyle(Palette.textTertiary)
                    InlineLink("Install…") { openURL(url) }
                }
            }
        case .signedOut(let hint):
            Text("Not signed in").foregroundStyle(Palette.caution).help(hint)
        case .signedIn:
            HStack(spacing: 5) {
                Icon(.check, size: 12)
                Text("Signed in")
            }
            .foregroundStyle(Palette.textSecondary)
        case .checking:
            Text("Checking…").foregroundStyle(Palette.textTertiary)
        }
    }
}

/// This Mac's name, the one every paired device sees, written in place.
/// Escape puts back the name it had.
private struct MachineName: View {
    let name: Given
    let keep: Offer
    let profile: ByteKey
    @Environment(\.desk) private var desk
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 12) {
            Icon(.laptop, size: 16)
                .foregroundStyle(Palette.textSecondary)
                .frame(width: 20)
            VStack(alignment: .leading, spacing: 1) {
                GivenField(.setupName(profile), given: name, prompt: "This Mac")
                    .textFieldStyle(.plain)
                    .font(.ui(.body, weight: .semibold))
                    .padding(.horizontal, 6)
                    .frame(height: 26)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                            .fill(focused ? Palette.well : .clear))
                    .overlay(
                        RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                            .strokeBorder(Palette.accent.opacity(focused ? 0.6 : 0)))
                    .focused($focused)
                    .keysTarget(.field(.setupName(profile)), focused: $focused)
                    .onExitCommand { desk.press(keep) }
                    .padding(.leading, -6)
                Text("The name your phone will see").font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
            }
            Spacer()
        }
        .frame(minHeight: 34)
        .padding(.vertical, 8)
        .padding(.horizontal, 2)
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }
}

// MARK: - Connect your phone

private struct PairPhone: View {
    let pairing: SetupPairing
    let paired: String?
    let account: AmuxAppCore.AccountView?
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let paired {
                Heading("Paired with \(paired)", "Your agents are on your phone now.")
            } else if let ask = pairing.ask {
                Asked(ask: ask)
            } else {
                switch pairing.way {
                case .throughAccount(let free): throughAccount(free: free)
                case .code: code(putOff: false)
                case .accountPutOff: code(putOff: true)
                }
            }
            if let other = pairing.otherPaired {
                Note("\(other) paired with this Mac too. Your phone pairs the same way.").padding(.top, 14)
            }
        }
    }

    @ViewBuilder private func code(putOff: Bool) -> some View {
        Heading(
            "Connect your phone",
            putOff
                ? "Without an account, your phone pairs on the same network as this Mac."
                : "Answer and start agents from your iPhone or Android phone.")
        if pairing.wayRound {
            help.padding(.top, 20)
        } else {
            SetupCodeRow(
                link: pairing.code, joining: pairing.joining, size: 150,
                detail: "It gets amux. Scan again once it’s installed, or press Pair in the app."
            )
            .padding(.top, 22)
            if let toggle = pairing.showWayRound.ready {
                InlineLink("Phone can’t find this Mac?") { desk.act(toggle) }
                    .font(.ui(.meta))
                    .padding(.top, 18)
            }
        }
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
            if pairing.throughAccount.shown {
                Text("Or pair through your amux account, from any network: sign in here and on your phone. That needs Pro.")
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 8) {
                ActButton("Pair Through My Account", pairing.throughAccount)
                    .buttonStyle(PillButtonStyle(prominent: true))
                ActButton("Show the Code Again", pairing.showWayRound)
                    .buttonStyle(PillButtonStyle())
            }
            .padding(.top, 4)
        }
        .padding(16)
        .frame(maxWidth: 440, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
    }

    /// Pairing through the account: the phone, signed in, lists this Mac
    /// under Devices, and asks. The code too where a phone on the same
    /// Tailscale network could reach it directly.
    @ViewBuilder private func throughAccount(free: Bool) -> some View {
        let email = account?.account.email ?? ""
        let signIn = email.isEmpty ? "sign in to the same account" : "sign in as \(email)"
        let computer = pairing.computer.isEmpty ? "this Mac" : pairing.computer
        VStack(alignment: .leading, spacing: 18) {
            Heading(
                "Pair through your account",
                "On your phone, open amux and \(signIn). Press Pair beside \(computer) under Devices, and both show a number to compare."
            )
            WaitingWords("Waiting for your phone")
            if pairing.code != nil {
                SetupCodeRow(
                    link: pairing.code, joining: pairing.joining, size: 104,
                    detail: "That works on the same Tailscale network.")
            }
            Note(
                free
                    ? "From another network, your phone reaches this Mac through amux’s relay, encrypted end to end. Your plan doesn’t include that: it needs Pro."
                    : "From another network, your phone reaches this Mac through amux’s relay, encrypted end to end.")
        }
    }
}

/// The phone asks to pair: the number it shows, in place of the code.
private struct Asked: View {
    let ask: AskView
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(AskWords.wants(ask.name)).font(.ui(.display, weight: .semibold))
            PairingNumber(digits: ask.number)
            Text("Does \(ask.name) show the same number? Confirm on both.")
                .font(.ui(.title))
                .foregroundStyle(Palette.textSecondary)
            if ask.waiting {
                WaitingWords("Waiting for \(ask.name)")
            } else {
                if !ask.others.names.isEmpty {
                    Toggle(isOn: desk.flip(ask.others.on, on: ask.others.turnOn, off: ask.others.turnOff)) {
                        Choice(title: OthersWords.pair.offer(ask.others.names), detail: OthersWords.when(ask.others.names))
                    }
                    .toggleStyle(AccentCheckbox())
                }
                HStack(spacing: 8) {
                    ActButton("They Match", ask.yes)
                        .buttonStyle(PillButtonStyle(prominent: true))
                    ActButton("Not Now", ask.no)
                        .buttonStyle(PillButtonStyle())
                        .keyboardShortcut(.cancelAction)
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// A pairing code and what scanning it does: dimmed under a spinner while
/// a phone is pairing with it, as it has done its work.
private struct SetupCodeRow: View {
    let link: String?
    let joining: String?
    let size: CGFloat
    let detail: LocalizedStringKey

    var body: some View {
        HStack(alignment: .center, spacing: 24) {
            code
            VStack(alignment: .leading, spacing: 4) {
                if let joining {
                    WaitingWords("\(joining) is pairing")
                } else {
                    Text("Scan with the phone’s camera").font(.ui(.row, weight: .medium))
                    Text(detail).foregroundStyle(Palette.textSecondary)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: 260, alignment: .leading)
        }
    }

    @ViewBuilder private var code: some View {
        if let link, let image = Self.image(link) {
            Image(decorative: image, scale: 1)
                .interpolation(.none)
                .resizable()
                .scaledToFit()
                .padding(10)
                .background(.white, in: RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous).strokeBorder(Palette.line))
                .frame(width: size, height: size)
                .opacity(joining == nil ? 1 : 0.3)
                .overlay {
                    if joining != nil {
                        ProgressView()
                            .controlSize(.small)
                            .frame(width: 44, height: 44)
                            .background(Circle().fill(Palette.raised))
                            .elevation(.raised)
                    }
                }
                .animation(.easeOut(duration: 0.2), value: joining)
                .accessibilityLabel("QR code to pair your phone, or get amux from the App Store or Google Play")
        } else {
            RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous)
                .fill(Palette.well)
                .frame(width: size, height: size)
                .overlay { ProgressView().controlSize(.regular) }
        }
    }

    private static let context = CIContext()

    /// Drawn by Core Image eight pixels to a module and scaled without
    /// smoothing, black on white whatever the appearance, so a camera reads
    /// it: drawn a module to a pixel, a renderer that smooths anyway blurs
    /// every edge.
    static func image(_ text: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: 8, y: 8)) else { return nil }
        return context.createCGImage(output, from: output.extent)
    }
}

// MARK: - Keep it ready

private struct KeepReachable: View {
    let reachable: SetupReachable
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading("Keep \(reachable.computer.isEmpty ? "this Mac" : reachable.computer) ready", "So your phone can reach it whenever you need it.")
            Choices {
                if let start = reachable.startAtLogin {
                    Toggle("Start amux when you log in", isOn: desk.flip(start.on, start.turn))
                        .disabled(start.turn.ready == nil)
                        .whyNot(start.turn.why)
                }
                Toggle(isOn: desk.flip(reachable.keepAwake.on, reachable.keepAwake.turn)) {
                    Choice(
                        title: "Keep this Mac awake while it’s plugged in",
                        detail: "On battery, only while an agent is working.")
                }
                .disabled(reachable.keepAwake.turn.ready == nil)
                .whyNot(reachable.keepAwake.turn.why)
            }
            .padding(.top, 18)
        }
    }
}

// MARK: - Reach it from anywhere

private struct SignIn: View {
    let signIn: SetupSignIn
    let order: SetupOrder
    let paired: String?
    let account: AmuxAppCore.AccountView?
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            switch signIn.offer {
            case .mayMake(_, let device, let email, _, _)?:
                Heading(
                    "Sign in \(device) too",
                    email.isEmpty
                        ? "Sign \(device) in to this Mac’s account, so with Pro it can reach this Mac from any network."
                        : "Sign \(device) in as \(email), so with Pro it can reach this Mac from any network.")
                Note("Your phone will ask you to confirm.").padding(.top, 12)
            case .received(_, let device, let email, let name, let failed, let accept, _)?:
                received(device: device, account: email.isEmpty ? name : email, failed: failed, accepting: accept.working)
            case nil:
                own
            }
        }
    }

    private func received(device: String, account: String, failed: OfferFailure?, accepting: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading(
                "Reach it from anywhere",
                "You’re signed in to amux on \(device). Use the same account here, and with Pro your phone can reach this Mac on any network."
            )
            HStack(spacing: 12) {
                Text(String(account.prefix(1)).uppercased())
                    .font(.ui(.body, weight: .semibold))
                    .frame(width: 28, height: 28)
                    .background(Circle().fill(Palette.well))
                VStack(alignment: .leading, spacing: 1) {
                    Text(account)
                    Text("Offered by \(device)").font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
            }
            .padding(14)
            .frame(maxWidth: 400, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
            .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
            .padding(.top, 20)
            if accepting {
                WaitingWords("Signing in…").padding(.top, 12)
            } else if let failed {
                Text(NoticeWords.offerFailure(failed, device: device))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.failure)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 12)
            }
        }
    }

    /// Signing in through the browser.
    @ViewBuilder private var own: some View {
        let throughAccount = if case .accountFirst = order { true } else { false }
        Heading(
            throughAccount ? "Sign in to pair from anywhere" : "Reach it from anywhere",
            throughAccount
                ? "Sign in here and on your phone, and they can find each other on any network. That needs Pro."
                : "Optional. \(paired ?? "Your phone") connects on this network without an account. With Pro, signing in lets it connect from anywhere else too, through amux’s relay."
        )
        if let signing = account?.signingIn {
            // The code is what to look at, and the wait is all there is to
            // do: both in the middle, where the eye rests.
            VStack(spacing: 14) {
                VStack(spacing: 10) {
                    Text("Continue in your browser. Check the code matches:")
                        .font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    if let code = signing.code, !code.code.isEmpty {
                        Text(code.code)
                            .font(.mono(.title, weight: .semibold))
                            .tracking(1.5)
                            .textSelection(.enabled)
                    }
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 18)
                .frame(maxWidth: 400)
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Waiting for the browser…")
                }
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
            }
            .frame(maxWidth: 400)
            .padding(.top, 20)
        } else {
            if let also = signIn.also {
                Choices {
                    Toggle(isOn: desk.flip(also.tick.on, also.tick.turn)) {
                        Choice(
                            title: "Also sign in \(also.name)",
                            detail: "Your phone asks you to confirm. No second trip through the browser.")
                    }
                }
                .padding(.top, 20)
            } else {
                Note("Signing in opens your browser.").padding(.top, 14)
            }
            Note("The relay carries encrypted traffic. It can’t read your chats or code.").padding(.top, 12)
        }
    }
}

// MARK: - Where should agents work?

private struct Repositories: View {
    let repositories: SetupRepositories
    let profile: ByteKey
    @Environment(\.desk) private var desk
    @State private var dropping = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Heading("Where should agents work?", "Where your agents ran lately. New agents offer these first.")
            list.padding(.top, 18)
            drop.padding(.top, 10)
            if let bringIn = repositories.bringIn {
                let count = repositories.recentChats
                Toggle(isOn: desk.flip(bringIn.on, bringIn.turn)) {
                    Choice(
                        title: count == 1 ? "Bring in 1 recent chat" : "Bring in \(count) recent chats",
                        detail: "From your agents in these repositories, over the last 30 days. Write to one to continue a copy here or on your phone.")
                }
                .toggleStyle(AccentCheckbox())
                .padding(.top, 16)
            }
        }
    }

    private var list: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if repositories.rows.isEmpty {
                    Text("Nothing yet. Drop a folder below.")
                        .foregroundStyle(Palette.textSecondary)
                        .padding(14)
                }
                ForEach(repositories.rows, id: \.path) { row in
                    Toggle(isOn: desk.flip(row.tick.on, row.tick.turn)) {
                        HStack(spacing: 10) {
                            RepositoryTile(repository: row.mark, size: 22)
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
                        if row.path != repositories.rows.last?.path {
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
            InlineLink("Choose…", action: choose)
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
            add(folders)
            return true
        } isTargeted: { dropping = $0 }
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Add"
        panel.message = "Choose folders for agents to work in."
        guard panel.runModal() == .OK else { return }
        add(panel.urls)
    }

    /// Each folder by its true path, which recent chats are counted under.
    private func add(_ folders: [URL]) {
        for folder in folders {
            desk.act(.setup(profile, .addFolder(folder.resolvingSymlinksInPath().standardizedFileURL.path)))
        }
    }
}

/// A path under the home folder as `~/…`.
func tilde(_ path: String) -> String {
    let home = FileManager.default.homeDirectoryForCurrentUser.path
    guard path == home || path.hasPrefix(home + "/") else { return path }
    return "~" + path.dropFirst(home.count)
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
