import AppKit
import AmuxMacScreens
import AmuxPreview
import AmuxFixtures
import AmuxValues
import AmuxWords
import Foundation
import SwiftUI

/// One named screen in one state, drawn from values alone with inert
/// actions: no daemon, no bridge and nothing of the person's.
public struct Story: Identifiable, Sendable {
    /// The window the screen belongs in.
    public enum Window: Sendable {
        case main
        case settings
        /// A sheet, drawn alone at its own size.
        case sheet
        /// The main window while setting up, at its compact size.
        case setup
    }

    public let name: String
    public let window: Window
    /// A main window's height at every size, for a screen whose whole
    /// content is the point: a feed of everything prose can hold.
    public let height: CGFloat?
    /// A main window's one size, for a screen whose width is the point.
    public let size: CGSize?
    /// Where to press once the screen is drawn, from the window's top left,
    /// for what only a press shows.
    public let press: CGPoint?
    private let build: @MainActor @Sendable () -> AnyView

    public var id: String { name }

    /// What comes before the first dot: the stories of one screen.
    public var group: String { String(name.prefix { $0 != "." }) }

    @MainActor public func view() -> AnyView { build() }

    init(
        _ name: String, window: Window = .main, height: CGFloat? = nil, size: CGSize? = nil, press: CGPoint? = nil,
        remembering: [String: Any] = [:],
        _ build: @escaping @MainActor @Sendable () -> some View
    ) {
        self.name = name
        self.window = window
        self.height = height
        self.size = size
        self.press = press
        nonisolated(unsafe) let remembering = remembering
        let build: @MainActor @Sendable () -> AnyView = {
            AnyView(build().defaultAppStorage(StillDefaults(remembering)))
        }
        self.build = {
            switch window {
            case .main: AnyView(build().frame(
                minWidth: MainWindowSize.least(tools: true).width, minHeight: MainWindowSize.least(tools: true).height))
            case .settings, .sheet, .setup: AnyView(build())
            }
        }
    }
}

/// What the app remembers of the person's choices, as a story has it:
/// nothing but what the story says, read from nowhere and kept nowhere.
private final class StillDefaults: UserDefaults {
    private var held: [String: Any]

    init(_ held: [String: Any]) {
        self.held = held
        super.init(suiteName: nil)!
    }

    override func object(forKey name: String) -> Any? { held[name] }

    override func set(_ value: Any?, forKey name: String) {
        willChangeValue(forKey: name)
        held[name] = value
        didChangeValue(forKey: name)
    }
}

/// A story as `tests/stories.json` lists it.
public struct ListedStory: Decodable, Sendable {
    public let name: String
    public let shows: String
    let clients: [String]
}

public enum Stories {
    /// Every story, in the list's order.
    public static let all: [Story] = [
        launch, setup, fleet, hosts, adding, usage, pairing, newAgent, chat, cards, turns, reviews, fileLists, tools,
        wideTools, terminals, settings,
    ].flatMap { $0 }

    /// The list's Mac stories, in its order.
    public static func listed(in list: Data) throws -> [ListedStory] {
        struct List: Decodable { let stories: [ListedStory] }
        return try JSONDecoder().decode(List.self, from: list).stories
            .filter { $0.clients.contains("mac") }
    }

    /// How the catalogue differs from the list's Mac stories: nothing when
    /// they are the same stories in the same order.
    public static func differences(from listed: [ListedStory]) -> [String] {
        let ours = all.map(\.name)
        let theirs = listed.map(\.name)
        var found: [String] = []
        let missing = theirs.filter { !ours.contains($0) }
        let unlisted = ours.filter { !theirs.contains($0) }
        if !missing.isEmpty { found.append("listed for the Mac but not drawn: \(missing)") }
        if !unlisted.isEmpty { found.append("drawn but not listed for the Mac: \(unlisted)") }
        if found.isEmpty, let at = ours.indices.first(where: { ours[$0] != theirs[$0] }) {
            found.append("story \(at + 1) is \(ours[at]) here but \(theirs[at]) in the list")
        }
        if Set(ours).count != ours.count { found.append("a story is named twice") }
        return found
    }

    // MARK: - Before amux answers

    private static let launch = [
        Story("app.installing") { LaunchScreen(state: .installing) },
        Story("app.connecting") { LaunchScreen(state: .attaching) },
        Story("app.not-running") {
            LaunchScreen(state: .failed("Could not reach the amux daemon at ~/.amux/amux.sock."))
        },
    ]

    // MARK: - Setting up

    private static let machine = "Ada’s MacBook Pro"
    private static let phone = PairingDevice(hostId: Array(repeating: 7, count: 16), name: "Ada’s iPhone", platform: .ios)
    private static let pairingLink = "https://amux.sh/pair#a-link-for-the-storybook"
    private static let shown = ShownCode.open(link: pairingLink, others: PairOthers(names: [], on: true))

    private static func ask(_ device: PairingDevice, profile: String, answered: Bool = false) -> WaitingAsk {
        WaitingAsk(
            profile: profile, token: [1], device: device, digits: "731 206", answered: answered, untilMs: 0,
            others: PairOthers(names: ["winvm"], on: true))
    }

    private static func home(_ path: String) -> String { NSHomeDirectory() + path }

    /// Claude Code signed in, Codex not installed: what Welcome checks.
    private static let readiness = [
        HostProvider(
            provider: "claude", name: "Claude", signInHint: "", version: "2.1.340", signedIn: true,
            capabilities: .claude, installed: true, installUrl: "https://code.claude.com/docs/en/setup"),
        HostProvider(
            provider: "codex", name: "Codex", signInHint: "", version: "", signedIn: nil,
            capabilities: .codex, installed: false, installUrl: "https://developers.openai.com/codex/cli"),
    ]

    private static let repositories = SetupChoices(repositories: [
        SetupRepository(path: home("/src/website"), ticked: true, repository: repository(home("/src/website"))),
        SetupRepository(path: home("/src/amux"), ticked: true, repository: repository(home("/src/amux"))),
        SetupRepository(path: home("/notes"), ticked: true, repository: repository(home("/notes"))),
        SetupRepository(path: home("/scratch/old-api"), ticked: false, repository: repository(home("/scratch/old-api"))),
    ])

