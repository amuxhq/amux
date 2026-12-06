import AmuxCore
import AmuxDesign
import AmuxFeatures
import AmuxShell
import AmuxWords
import SwiftUI

/// Whole screens in named states, drawn from invented values with no
/// runtime behind them: the agent list as a catalogue example, and the whole
/// app on the same values for a preview you can tap through.
///
/// Debug-only for the same reason as the rest of the catalogue: none of this
/// content belongs in a build somebody installs.
extension ComponentCatalog {
    // MARK: - Fleet

    static let fleet: [ComponentExample] = [
        fleet("busy") { StoryFleet.busy(away: true) },
        fleet("notifications-offer", offerNotifications: true) { StoryFleet.busy(nearby: false) },
        fleet("settled", scope: .closed) { StoryFleet.busy() },
        fleet("subagents") { StoryFleet.busy(subagents: true) },
        fleet("working-shown", showsWorking: true) { StoryFleet.busy() },
        fleet("working-filter", workingControl: .filter) { StoryFleet.busy() },
        fleet("no-agents") { StoryFleet.noAgents() },
        fleet("first-run") { StoryFleet.firstRun() },
        fleet("first-run-two-found") { StoryFleet.firstRun(found: [StoryFleet.laptop, StoryFleet.studioFound]) },
        fleet("first-run-looking") { StoryFleet.firstRun(found: []) },
        fleet("first-run-on-the-account-free") { StoryFleet.firstRun(found: [StoryFleet.onTheAccount], pro: false) },
        fleet("first-run-refused") { StoryFleet.firstRun(found: [], network: .denied) },
        fleet("first-run-signed-out") { StoryFleet.firstRun(found: [], accounts: 0) },
        fleet("first-run-signed-out-found") { StoryFleet.firstRun(accounts: 0) },
        fleet("first-run-window-open") { StoryFleet.firstRun(found: [StoryFleet.laptopOpen]) },
        fleet("first-run-explain") { StoryFleet.firstRun(found: [], explained: false) },
        fleet("large-text", size: .accessibility3) { StoryFleet.busy() },
        fleet("two-accounts") { StoryFleet.busy(accounts: 2) },
        fleet("signed-out") { StoryFleet.busy(accounts: 0) },
        fleet("picture") { StoryFleet.busy(accounts: 2, picture: true) },
        fleet("filter") {
            // The runtime filters the rows; filtered, it lists the two whose
            // step runs the tests.
            var stores = StoryFleet.busy()
            stores.fleet.filter = FleetFilter(words: "test", only: nil)
            let matching: Set = ["auth-refactor", "flaky-e2e"]
            let sections = stores.view.sections.compactMap { section -> FleetSection? in
                var section = section
                section.rows = section.rows.filter { matching.contains($0.card.name) }
                section.families = UInt32(section.rows.count)
                return section.rows.isEmpty ? nil : section
            }
            stores.view = FleetView(sections: sections, needYou: stores.view.needYou, working: stores.view.working)
            stores.fleet.show(stores.view, hosts: stores.hostViews)
            return stores
        },
        fleet("no-matches") {
            // The runtime filters the rows; filtered to nothing, it lists none.
            var stores = StoryFleet.busy()
            stores.fleet.filter = FleetFilter(words: "kubernetes", only: nil)
            stores.view = FleetView(sections: [], needYou: stores.view.needYou, working: stores.view.working)
            stores.fleet.show(stores.view, hosts: stores.hostViews)
            return stores
        },
        ComponentExample(
            id: "fleet.chat-open", family: .fleet, canvas: CGSize(width: 390, height: 844)
        ) { StoryApp(chatOpen: true) },
        ComponentExample(
            id: "chat.exited", family: .chat, canvas: CGSize(width: 390, height: 844)
        ) { StoryApp(chatOpen: true, chatPhase: .exited(cause: .failed("ended while amux was stopped"))) },
        ComponentExample(
            id: "settings.signed-in", family: .settings, canvas: CGSize(width: 390, height: 844)
        ) { StoryApp(settingsOpen: true).settings },
    ]