    private static let setup = [
        Story("onboarding.welcome", window: .setup) {
            SetupStory(SetupContent(step: .welcome, machineName: machine, readiness: readiness))
        },
        Story("onboarding.welcome-rename", window: .setup) {
            SetupStory(SetupContent(step: .welcome, machineName: machine, readiness: readiness, renaming: machine))
        },
        Story("onboarding.pair", window: .setup) {
            SetupStory(SetupContent(step: .pairPhone, machineName: machine, code: shown))
        },
        Story("onboarding.pair-help", window: .setup) {
            SetupStory(SetupContent(step: .pairPhone, helpOpen: true, machineName: machine, code: shown))
        },
        Story("onboarding.pair-through-account", window: .setup) {
            SetupStory(
                SetupContent(
                    step: .pairPhone, throughAccount: true, machineName: machine, code: shown,
                    account: "ada@example.com"))
        },
        Story("onboarding.pair-account-first-tailscale", window: .setup) {
            SetupStory(
                SetupContent(
                    step: .pairPhone, order: .accountFirst(directQr: true), machineName: machine, code: shown,
                    account: "ada@example.com"))
        },
        Story("onboarding.pairing", window: .setup) {
            SetupStory(
                SetupContent(step: .pairPhone, machineName: machine, code: .joining(link: pairingLink, phone)))
        },
        Story("onboarding.pair-asked", window: .setup) {
            SetupStory(
                SetupContent(step: .pairPhone, machineName: machine, code: shown, ask: ask(phone, profile: "p1")))
        },
        Story("onboarding.pair-answered", window: .setup) {
            SetupStory(
                SetupContent(
                    step: .pairPhone, machineName: machine, code: shown,
                    ask: ask(phone, profile: "p1", answered: true)))
        },
        Story("onboarding.paired-phone", window: .setup) {
            SetupStory(SetupContent(step: .pairPhone, machineName: machine, paired: phone, introducing: ["winvm"]))
        },
        Story("onboarding.paired", window: .setup) {
            SetupStory(SetupContent(step: .keepReachable, machineName: machine, paired: phone))
        },
        Story("onboarding.sign-in", window: .setup) {
            SetupStory(
                SetupContent(step: .signIn, machineName: machine, paired: phone, also: phone),
                choices: SetupChoices(alsoTicked: true))
        },
        Story("onboarding.sign-in-account-first", window: .setup) {
            SetupStory(SetupContent(step: .signIn, throughAccount: true, machineName: machine))
        },
        Story("onboarding.sign-in-waiting", window: .setup) {
            SetupStory(SetupContent(step: .signIn, machineName: machine, signingIn: true, signInCode: "WXYZ-4821"))
        },
        Story("onboarding.sign-in-offer", window: .setup) {
            SetupStory(
                SetupContent(
                    step: .signIn, machineName: machine,
                    offer: SignInOfferView(
                        hostId: phone.hostId, hostName: phone.name, email: "ada@example.com",
                        accountName: "Ada")))
        },
        Story("onboarding.sign-in-phone", window: .setup) {
            SetupStory(
                SetupContent(step: .signIn, machineName: machine, also: phone, offering: "ada@example.com"))
        },
        Story("onboarding.repositories", window: .setup) {
            SetupStory(
                SetupContent(
                    step: .repositories, machineName: machine, recentChats: 7),
                choices: repositories)
        },
        Story("onboarding.home-cards") {
            MainStory(
                MainContent(
                    profiles: [signedIn], fleet: FleetContent(), hosts: paired, thisMac: thisMac,
                    offer: .tryFromPhone(phone: phone.name)))
        },
        Story("onboarding.trial") {
            MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, offer: .trial(days: 7)),
                place: Place(agent: flaky.card.agent),
                chat: StillChat(
                    rows: conversationRows, work: [1: conversationWork], frame: frame(flaky.card, .idle),
                    changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude))
        },
    ]

    // MARK: - The agent list

    private static func account(_ binding: AccountBinding) -> AccountView {
        AccountView(
            binding: binding,
            email: binding == .unbound ? "" : "ada@example.com",
            name: binding == .signedIn ? "Ada Lovelace" : "",
            picture: "",
            pro: binding == .signedIn ? true : nil,
            relay: binding == .signedIn ? .connected : .off)
    }

    private static let signedIn = ProfileView(id: "personal", label: "Personal", subject: "ada", account: account(.signedIn))
    private static let work = ProfileView(id: "work", label: "Work", subject: "", account: account(.unbound))

    private static let elsewhere = Array(repeating: 2, count: 16) as [UInt8]

    private static func card(
        _ number: UInt8, _ name: String, on host: String, _ attention: Attention, folder: String = "/src/amux",
        filing: Filing = .open, children: UInt32 = 0, ago: Int64 = 0, exit: ExitCause? = nil,
        branch: String = "main", reach: Reach = .online(.direct), state: RowState? = nil,
        agent: HostProvider = agents[0], unseen: Bool = false, jobs: UInt32 = 0
    ) -> FleetCard {
        let place = repository(folder)?.name ?? host
        // The stories' fleets span this Mac and the build box, so every card
        // names its device, as the runtime's do.
        return FleetCard(
            agent: AgentKey(host: host == machine ? Array(repeating: 1, count: 16) : elsewhere, agent: Array(repeating: number, count: 16)),
            name: name,
            handle: name,
            kind: (["claude": .claude, "codex": .codex] as [String: Kind])[agent.provider] ?? .acp,
            provider: agent.provider,
            providerName: agent.name,
            attention: attention,
            state: state ?? live(attention, exit: exit, filing: filing),
            exitCause: exit,
            branch: branch,
            folder: home(folder),
            repository: repository(folder),
            phaseSinceMs: Int64(Date.now.timeIntervalSince1970 * 1000) - ago * 1000,
            host: host,
            hostReach: reach,
            place: place,
            placeAndDevice: place == host ? place : "\(place) · \(host)",
            familyAttention: attention,
            members: children + 1,
            descendants: children,
            backgroundJobs: jobs,
            unseen: unseen, done: unseen && jobs == 0,
            closeHeld: false,
            filing: filing,
            topLevel: true,
            native: false)
    }

    /// The state the runtime gives an agent on a reachable host.
    private static func live(_ attention: Attention, exit: ExitCause?, filing: Filing) -> RowState {
        switch attention {
        case .needsYou: return .needsYou
        case .working: return .working
        case .starting: return .starting
        case .idle: return .idle
        case .exited:
            if case .failed = exit { return .exited(exit ?? .ended) }
            return filing == .closed ? .settled : .exited(exit ?? .ended)
        }
    }

    /// The repository the runtime would name for a folder under /src, as if
    /// each had an origin at github.com/amuxhq: the tints are the runtime's
    /// for those remotes, and the colours its `REPOSITORY_COLOURS`.
    static func repository(_ folder: String) -> Repository? {
        let name = (folder as NSString).lastPathComponent
        let tints: [String: UInt8] = ["amux": 9, "website": 11, "console": 6, "amuxcloud": 8, "skills": 11]
        let colours: [UInt32] = [
            0x92691D, 0x7C741D, 0x617D1D, 0x22827A, 0x217E91, 0x207AA6, 0x6B5EC9, 0x8256BF, 0x944FB0,
            0xA3489D, 0xAF4387, 0xB73F6E,
        ]
        let letters = name.filter { $0.isLetter || $0.isNumber }.lowercased()
        guard let first = letters.first, let last = letters.last else { return nil }
        let tint = tints[name] ?? UInt8(name.unicodeScalars.reduce(0) { $0 + Int($1.value) } % colours.count)
        return Repository(
            key: "github.com/amuxhq/\(name)", name: name,
            mark: letters.count == 1 ? String(first) : "\(first)\(last)", tint: tint, colour: colours[Int(tint)])
    }

    private static func row(_ card: FleetCard, _ line: SecondLine, memberAsks: Bool = false) -> FleetRow {
        FleetRow(card: card, secondLine: line, memberAsks: memberAsks)
    }

    private static func step(_ text: String) -> SecondLine {
        .step(LastStep(words: text, code: true))
    }

    private static let pinned = FleetSection(
        kind: .pinned, families: 1, foldedByDefault: false,
        rows: [
            row(card(6, "Ship 0.9.0", on: machine, .idle, filing: .pinned, ago: 3_600),
                .lastSaid("Everything on the list is done but the App Store build.")),
        ])

    private static let needsYou = FleetSection(
        kind: .needsYou, families: 1, foldedByDefault: false,
        rows: [
            row(card(1, "Fix the flaky relay test", on: machine, .needsYou, ago: 40, branch: "relay-flake"),
                .said(.ask(key: "a", wants: .run(command: "cargo test -p relay"), why: "", more: 0))),
        ])

    /// Finished and not looked at; finished with a dev server of its own
    /// still up; long since read; out of reach; and failed.
    private static let live = FleetSection(
        kind: .live, families: 5, foldedByDefault: false,
        rows: [
            row(card(8, "Tidy the file explorer", on: machine, .idle, ago: 360, branch: "explorer", unseen: true),
                .lastSaid("Both sizes are in and the tests pass.")),
            row(card(12, "Try the new docs theme", on: machine, .idle, folder: "/src/website", ago: 900, branch: "docs-theme", unseen: true, jobs: 1),
                .lastSaid("The dev server is up on port 4321.")),
            row(card(4, "Review the store migration", on: "build-box", .idle, folder: "/src/amuxcloud", ago: 7_200, agent: agents[2]),
                .lastSaid("The migration is safe; two nits inside.")),
            row(card(7, "Profile the phone build", on: "studio", .working, folder: "/src/amux", ago: 1_800, branch: "phone-profile", reach: .away, state: .hostAway),
                step("Recording a trace")),
            row(card(5, "Bump the toolchain", on: machine, .exited, ago: 86_400, exit: .failed("rustup was not found")),
                .exited(.failed("rustup was not found"))),
        ])

    private static let working = FleetSection(
        kind: .working, families: 3, foldedByDefault: false,
        rows: [
            row(card(2, "Write the release notes", on: machine, .working, folder: "/src/website", ago: 12, branch: "release-notes"),
                step("git log --oneline v0.8.7..HEAD")),
            row(card(3, "Tidy the settings page", on: "build-box", .working, folder: "/src/console", children: 2, ago: 95, branch: "settings-tidy"),
                step("cargo build -p amux-ui")),
            row(card(13, "Speed up the first frame", on: machine, .working, ago: 240, branch: "first-frame", agent: agents[1]),
                step("Reading FontLoader.swift")),
        ])

    /// Everything at work but one, more than the section's share of the
    /// sidebar holds.
    private static let atWork = FleetContent(sections: [
        pinned,
        FleetSection(
            kind: .working, families: 11, foldedByDefault: false,
            rows: working.rows + [
                (20, "Add a usage export", "/src/amuxcloud"), (21, "Check the Windows build", "/src/amux"),
                (22, "Trim the relay's logs", "/src/amux"), (23, "Audit the paywall copy", "/src/console"),
                (24, "Rewrite the install page", "/src/website"), (25, "Sweep the stale fixtures", "/src/amux"),
                (26, "Name the pairing errors", "/src/amux"), (27, "Pin the nightly toolchain", "/src/skills"),
            ].map { row(card($0.0, $0.1, on: machine, .working, folder: $0.2, ago: 300), step("cargo check")) }),
        settled,
    ])

    private static let settled = FleetSection(
        kind: .closed, families: 3, foldedByDefault: true,
        rows: [
            row(card(9, "Rename the crates", on: machine, .exited, filing: .closed, ago: 172_800, exit: .finished),
                .lastSaid("Renamed all twelve; the build is green.")),
            row(card(10, "Draft the launch post", on: machine, .exited, folder: "/src/website", filing: .closed, ago: 259_200, exit: .finished),
                .lastSaid("The draft is in notes/launch.md.")),
            row(card(11, "Measure cold start", on: "build-box", .exited, filing: .closed, ago: 400_000, exit: .finished),
                .lastSaid("Cold start is 410 ms on the M1.")),
        ])

    private static let busy = FleetContent(sections: [pinned, needsYou, live, working, settled], needYou: 1)

    /// Deleting an agent whose worktree goes, once its host answers with
    /// `answer`; a host that never answers when nil.
    @MainActor private static func deleting(answer: DeleteWarning?) -> some View {
        let agent = card(12, "Fix the scroll jump", on: machine, .idle, ago: 600)
        return DeleteSheet(card: agent, ask: { _ in
            guard let answer else {
                try? await Task.sleep(for: .seconds(86_400))
                return .success(nil)
            }
            return .success(answer)
        }, cancel: {}, confirm: { _ in })
            .background(Color(nsColor: .windowBackgroundColor))
    }

    private static let fleet = [
        Story("fleet.no-agents") { MainStory(MainContent(profiles: [signedIn, work], fleet: FleetContent(), thisMac: thisMac)) },
        Story("fleet.busy") { MainStory(MainContent(profiles: [signedIn, work], fleet: busy, thisMac: thisMac)) },
        Story("fleet.delete-changes", window: .sheet) {
            deleting(answer: .goes(WorkspaceGoes(
                uncommitted: ChangeTotals(files: 3, added: 42, removed: 7),
                branch: "fix-scroll",
                branchCommits: 3)))
        },
        Story("fleet.delete-clean", window: .sheet) {
            deleting(answer: .goes(WorkspaceGoes(uncommitted: nil, branch: "fix-scroll", branchCommits: 0)))
        },
        Story("fleet.delete-checking", window: .sheet) { deleting(answer: nil) },
        Story("fleet.finish-setup") {
            MainStory(
                MainContent(
                    profiles: [signedIn, work],
                    fleet: FleetContent(sections: [needsYou, FleetSection(
                        kind: .working, families: 1, foldedByDefault: false, rows: [working.rows[0]])], needYou: 1),
                    thisMac: thisMac, toFinish: 3))
        },
        Story("fleet.working") {
            MainStory(MainContent(profiles: [signedIn, work], fleet: atWork, thisMac: thisMac))
        },
        Story("fleet.settled") {
            MainStory(MainContent(profiles: [signedIn, work], fleet: busy, thisMac: thisMac), place: Place(settled: true))
        },
    ]

    // MARK: - Hosts

    /// The clock the stories' devices are read against.
    private static func daysAgo(_ days: Double) -> Int64 {
        Int64(FleetContent().now.addingTimeInterval(-86_400 * days).timeIntervalSince1970 * 1_000)
    }

    private static func host(
        _ number: UInt8, _ name: String, _ reach: Reach = .online(.direct), platform: Platform = .macos,
        place: DevicePlace = .paired, line: DeviceLine? = nil, fresh: Bool = false, paired: Double = 30,
        seen: Double? = 1, introducedBy: String? = nil, addrs: [String] = []
    ) -> HostView {
        .fixture(
            Array(repeating: number, count: 16), name, place: place, line: line, fresh: fresh,
            pairedAtMs: place == .paired ? daysAgo(paired) : nil,
            lastSeenMs: place == .paired ? seen.map(daysAgo) : nil, introducedBy: introducedBy, reach: reach,
            platform: platform, version: place == .ready || place == .ignored ? nil : "0.9.0", addrs: addrs,
            signedIn: place == .paired ? true : nil, providers: place == .ready || place == .ignored ? [] : agents)
    }

    /// What a host offers: Claude and Codex, the built-in agents that speak
    /// ACP, one of them signed out there, and one a person added to the
    /// host's config.
    static let agents = [
        offered("claude", "Claude", hint: "Run claude and sign in with /login.", can: .claude,
            from: "https://code.claude.com/docs/en/setup", command: "claude auth login"),
        offered("codex", "Codex", hint: "Run codex login.", can: .codex,
            from: "https://developers.openai.com/codex/cli", command: "codex login"),
        offered("antigravity", "Antigravity", hint: "Log in with your Google account", can: .acp),
        offered("opencode", "OpenCode", hint: "Run opencode auth login in the terminal", can: .acp),
        offered("grok", "Grok", hint: "Sign in with Grok", signedIn: false, can: .acp, command: "grok login"),
        offered("local-llm", "Local Llama", hint: "", can: .acp),
    ]

    private static func offered(
        _ id: String, _ name: String, hint: String, signedIn: Bool = true, can: Capabilities, from installUrl: String = "",
        command: String = ""
    ) -> HostProvider {
        HostProvider(
            provider: id,
            name: name,
            signInHint: hint,
            version: "",
            signedIn: signedIn,
            capabilities: can,
            installUrl: installUrl,
            signInCommand: command)
    }

    private static let thisMac = host(1, machine, place: .thisDevice)
    private static let paired = [
        host(2, "build-box", .online(.direct), platform: .linux),
        host(3, "Ada’s iPhone", .online(.relay), platform: .ios),
        host(4, "studio.local", .offline(.plain)),
    ]

    /// The phone somebody lost, which the Windows machine is paired with too.
    private static var lost: HostView {
        var phone = paired[1]
        phone.unpairOthers = ["winvm"]
        return phone
    }

    private static let ready = [
        host(5, "mini", place: .ready, fresh: true),
        host(6, "laptop", place: .ready, addrs: ["192.168.1.30:47821"]),
    ]
    private static let ignored = [host(10, "lab-3", platform: .linux, place: .ignored)]

    /// build-box, with what it says of itself.
    private static var buildBox: HostView {
        var box = paired[0]
        box.providers = agents.map { agent in
            var agent = agent
            if agent.provider == "codex" { agent.signedIn = false }
            return agent
        }
        box.addrs = ["192.168.1.24:47821", "[fe80::1c2b:3a]:47821"]
        return box
    }

    /// The first device ready to pair, as it names itself while pairing.
    private static let studio = PairingDevice(hostId: ready[0].hostId, name: ready[0].name, platform: .macos)

    private static func addingDevice(_ code: ShownCode?) -> some View {
        MainStory(
            MainContent(
                profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, ready: ready, code: code,
                ssh: reached),
            place: Place(surface: .hosts))
    }

    private static func machine(_ name: String, _ platform: Platform?, onTailnet: Bool = true) -> SshMachine {
        SshMachine(target: name, name: name, user: "ada", platform: platform, onTailnet: onTailnet)
    }

    /// The machines SSH reaches: on the tailnet, in the SSH config, and one
    /// that amux has to be installed on by hand.
    private static let reached = SshContent(
        machines: [machine("nova", .linux), machine("nova-test", nil, onTailnet: false), machine("winbox", .windows)],
        others: ["Ada’s iPhone"])

    /// nova being added, as far as `steps` says.
    private static func addingNova(
        _ steps: [(AddStepState, String)], asks question: SshQuestion? = nil, failed: String? = nil
    ) -> some View {
        var ssh = reached
        ssh.adding = MachineAdding(
            machine: AddMachine(
                target: "nova", user: "ada", name: "nova", introduce: true, account: "ada@example.com",
                startAtBoot: true),
            progress: AddProgress(
                steps: steps.map { AddStep(state: $0.0, words: $0.1) }, question: question, added: nil,
                failed: failed))
        return MainStory(
            MainContent(
                profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, ready: ready, ssh: ssh),
            place: Place(surface: .hosts))
    }

    private static func asking(_ phase: PairingPhase, ssh: SshContent = SshContent()) -> some View {
        MainStory(
            MainContent(
                profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, ready: ready,
                started: StartedPairing(device: studio.hostId, phase: phase), ssh: ssh),
            place: Place(surface: .hosts, host: studio.hostId))
    }

    private static let hosts = [
        Story("hosts.list") {
            MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: [buildBox] + paired.dropFirst(), thisMac: thisMac),
                place: Place(surface: .hosts, host: buildBox.hostId))
        },
        Story("hosts.ready") {
            MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, ready: ready, ignored: ignored,
                    newDevices: true),
                place: Place(surface: .hosts, host: ready[1].hostId))
        },
        Story("hosts.ignored") {
            var place = Place(surface: .hosts)
            place.showsIgnored = true
            return MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, ready: [ready[0]],
                    ignored: ignored),
                place: place)
        },
        // The ways a paired device is out of reach: one that has not heard
        // about this Mac yet, and one that dropped it.
        Story("hosts.unpaired") {
            let dropped = host(7, "old-studio", .offline(.revoked), seen: 40)
            return MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy,
                    hosts: paired + [
                        host(8, "nova", .online(.relay), platform: .linux, fresh: true, introducedBy: machine),
                        host(9, "winvm", .offline(.plain), platform: .windows, line: .notYet, seen: nil), dropped,
                    ], thisMac: thisMac),
                place: Place(surface: .hosts, host: dropped.hostId))
        },
        Story("hosts.unpair") {
            UnpairSheet(host: lost, now: FleetContent().now, unpair: { _, _ in nil }, done: {})
                .background(Color(nsColor: .windowBackgroundColor))
        },
        Story("hosts.unpair-failed") {
            UnpairSheet(
                host: lost, now: FleetContent().now, failure: "amux isn’t running", unpair: { _, _ in nil }, done: {})
        },
        Story("hosts.empty") {
            MainStory(MainContent(profiles: [work], thisMac: thisMac), place: Place(surface: .hosts))
        },
    ]

    // MARK: - Adding a machine over SSH

    private static let adding = [
        Story("add.machine") {
            AddMachineSheet(reached.machines[0], account: "ada@example.com", others: reached.others)
                .background(Color(nsColor: .windowBackgroundColor))
        },
        Story("add.question") {
            addingNova(
                [
                    (.now, "Connecting over SSH"), (.next, "Installing amux"), (.next, "Starting amux"),
                    (.next, "Pairing"), (.next, "Signing in"),
                ], asks: SshQuestion(text: "ada@nova's password:", secret: true))
        },
        Story("add.steps") {
            addingNova([
                (.done, "Connected over SSH as ada"), (.done, "Installed amux 0.11.0"), (.done, "amux is running"),
                (.now, "Pairing"), (.next, "Signing in"),
            ])
        },
        Story("add.failed") {
            addingNova(
                [
                    (.done, "Connected over SSH as ada"), (.failed, "Installing amux"), (.next, "Starting amux"),
                    (.next, "Pairing"), (.next, "Signing in"),
                ], failed: "Installing amux didn’t work: no space left on device.")
        },
        // Added, with Codex still to sign in to and one command to run.
        Story("add.done") {
            var ssh = reached
            ssh.added = AddedMachine(
                hostId: buildBox.hostId, name: buildBox.name, ownAccount: nil,
                runThere: "sudo loginctl enable-linger ada", others: [])
            return MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy, hosts: [buildBox] + paired.dropFirst(), thisMac: thisMac,
                    ssh: ssh),
                place: Place(surface: .hosts, host: buildBox.hostId))
        },
        // Neither of the tools most people start with is there.
        Story("add.no-tools") {
            var box = buildBox
            box.providers = agents.prefix(2).map { agent in
                var agent = agent
                (agent.installed, agent.signedIn) = (false, nil)
                return agent
            }
            return MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy, hosts: [box] + paired.dropFirst(), thisMac: thisMac),
                place: Place(surface: .hosts, host: box.hostId))
        },
    ]

    // MARK: - Pairing

    private static let both = PairOthers(names: ["Ada’s iPhone", "winvm"], on: true)

    private static let pairing = [
        Story("pair.connecting") { asking(.connecting) },
        Story("pair.compare") { asking(.comparing(studio, digits: "482 913", others: both)) },
        Story("pair.waiting") { asking(.waiting(studio, digits: "482 913")) },
        Story("pair.nobody") { asking(.ended(.unanswered)) },
        Story("pair.nobody-over-ssh") {
            asking(.ended(.unanswered), ssh: SshContent(machines: [machine(studio.name, .macos)]))
        },
        Story("pair.asked") {
            MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, ready: ready,
                    asks: [ask(phone, profile: signedIn.id)]),
                place: Place(surface: .hosts))
        },
        Story("pair.asked-open") {
            MainStory(
                MainContent(
                    profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, ready: ready,
                    asks: [ask(studio, profile: signedIn.id)]),
                place: Place(surface: .hosts, host: studio.hostId))
        },
        // It asked a profile that is not the one on screen.
        Story("pair.asked-other-profile") {
            MainStory(
                MainContent(
                    profiles: [signedIn, work], profile: signedIn.id, fleet: busy, hosts: paired, thisMac: thisMac,
                    ready: ready, asks: [ask(phone, profile: work.id, answered: true)]),
                place: Place(surface: .hosts))
        },
        Story("pair.add") { addingDevice(.open(link: pairingLink, others: PairOthers(names: ["winvm"], on: true))) },
        Story("pair.add-closed") { addingDevice(nil) },
        Story("pair.add-no-code") { addingDevice(.failed) },
    ]

    // MARK: - Usage

    private static func using(
        _ page: UsagePage, account: [UInt8]? = nil, surface: Surface = .usage, glancing: Bool = false
    ) -> some View {
        MainStory(
            MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac, usage: page),
            place: Place(surface: surface, account: account, glancing: glancing))
    }

    private static let usage = [
        Story("usage.overview", height: 1_180) {
            using(UsageFixtures().page(UsageFixtures().nearlyOut, missing: ["build-box"]))
        },
        Story("usage.account", height: 1_180) {
            using(UsageFixtures().page(UsageFixtures().nearlyOut, range: .month), account: UsageFixtures.codexKey)
        },
        Story("usage.today") { using(UsageFixtures().page(UsageFixtures().fine, range: .today)) },
        Story("usage.no-limits") { using(UsageFixtures().page(UsageFixtures().noLimits)) },
        Story("usage.glance") {
            using(UsageFixtures().page(UsageFixtures().nearlyOut), surface: .agents, glancing: true)
        },
        Story("usage.blocked") {
            using(UsageFixtures().page(UsageFixtures().blocked), surface: .agents, glancing: true)
        },
    ]

    // MARK: - Starting an agent

    /// The New Agent page on this Mac, with another device to pick beside it
    /// and one out of reach.
    @MainActor static func starting() -> StillNewAgent {
        let studio = paired[2]
        return StillNewAgent(
            places: [
                DevicePlaces(
                    host: thisMac,
                    repositories: [
                        folder("/src/amux", hoursAgo: 1), folder("/src/website", hoursAgo: 30), folder("/src/skills"),
                    ],
                    recent: [folder("/src/amux-a2a", hoursAgo: 9), folder("/Desktop/notes", hoursAgo: 52)],
                    history: [folder("/src/dotfiles")]),
                DevicePlaces(
                    host: buildBox,
                    repositories: [
                        folder("/srv/amux", hoursAgo: 3, home: false), folder("/srv/amuxcloud", home: false),
                    ],
                    recent: [folder("/data/models", hoursAgo: 26, home: false)]),
                DevicePlaces(host: studio, repositories: [folder("/src/amux"), folder("/src/film")]),
            ],
            directory: home("/src/amux"))
    }

    private static func folder(_ path: String, hoursAgo: Int64? = nil, home inHome: Bool = true) -> Directory {
        let whole = inHome ? home(path) : path
        return Directory(
            path: whole, name: path.split(separator: "/").last.map(String.init) ?? path,
            repository: repository(whole), lastUsedMs: hoursAgo.map { nowMs - $0 * 3_600_000 })
    }

    /// What a Claude agent offers to change, as a chat's settings hold it.
    @MainActor static var claude: SettingsView { starting().settings! }

    private static let newAgent = [
        Story("new-agent.claude") {
            MainStory(MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac))
        },
        Story("new-agent.attachments") {
            let page = starting()
            StillPictures.all.forEach { page.files[$0.blob.hash] = $0.data }
            page.message = attachedDraft
            return MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac), starting: page)
        },
        Story("new-agent.draft") {
            let page = starting()
            page.message = Draft(
                words: "The relay drops the first frame after a reconnect. Find out why.", attachments: [])
            return MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: Place(agent: flaky.card.agent),
                chat: StillChat(
                    rows: conversationRows, work: [1: conversationWork], frame: frame(flaky.card, .idle),
                    changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude),
                starting: page)
        },
        Story("new-agent.picker", window: .sheet) {
            AgentPicker(surface: starting())
                .background(Color(nsColor: .windowBackgroundColor))
        },
        Story("new-agent.browsing", window: .sheet) {
            PlacePicker(surface: starting())
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color(nsColor: .windowBackgroundColor))
        },
    ]

    // MARK: - A chat

    private static var nowMs: Int64 { Int64(Date.now.timeIntervalSince1970 * 1000) }

    /// A row, in its run as `run` places it with the run folded, and
    /// stamped a second apart by the number in its id, within the last two
    /// minutes: a turn's rows are stamped by its end and what follows after.
    private static func r(
        _ id: String, _ kind: RowKind, run: Stepped? = nil, attention: Bool = false, at: Int64? = nil,
        closing: TurnClosing? = nil
    ) -> Row {
        let order = UInt64(id.drop { !$0.isNumber }) ?? 0
        // A scripted read names the file it read, as Claude's does.
        let reads: FileLink? = if case .explore(.read, let path, _, _) = kind { FileLink(path: path) } else { nil }
        return Row(
            id: id,
            order: order,
            atMs: at ?? stamp(Int64(order) * 1_000),
            kind: kind,
            run: run?.run,
            placement: run?.placement ?? .own,
            decision: nil,
            attention: attention,
            opens: nil,
            reads: reads,
            group: nil,
            closing: closing)
    }

    /// A step's run, and where the feed places the step while the run is
    /// folded.
    typealias Stepped = (run: Run, placement: Placement)

    private static func stamp(_ ms: Int64) -> Int64 { nowMs - 120_000 + ms }

    /// A finished turn's line, stamped at its end: after the rows numbered
    /// for it (a turn's ids run from ten times its id to the nine after).
    /// `closing` is the words a turn that left no final message closes
    /// with, which its line carries; `work` whether anything is folded under
    /// it.
    private static func line(
        _ turn: UInt64, _ outcome: TurnEnding = .completed, ms: Int64 = 194_000, closing: String? = nil,
        work: Bool = true
    ) -> Row {
        r("turn-line:\(turn)", .turnLine(TurnLine(
            turn: turn,
            durationMs: ms,
            outcome: outcome,
            work: work,
            open: false,
            loading: false,
            unreachable: false,
            failed: false)), attention: outcome == .failed, at: stamp(Int64(turn * 10 + 9) * 1_000 + 500),
          closing: closing.map { TurnClosing(words: $0, failed: outcome == .failed) })
    }

    private static func command(
        _ text: String, _ state: CallPhase, output: [String] = [], lines: UInt32 = 0, ms: Int64? = 1_200,
        exit: Int32? = 0, description: String = ""
    ) -> RowKind {
        .command(
            command: text,
            description: description,
            state: state,
            exitCode: state == .running ? nil : exit,
            outputTrimmed: false,
            outputTail: output,
            outputLines: max(lines, UInt32(output.count)),
            durationMs: state == .running ? nil : ms)
    }

    private static func text(_ words: String) -> [ProsePart] { [.fixture(words)] }

    private static func frame(
        _ card: FleetCard, _ phase: PhaseView, activity: ActivityKind? = nil, mode: Composer = .send,
        chip: ReviewChip? = nil
    ) -> ChatFrame {
        ChatFrame(
            agent: card.agent,
            name: card.name,
            provider: ProviderLabel(provider: card.provider, name: card.providerName),
            capabilities: agents.first { $0.provider == card.provider }?.capabilities ?? .claude,
            phase: phase,
            exit: nil,
            composer: ComposerView(
                mode: mode,
                // The turn started when the agent went to work, so the chat's
                // clock and the list's agree; the step at work began 4s ago.
                activity: activity.map {
                    let now = Int64(Date.now.timeIntervalSince1970 * 1000)
                    return Activity(kind: $0, sinceMs: now - 4_000, turnSinceMs: card.phaseSinceMs)
                }),
            controls: ControlsSummary(model: "Opus 5.5", effort: "High", permission: nil, mode: nil),
            changes: ChangeTotals(files: 3, added: 48, removed: 12),
            git: BranchView(name: card.branch, base: card.branch == "main" ? nil : "main"),
            signIn: nil,
            connection: .live,
            caughtUp: true,
            hasOlder: false,
            arrivalsHeld: false,
            queue: [],
            underway: [],
            refused: [],
            askInput: nil,
            ended: nil,
            reviewChip: chip)
    }

    /// The relay investigation, folded: the prompt, the turn's line and
    /// its answer. Its work is `conversationWork`.
    private static let conversationRows: [Row] = [
        r("r1", .prompt(text: text("The relay test fails about one run in twenty on CI. Can you find out why?"), steered: false)),
        line(1),
        conversationAnswer,
    ]

    private static let conversationAnswer = r("r9", .prose(text: text("""
        Found it. The test cuts the link **before the relay has acknowledged the hello**, so on a slow \
        runner the reconnect races the first handshake.

        - `reconnect_after_cut` sleeps 50 ms instead of waiting for the link to settle
        - on CI the hello takes up to 80 ms

        The fix is to wait on the settled event:

        ```rust
        link.settled().await;
        relay.cut(&link);
        ```
        """), streaming: false, workingNote: false))

    /// What the relay turn did, drawn under its line once it is opened.
    private static let conversationWork: [Row] = {
        let looked = run(["r3", "r4", "r5"], counts: counts(commands: 1, reads: 1, searches: 1))
        return [
            r("r2", .prose(text: text("I'll start with the test and the last few CI logs."), streaming: false, workingNote: true)),
            r("r3", command("cargo nextest run -p relay reconnect", .succeeded), run: looked("r3")),
            r("r4", .explore(verb: .read, subject: "crates/relay/tests/reconnect.rs", state: .succeeded, result: ""),
              run: looked("r4")),
            r("r5", .explore(verb: .search, subject: "sleep(", state: .succeeded, result: ""), run: looked("r5")),
            r("r7", .fileChange(files: [reconnectEdit], state: .succeeded)),
            r("r8", command("cargo nextest run -p relay reconnect --retries 0", .succeeded,
                            output: ["        PASS [   0.412s] relay::reconnect", "     Summary [   1.204s] 4 tests run: 4 passed"],
                            lines: 9)),
        ]
    }()

    private static let reconnectEdit = FileRow(
        path: "crates/relay/tests/reconnect.rs", change: .edited, added: 3, removed: 2, line: 40)

    /// Words that stand beside an attachment, their edges kept as typed.
    private static func said(_ words: String) -> ProsePart {
        .text(Markdown(
            source: words,
            blocks: [.paragraph(text: [InlineRun(words: words.trimmingCharacters(in: .whitespacesAndNewlines))])]))
    }

    private static let log = (1...34).map { run in
        "2026-12-07T09:14:\(String(format: "%02d", run)) relay::link  hello \(run) sent, waiting for the acknowledgement"
    }.joined(separator: "\n")

    private static let runbook = BlobRef(
        hash: Array("runbook".utf8), name: "relay-runbook.pdf", mime: "application/pdf", size: 184_320)

    /// A turn's steps so far, none of them at work.
    private static let steppedRows: [Row] = [
        r("r1", .prompt(text: text("Draft the release notes for 0.9.0 from the changelog."), steered: false)),
        r("r2", .explore(verb: .read, subject: "CHANGELOG.md", state: .succeeded, result: "")),
        r("r3", .explore(verb: .search, subject: "BREAKING", state: .succeeded, result: "")),
        r("r4", command("git log --oneline v0.8.7..HEAD", .succeeded)),
    ]

    /// Every form of markdown the gallery holds, one reply to each.
    private static let markdownRows: [Row] =
        [r("m0", .prompt(text: [.text(Markdown(words: "Show me every form of markdown."))], steered: false))]
        + MarkdownFixtures.gallery.enumerated().map { index, shown in
            r("m\(index + 1)", .prose(text: [.text(shown.markdown)], streaming: false, workingNote: false))
        }

    /// Messages with each kind of attachment among their words.
    private static let attachedRows: [Row] = [
        r("r1", .prompt(
            text: [
                said("The dashboard looks like "), .attachment(.image(StillPictures.before.blob)),
                said(" since the deploy, but it should look like "), .attachment(.image(StillPictures.after.blob)),
                said(". The steps to roll back are in "), .attachment(.file(runbook)), said("."),
            ],
            steered: false)),
        r("r2", .prompt(
            text: [
                said("And this is what the relay logged:\n"),
                .attachment(.text(name: "Pasted text", lines: 34, text: log)),
                said("\nIs the hello being retried?"),
            ],
            steered: false)),
    ]

    /// A message of one picture and no words, and an answer with one.
    private static let pictureRows: [Row] = [
        r("r1", .prompt(text: [.attachment(.image(StillPictures.before.blob))], steered: false)),
        r("r2", .prose(
            text: [
                said("The hello is never acknowledged, so the link drops. This is the same minute after the fix:"),
                .attachment(.image(StillPictures.after.blob)),
            ],
            streaming: false, workingNote: false)),
    ]

    private static let attachedDraft = Draft(parts: [
        .text("Make "), .attachment(.image(StillPictures.before.blob)),
        .text(" match the spacing in "), .attachment(.image(StillPictures.after.blob)),
        .text(", and check the names against "), .attachment(.text(name: "Pasted text", text: log)),
        .text(" before you commit."),
    ])

    /// The run under way: its newest step shows, under what the steps
    /// before it did.
    private static let workingRows: [Row] = {
        let reading = run(
            ["r2", "r3", "r4", "r5"], counts: counts(commands: 1, reads: 2, searches: 1), live: true,
            hidden: counts(reads: 2, searches: 1))
        return [
            r("r1", .prompt(text: text("Draft the release notes for 0.9.0 from the changelog."), steered: false)),
            r("r2", .explore(verb: .read, subject: "CHANGELOG.md", state: .succeeded, result: ""), run: reading("r2")),
            r("r3", .explore(verb: .read, subject: "docs/guide/README.md", state: .succeeded, result: ""),
              run: reading("r3")),
            r("r4", .explore(verb: .search, subject: "BREAKING", state: .succeeded, result: ""), run: reading("r4")),
            r("r5", command("git log --oneline v0.8.7..HEAD", .running), run: reading("r5")),
        ]
    }()

    private static var flaky: FleetRow { needsYou.rows[0] }
    private static var notes: FleetRow { live.rows[0] }

    /// The same turn before it ended: its items draw as they arrived.
    private static let askRows: [Row] = [conversationRows[0]] + conversationWork.prefix(4) + [
        r("r7", command("cargo test -p relay -- --test-threads 1", .asking), attention: true),
    ]

    // MARK: - Subagents

    /// An agent that handed its audit to four of Claude's subagents.
    /// One of them waits on the person, which the head's row says, in that
    /// subagent's words and without naming it.
    private static var auditor: FleetRow {
        var head = card(12, "Audit the pairing code", on: machine, .working, children: 4, ago: 50, branch: "pairing-audit")
        head.familyAttention = .needsYou
        head.state = .needsYou
        return row(
            head, .said(.ask(key: "a", wants: .run(command: "cargo check --target x86_64-pc-windows-msvc"), why: "", more: 0)),
            memberAsks: true)
    }

    /// Its subagents, by the titles Claude gave them: each its own agent,
    /// with no folder, reached from the parent's chat rather than listed.
    private static let delegated: [(UInt8, String, Attention, String)] = [
        (21, "Survey the relay's retry path", .working, "sub-3f9a01c2"),
        (22, "Check the Windows build", .needsYou, "sub-81c4d2e7"),
        (23, "Find every INVALID_PIN reader", .exited, "sub-0b6e9f14"),
        (24, "Read the pairing spec", .working, "sub-d27a5c90"),
    ]

    private static var subagents: [FleetRow] {
        delegated.map { number, title, attention, handle in
            var member = card(number, title, on: machine, attention, ago: 40, exit: attention == .exited ? .finished : nil)
            member.handle = handle
            member.topLevel = false
            member.native = true
            member.branch = nil
            let line: SecondLine = switch attention {
            case .needsYou: .said(.ask(key: "a", wants: .run(command: "cargo check --target x86_64-pc-windows-msvc"), why: "", more: 0))
            case .exited: .lastSaid("Three readers, all on the same string.")
            default: step("Reading crates/relay-core/src/dial.rs")
            }
            return row(member, line)
        }
    }

    private static var delegatingFleet: FleetContent {
        FleetContent(sections: [
            FleetSection(kind: .needsYou, families: 2, foldedByDefault: false, rows: [auditor] + needsYou.rows),
            FleetSection(kind: .working, families: 1, foldedByDefault: false, rows: [working.rows[0]]),
        ])
    }

    /// The delegating fleet, with the subagents its head stands for.
    private static var delegating: MainContent {
        let members = subagents
        let head = auditor.card.agent
        return MainContent(
            profiles: [signedIn], fleet: delegatingFleet, hosts: paired, thisMac: thisMac,
            member: { agent in members.first { $0.card.agent == agent } },
            head: { agent in members.contains { $0.card.agent == agent } ? head : nil })
    }

    private static func call(_ id: String, _ title: String, _ agent: UInt8, group: SubagentGroup?) -> Row {
        Row(
            id: id,
            order: UInt64(id.dropFirst()) ?? 0,
            atMs: nowMs,
            kind: .subagent(description: title, continued: false, background: false, state: .running, answer: "", durationMs: nil),
            run: nil,
            placement: .own,
            decision: nil,
            attention: false,
            opens: Array(repeating: agent, count: 16),
            group: group,
            closing: nil)
    }

    /// The turn that started them: its calls fold into one group, which a
    /// click opens.
    private static var delegatingRows: [Row] {
        let group = SubagentGroup(
            first: "d4", agents: delegated.map { Array(repeating: $0.0, count: 16) }, open: false)
        return [
            r("d1", .prompt(text: text("Audit the pairing code four ways at once and report back."), steered: false)),
            r("d2", .thinking(text: "", open: false, durationMs: 3_000)),
            r("d3", .prose(text: text("Starting four subagents, one per area."), streaming: false, workingNote: false)),
        ] + delegated.enumerated().map { index, agent in
            call("d\(index + 4)", agent.1, agent.0, group: group)
        }
    }

    /// What the fleet says of them, as the runtime hands it with the chat.
    private static var delegatedAgents: ChatAgents {
        ChatAgents(
            agents: delegated.map { number, title, attention, _ in
                let phase: PhaseView = switch attention {
                case .needsYou: .needsYou
                case .exited: .exited(cause: .finished)
                default: .working
                }
                let standing: AgentStanding = switch attention {
                case .needsYou: .needsYou
                case .exited: .done
                default: .running
                }
                return OpenedAgent(
                    agent: AgentKey(host: Array(repeating: 1, count: 16), agent: Array(repeating: number, count: 16)),
                    name: title, kind: .claude, phase: phase, standing: standing)
            },
            groups: [GroupView(first: "d4", state: GroupState(
                agents: 4, running: 2, needsYou: 1, idle: 0, finished: 1, ended: 0, failed: 0, unknown: 0,
                summary: SubagentGroupSummary(
                    total: 4,
                    parts: [
                        StandingCount(standing: .running, count: 2),
                        StandingCount(standing: .needsYou, count: 1),
                        StandingCount(standing: .done, count: 1),
                    ],
                    standing: .needsYou)))],
            live: GroupState(
                agents: 3, running: 2, needsYou: 1, idle: 0, finished: 0, ended: 0, failed: 0, unknown: 0,
                summary: SubagentGroupSummary(
                    total: 3,
                    parts: [
                        StandingCount(standing: .running, count: 2),
                        StandingCount(standing: .needsYou, count: 1),
                    ],
                    standing: .needsYou)))
    }

    /// The first subagent's own chat: the task its parent gave it, its
    /// thinking, its tools and what it found so far.
    private static let subagentRows: [Row] = [
        r("u1", .prompt(text: text("Survey the relay's retry path: where a dropped link is retried, and what bounds it."), steered: false)),
        r("u2", .thinking(text: "The retry lives in the link layer; start at the dialler.", open: false, durationMs: 2_000)),
        r("u3", .explore(verb: .search, subject: "retry_after", state: .succeeded, result: "")),
        r("u4", .explore(verb: .read, subject: "crates/relay-core/src/dial.rs", state: .succeeded, result: "")),
        r("u5", command("cargo test -p relay-core retry", .succeeded, ms: 6_100)),
        r("u6", .prose(text: text("The dialler retries a dropped link with backoff capped at 30 s and gives up at the link's deadline. The cap is `MAX_BACKOFF` in dial.rs."), streaming: false, workingNote: false)),
        r("u7", .explore(verb: .read, subject: "crates/relay-core/src/link.rs", state: .running, result: "")),
    ]

    private static func chatStory(
        _ name: String, _ row: FleetRow, height: CGFloat? = nil, _ chat: @escaping @MainActor () -> StillChat
    ) -> Story {
        Story(name, height: height) {
            MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: Place(agent: row.card.agent), chat: chat())
        }
    }

    private static let chat = [
        chatStory("chat.loading", notes) { StillChat(rows: [], frame: nil, loading: true) },
        chatStory("chat.working", notes) {
            StillChat(rows: workingRows, frame: frame(notes.card, .working, activity: .running(key: "r5")), settings: claude)
        },
        chatStory("chat.conversation", flaky) {
            StillChat(
                rows: conversationRows, work: [1: conversationWork], frame: frame(flaky.card, .idle),
                changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude)
        },
        chatStory("chat.reply", flaky) {
            let chat = StillChat(
                rows: conversationRows, work: [1: conversationWork], frame: frame(flaky.card, .idle),
                changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude)
            chat.message = Draft(
                words: "> The pairing errors all come from one table in the\n> wire crate, so they can share one string.\n\n"
                    + "Yes, but keep **each code** distinct, and rename `PairError` to *match*.",
                attachments: [])
            return chat
        },
        chatStory("chat.markdown", flaky, height: 7600) {
            StillChat(rows: markdownRows, frame: frame(flaky.card, .idle), settings: claude)
        },
        chatStory("chat.attachments", flaky) {
            let chat = StillChat(
                rows: attachedRows, frame: frame(flaky.card, .idle),
                changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude)
            StillPictures.all.forEach { chat.files[$0.blob.hash] = $0.data }
            chat.message = attachedDraft
            return chat
        },
        chatStory("chat.picture-answer", flaky) {
            let chat = StillChat(rows: pictureRows, frame: frame(flaky.card, .idle), settings: claude)
            StillPictures.all.forEach { chat.files[$0.blob.hash] = $0.data }
            return chat
        },
        chatStory("chat.thinking", notes) {
            StillChat(
                rows: steppedRows + [r("r6", .thinking(text: "", open: true, durationMs: nil))],
                frame: frame(notes.card, .working, activity: .thinking), settings: claude,
                live: LiveRow(row: "r6", timed: true))
        },
        chatStory("chat.between-steps", notes) {
            StillChat(
                rows: steppedRows, frame: frame(notes.card, .working, activity: .working), settings: claude,
                live: steppedRows.last.map { LiveRow(row: $0.id, timed: false) })
        },
        chatStory("chat.asking", flaky) {
            StillChat(
                rows: askRows, frame: frame(flaky.card, .needsYou),
                ask: AskCard(
                    kind: .claude, key: "a", itemKey: "r7", position: 1, count: 1,
                    body: .command(
                        command: "cargo test -p relay -- --test-threads 1", cwd: home("/src/amux"),
                        reason: "", description: "Run the relay tests one at a time to rule out cross-test interference"),
                    choices: [
                        Choice(outcome: .allowOnce, primary: true, takesNote: false, refuses: false),
                        Choice(
                            outcome: .allowSimilar(prefix: ["cargo", "test"]), primary: false, takesNote: false, refuses: false),
                        Choice(outcome: .deny, primary: false, takesNote: true, refuses: true),
                    ],
                    replyInstead: false, stopsTurn: true, defaultToNo: false,
                    state: .open),
                changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude)
        },
        chatStory("chat.question", flaky) {
            StillChat(
                rows: askRows, frame: frame(flaky.card, .needsYou),
                ask: AskCard(
                    kind: .claude, key: "q", itemKey: "r7", position: 1, count: 1,
                    body: .question([
                        QuestionView(
                            header: "Watchman",
                            question: "Watchman, which every worktree's Buck2 shares, has run out of file handles: it "
                                + "holds about 39,000 open files, roughly 5,000 per tree. Buck2 in this tree can't start "
                                + "until that's fixed. May I restart Watchman? Each tree's Buck2 reconnects and "
                                + "re-crawls once, and a build running right now in another tree could fail.",
                            headerRuns: [], questionRuns: [], multiSelect: false,
                            options: [
                                OptionView(
                                    label: "Restart it",
                                    description: "I run `watchman shutdown-server` now and carry on building.",
                                    preview: "", recommended: true, labelRuns: [],
                                    descriptionRuns: [
                                        InlineRun(text: "I run ", strong: false, emphasis: false, strikethrough: false, code: false),
                                        InlineRun(text: "watchman shutdown-server", strong: false, emphasis: false, strikethrough: false, code: true),
                                        InlineRun(text: " now and carry on building.", strong: false, emphasis: false, strikethrough: false, code: false),
                                    ]),
                                OptionView(
                                    label: "I'll handle it",
                                    description: "I wait. You restart Watchman, or close some trees, and tell me when it's done.",
                                    preview: "", recommended: false, labelRuns: [], descriptionRuns: []),
                            ],
                            allowOther: true, secret: false)
                    ]),
                    choices: [], replyInstead: true, stopsTurn: false, defaultToNo: false,
                    state: .open),
                changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude)
        },
        Story("chat.subagents") {
            MainStory(
                delegating,
                place: Place(agent: auditor.card.agent),
                chat: StillChat(
                    rows: delegatingRows,
                    frame: frame(auditor.card, .working, activity: .subagents(count: 3)),
                    settings: claude, agents: delegatedAgents))
        },
        Story("chat.subagent") {
            MainStory(
                delegating,
                place: Place(agent: subagents[0].card.agent),
                chat: {
                    var native = frame(
                        subagents[0].card, .working, activity: .running(key: "u7"),
                        mode: .native(stop: .offered(key: "toolu_02")))
                    native.changes = nil
                    native.controls = ControlsSummary(model: nil, effort: nil, permission: nil, mode: nil)
                    return StillChat(rows: subagentRows, frame: native)
                }(),
                family: FamilyHeader(parent: auditor.card, children: [], attention: .working, needYou: 0))
        },
        Story("chat.overview") {
            MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: Place(agent: flaky.card.agent, tool: .review),
                chat: {
                    let chat = StillChat(
                        rows: conversationRows, frame: frame(flaky.card, .idle),
                        changes: ChangeTotals(files: 3, added: 18, removed: 6), settings: claude)
                    chat.page = StillReviewPage(page: firstLook())
                    return chat
                }())
        },
    ]

    // MARK: - The chat's card

    /// The agent whose chat the card's stories stand beside.
    private static var builder: FleetRow {
        row(card(40, "Mac app UI improvements", on: machine, .working, ago: 18, branch: "grand-falcon"),
            .lastSaid("The card lists subagents now."))
    }

    private static func builders(_ state: FleetCard? = nil) -> MainContent {
        var open = builder
        if let state { open = row(state, .said(.ask(key: "a", wants: .run(command: "just premerge"), why: "", more: 0))) }
        return MainContent(
            profiles: [signedIn],
            fleet: FleetContent(sections: [
                FleetSection(
                    kind: .live, families: 3, foldedByDefault: false,
                    rows: [
                        row(card(41, "Paper cuts with apps", on: machine, .idle, ago: 240),
                            .lastSaid("An Opus reviewer is now going through it.")),
                        row(card(42, "Antigravity resume not loading", on: machine, .idle, ago: 40),
                            .lastSaid("Yes. Making the copy straight away.")),
                        row(card(43, "GPT 6.2 delegation and permissions", on: machine, .idle, ago: 300),
                            .lastSaid("The Linux and Windows release is out.")),
                    ]),
                FleetSection(
                    kind: open.state == .needsYou ? .needsYou : open.state == .working ? .working : .live,
                    families: 1, foldedByDefault: false, rows: [open]),
                settled,
            ]),
            hosts: paired, thisMac: thisMac)
    }

    private static let cardRows: [Row] = [
        r("r1", .prompt(
            text: text("Can the card list the subagents too, and the commands the agent leaves running? Maybe make each part collapsible."),
            steered: false)),
        line(1, ms: 182_000),
        r("r9", .prose(text: text("""
            Yes. Both already exist in data every app shares, along with the agent's task list, and each \
            background job can be stopped on its own.

            The phone's overview shows both; the Mac shows neither yet, so the card becomes the Mac's overview.
            """), streaming: false, workingNote: false)),
    ]

    private static func todo(_ done: Int, _ subjects: [String], doing: String = "") -> TasksView {
        TasksView(
            done: UInt32(done), total: UInt32(subjects.count), current: doing,
            entries: subjects.enumerated().map { at, subject in
                TaskLine(subject: subject, mark: at < done ? .done : at == done && !doing.isEmpty ? .current : .todo)
            })
    }

    private static let cardTasks = [
        "Read the Mac chat surface", "Find what the overview already carries", "Write the card view",
        "Fold sections and remember the fold", "Move the counts out of the title bar",
    ]

    private static func job(
        _ command: String, minutes: Int64, kind: BackgroundKind = .shell, stop: JobStop = .offered(key: "job")
    ) -> JobRow {
        JobRow(step: nil, command: command, startedAtMs: nowMs - minutes * 60_000 - 5_000, kind: kind, stop: stop)
    }

    private static func helper(
        _ number: UInt8, _ name: String, _ attention: Attention, agent: HostProvider = agents[0], exit: ExitCause? = nil,
        reach: Reach = .online(.direct), state: RowState? = nil, standing: ChildStanding = .running
    ) -> FamilyChild {
        var helper = card(
            number, name, on: machine, attention, exit: exit, branch: name, reach: reach, state: state, agent: agent)
        helper.topLevel = false
        return FamilyChild(card: helper, standing: standing)
    }

    private static let watchedTest = job("just test //crates/ui-view:", minutes: 4)

    /// The card with every section in it.
    private static func fullCard(servers: [ServerView] = []) -> ChatCard? {
        aCard(
            changes: ChangeTotals(files: 12, added: 340, removed: 85),
            overview: Overview(
                tasks: todo(2, cardTasks, doing: "Writing the card view"),
                jobs: [watchedTest, job("Watching CI on #812", minutes: 12, kind: .monitor)], failedServers: servers),
            children: [
                helper(50, "tidy-wren", .needsYou, agent: agents[1], standing: .waiting),
                helper(51, "quiet-heron", .working), helper(52, "Explore the store code", .working),
            ],
            terminals: [
                TerminalStills.item("npm", state: .running, command: "npm run dev"),
                TerminalStills.item("Terminal 2", id: "a2"),
            ],
            previews: ["localhost:5173"])
    }

    private static func aCard(
        git: BranchView? = BranchView(name: "grand-falcon", base: "main"), folder: String = "/src/amux",
        here: Bool = true, changes: ChangeTotals? = nil, overview: Overview? = nil, parent: FleetCard? = nil,
        children: [FamilyChild] = [], terminals: [TerminalItem] = [], previews: [String] = []
    ) -> ChatCard? {
        ChatCard(
            git: git, folder: home(folder), here: here, native: false, changes: changes, overview: overview,
            family: FamilyHeader(parent: parent, children: children, attention: .working, needYou: 0),
            terminals: terminals, previews: previews.map { (id: UUID(), title: $0) }).worthShowing
    }

    /// The chat with `card` beside it, in a window this wide.
    private static func cardStory(
        _ name: String, width: CGFloat = 1280, height: CGFloat = 820, folded: String = "",
        _ card: @escaping @MainActor @Sendable () -> ChatCard?
    ) -> Story {
        Story(
            name, size: CGSize(width: width, height: height), remembering: ["foldedCardSections": folded]
        ) {
            MainStory(
                builders(), place: Place(agent: builder.card.agent),
                chat: StillChat(rows: cardRows, frame: frame(builder.card, .idle), settings: claude), beside: card())
        }
    }

    private static let cards = [
        cardStory("card.wide", width: 1840, height: 900) { fullCard() },
        cardStory("card.laptop", width: 1512) { fullCard() },
        cardStory("card.first-size") { fullCard() },
        // A little under the narrowest window that fits both.
        cardStory("card.no-room", width: 1240) { fullCard() },
        cardStory("card.folded", folded: "tasks,subagents") { fullCard() },
        cardStory("card.folded-all", folded: "tasks,background,subagents,tools") {
            fullCard(servers: [ServerView(name: "linear-server", error: "connection refused", needsAuth: false)])
        },
        // Each section with something wrong or finished in it.
        cardStory("card.trouble") {
            aCard(
                changes: ChangeTotals(files: 1, added: 18, removed: 3),
                overview: Overview(
                    tasks: todo(
                        1,
                        ["Read the store schema", "Move the review drafts onto the host", "Re-record the goldens"],
                        doing: "Moving the review drafts onto the host so every client sees the same comments"),
                    jobs: [
                        job("just test //crates/ui-view:", minutes: 4, stop: .stopping),
                        job("cargo build --release", minutes: 1),
                    ],
                    failedServers: [
                        ServerView(name: "claude.ai Google Drive", error: "", needsAuth: true),
                        ServerView(name: "linear-server", error: "connection refused", needsAuth: false),
                    ]),
                children: [
                    helper(53, "payment-tests", .exited, agent: agents[1], exit: .failed("the build failed"), standing: .failed),
                    helper(54, "Check Windows build", .working, reach: .away, state: .hostAway, standing: .away),
                    helper(51, "quiet-heron", .working),
                    // Finished, so it has left the list.
                    helper(55, "Read the pairing spec", .exited, exit: .finished, standing: .over),
                ],
                terminals: [
                    TerminalStills.item("just", command: "just fast", exit: 101),
                    TerminalStills.item("npm", command: "npm run build", exit: 0, id: "a2"),
                ])
        },
        // One command run twice: the agent's, which Stop ends, and the
        // person's, which they end in its terminal.
        cardStory("card.same-command") {
            aCard(
                overview: Overview(tasks: nil, jobs: [watchedTest], failedServers: []),
                children: [helper(51, "quiet-heron", .working)],
                terminals: [TerminalStills.item("just", state: .running, command: "just test //crates/ui-view:")])
        },
        cardStory("card.subagent") {
            aCard(
                git: BranchView(name: "quiet-heron", base: "grand-falcon"),
                changes: ChangeTotals(files: 2, added: 18, removed: 3),
                overview: Overview(tasks: todo(5, cardTasks), jobs: [], failedServers: []),
                parent: card(41, "Paper cuts with apps", on: machine, .working),
                children: [helper(50, "tidy-wren", .working, agent: agents[1])])
        },
        cardStory("card.empty") { aCard(git: BranchView(name: "swift-otter", base: "main")) },
        cardStory("card.base-branch") { aCard(git: BranchView(name: "main", base: nil)) },
        cardStory("card.outside-git") { aCard(git: nil, folder: "/scratch") },
        cardStory("card.elsewhere") { aCard(here: false, changes: ChangeTotals(files: 12, added: 340, removed: 85)) },
        // Outside git on another device: no card until there is a section
        // to show.
        cardStory("card.elsewhere-outside-git") { aCard(git: nil, folder: "/notes", here: false) },
        cardStory("card.elsewhere-section") {
            aCard(
                git: nil, folder: "/notes", here: false,
                children: [helper(50, "tidy-wren", .working, agent: agents[1])])
        },
    ]

    // MARK: - Every way a turn ends

    /// The agent the turn tour plays on, and the one nobody prompted.
    private static var tour: FleetRow {
        row(card(31, "Tour the turns", on: machine, .idle, ago: 30, branch: "turns"),
            .lastSaid("Looking for fixtures nothing reads."))
    }

    private static var quiet: FleetRow {
        row(card(32, "Quiet agent", on: machine, .idle, ago: 5), .lastSaid(""))
    }

    /// The quiet agent half way through a long turn of its own.
    private static var surveying: FleetRow {
        row(card(32, "Quiet agent", on: machine, .working, ago: 50), step("Check every README's links"))
    }

    /// The fleet with the tour's agents on it; `working` names the tour's
    /// running step by its description, as the fleet row words it.
    private static func tourFleet(working: String? = nil, surveying busy: Bool = false) -> FleetContent {
        var head = tour
        if let working {
            head = row(card(31, "Tour the turns", on: machine, .working, ago: 8, branch: "turns"), step(working))
        }
        let heads = [head, busy ? surveying : quiet]
        let atWork = heads.filter { $0.state == .working }
        let rest = heads.filter { $0.state != .working }
        return FleetContent(sections: [
            FleetSection(kind: .live, families: UInt32(rest.count), foldedByDefault: false, rows: rest),
            FleetSection(kind: .working, families: UInt32(atWork.count), foldedByDefault: false, rows: atWork),
            settled,
        ])
    }

    /// The quiet agent's long turn, as the journeys script it: words between
    /// groups of README reads (a crate's name), then the links checked.
    private static let survey: [String] = [
        "> Starting with the journal and the store.", "journal", "store", "wire", "interpret", "settings",
        "> Now the views every client shares.", "ui-state", "ui-view", "ui-runtime", "app-runtime", "app-ffi",
        "> Next, the daemon and what it runs.", "daemon-core", "node", "relay", "supervise", "provider-fakes",
        "> Then the clients.", "tui", "shot", "app-jni", "ios-tools", "browser",
        "> The test harnesses come last.", "testnet", "net-harness", "models", "fixtures", "bench",
        "> And the odds and ends.", "credentials", "telemetry", "platform", "dump", "repro",
        "> Every README is read; checking their links now.",
    ]

    /// The long turn opened while its links are checked: its prompt, its
    /// earlier work folded to one row, then the newest of it as the feed
    /// sends it, from the last read of the clients on. Opened, the earlier
    /// work goes in under the row.
    private static func surveyLive(opened: Bool) -> [Row] {
        let from = opened ? 0 : survey.firstIndex(of: "browser")!
        var rows = [
            prompt("s00", "Read every crate's README and check their links."),
            r("earlier-work:1", .earlierWork(turn: 1, open: opened, loading: false, unreachable: false, failed: false)),
        ]
        var reads: [(id: String, crate: String)] = []
        // The first group the window holds is cut by the earlier work, so
        // it can't say how many it read.
        var cut = !opened
        func flush() {
            guard !reads.isEmpty else { return }
            let placed = run(reads.map(\.id), counts: counts(reads: UInt32(reads.count)), gap: cut)
            cut = false
            rows += reads.map {
                r($0.id, .explore(verb: .read, subject: "crates/\($0.crate)/README.md", state: .succeeded, result: ""),
                  run: placed($0.id))
            }
            reads = []
        }
        for (at, item) in survey.enumerated().dropFirst(from) {
            let id = String(format: "s%02d", at + 1)
            if item.hasPrefix("> ") {
                flush()
                rows.append(prose(id, String(item.dropFirst(2))))
            } else {
                reads.append((id, item))
            }
        }
        flush()
        let check = run(["s38"], counts: counts(commands: 1), live: true)
        rows.append(r(
            "s38", command("scripts/check-links crates/*/README.md", .running, description: "Check every README's links"),
            run: check("s38")))
        return rows
    }

    private static func tourStory(
        _ name: String, working: String? = nil, agent: FleetRow? = nil, surveying busy: Bool = false,
        _ chat: @escaping @MainActor () -> StillChat
    ) -> Story {
        let shown = agent ?? tour
        let fleet = tourFleet(working: working, surveying: busy)
        return Story(name) {
            MainStory(
                MainContent(profiles: [signedIn], fleet: fleet, hosts: paired, thisMac: thisMac),
                place: Place(agent: shown.card.agent), chat: chat())
        }
    }

    private static func prose(_ id: String, _ words: String) -> Row {
        r(id, .prose(text: text(words), streaming: false, workingNote: false))
    }

    private static func prompt(_ id: String, _ words: String) -> Row {
        r(id, .prompt(text: text(words), steered: false))
    }

    /// The steps `ids` as one run, each with where the feed places it while
    /// the run is folded: over, its one line on its newest step; under way,
    /// its newest step under what the rest did (`hidden`).
    private static func run(
        _ ids: [String], counts: RunCounts, live: Bool = false, hidden: RunCounts? = nil, gap: Bool = false
    ) -> (String) -> Stepped {
        { id in
            let at = ids.firstIndex(of: id) ?? 0
            let after = UInt32(ids.count - 1 - at)
            let placement: Placement
            if after != 0 {
                placement = .own
            } else if live {
                placement = hidden.map { .under(counts: $0, clauses: [], open: false) } ?? .own
            } else {
                placement = .folded(counts: counts, clauses: [], kept: false)
            }
            return (
                Run(
                    last: ids[ids.count - 1], steps: UInt32(ids.count), live: live, openBelow: false, gapBelow: gap,
                    recent: after < 2 ? after : nil),
                placement
            )
        }
    }

    private static func counts(commands: UInt32 = 0, reads: UInt32 = 0, searches: UInt32 = 0) -> RunCounts {
        RunCounts(
            commands: commands, edits: 0, reads: reads, searches: searches, lists: 0, fetches: 0, subagents: 0,
            other: 0, denied: 0)
    }

    private static let storeTests = (1...48).map { String(format: "test sqlite::case_%02d ... ok", $0) }

    /// The tour's turns, each folded to its opener, its line and its answer.
    private static let tourTurns: [[Row]] = [
        [prompt("t10", "How does the journal rotate its files?"), line(1, ms: 41_000),
         prose("t17", "The journal rotates when a file passes 64 MB: the writer syncs it, moves on to the next sequence number and opens a fresh file. Readers follow the sequence, so nothing is lost across a rotation.")],
        [prompt("t20", "Run the store's checks."), line(2, ms: 58_000),
         prose("t25", "The store's 48 tests pass, the lint is clean and the working tree has no changes.")],
        [prompt("t30", "Draft the release notes for 0.11."),
         prompt("t32", "Mention the store reset too."), line(3, ms: 36_000),
         prose("t34", "Drafted the notes: folded turns, paging by entries, and the store reset each get a paragraph.")],
        [prompt("t40", "Soak the relay for an hour."), line(4, .stopped, ms: 12_000)],
        [prompt("t50", "Publish the notes."), line(5, .failed, ms: 1_000, closing: "Invalid API key · Please run /login")],
        [prompt("t60", "Start the nightly build in the background."), line(6, ms: 3_000),
         prose("t62", "The nightly build is running in the background; I'll say when it finishes.")],
        // The row opens to what Claude's notification said, its summary, as
        // the fake Claude the phone journeys run says it.
        [r("t70", .task(
            description: "Run the nightly build", state: .succeeded,
            result: "Background command \"Run the nightly build\" completed (exit code 0)", exitCode: 0)),
         line(7, ms: 2_000, work: false), prose("t71", "The nightly build finished: all 214 tests passed.")],
        [prompt("t80", "Tidy the stale fixtures."),
         line(8, .exited, ms: 4_000),
         r("t81", .prose(text: text("Looking for fixtures nothing reads."), streaming: false, workingNote: false),
           closing: TurnClosing(words: "Claude exited: exit code 1", failed: false))],
    ]

    /// Each turn's work, drawn under its line when it is opened.
    private static let tourWork: [UInt64: [Row]] = {
        let reads = run(["t12", "t13"], counts: counts(reads: 1, searches: 1))
        let writer = run(["t15"], counts: counts(reads: 1))
        let checks = run(["t21", "t22", "t23"], counts: counts(commands: 3))
        return [
            1: [
                prose("t11", "I'll start at the journal crate's entry point."),
                r("t12", .explore(verb: .read, subject: "crates/journal/src/lib.rs", state: .succeeded, result: ""),
                  run: reads("t12")),
                r("t13", .explore(verb: .search, subject: "ROTATE_AT", state: .succeeded, result: ""),
                  run: reads("t13")),
                prose("t14", "Rotation lives in the writer; reading that next."),
                r("t15", .explore(verb: .read, subject: "crates/journal/src/writer.rs", state: .succeeded, result: ""),
                  run: writer("t15")),
            ],
            2: [
                r("t21", command("cargo test -p store", .succeeded, output: Array(storeTests.suffix(3)) + ["", "test result: ok. 48 passed; 0 failed; 0 ignored"], lines: 52, ms: 300, description: "Run the store's tests"),
                  run: checks("t21")),
                r("t22", command("cargo clippy -p store -- -D warnings", .succeeded, output: ["    Checking store v0.11.0", "    Finished `dev` profile in 4.2s"], ms: 4_200, description: "Lint the store crate"),
                  run: checks("t22")),
                r("t23", command("git status --short", .succeeded, ms: 40, description: "Check the working tree"),
                  run: checks("t23")),
            ],
            3: [
                prose("t31", "Reading what changed since 0.10.2."),
                r("t33", command("git log --oneline v0.10.2..HEAD", .succeeded, output: ["9f1c2ab Fold finished turns on every client", "3b7d0e4 Page chats by outline entries", "51aa6c9 Reset every store"], ms: 900, description: "List the changes since 0.10.2")),
            ],
            6: [
                r("t61", .background(command: "scripts/nightly", description: "Run the nightly build", running: false, durationMs: nil)),
            ],
            8: [
                r("t82", .explore(verb: .search, subject: "recorded_old_prompt", state: .succeeded, result: "")),
            ],
        ]
    }()

    /// The tour's first `count` turns.
    private static func tourRows(_ count: Int) -> [Row] { tourTurns.prefix(count).flatMap { $0 } }

    /// The checks' turn while its lint runs: the run's newest step by its
    /// description, under what the step before it did.
    private static let tourLive: [Row] = {
        let checks = run(["t21", "t22"], counts: counts(commands: 2), live: true, hidden: counts(commands: 1))
        return tourRows(1) + [
            prompt("t20", "Run the store's checks."),
            r("t21", command("cargo test -p store", .succeeded, ms: 300, description: "Run the store's tests"),
              run: checks("t21")),
            r("t22", command("cargo clippy -p store -- -D warnings", .running, description: "Lint the store crate"),
              run: checks("t22")),
        ]
    }()

    private static func tourFrame(_ phase: PhaseView, activity: ActivityKind? = nil) -> ChatFrame {
        frame(tour.card, phase, activity: activity)
    }

    private static let turns = [
        tourStory("chat.turns-folded") {
            StillChat(rows: tourRows(8), work: tourWork, frame: tourFrame(.idle))
        },
        tourStory("chat.turns-turn-opened") {
            StillChat(rows: tourRows(2), work: tourWork, openTurns: [1], frame: tourFrame(.idle))
        },
        tourStory("chat.turns-run-opened") {
            StillChat(
                rows: tourRows(2), work: tourWork, openTurns: [2], openRuns: ["t23"], opened: ["t21"],
                frame: tourFrame(.idle))
        },
        tourStory("chat.turns-live-run", working: "Lint the store crate") {
            StillChat(rows: tourLive, frame: tourFrame(.working, activity: .running(key: "t22")))
        },
        tourStory("chat.turns-steer") {
            StillChat(rows: tourRows(3), work: tourWork, frame: tourFrame(.idle))
        },
        tourStory("chat.turns-stopped") {
            StillChat(rows: tourRows(4), work: tourWork, frame: tourFrame(.idle))
        },
        tourStory("chat.turns-failed") {
            StillChat(rows: tourRows(5), work: tourWork, frame: tourFrame(.idle))
        },
        tourStory("chat.turns-background-running") {
            StillChat(
                rows: tourRows(6), work: tourWork, frame: tourFrame(.idle, activity: .background(jobs: 1)),
                backgroundJobs: 1)
        },
        tourStory("chat.turns-background-turn") {
            StillChat(rows: tourRows(7), work: tourWork, frame: tourFrame(.idle))
        },
        tourStory("chat.turns-empty", agent: quiet) {
            StillChat(rows: [], frame: frame(quiet.card, .idle))
        },
        tourStory("chat.turns-live-mid-way", agent: surveying, surveying: true) {
            StillChat(
                rows: surveyLive(opened: false), frame: frame(surveying.card, .working, activity: .running(key: "s38")))
        },
        tourStory("chat.turns-earlier-opened", agent: surveying, surveying: true) {
            StillChat(
                rows: surveyLive(opened: true), openTurns: [1],
                frame: frame(surveying.card, .working, activity: .running(key: "s38")))
        },
        tourStory("chat.turns-fleet-row-command", working: "Lint the store crate") {
            StillChat(rows: tourLive, frame: tourFrame(.working, activity: .running(key: "t22")))
        },
    ]

    // MARK: - The agent's review

    /// The relay flake's chat with its review open in the tool window.
    private static func reviewStory(
        _ name: String, rows: [Row] = conversationRows, chip: ReviewChip? = nil,
        _ page: @escaping @MainActor @Sendable () -> StillReviewPage
    ) -> Story {
        Story(name) {
            MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: Place(agent: flaky.card.agent, tool: .review),
                chat: {
                    let chat = StillChat(
                        rows: rows, frame: frame(flaky.card, .idle, chip: chip),
                        changes: ChangeTotals(files: 3, added: 18, removed: 6), settings: claude)
                    chat.page = page()
                    chat.reviewChip = chip
                    return chat
                }())
        }
    }

    private static let snapshot = "5e1d0c94b2a7"
    private static let base = "a41f2b7e9013"
    private static let lastRound = "c03b9e2d17f4"
    private static let test = "crates/relay/tests/reconnect.rs"
    private static let link = "crates/relay/src/link.rs"

    /// The relay flake's fix on a first look, everything against main: the
    /// lock file folded, the link's new call, and the test's edit with a
    /// draft on the line that waits for the link to settle.
    private static func firstLook(banners: [ReviewBanner] = []) -> ReviewPage {
        ReviewPage(
            header: header(view: .all, files: 3, added: 18, removed: 6, drafts: 1, sent: 0),
            banners: banners,
            rows: [
                fileHead("Cargo.lock", added: 12, removed: 4, flags: [.lockfile], folded: true),
                fileHead(link, added: 3, removed: 0),
                hunkHead(link, old: 120, new: 120, against: base, scope: ["impl Link"]),
                kept(link, 120, 120, "    /// Resolves once the relay acknowledged the hello."),
                put(link, 121, "    pub async fn settled(&self) {"),
                put(link, 122, "        self.hello.wait().await"),
                put(link, 123, "    }"),
                gap(link, "end", hidden: nil, down: (124, 143, nil)),
                fileHead(test, added: 3, removed: 2, comments: 1),
                gap(test, "top", hidden: 37, up: (36, 37, "async fn reconnect_after_cut")),
                hunkHead(test, old: 38, new: 38, against: base, scope: ["async fn reconnect_after_cut"]),
                kept(test, 38, 38, "    let relay = Relay::start().await;"),
                kept(test, 39, 39, "    let link = relay.dial(&host).await?;"),
                cut(test, 40, "    // Give the hello time to land.", changed: ["Give the hello time to land."]),
                cut(test, 41, "    tokio::time::sleep(Duration::from_millis(50)).await;"),
                put(test, 40, "    // Cut only once the relay has acknowledged the hello:",
                    changed: ["Cut only once the relay has acknowledged the hello:"]),
                put(test, 41, "    // a slow runner otherwise races the first handshake."),
                put(test, 42, "    link.settled().await;", commented: true),
                comment(
                    "draft-settled", test,
                    "Is there a timeout on settled()? A link that never settles would hang the test.",
                    .draft, .lines(start: 42, end: 42)),
                kept(test, 42, 43, "    relay.cut(&link);"),
                kept(test, 43, 44, ""),
                kept(test, 44, 45, "    let back = link.reconnected().await?;"),
                gap(test, "end", hidden: nil, down: (46, 65, "async fn reconnect_after_cut")),
            ],
            empty: nil,
            toFetch: [],
            opening: false)
    }

    /// The row the second comment on the first look is being written under:
    /// the test's line after the reconnect.
    private static var firstLookWriting: Int {
        firstLook().rows.firstIndex { $0.key == "l/\(test)/44/45" } ?? 0
    }

    /// The next look, after one round: since the last review the agent put
    /// a timeout round the wait, so the comment sent on that line is
    /// outdated and folded, the one sent on the dial sits with its code as
    /// it was, its code nearby changed, and a new draft is on the new line.
    private static let sinceLast = ReviewPage(
        header: header(
            view: .sinceLast, files: 1, added: 1, removed: 1, drafts: 1, sent: 2, rounds: 1, sinceFiles: 1),
        banners: [],
        rows: [
            fileHead(test, added: 1, removed: 1, changedSinceLast: true, comments: 3),
            comment(
                "sent-settled", test,
                "Is there a timeout on settled()? A link that never settles would hang the test.",
                .sent(round: 1), .outdated, scope: ["async fn reconnect_after_cut"],
                snippet: [
                    line(test, .added, "    // a slow runner otherwise races the first handshake.", new: 41),
                    line(test, .added, "    link.settled().await;", new: 42),
                ],
                folded: true),
            gap(test, "top", hidden: 40, up: (21, 40, nil)),
            comment(
                "sent-dial", test, "Name the host in the dial, so a failure says which one it was.",
                .sent(round: 1), .lines(start: 39, end: 39), changedNear: true,
                scope: ["async fn reconnect_after_cut"],
                snippet: [
                    line(test, .context, "async fn reconnect_after_cut() -> Result<()> {", old: 37, new: 37),
                    line(test, .context, "    let relay = Relay::start().await;", old: 38, new: 38),
                    line(test, .context, "    let link = relay.dial(&host).await?;", old: 39, new: 39),
                ]),
            hunkHead(test, old: 41, new: 41, against: lastRound, scope: ["async fn reconnect_after_cut"]),
            kept(test, 41, 41, "    // a slow runner otherwise races the first handshake."),
            cut(test, 42, "    link.settled().await;", changed: ["link.settled()"]),
            put(test, 42, "    timeout(SETTLE, link.settled()).await??;",
                changed: ["timeout(SETTLE, link.settled())", "??"], commented: true),
            comment(
                "draft-timeout", test, "Good. Say in a comment what SETTLE is sized for.", .draft,
                .lines(start: 42, end: 42)),
            kept(test, 43, 43, "    relay.cut(&link);"),
            kept(test, 44, 44, ""),
            kept(test, 45, 45, "    let back = link.reconnected().await?;"),
            gap(test, "end", hidden: nil, down: (46, 65, "async fn reconnect_after_cut")),
        ],
        empty: nil,
        toFetch: [],
        opening: false)

    /// The first round as its chip in the chat opens it: its whole diff,
    /// from main to the round's snapshot, with the two comments it sent on
    /// the lines they were written on.
    private static let sentRound = ReviewPage(
        header: header(
            view: .all, files: 3, added: 18, removed: 6, drafts: 0, sent: 2, at: lastRound),
        banners: [],
        rows: [
            fileHead("Cargo.lock", added: 12, removed: 4, flags: [.lockfile], folded: true),
            fileHead(link, added: 3, removed: 0),
            hunkHead(link, old: 120, new: 120, against: base, scope: ["impl Link"]),
            kept(link, 120, 120, "    /// Resolves once the relay acknowledged the hello."),
            put(link, 121, "    pub async fn settled(&self) {"),
            put(link, 122, "        self.hello.wait().await"),
            put(link, 123, "    }"),
            fileHead(test, added: 3, removed: 2, comments: 2),
            hunkHead(test, old: 38, new: 38, against: base, scope: ["async fn reconnect_after_cut"]),
            kept(test, 38, 38, "    let relay = Relay::start().await;"),
            kept(test, 39, 39, "    let link = relay.dial(&host).await?;", commented: true),
            comment(
                "sent-dial", test, "Name the host in the dial, so a failure says which one it was.",
                .sent(round: 1), .lines(start: 39, end: 39), scope: ["async fn reconnect_after_cut"]),
            cut(test, 40, "    // Give the hello time to land.", changed: ["Give the hello time to land."]),
            cut(test, 41, "    tokio::time::sleep(Duration::from_millis(50)).await;"),
            put(test, 40, "    // Cut only once the relay has acknowledged the hello:",
                changed: ["Cut only once the relay has acknowledged the hello:"]),
            put(test, 41, "    // a slow runner otherwise races the first handshake."),
            put(test, 42, "    link.settled().await;", commented: true),
            comment(
                "sent-settled", test,
                "Is there a timeout on settled()? A link that never settles would hang the test.",
                .sent(round: 1), .lines(start: 42, end: 42), scope: ["async fn reconnect_after_cut"]),
            kept(test, 42, 43, "    relay.cut(&link);"),
            kept(test, 43, 44, ""),
            kept(test, 44, 45, "    let back = link.reconnected().await?;"),
        ],
        empty: nil,
        toFetch: [],
        opening: false)

    /// A review with nothing changed and no comments.
    private static let nothingToReview = ReviewPage(
        header: header(view: .all, files: 0, added: 0, removed: 0, drafts: 0, sent: 0, allFiles: 0),
        banners: [],
        rows: [],
        empty: .nothing,
        toFetch: [],
        opening: false)

    /// The page for an agent whose computer runs no reviews: what the
    /// runtime hands over once the host answers that it offers none.
    private static let notOffered = ReviewPage(
        header: nil,
        banners: [.notOffered],
        rows: [],
        empty: nil,
        toFetch: [],
        opening: false)

    private static func header(
        view: ReviewView, files: UInt32, added: UInt32, removed: UInt32, drafts: UInt32, sent: UInt32,
        rounds: UInt32 = 0, allFiles: UInt32 = 3, sinceFiles: UInt32 = 0, at: String = snapshot
    ) -> ReviewHeader {
        ReviewHeader(
            baseBranch: "main", baseCommit: base, snapshot: at, view: view,
            comparedWith: view == .all ? base : lastRound, comparedBase: view == .all ? "" : base,
            views: [ReviewViewTab(view: .all, files: allFiles)]
                + (rounds > 0 ? [ReviewViewTab(view: .sinceLast, files: sinceFiles)] : []),
            rounds: rounds, files: files, added: added, removed: removed, drafts: drafts, sent: sent,
            discardDrafts: drafts > 0, startOver: true)
    }

    /// The chat after the first round went: the person's review sent with
    /// a word, and the agent's answer.
    private static let reviewedRows: [Row] = conversationRows + [
        r("r10", .prompt(
            text: [
                .fixture("Two things on the test."),
                .attachment(.sentReview(
                    comments: 2,
                    review: SentReviewRef(
                        reviewId: Array("review".utf8), round: 1, inputId: Array("r10".utf8)),
                    text: sentText)),
            ],
            steered: false)),
        r("r11", .prose(text: text("""
            Both done: the dial names its host in the error, and the wait for the link to settle is \
            bounded by `SETTLE`, so a link that never settles fails the test instead of hanging it.
            """), streaming: false, workingNote: false)),
    ]

    /// What the agent read for the first round.
    private static let sentText = """
        2 comments from a review of your changes.

        ## crates/relay/tests/reconnect.rs, line 39, in async fn reconnect_after_cut

        ```diff
         async fn reconnect_after_cut() -> Result<()> {
             let relay = Relay::start().await;
             let link = relay.dial(&host).await?;
        ```

        Name the host in the dial, so a failure says which one it was.

        ## crates/relay/tests/reconnect.rs, line 42, in async fn reconnect_after_cut

        ```diff
        +    // a slow runner otherwise races the first handshake.
        +    link.settled().await;
        ```

        Is there a timeout on settled()? A link that never settles would hang the test.

        ---
        Line numbers are those of snapshot \(lastRound), a commit of the working tree taken for this \
        review and kept outside the repository, so the files may have changed since. Paths are \
        relative to the repository's top, ~/src/amux. To see what has changed since the snapshot, \
        untracked files included, run this; it writes nothing, and after the diff it lists the files \
        made since the snapshot:

        ```sh
        GIT_INDEX_FILE=~/.amux/agents/flaky/review/index GIT_ALTERNATE_OBJECT_DIRECTORIES=~/.amux/agents/flaky/review/objects git -C ~/src/amux diff \(lastRound) && GIT_INDEX_FILE=~/.amux/agents/flaky/review/index git -C ~/src/amux ls-files --others --exclude-standard
        ```
        """

    private static func fileHead(
        _ path: String, added: UInt32, removed: UInt32, flags: [ReviewFileFlag] = [], folded: Bool = false,
        changedSinceLast: Bool = false, comments: UInt32 = 0, status: FileStatus = .modified
    ) -> ReviewRow {
        ReviewRow(
            key: "f/\(path)",
            of: .file(ReviewFileHead(
                path: path,
                oldPath: nil,
                status: status,
                added: added,
                removed: removed,
                binary: false,
                language: path.hasSuffix(".rs") ? "rust" : "",
                flags: flags,
                folded: folded,
                changedSinceLast: changedSinceLast,
                inChange: true,
                comments: comments,
                outline: [])))
    }

    private static func hunkHead(_ path: String, old: UInt32, new: UInt32, against: String, scope: [String]) -> ReviewRow {
        ReviewRow(
            key: "h/\(path)/\(old)/\(new)",
            of: .hunk(ReviewHunkHead(path: path, oldCommit: against, oldStart: old, newStart: new, scope: scope)))
    }

    /// Lines of the snapshot not shown: `down` and `up` load from the code
    /// above and below, each its first and last line and the definition
    /// whose edge it reaches.
    private static func gap(
        _ path: String, _ at: String, hidden: UInt32?, down: (UInt32, UInt32, String?)? = nil,
        up: (UInt32, UInt32, String?)? = nil
    ) -> ReviewRow {
        let ask = { (lines: (UInt32, UInt32, String?)) in
            ReviewContextAsk(path: path, commit: snapshot, start: lines.0, end: lines.1, definition: lines.2)
        }
        return ReviewRow(
            key: "g/\(path)/\(at)",
            of: .gap(ReviewGap(path: path, hidden: hidden, up: up.map(ask), down: down.map(ask), loading: false)))
    }

    private static func comment(
        _ id: String, _ path: String, _ words: String, _ state: ReviewCommentState, _ at: ReviewCommentAt,
        changedNear: Bool = false, scope: [String] = [], snippet: [ReviewCodeLine] = [], folded: Bool = false
    ) -> ReviewRow {
        ReviewRow(
            key: "c/\(id)",
            of: .comment(ReviewCommentRow(
                id: Array(id.utf8), path: path, text: words, state: state, at: at, changedNear: changedNear,
                scope: scope, snippet: snippet, folded: folded)))
    }

    private static func kept(
        _ path: String, _ old: UInt32, _ new: UInt32, _ code: String, commented: Bool = false
    ) -> ReviewRow {
        ReviewRow(
            key: "l/\(path)/\(old)/\(new)",
            of: .line(line(path, .context, code, old: old, new: new, commented: commented)))
    }

    private static func put(
        _ path: String, _ new: UInt32, _ code: String, changed: [String] = [], commented: Bool = false
    ) -> ReviewRow {
        ReviewRow(
            key: "l/\(path)/+\(new)",
            of: .line(line(path, .added, code, new: new, changed: changed, commented: commented)))
    }

    private static func cut(_ path: String, _ old: UInt32, _ code: String, changed: [String] = []) -> ReviewRow {
        ReviewRow(key: "l/\(path)/-\(old)", of: .line(line(path, .removed, code, old: old, changed: changed)))
    }

    private static func line(
        _ path: String, _ kind: LineKind, _ code: String, old: UInt32? = nil, new: UInt32? = nil,
        changed: [String] = [], commented: Bool = false
    ) -> ReviewCodeLine {
        ReviewCodeLine(
            path: path,
            kind: kind,
            oldLine: old,
            newLine: new,
            text: code,
            runs: rust(code, changed: changed),
            commented: commented,
            extra: false)
    }

    private static let keywords: Set<String> = [
        "as", "async", "await", "fn", "for", "if", "impl", "in", "let", "match", "mut", "pub", "return",
        "struct", "use",
    ]

    /// Rust as the host's highlighter would colour it, near enough for a
    /// story; the stretches in `changed` marked as the words that differ.
    private static func rust(_ code: String, changed: [String]) -> [ReviewRun] {
        let chars = Array(code)
        var kinds = [TokenKind](repeating: .plain, count: chars.count)
        var at = 0
        while at < chars.count {
            let c = chars[at]
            if c == "/", at + 1 < chars.count, chars[at + 1] == "/" {
                for i in at..<chars.count { kinds[i] = .comment }
                break
            } else if c == "\"" {
                var end = at + 1
                while end < chars.count, chars[end] != "\"" { end += 1 }
                for i in at...min(end, chars.count - 1) { kinds[i] = .string }
                at = end + 1
            } else if c.isLetter || c == "_" {
                var end = at
                while end < chars.count, chars[end].isLetter || chars[end].isNumber || chars[end] == "_" { end += 1 }
                let word = String(chars[at..<end])
                let kind: TokenKind =
                    keywords.contains(word)
                    ? .keyword
                    : word == "self"
                    ? .receiver
                    : (end < chars.count && (chars[end] == "(" || chars[end] == "!"))
                        ? .function
                        : c.isUppercase
                            ? .type
                            : end + 1 < chars.count && chars[end] == ":" && chars[end + 1] == ":"
                            ? .module
                            : (at > 0 && chars[at - 1] == ".")
                                || (end < chars.count && chars[end] == ":") ? .property : .variable
                for i in at..<end { kinds[i] = kind }
                at = end
            } else if c.isNumber {
                kinds[at] = .number
                at += 1
            } else {
                if "&=?!+-*<>|".contains(c) {
                    kinds[at] = .operator
                } else if c != " " {
                    kinds[at] = .punctuation
                }
                at += 1
            }
        }
        var marked = [Bool](repeating: false, count: chars.count)
        for stretch in changed {
            guard let range = code.range(of: stretch) else { continue }
            let start = code.distance(from: code.startIndex, to: range.lowerBound)
            for i in start..<(start + stretch.count) { marked[i] = true }
        }
        var runs: [ReviewRun] = []
        for (index, char) in chars.enumerated() {
            let byteLen = UInt32(char.utf8.count)
            if let last = runs.last, last.kind == kinds[index], last.changed == marked[index] {
                runs[runs.count - 1].len += byteLen
            } else {
                runs.append(ReviewRun(len: byteLen, kind: kinds[index], changed: marked[index]))
            }
        }
        return runs
    }

    // MARK: - A file

    /// The chat with the file its step changed open on the line it changed.
    @MainActor private static func readingAFile() -> StillChat {
        let chat = StillChat(
            rows: conversationRows, work: [1: conversationWork], openTurns: [1], frame: frame(flaky.card, .idle),
            changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude)
        let path = "crates/relay/tests/reconnect.rs"
        let text = """
            use std::time::Duration;

            use relay::{Link, Relay};

            /// A dropped link comes back within the backoff's first step, so a
            /// person who closed their laptop finds their agents where they were.
            #[tokio::test(start_paused = true)]
            async fn a_dropped_link_reconnects() {
                let relay = Relay::start().await;
                let mut link = Link::dial(relay.address()).await.unwrap();
                relay.drop_links().await;
                tokio::time::advance(Duration::from_secs(1)).await;
                link.until_open().await;
                assert_eq!(relay.links().await, 1);
            }

            """
        chat.hostFiles[path] = FilePage(
            path: home("/src/amux/\(path)"), name: "reconnect.rs", size: UInt64(text.utf8.count), cut: false,
            body: .text(text: text))
        chat.open(file: FileLink(path: path, line: 12))
        return chat
    }

    // MARK: - Browser tabs

    /// The chat with a browser tab open beside it on `page`.
    private static func browserStory(_ name: String, page: @escaping @MainActor @Sendable () -> PreviewPage) -> Story {
        Story(name) {
            let id = UUID(uuidString: "00000000-0000-0000-0000-00000000b0b0")!
            return MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: Place(agent: flaky.card.agent, tool: .browser(id)), chat: browsing(), pages: [id: page()], previewDevice: StillPreviews.device)
        }
    }

    /// The chat with the tool window open on `tabs`, the last showing.
    private static func toolsStory(
        _ name: String, tabs: [Tool], pages: [UUID] = [], previews: Bool = true
    ) -> Story {
        Story(name) {
            MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: {
                    var place = Place(agent: flaky.card.agent)
                    place.toolsOpen = true
                    for tab in tabs { place.show(tab) }
                    return place
                }(), chat: browsing(),
                terminal: previews ? StillTerminal(TerminalStills.running) : nil,
                pages: Dictionary(uniqueKeysWithValues: pages.map { ($0, StillPreviews.page("/")) }),
                previewDevice: previews ? StillPreviews.device : nil)
        }
    }

    /// More browser tabs than the strip has room for.
    private static let crowd = (1...9).map { UUID(uuidString: "00000000-0000-0000-0000-00000000000\($0)")! }

    /// The conversation a browser tab opens beside.
    @MainActor private static func browsing() -> StillChat {
        StillChat(
            rows: conversationRows, work: [1: conversationWork], openTurns: [1], frame: frame(flaky.card, .idle),
            changes: ChangeTotals(files: 1, added: 3, removed: 2), settings: claude)
    }

    // MARK: - Settings

    private static let pinnedFolders = [home("/src/amux"), home("/src/website")]

    private static let machineSettings = MachineSettings(
        hostName: machine,
        startAtLogin: true,
        keepAwake: true,
        telemetry: true,
        autoReports: false,
        repositories: pinnedFolders,
        experiments: [
            ExperimentView(
                name: "workspaces", version: "workspaces/1",
                description: "Run each agent in a workspace that amux makes, starts and stops with its agents.",
                enabled: true, applying: false),
            ExperimentView(
                name: "suspension", version: "suspension/1",
                description: "Suspend idle agents and resume them when a message arrives.",
                enabled: false, applying: false),
        ])

    /// On nightly builds, which keep usage counts and reports on.
    private static var nightlySettings: MachineSettings {
        var settings = machineSettings
        settings.autoReports = true
        settings.nightly = true
        return settings
    }

    /// Suspension just switched on, while amux restarts to run it.
    private static var applyingSettings: MachineSettings {
        var settings = machineSettings
        settings.experiments[1].enabled = true
        settings.experiments[1].applying = true
        return settings
    }

    /// A chat with the workspace's terminal beside it.
    private static func terminalStory(
        _ name: String, _ delta: TerminalDelta?, problem: String? = nil, rows: [Row]? = nil
    ) -> Story {
        Story(name) {
            MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: {
                    var place = Place(agent: flaky.card.agent)
                    place.show(.terminal(storyTerminal))
                    return place
                }(),
                chat: StillChat(
                    rows: rows ?? conversationRows, work: rows == nil ? [1: conversationWork] : [:], openTurns: [1],
                    frame: frame(flaky.card, .idle), settings: claude),
                terminal: StillTerminal(delta, problem: problem))
        }
    }

    private static let reviews = [
        reviewStory("review.page", chip: ReviewChip(comments: 1, moved: false)) {
            // A second comment being written under the draft's lines.
            StillReviewPage(
                page: firstLook(), selected: firstLookWriting...firstLookWriting,
                words: "Assert the reconnect lands within the backoff's first step, too.")
        },
        reviewStory("review.since-last", rows: reviewedRows, chip: ReviewChip(comments: 1, moved: false)) {
            StillReviewPage(page: sinceLast)
        },
        reviewStory("review.drafts-stale", chip: ReviewChip(comments: 1, moved: true)) {
            StillReviewPage(page: firstLook(banners: [.changedSinceYouStarted]))
        },
        reviewStory("review.empty") { StillReviewPage(page: nothingToReview) },
        // A host with no reviews: the page says so, with nothing of the
        // review to draw.
        reviewStory("review.not-offered") { StillReviewPage(page: notOffered) },
        Story("review.round", window: .sheet) {
            ReviewRoundSheet(
                round: 1, text: sentText, page: sentRound, read: { sentRound }, openReview: {}, close: {})
        },
        Story("file.page") {
            MainStory(
                MainContent(profiles: [signedIn], fleet: busy, hosts: paired, thisMac: thisMac),
                place: Place(agent: flaky.card.agent, tool: .file), chat: readingAFile())
        },
    ]

    // MARK: - The review's files

    private static let session = "crates/relay/src/session.rs"

    /// A review long enough to want its list of files: one the page folds,
    /// one deleted, one new, one commented on, in five folders.
    private static var eightFiles: ReviewPage {
        let unsettled = "crates/relay/src/sleep.rs"
        let settled = "crates/relay/tests/settled.rs"
        let protocolPage = "docs/PROTOCOL.md"
        let testing = "docs/TESTING.md"
        return ReviewPage(
            header: header(view: .all, files: 8, added: 150, removed: 67, drafts: 1, sent: 0, allFiles: 8),
            banners: [],
            rows: [
                fileHead("Cargo.lock", added: 12, removed: 4, flags: [.lockfile], folded: true),
                fileHead(link, added: 31, removed: 0),
                hunkHead(link, old: 119, new: 119, against: base, scope: ["impl Link"]),
                kept(link, 119, 119, ""),
                kept(link, 120, 120, "    /// Resolves once the relay acknowledged the hello."),
                put(link, 121, "    pub async fn settled(&self) {"),
                put(link, 122, "        self.hello.wait().await"),
                put(link, 123, "    }"),
                put(link, 124, ""),
                put(link, 125, "    /// Whether the hello has been acknowledged, without waiting."),
                put(link, 126, "    pub fn is_settled(&self) -> bool {"),
                put(link, 127, "        self.hello.is_set()"),
                put(link, 128, "    }"),
                kept(link, 121, 129, "}"),
                fileHead(session, added: 22, removed: 9),
                hunkHead(session, old: 64, new: 64, against: base, scope: ["async fn open"]),
                kept(session, 64, 64, "    let link = relay.dial(&host).await?;"),
                cut(session, 65, "    tokio::time::sleep(SETTLE).await;"),
                put(session, 65, "    link.settled().await;"),
                kept(session, 66, 66, "    let session = Session::over(link);"),
                kept(session, 67, 67, "    Ok(session)"),
                kept(session, 68, 68, "}"),
                fileHead(unsettled, added: 0, removed: 46, folded: true, status: .deleted),
                fileHead(test, added: 14, removed: 6, comments: 1),
                hunkHead(test, old: 38, new: 38, against: base, scope: ["async fn reconnect_after_cut"]),
                kept(test, 38, 38, "    let relay = Relay::start().await;"),
                kept(test, 39, 39, "    let link = relay.dial(&host).await?;"),
                cut(test, 40, "    // Give the hello time to land."),
                cut(test, 41, "    tokio::time::sleep(Duration::from_millis(50)).await;"),
                put(test, 40, "    link.settled().await;"),
                kept(test, 42, 41, "    relay.cut(&link);"),
                kept(test, 43, 42, "    let back = link.reconnected().await?;"),
                fileHead(settled, added: 58, removed: 0, status: .added),
                hunkHead(settled, old: 0, new: 1, against: base, scope: []),
                put(settled, 1, "use relay::Link;"),
                put(settled, 2, ""),
                put(settled, 3, "#[tokio::test]"),
                put(settled, 4, "async fn settles_once_acknowledged() {"),
                fileHead(protocolPage, added: 9, removed: 2),
                hunkHead(protocolPage, old: 88, new: 88, against: base, scope: []),
                put(protocolPage, 88, "A link is settled once the relay acknowledged its hello."),
                fileHead(testing, added: 4, removed: 0),
                hunkHead(testing, old: 12, new: 12, against: base, scope: []),
                put(testing, 12, "Wait on `settled()`, never on a sleep."),
            ],
            empty: nil,
            toFetch: [],
            opening: false)
    }

    /// The eight files' review beside the chat, or with the window to
    /// itself.
    private static func fileListStory(
        _ name: String, wide: Bool, waiting: Bool = false, remembering: [String: Any] = [:], press: CGPoint? = nil,
        _ page: @escaping @MainActor @Sendable () -> ReviewPage = { eightFiles }
    ) -> Story {
        Story(name, size: MainWindowSize.first, press: press, remembering: remembering) {
            MainStory(
                builders(waiting ? card(40, "Mac app UI improvements", on: machine, .needsYou, branch: "grand-falcon") : nil),
                place: {
                    var place = Place(agent: builder.card.agent, sidebar: wide, tool: .review)
                    place.show(.terminal(storyTerminal))
                    place.select(.review)
                    place.toolsWide = wide
                    return place
                }(),
                chat: {
                    let chat = StillChat(rows: cardRows, frame: frame(builder.card, .idle), settings: claude)
                    chat.page = StillReviewPage(page: page())
                    return chat
                }(),
                terminal: StillTerminal(TerminalStills.running), previewDevice: StillPreviews.device)
        }
    }

    private static let fileLists = [
        fileListStory("review.files", wide: true),
        fileListStory("review.files-hidden", wide: true, remembering: ["reviewFileColumn": false]),
        fileListStory("review.files-floating", wide: false, press: CGPoint(x: 1198, y: 70)),
    ]

    private static let wideTools = [
        fileListStory("tools.wide-needs-you", wide: true, waiting: true),
    ]

    private static let tools = [
        browserStory("browser.page") { StillPreviews.page("/") },
        browserStory("browser.file") { StillPreviews.file() },
        browserStory("browser.notice") { StillPreviews.page("/orders") },
        browserStory("browser.nothing-listening") { StillPreviews.page("/", problem: StillPreviews.problem(.nothingListening)) },
        browserStory("browser.unreachable") { StillPreviews.page("/", problem: StillPreviews.problem(.unreachable)) },
        browserStory("browser.plan-lapsed") { StillPreviews.page("/", problem: StillPreviews.problem(.planLapsed)) },
        browserStory("browser.tunnels-off") { StillPreviews.page("/", problem: StillPreviews.problem(.tunnelsOff)) },
        browserStory("browser.not-the-device") { StillPreviews.page("/", problem: StillPreviews.problem(.notTheDevice)) },
        browserStory("browser.failed") { StillPreviews.page("/", problem: StillPreviews.problem(.failed)) },
        browserStory("browser.blank") { StillPreviews.blank() },
        toolsStory("tools.page", tabs: []),
        toolsStory("tools.page-no-browser", tabs: [], previews: false),
        toolsStory("tools.new-tab", tabs: [.review, .newTab]),
        toolsStory("tools.tabs-crowded", tabs: [.review] + crowd.map { .browser($0) }, pages: crowd),
    ]

    private static let terminals = [
        terminalStory("terminal.idle", TerminalStills.idle),
        terminalStory("terminal.running", TerminalStills.running),
        terminalStory("terminal.failed", TerminalStills.failed),
        // The command sent into the chat, and what the agent made of it.
        terminalStory(
            "terminal.sent", TerminalStills.failed,
            rows: [
                r("r1", .prompt(
                    text: [said("Why does this fail?"), .attachment(.terminal(TerminalStills.card))], steered: false)),
                r("r2", .prose(
                    text: text("The view acknowledges a frame before it has drawn it, so one more arrives than it has lines."),
                    streaming: false, workingNote: false)),
            ]),
        terminalStory("terminal.exited", TerminalStills.exited),
        terminalStory("terminal.sized-elsewhere", TerminalStills.sizedForPhone),
        terminalStory("terminal.reconnecting", TerminalStills.reconnecting),
        terminalStory("terminal.full-screen", TerminalStills.tui),
        terminalStory("terminal.powerline", TerminalStills.powerline),
        terminalStory("terminal.palette", TerminalStills.everything),
        terminalStory("terminal.unavailable", nil, problem: "studio could not start a shell: no such file /bin/fish"),
    ]

    private static let settings = [
        Story("settings.machine", window: .settings) {
            SettingsScreen(
                state: .ready(machineSettings), account: SettingsAccount(profile: signedIn),
                repositories: pinnedFolders)
        },
        Story("settings.machine-signed-out", window: .settings) {
            SettingsScreen(
                state: .ready(machineSettings), account: SettingsAccount(profile: work), repositories: pinnedFolders)
        },
        Story("settings.experiment-applying", window: .settings) {
            // Scrolled to the experiments, at the end of the form.
            SettingsScreen(
                state: .ready(applyingSettings), account: SettingsAccount(profile: signedIn),
                repositories: pinnedFolders)
                .defaultScrollAnchor(.bottom)
        },
        Story("settings.nightly", window: .settings) {
            SettingsScreen(
                state: .ready(nightlySettings), account: SettingsAccount(profile: signedIn),
                repositories: pinnedFolders)
        },
    ]
}