    private static func fleet(
        _ id: String, size: DynamicTypeSize = .large, offerNotifications: Bool = false,
        scope: HomeScope = .fleet, showsWorking: Bool = false, workingControl: WorkingControl = .chip,
        stores: @escaping @MainActor () -> StoryFleet.Stores
    ) -> ComponentExample {
        ComponentExample(
            id: "fleet.\(id)", family: .fleet, canvas: CGSize(width: 390, height: 844),
            dynamicTypeSize: size
        ) {
            let stores = stores()
            // A story's own defaults, so whether the agents at work are
            // listed is the story's and not the last run's.
            let defaults = UserDefaults(suiteName: "story.fleet.\(id)") ?? .standard
            let _ = defaults.set(showsWorking, forKey: "fleet.showsWorking")
            let home = AgentsHome(
                model: stores.fleet, accounts: stores.accounts, hosts: stores.hosts,
                offerNotifications: offerNotifications, scope: scope, workingControl: workingControl,
                defaults: defaults
            ) { _ in }
            // In a navigation stack, as the app shows it, so the title and
            // the buttons beside it are the system bar's. The Closed page
            // too stands at the stack's root: a list pushed without the
            // push's animation draws its large title over its first row.
            NavigationStack { home }
                .onAppear { Design.app.dressNavigationBars() }
        }
    }
}

/// An invented fleet: four machines, agents in every state, a family and a
/// few the person closed.
@MainActor
enum StoryFleet {
    struct Stores {
        let fleet: FleetStore
        let hosts: HostsStore
        let accounts: AccountRegistry
        /// What the stores were shown, for the whole app to show its own.
        var view = FleetView(sections: [], needYou: 0, working: 0)
        var hostViews: [HostView] = []
    }

    static let now = CatalogFixtures.now

    static let desk = host(1, "desk", platform: .macos)
    static let studio = host(2, "studio", platform: .macos)
    static let pi = host(3, "garage-pi", platform: .linux)
    static let laptop = host(4, "laptop", platform: .macos, trusted: false, candidate: true)
    static let studioFound = host(5, "studio", platform: .macos, trusted: false, candidate: true)
    static let onTheAccount = host(6, "nova-test", platform: .linux, trusted: false, candidate: true, relayOnly: true)
    /// The laptop with its pairing window open, as `amux pair` holds it.
    static let laptopOpen = host(4, "laptop", platform: .macos, trusted: false, candidate: true, pairingOpen: true)

    /// - Parameter nearby: whether a machine this phone has not paired is
    ///   on its network, offering itself above the list.
    /// - Parameter subagents: lists the migration's subagents under it, as
    ///   a person who opened its family sees them.
    static func busy(
        away: Bool = false, accounts: Int = 1, picture: Bool = false,
        nearby: Bool = true, subagents: Bool = false
    ) -> Stores {
        let studioReach: Reach = away ? .away : .online(.direct)
        let pinned = [
            row(10, "nightly-triage", on: desk, .idle, minutes: 95, filing: .pinned,
                .lastSaid("Nothing new failed overnight.")),
        ]
        let needs = [
            row(1, "release-notes", on: desk, .needsYou, minutes: 2,
                .said(.ask(key: "", wants: .question(text: "Which changes should the release notes keep?"), why: "", more: 0))),
            row(2, "auth-refactor", on: studio, .needsYou, minutes: 6, reach: studioReach,
                state: away ? .hostAway : .needsYou, branch: "refactor-auth",
                .said(.ask(key: "", wants: .run(command: "cargo test -p amux-auth"), why: "", more: 0))),
        ]
        let live: [FleetRow] = [
            row(3, "flaky-e2e", on: desk, .working, minutes: 1,
                .step(ActivityLine(activity: activity(.running(key: "t1")), step: "cargo test -p e2e reconnect", subagents: nil))),
            row(4, "migration", on: desk, .working, minutes: 3, children: 2, expanded: subagents,
                .step(ActivityLine(activity: activity(.subagents(count: 2)), step: nil, subagents: nil))),
        ] + (subagents ? [
            // Claude's subagents, by the titles Claude gave them; each its
            // own agent with no folder, listed under the parent that runs it.
            row(12, "Port the schema to the new store", on: desk, .working, minutes: 3, handle: "sub-3f9a01c2",
                native: true, .step(ActivityLine(activity: activity(.running(key: "t2")), step: "cargo test -p store", subagents: nil))),
            row(13, "Check the old migrations still apply", on: desk, .needsYou, minutes: 1, handle: "sub-81c4d2e7",
                native: true,
                .said(.ask(key: "", wants: .run(command: "sqlite3 fleet.db .schema"), why: "", more: 0))),
        ] : []) + [
            row(5, "docs-pass", on: studio, .working, minutes: 4, kind: .codex, reach: studioReach,
                state: away ? .hostAway : .working,
                .step(ActivityLine(activity: activity(.thinking), step: nil, subagents: nil))),
            row(6, "licensing", on: desk, .idle, minutes: 18,
                .lastSaid("Drafted the licensing page; it's ready for you to read.")),
            row(7, "sensor-logger", on: pi, .idle, minutes: 52, kind: .codex,
                .lastSaid("Running under systemd now.")),
        ]
        // A settled agent says what it last said, as it did on the list; one
        // that failed says why.
        let stopped = [
            row(8, "spike-quic", on: studio, .exited, minutes: 180, reach: studioReach, state: .settled, exit: .finished,
                filing: .closed, .lastSaid("QUIC holds up behind both NATs. The notes are in spike/quic.md.")),
            row(11, "readme-pass", on: desk, .exited, minutes: 240, state: .settled, exit: .ended, filing: .closed,
                .lastSaid("Added a Getting started section to the README.")),
            row(9, "bisect-hang", on: desk, .exited, minutes: 300,
                state: .exited(.failed("the provider exited: exit code 1")),
                exit: .failed("the provider exited: exit code 1"), filing: .closed,
                .exited(.failed("the provider exited: exit code 1"))),
        ]
        let sections = [
            FleetSection(kind: .pinned, families: 1, foldedByDefault: false, rows: pinned),
            FleetSection(kind: .needsYou, families: 2, foldedByDefault: false, rows: needs),
            FleetSection(kind: .live, families: 5, foldedByDefault: false, rows: live),
            FleetSection(kind: .closed, families: 3, foldedByDefault: true, rows: stopped),
        ]
        let view = FleetView(sections: sections, needYou: 2, working: 3)
        var studio = studio
        if away { studio.reach = .away }
        var stores = Self.stores(
            hosts: nearby ? [desk, studio, pi, laptop] : [desk, studio, pi], accounts: accounts,
            picture: picture)
        stores.view = view
        stores.fleet.show(view, hosts: stores.hostViews)
        return stores
    }

    static func noAgents() -> Stores {
        let stores = Self.stores(hosts: [desk])
        stores.fleet.show(FleetView(sections: [], needYou: 0, working: 0), hosts: [desk])
        return stores
    }

    /// Nothing paired, with what this phone has found on its network.
    /// - Parameter explained: whether the person was told why amux looks on
    ///   the local network; until then nothing is looked for.
    static func firstRun(
        found: [HostView] = [laptop], network: LocalNetworkPermission = .granted, accounts: Int = 1,
        pro: Bool? = nil, explained: Bool = true
    ) -> Stores {
        let stores = Self.stores(hosts: found, accounts: accounts)
        stores.hosts.explainedNetwork(explained)
        stores.hosts.sawLocalNetwork(network)
        if let pro { stores.hosts.show(CatalogFixtures.account(pro: pro)) }
        stores.fleet.show(FleetView(sections: [], needYou: 0, working: 0), hosts: found)
        return stores
    }

    // MARK: - Building values