/// The tab a story's terminal is in.
private let storyTerminal = UUID()

/// A setting-up screen whose choices can be flipped in the storybook.
private struct SetupStory: View {
    let content: SetupContent
    @State private var choices: SetupChoices

    init(_ content: SetupContent, choices: SetupChoices = SetupChoices()) {
        self.content = content
        _choices = State(initialValue: choices)
    }

    var body: some View { SetupScreen(content: content, choices: $choices) }
}

/// The main window with its first profile open, somewhere the storybook
/// can move around, and a still chat for the agent it opens.
private struct MainStory: View {
    /// The content, with the open agent's changes and relatives for the
    /// bars, as the app reads them off its chat.
    private var opened: MainContent {
        var opened = content
        let starting = starting
        opened.draft = { starting.message }
        if place.surface == .agents, place.agent != nil {
            opened.opened = OpenAgentBar(
                family: family, file: chat?.file?.name,
                terminals: terminal?.terminals,
                terminalTabs: (terminal?.terminal?.header?.item).map { [storyTerminal: $0] } ?? [:],
                previewDevice: previewDevice, browserTitles: pages.mapValues { $0.blank ? "Browser" : $0.title.isEmpty ? $0.label : $0.title },
                actions: actions)
        }
        return opened
    }

    private var actions: AgentActions {
        AgentActions(
            openChanges: { place.show(.review) },
            openFile: { link in
                chat?.open(file: link)
                place.show(.file)
            },
            closeFile: {
                chat?.closeFile()
                place.close(.file)
            },
            closeReview: { place.close(.review) },
            closeTerminal: { place.close(.terminal($0)) },
            closeBrowser: { id in place.close(.browser(id)) },
            previewDevice: { previewDevice })
    }