    static func stores(hosts: [HostView], accounts count: Int = 1, picture: Bool = false) -> Stores {
        let fleet = FleetStore(now: now)
        let hostsStore = CatalogFixtures.hostsStore(hosts)
        let accounts = AccountRegistry()
        let profiles = [
            ProfileView(
                id: "p1", label: "", subject: "ada",
                account: AccountView(binding: .signedIn, email: "ada@example.com", name: "Ada", picture: picture ? avatar : "", pro: true, relay: .connected)),
            ProfileView(
                id: "p2", label: "", subject: "ada-work",
                account: AccountView(binding: .signedIn, email: "ada@lovelace.dev", name: "Lovelace Labs", picture: "", pro: true, relay: .connected)),
        ]
        accounts.show(Array(profiles.prefix(count)))
        return Stores(fleet: fleet, hosts: hostsStore, accounts: accounts, hostViews: hosts)
    }

    /// A stand-in profile picture: a head and shoulders on a warm gradient,
    /// carried in the URL so it loads with no network.
    static let avatar = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAGAAAABgCAIAAABt+uBvAAAFVklEQVR42u3a91NaWRTA8fMnbrKptti7xhqjKGLvBWuqUbErFhBUEFHE3iu29N3N1uz+CXsu7OwvGW/eA+6D97wz37/gM8zw7jkH/ukI+bs95Gt76Ne20L/awv7EWsP/aI3Afm959BumjfxVG/lFG/WlOfoXUszPTTE/NcVinxvjPjXGf2qI/9iQgH2oT3xPSnpXl/yWlHJVi6Ve1qRe1KRd1KSfV6efVT/GXFUZ2GlV5kllFnZckX1Eyjksx3IPyp/sl2F5e2V5u6VPsZ2S/O2SAmxLo8I2NYUbxVjRerF6Xa1eUxevFmGalSKNs7DEWVi6jKnKHKqyJVX5UkH5YkGFPb8SW8ivsj3FquexvBprXq0Fe1I3h+XWz+bWz+Q2zOQ0mnMaTTlNpuym6exm4DoUnelsLXAdio4xC4G4zvU6hqwW4DoUHUNmC3Adis5UZitwHYrOJAJxHYrOZEYbcB2KzkRGO3Adig4B4joUnfHHHcB1KDp6BOI6FB19eidwHYrOGAHiOtfrjKY/A65D0RlNew5ch6IzgkBch6IzkvYCuA5FZzjVDcR1rtMZSn0JXIeiQ4C4DkVnMOUVBFznw+zs+xlsDntnxiye3potV2brlckaQJ2BlNcQQB2k+a4OdmmaxwKiM5DsBpJex0MjXOfSZLuYJkms05/cBTLScbcgpQ4BklLn4+yMjzrnnox2aXT6kt6AjH47/+ucIZAkOjoEkqMO5jLaJdDRJXWDTHVcxkWXYZG1Tm9iDwThP7pAnVPDImudHgSSr86pYQljqtOT2AvB8K3stc4JAWKo053QC7LWOTE4TqYc7HS6E3TA+hXKWud4apmdzpt4AsT2jc5a53hymZ1OV3wfsJ5gsNbB2Ol0xfcD6/kOa50jBGKm8zrODcR0+sVa52jSyU7nVdwAsJ4NstbxADHS+Q+I6eSUtQ7GTudl7CCwniuz1jmcWGGnQ4BYT91Z6xwgEDOdF7FDwHonwVoHY6fzPGYYJNjYyFeHAEmwz2KngzHVeRY9AtJs+2Sq04lA0uxCWejsT6yy1umMHgXJNsVy1OmIGgUp9+iy0+mIGgMprwz8pbM/viqNTnuUHqS/wZDLbwd12iL1EJALFbnotEWOQwDvd4LtH/1bnVYPUGCvmwL+rUzRaXk0AfK9/ZJAhwBxHYqONmISuA5FRxsxBVyHotPsAeI61+k0hRuA61B0CFAAdSgvCXdre6R1bFe/HhCdxnAjSK/z3XfWtzq7+g1sx52UOg1hRpBSR8grlK6zPbbpSRqdhrBpkEZH4BtdoM7W6JYn1jr1YSYI+EvCa51N0vbmyDY7nfpQE8hdZ4O0w0inLtQMjHRETb981MHWR3Yxv+vUhphBMTrrwyT/6tSGzICSdNaG91aH9/yoU+MGUpQOaWjfXzrVD2dBeTor7vyiU/1wDhSp4+7Ad50qBFKqjhMbPPBRp+qBBeT1vSNKxzl46KNOJQFSrs4y6cgXnYoHVlC2DuYYOPJap+K+FYLzFepHHcfAsdc65ffnQfE6S1j/sXc6ZfdsECTzHaY6mHc6BOgm6Cz2n2Be6JTeW4BATU4l1sG80Cm9uwA3RMfef2rvOxWrU3LXDt7tJOSog4nV0SDQzdFZILlE6WjuLALrfVZQ6WCidIrvLIEXu1D56th0LlE6agS6UTo23RkmXEf9owPE7tHlrmPTnQvXKUIgsVcGcteZ150L1ym8vQxibzDkrmNFIME6bqAbpmPtxS4E6qhuO0HU/Y4ydCxuICE6qlsrIOq6SRk6mECdAgIk5vZLGTqW3kuBOvm3VkHUZZwydCw9lwJ18n9Y/RebN+p3f+R8FAAAAABJRU5ErkJggg=="

    /// A machine; one nobody paired was found on this network unless only
    /// the relay reaches it.
    static func host(
        _ index: UInt8, _ name: String, platform: Platform, trusted: Bool = true, candidate: Bool = false,
        relayOnly: Bool = false, pairingOpen: Bool = false
    ) -> HostView {
        HostView(
            hostId: Array(repeating: index, count: 16),
            name: name,
            local: false,
            trusted: trusted,
            candidate: candidate,
            reach: .online(.direct),
            group: candidate ? (relayOnly ? .relayed : .local) : .direct,
            link: 0,
            platform: platform,
            version: nil,
            lastDialError: nil,
            addrs: candidate && !relayOnly ? ["192.168.1.\(index):4433"] : [],
            through: nil,
            relayOnly: relayOnly,
            pairingOpen: pairingOpen,
            signedIn: nil,
            current: true,
            providers: CatalogFixtures.agents(claudeSignedIn: true))
    }

    static func key(_ index: UInt8, on host: HostView) -> AgentKey {
        AgentKey(host: host.hostId, agent: Array(repeating: index, count: 16))
    }

    /// The state the runtime gives an agent on a reachable host.
    private static func live(_ attention: Attention) -> RowState {
        switch attention {
        case .needsYou: .needsYou
        case .working: .working
        case .starting: .starting
        case .idle: .idle
        case .exited: .exited(.ended)
        }
    }

    private static func activity(_ kind: ActivityKind) -> Activity {
        Activity(kind: kind, sinceMs: ms(minutesAgo: 1), turnSinceMs: ms(minutesAgo: 1))
    }

    private static func ms(minutesAgo: Double) -> Int64 {
        Int64(now.addingTimeInterval(-60 * minutesAgo).timeIntervalSince1970 * 1_000)
    }