    /// The card beside the chat, as the app makes it from what it holds.
    private func card(_ chat: StillChat, _ row: FleetRow?) -> ChatCard? {
        if let beside { return beside }
        guard let frame = chat.frame, let row else { return nil }
        return ChatCard(
            git: frame.git, folder: row.workingDirectory, here: row.card.agent.host == content.thisMac?.hostId,
            native: row.native, changes: frame.changes, overview: chat.overview, family: family,
            terminals: terminal?.terminals?.terminals ?? [],
            previews: pages.sorted { $0.key.uuidString < $1.key.uuidString }.map {
                (id: $0.key, title: $0.value.title.isEmpty ? $0.value.label : $0.value.title)
            }).worthShowing
    }

    /// The editors on the Mac drawing the story stand in for the person's.
    private static let apps = FolderApps(editors: FolderApps.installed())

    let content: MainContent
    let chat: StillChat?
    /// The card a story gives, in place of the one made from the rest.
    let beside: ChatCard??
    let family: FamilyHeader?
    let terminal: StillTerminal?
    /// The browser tabs open beside the chat.
    let pages: [UUID: PreviewPage]
    let previewDevice: String?
    @State private var place: Place
    @State private var starting: StillNewAgent

    init(
        _ content: MainContent, place: Place = Place(), chat: StillChat? = nil, family: FamilyHeader? = nil,
        starting: StillNewAgent? = nil, terminal: StillTerminal? = nil,
        pages: [UUID: PreviewPage] = [:], previewDevice: String? = nil, beside: ChatCard?? = .none
    ) {
        self.beside = beside
        _starting = State(initialValue: starting ?? Stories.starting())
        self.content = content
        self.chat = chat
        self.family = family
        self.terminal = terminal
        self.pages = pages
        self.previewDevice = previewDevice
        _place = State(initialValue: place)
    }

    var body: some View {
        MainScreen(
            content: opened, place: $place, actions: MainActions(newAgent: { place.open(nil, browsing: false) })
        ) {
            if place.surface == .agents, let chat, let agent = place.agent {
                let row = content.row(agent)
                ChatPane(chat: chat, row: row, actions: actions, card: card(chat, row), apps: Self.apps)
            } else if place.surface == .agents, place.agent == nil {
                NewAgentPage(surface: starting)
            } else if place.surface == .hosts {
                DevicesCentre(content: content, place: place)
            } else if place.surface == .usage {
                UsagePane(
                    page: content.usage, account: place.account,
                    actions: UsageActions(openAccount: { place.account = $0 }))
            } else {
                EmptyCentre(surface: place.surface)
            }
        } inspector: {
            if let chat, place.showsTools {
                switch place.tab {
                case .review:
                    ChangesPane(chat: chat)
                case .file:
                    if let file = chat.file {
                        FilePane(
                            file: file, reading: chat.fileReading, open: actions.openFile,
                            here: .init(edit: { _ in }, reveal: { _ in }))
                    }
                case .terminal:
                    if let terminal {
                        TerminalPane(
                            surface: terminal, terminal: terminal.terminal?.header?.id,
                            focus: $place.focusingTerminal)
                    }
                case .browser(let id):
                    if let page = pages[id] { PreviewPane(page: page).id(id) }
                case .newTab, nil:
                    ToolsPage(
                        reviews: true, terminals: terminal?.terminals,
                        untabbed: place.tab == nil ? [] : terminal?.terminals?.terminals ?? [], device: previewDevice,
                        openReview: { place.show(.review) },
                        openTerminal: { _ in place.show(.terminal(storyTerminal)) }, openBrowser: {})
                }
            }
        }
    }
}

extension Capabilities {
    /// What Claude, Codex and an ACP agent that reopens its
    /// conversations can do, for the stories.
    static let claude = Capabilities(
        stopsJob: true, resumable: true, sendsNow: true, images: true,
        passesUnknownCommands: true)
    static let codex = Capabilities(
        stopsJob: true, resumable: true, sendsNow: true, images: true,
        passesUnknownCommands: false)
    static let acp = Capabilities(
        stopsJob: false, resumable: true, sendsNow: false, images: true,
        passesUnknownCommands: true)
}