    private static func row(
        _ index: UInt8, _ name: String, on host: HostView, _ attention: Attention, minutes: Double,
        kind: Kind = .claude, reach: Reach = .online(.direct), state: RowState? = nil, children: UInt32 = 0,
        branch: String? = nil, exit: ExitCause? = nil, filing: Filing = .open, expanded: Bool = false,
        handle: String? = nil, native: Bool = false, _ second: SecondLine
    ) -> FleetRow {
        FleetRow(
            card: FleetCard(
                agent: key(index, on: host),
                name: name,
                handle: handle ?? name,
                kind: kind,
                provider: kind == .codex ? "codex" : "claude",
                providerName: kind == .codex ? "Codex" : "Claude",
                attention: attention,
                state: state ?? live(attention),
                exitCause: exit,
                branch: branch,
                cwd: native ? "" : "/Users/ada/src/\(name)",
                repository: nil,
                phaseSinceMs: ms(minutesAgo: minutes),
                host: host.name,
                hostReach: reach,
                children: children,
                familyAttention: attention,
                members: children + 1,
                descendants: children,
                backgroundJobs: 0,
                closeHeld: false,
                filing: filing,
                topLevel: !native,
                native: native),
            depth: native ? 1 : 0, expanded: expanded, secondLine: second, loud: nil)
    }
}

// MARK: - The whole app

/// The whole app on the invented fleet, with every agent's chat answering
/// from the catalogue's conversation. In the canvas's live mode it taps
/// through like the app: open a chat, go back, switch tabs.
@MainActor
struct StoryApp: View {
    @State private var router: Router
    @State private var app: (accounts: AccountRegistry, stores: StoreBundle)
    private let notifications: NotificationsSetting?
    private let signIn: SignInStore

    /// - Parameters:
    ///   - chatOpen: opens the first agent's chat, as a person who had just
    ///     tapped it would see it.
    ///   - settingsOpen: raises the settings sheet over the list.
    ///   - reviewOpen: opens the first agent's chat and its review over it.
    ///   - newAgentOpen: raises New Agent over the list.
    ///   - notifications: what Settings says of notifications; none leaves
    ///     the row out, as a build that offers none does.
    ///   - signIn: the sign-in in flight, or what it is asking.
    init(
        chatOpen: Bool = false,
        settingsOpen: Bool = false,
        reviewOpen: Bool = false,
        newAgentOpen: Bool = false,
        notifications: NotificationsSetting? = nil,
        signIn: SignInStore = SignInStore(),
        chatPhase: PhaseView = .idle,
        _ fleet: @escaping @MainActor () -> StoryFleet.Stores = { StoryFleet.busy() }
    ) {
        let invented = fleet()
        let router = Router()
        if chatOpen || reviewOpen, let first = invented.view.sections.first?.rows.first {
            router.open(.conversation(first.card.agent))
            if reviewOpen { router.open(.changes(first.card.agent)) }
        }
        if settingsOpen { router.select(.you) }
        if newAgentOpen { router.composing = true }
        _router = State(initialValue: router)
        let bundle = StoreBundle(
            account: AccountId("ada"), clock: { StoryFleet.now },
            opener: { _ in
                let chat = ScriptedChat(
                    rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: chatPhase),
                    strip: ScriptedChat.strip(model: "opus 4.6", git: CatalogFixtures.git))
                chat.reviewOnOpening = ReviewStory.page()
                chat.roundOnOpening = ReviewStory.round()
                return chat
            })
        bundle.fleet.show(invented.view, hosts: invented.hostViews)
        bundle.hosts.stopWaiting()
        bundle.hosts.show(invented.hostViews)
        if let roster = invented.hosts.roster { bundle.hosts.show(roster) }
        _app = State(initialValue: (invented.accounts, bundle))
        self.notifications = notifications
        self.signIn = signIn
    }

    var body: some View {
        shell.environment(\.design, Design.app)
            .environment(\.codeHighlighting, .bridge)
    }

    /// The settings sheet alone, as it is drawn over the app: a capture
    /// leaves out what the app presents.
    var settings: some View {
        shell.settings.environment(\.design, Design.app)
            .environment(\.codeHighlighting, .bridge)
    }

    private var shell: Shell {
        Shell(
            router: router, accounts: app.accounts, stores: app.stores, signIn: signIn,
            paywall: PaywallStore(), deletion: DeletionStore(), notifications: notifications
        ) { _ in }
    }
}

extension ScriptedChat: OpenChat {
    public var id: UInt64 { 0 }
    public func close() {}
}

/// Every example of one family, one under the other.
@MainActor
struct StoryGallery: View {
    @Environment(\.colorScheme) private var scheme
    let family: ComponentExample.Family

    init(_ family: ComponentExample.Family) { self.family = family }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 24) {
                ForEach(ComponentCatalog.examples.filter { $0.family == family }) { example in
                    VStack(alignment: .leading, spacing: 8) {
                        Text(example.id).font(.caption.monospaced()).foregroundStyle(.secondary)
                        ComponentExampleView(
                            example: example, appearance: scheme, reducesTransparency: false)
                    }
                }
            }
            .padding(.vertical, 20)
        }
    }
}

// MARK: - Foundation

/// The visual foundation on one page: every type role at its size, and the
/// spacing scale every gap is taken from.
@MainActor
struct FoundationSheet: View {
    @Environment(\.design) private var design

    private let roles: [(Design.Role, String, String)] = [
        (.screenTitle, "Screen title", "A title inside a page"),
        (.identifier, "Name", "release-notes"),
        (.body, "Body", "The pairing errors all come from one table."),
        (.detail, "Preview", "Which changes should the release notes keep?"),
        (.sectionTitle, "Section", "Exited"),
        (.caption, "Meta", "desk · 2m"),
        (.mono, "Code", "cargo test -p amux-auth"),
        (.monoSmall, "Code, small", "crates/wire/src/codes.rs"),
    ]

    private let steps: [(String, CGFloat)] = [
        ("xxs", Space.xxs), ("xs", Space.xs), ("s", Space.s), ("m", Space.m),
        ("l · margin", Space.l), ("xl", Space.xl), ("xxl", Space.xxl),
    ]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.xl) {
                Text("Type")
                    .designFont(.sectionTitle, design).foregroundStyle(design.inkMuted.color)
                ForEach(roles.indices, id: \.self) { index in
                    let (role, name, sample) = roles[index]
                    let spec = design.spec(role)
                    VStack(alignment: .leading, spacing: Space.xs) {
                        Text(sample).designFont(role, design).foregroundStyle(design.ink.color)
                        Text("\(name) · \(spec.family) \(Int(spec.size)) pt")
                            .font(.caption2.monospaced()).foregroundStyle(design.inkFaint.color)
                    }
                }
                Rectangle().fill(design.hairline.color).frame(height: 0.5)
                Text("Space")
                    .designFont(.sectionTitle, design).foregroundStyle(design.inkMuted.color)
                ForEach(steps.indices, id: \.self) { index in
                    let (name, value) = steps[index]
                    HStack(spacing: Space.m) {
                        Rectangle().fill(design.accent.color).frame(width: value, height: 12)
                        Text("\(name) · \(Int(value)) pt")
                            .font(.caption2.monospaced()).foregroundStyle(design.inkMuted.color)
                    }
                }
            }
            .padding(.horizontal, Space.margin)
            .padding(.vertical, Space.xl)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Ground())
        .environment(\.design, Design.app)
    }
}

/// Every state's mark, once per way a working agent's mark could move.
@MainActor
struct WorkingMarks: View {
    @Environment(\.design) private var design

    private static let states: [String] = ["needs-you", "working", "idle", "away", "stopped"]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xl) {
            ForEach(WorkingMark.allCases, id: \.self) { style in
                VStack(alignment: .leading, spacing: Space.s) {
                    Text(style.rawValue.capitalized)
                        .designFont(.identifier, design).foregroundStyle(design.ink.color)
                    HStack(spacing: Space.xl) {
                        ForEach(Self.states, id: \.self) { state in
                            VStack(spacing: Space.s) {
                                StateMarkSample(state).frame(width: 14, height: 14)
                                Text(state).designFont(.caption, design).foregroundStyle(design.inkFaint.color)
                            }
                        }
                    }
                    .environment(\.workingMark, style)
                }
            }
        }
        .padding(Space.margin)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Ground())
        .environment(\.design, Design.app)
    }
}
