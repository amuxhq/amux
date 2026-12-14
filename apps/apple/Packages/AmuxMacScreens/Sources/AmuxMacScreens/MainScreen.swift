import AmuxValues
import AmuxWords
import SwiftUI

/// The fleet as the sidebar lists it.
public struct FleetContent: Sendable {
    /// The runtime's sections, in its order, settled agents among them.
    public var sections: [FleetSection]
    /// How many agents need the person, whatever the search leaves listed.
    public var needYou: Int
    /// Whether the runtime has said what it lists: until then an empty list
    /// is not yet read.
    public var loaded: Bool
    /// The clock ages are read against.
    public var now: Date

    public init(
        sections: [FleetSection] = [], needYou: Int = 0, loaded: Bool = true, now: Date = Date()
    ) {
        self.sections = sections
        self.needYou = needYou
        self.loaded = loaded
        self.now = now
    }

    /// Every section but the settled agents'.
    var live: [FleetSection] { sections.filter { $0.kind != .closed } }
    var settled: FleetSection? { sections.first { $0.kind == .closed } }
    var rows: [FleetRow] { sections.flatMap(\.rows) }

    func row(_ agent: AgentKey) -> FleetRow? { rows.first { $0.card.agent == agent } }
}

/// What the main window shows around the open surface.
public struct MainContent {
    public var profiles: [ProfileView]
    /// The profile on screen.
    public var profile: String?
    public var fleet: FleetContent
    /// The machines the profile trusts, this Mac apart.
    public var hosts: [HostView]
    /// This Mac, as the profile knows it.
    public var thisMac: HostView?
    /// The devices running amux that nobody paired, and the ones put out of
    /// sight.
    public var ready: [HostView]
    public var ignored: [HostView]
    /// One of the devices is new, and nobody has looked.
    public var newDevices: Bool
    /// The devices asking this Mac to pair, whichever profile they asked.
    public var asks: [WaitingAsk]
    /// The pairing this Mac started.
    public var started: StartedPairing?
    /// The pairing code on show beside "Add a device".
    public var code: ShownCode?
    /// The machines SSH reaches, and the one being added.
    public var ssh: SshContent
    /// How many setting-up steps the window offers to finish.
    public var toFinish: UInt32
    /// What home offers next, at the foot of the agent list.
    public var offer: HomeCard?
    /// The provider accounts, and what the agents used.
    public var usage: UsagePage
    public var problem: String?
    public var note: String?
    public var signingIn: Bool
    public var signInCode: String?
    public var updateReady: Bool
    /// An agent the sidebar does not list, as a row: a member of a family,
    /// whose head stands for it there. Nil for one the host no longer has.
    public var member: @MainActor (AgentKey) -> FleetRow?
    /// The head of the family an agent the sidebar does not list is in:
    /// the row that stands for it.
    public var head: @MainActor (AgentKey) -> AgentKey?
    /// The message on the New Agent page, asked for by the row that says
    /// what waits there.
    public var draft: @MainActor () -> Draft?
    /// The open agent's branch, changes, relatives and actions, for the
    /// bars around its chat.
    public var opened: OpenAgentBar?

    public init(
        profiles: [ProfileView], profile: String? = nil, fleet: FleetContent = FleetContent(),
        hosts: [HostView] = [], thisMac: HostView? = nil, ready: [HostView] = [], ignored: [HostView] = [],
        newDevices: Bool = false, asks: [WaitingAsk] = [], started: StartedPairing? = nil,
        code: ShownCode? = nil, ssh: SshContent = SshContent(), toFinish: UInt32 = 0, offer: HomeCard? = nil,
        usage: UsagePage = UsagePage(), problem: String? = nil,
        note: String? = nil, signingIn: Bool = false, signInCode: String? = nil,
        updateReady: Bool = false,
        member: @escaping @MainActor (AgentKey) -> FleetRow? = { _ in nil },
        head: @escaping @MainActor (AgentKey) -> AgentKey? = { _ in nil },
        draft: @escaping @MainActor () -> Draft? = { nil }, opened: OpenAgentBar? = nil
    ) {
        self.profiles = profiles
        self.profile = profile ?? profiles.first?.id
        self.fleet = fleet
        self.hosts = hosts
        self.thisMac = thisMac
        self.ready = ready
        self.ignored = ignored
        self.newDevices = newDevices
        self.asks = asks
        self.started = started
        self.code = code
        self.ssh = ssh
        self.toFinish = toFinish
        self.offer = offer
        self.usage = usage
        self.problem = problem
        self.note = note
        self.signingIn = signingIn
        self.signInCode = signInCode
        self.updateReady = updateReady
        self.member = member
        self.head = head
        self.draft = draft
        self.opened = opened
    }

    var current: ProfileView? { profiles.first { $0.id == profile } }

    /// What a profile other than the one on screen is called.
    func profileName(_ id: String) -> String? { profiles.first { $0.id == id }.map(Words.profileName) }

    /// An agent's row, whether the sidebar lists it or a family's head
    /// stands for it there.
    @MainActor public func row(_ agent: AgentKey) -> FleetRow? {
        fleet.row(agent) ?? member(agent)
    }

    /// A device on the list, this Mac among them, by its id's bytes.
    public func device(_ id: [UInt8]) -> HostView? {
        ([thisMac].compactMap { $0 } + hosts + ready + ignored).first { $0.hostId == id }
    }

    /// The sidebar's row for an agent: its own, else its family head's.
    @MainActor func listed(_ agent: AgentKey) -> AgentKey? {
        fleet.row(agent) != nil ? agent : head(agent)
    }
}

/// What the main window can ask for.
public struct MainActions {
    public var openProfile: @MainActor (String) -> Void
    public var signIn: @MainActor () -> Void
    public var cancelSignIn: @MainActor () -> Void
    public var signOut: @MainActor () -> Void
    public var finishSettingUp: @MainActor () -> Void
    public var dismissFinishing: @MainActor () -> Void
    public var dismissOffer: @MainActor (HomeCard) -> Void
    /// Opens the account's page that starts the trial.
    public var openTrial: @MainActor () -> Void
    public var restartToUpdate: @MainActor () -> Void
    public var newAgent: @MainActor () -> Void
    /// The same for an agent on a device, by its id's bytes, in a folder
    /// of it when one is given.
    public var newAgentOn: @MainActor (_ host: [UInt8], _ folder: String?) -> Void
    /// A device's files, as they are being looked through.
    public var files: @MainActor ([UInt8]) -> FilesTab?
    public var showFiles: @MainActor (Bool) -> Void
    /// Opens a file on this Mac, or shows it in Finder.
    public var here: FilesContext.Here?
    /// Narrows the fleet to the rows that say these words.
    public var search: @MainActor (String) -> Void
    /// Pins, settles, renames or deletes an agent.
    public var act: @MainActor (AgentAct, AgentKey) -> Void
    /// What deleting an agent does to its workspace, for its confirmation.
    public var deleteWarning: DeleteWarningAsk
    /// Takes the line saying something went wrong away.
    public var dismissProblem: @MainActor () -> Void
    /// Takes the line saying why an agent opened away.
    public var dismissNote: @MainActor () -> Void
    /// Whether the agent's folder is on this Mac, to open or show here.
    public var reveals: @MainActor (AgentKey) -> Bool
    /// The agent's folder in Finder.
    public var reveal: @MainActor (AgentKey) -> Void
    /// The app the person opens a folder in, by name.
    public var folderApp: @MainActor () -> String
    /// Opens the agent's folder in it.
    public var openFolder: @MainActor (AgentKey) -> Void
    /// Stops trusting a paired device, by its id's bytes.
    public var unpair: Unpair
    /// Keeps a device nobody paired out of what is offered, or (false)
    /// offers it again.
    public var ignore: @MainActor ([UInt8], Bool) -> Void
    /// The device list came in front of somebody, or left.
    public var lookAtDevices: @MainActor (Bool) -> Void
    public var pairing: PairingActions
    public var ssh: SshActions

    public init(
        openProfile: @escaping @MainActor (String) -> Void = { _ in },
        signIn: @escaping @MainActor () -> Void = {},
        cancelSignIn: @escaping @MainActor () -> Void = {},
        signOut: @escaping @MainActor () -> Void = {},
        finishSettingUp: @escaping @MainActor () -> Void = {},
        dismissFinishing: @escaping @MainActor () -> Void = {},
        dismissOffer: @escaping @MainActor (HomeCard) -> Void = { _ in },
        openTrial: @escaping @MainActor () -> Void = {},
        restartToUpdate: @escaping @MainActor () -> Void = {},
        newAgent: @escaping @MainActor () -> Void = {},
        newAgentOn: @escaping @MainActor ([UInt8], String?) -> Void = { _, _ in },
        files: @escaping @MainActor ([UInt8]) -> FilesTab? = { _ in nil },
        showFiles: @escaping @MainActor (Bool) -> Void = { _ in }, here: FilesContext.Here? = nil,
        search: @escaping @MainActor (String) -> Void = { _ in },
        act: @escaping @MainActor (AgentAct, AgentKey) -> Void = { _, _ in },
        deleteWarning: @escaping DeleteWarningAsk = { _ in .failure(DeleteUnasked()) },
        dismissProblem: @escaping @MainActor () -> Void = {},
        dismissNote: @escaping @MainActor () -> Void = {},
        reveals: @escaping @MainActor (AgentKey) -> Bool = { _ in false },
        reveal: @escaping @MainActor (AgentKey) -> Void = { _ in },
        folderApp: @escaping @MainActor () -> String = { "Finder" },
        openFolder: @escaping @MainActor (AgentKey) -> Void = { _ in },
        unpair: @escaping Unpair = { _, _ in nil },
        ignore: @escaping @MainActor ([UInt8], Bool) -> Void = { _, _ in },
        lookAtDevices: @escaping @MainActor (Bool) -> Void = { _ in },
        pairing: PairingActions = PairingActions(), ssh: SshActions = SshActions()
    ) {
        self.openProfile = openProfile
        self.signIn = signIn
        self.cancelSignIn = cancelSignIn
        self.signOut = signOut
        self.finishSettingUp = finishSettingUp
        self.dismissFinishing = dismissFinishing
        self.dismissOffer = dismissOffer
        self.openTrial = openTrial
        self.restartToUpdate = restartToUpdate
        self.newAgent = newAgent
        self.newAgentOn = newAgentOn
        self.files = files
        self.showFiles = showFiles
        self.here = here
        self.search = search
        self.act = act
        self.deleteWarning = deleteWarning
        self.dismissProblem = dismissProblem
        self.dismissNote = dismissNote
        self.reveals = reveals
        self.reveal = reveal
        self.folderApp = folderApp
        self.openFolder = openFolder
        self.unpair = unpair
        self.ignore = ignore
        self.lookAtDevices = lookAtDevices
        self.pairing = pairing
        self.ssh = ssh
    }
}

/// The main window: a frame holding the window's buttons, the title row
/// and the rail, with the app's content on it as one rounded window: the
/// open surface's sidebar, its centre and, for an agent, the tool column,
/// hairlines between them, with the tools' tabs on the title row above
/// the tool column.
///
/// The frame carries only what is the window's: the system's buttons,
/// which stay where the system puts them, the sidebar toggle, back and
/// forward, and the surfaces. What belongs to the open agent sits in its
/// window's own bar.
public struct MainScreen<Detail: View, Inspector: View>: View {
    let content: MainContent
    @Binding var place: Place
    let actions: MainActions
    let detail: Detail
    let inspector: Inspector

    /// The columns' widths as the person last dragged them, kept across
    /// launches.
    @AppStorage("sidebarWidth") private var storedSidebar = Double(Metrics.sidebar)
    @AppStorage("inspectorWidth") private var storedInspector = Double(Metrics.inspector)
    private var sidebarWidth: CGFloat { CGFloat(storedSidebar) }
    private var inspectorWidth: CGFloat { CGFloat(storedInspector) }
    /// In full screen the window's buttons are gone from the title row, and
    /// so is the room the row keeps for them.
    @State private var fullScreen = false
    /// What the agents are searched for. Held here, not in the sidebar,
    /// because the runtime keeps filtering the list while the sidebar is
    /// hidden or another surface is showing.
    @State private var search = ""
    /// The agent being renamed or deleted, asked about here so every menu
    /// that offers it (the row's, the title's, the menu bar's) asks alike.
    @State private var renaming: FleetRow?
    @State private var newName = ""
    @State private var deleting: FleetRow?
    /// The popover about to show or go, unless the pointer moves first.
    @State private var glancing: Task<Void, Never>?

    public init(
        content: MainContent, place: Binding<Place>, actions: MainActions = MainActions(),
        @ViewBuilder detail: () -> Detail, @ViewBuilder inspector: () -> Inspector
    ) {
        self.content = content
        _place = place
        self.actions = actions
        self.detail = detail()
        self.inspector = inspector()
    }

    public var body: some View {
        GeometryReader { window in
            // The title bar, made the row's height, its middle the window
            // buttons' line.
            let titleBar = Metrics.titleRow
            let bar = titleBar
            let layout = ColumnLayout(
                width: window.size.width - Metrics.rail - Metrics.gap,
                sidebar: place.sidebar ? sidebarWidth + 1 : 0,
                inspector: inspecting ? inspectorWidth + 1 : 0, wide: place.showsToolsWide)
            VStack(spacing: 0) {
                titleRow(layout)
                    .frame(width: window.size.width - Metrics.gap, height: titleBar, alignment: .leading)
                    .frame(height: bar, alignment: .top)
                    .clipped()
                HStack(spacing: 0) {
                    Rail(content: content, surface: $place.surface, actions: actions, glance: glance)
                        .frame(width: Metrics.rail)
                    // One rounded window on the frame: the list, the chat and
                    // the tools, hairlines between them.
                    workspace(layout)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .onFrame()
                }
                .padding(.bottom, Metrics.gap)
            }
            .overlay(alignment: .bottomLeading) { usagePopover }
            .overlay { findFile }
            // Round both rows, so their columns end at the same edge.
            .padding(.trailing, Metrics.gap)
            .background {
                // The frame stands in for the title bar wherever nothing on
                // it takes the pointer: it drags the window, and a
                // double-click does what the person set for a title bar's.
                Palette.frame.overlay { WindowGround() }
            }
            .ignoresSafeArea(.container, edges: .top)
            .focusedSceneValue(\.mainCommands, commands(layout))
        }
        .textTiers()
        .windowChrome(fullScreen: $fullScreen)
        // A search narrows the agents; another surface starts it afresh, so
        // nothing there is listed through a filter no field shows.
        // Another profile's fleet starts unfiltered, and so does the field.
        .onChange(of: content.profile) { search = "" }
        .onChange(of: place.surface) { _, surface in
            if surface != .agents, !search.isEmpty {
                search = ""
                actions.search("")
            }
        }
        .environment(\.browsingList, place.browsing)
        // Another chat comes with its own tool window, open or shut, at once:
        // only opening or shutting it slides.
        .transaction(value: place.agent) {
            $0.animation = nil
            $0.disablesAnimations = true
        }
        .animation(.snappy(duration: 0.2), value: place.sidebar)
        .animation(.snappy(duration: 0.2), value: place.toolsOpen)
        .animation(.snappy(duration: 0.2), value: place.toolsWide)
        .alert("Rename agent", isPresented: isRenaming, presenting: renaming) { row in
            TextField("Name", text: $newName)
            Button("Rename") { actions.act(.rename(newName), row.card.agent) }
            Button("Cancel", role: .cancel) {}
        }
        .sheet(isPresented: isDeleting) {
            if let row = deleting {
                DeleteSheet(card: row.card, ask: actions.deleteWarning) {
                    deleting = nil
                } confirm: { act in
                    deleting = nil
                    actions.act(act, row.card.agent)
                }
            }
        }
    }

    /// Finding one of the open agent's files, over everything.
    @ViewBuilder private var findFile: some View {
        if place.findingFile, place.surface == .agents, let agent = place.agent, let row = content.row(agent),
            let opened = content.opened, let files = opened.lookIn()
        {
            FilesSearch(
                model: files, device: PlaceNames.host(row.hostName), open: opened.actions.openFound,
                look: opened.actions.showFolder, close: { place.findingFile = false })
        }
    }

    // MARK: - The usage popover

    /// Beside the glyph, over the window: not the system's popover, which
    /// takes the keyboard from what the person is typing in and puts its
    /// first click to closing itself.
    @ViewBuilder private var usagePopover: some View {
        if place.glancing, place.surface != .usage, !content.usage.current.isEmpty {
            UsagePopover(page: content.usage) { account in
                place.glancing = false
                place.account = account?.key
                place.surface = .usage
            }
            .onHover(perform: glance)
            .padding(.leading, Metrics.rail - 2)
            .padding(.bottom, Metrics.gap + 12)
            .padding(.top, Metrics.titleRow)
            .transition(.opacity)
        }
    }

    /// Shows the popover once the pointer rests on the glyph, and keeps it
    /// while the pointer crosses to it.
    private func glance(_ on: Bool) {
        glancing?.cancel()
        guard on != place.glancing else { return }
        glancing = Task {
            try? await Task.sleep(for: .milliseconds(on ? 250 : 180))
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.12)) { place.glancing = on }
        }
    }

    private var edits: AgentEdits {
        AgentEdits(
            rename: { row in
                newName = row.card.name
                renaming = row
            },
            delete: { deleting = $0 })
    }

    private var isRenaming: Binding<Bool> {
        Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })
    }

    private var isDeleting: Binding<Bool> {
        Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } })
    }

    /// What the menu bar's commands act on: the open agent, and the sidebar
    /// as this window shows it.
    private func commands(_ layout: ColumnLayout) -> MainCommands {
        let binding = $place
        let shown = layout.showsSidebar
        return MainCommands(
            row: place.surface == .agents ? place.agent.flatMap { content.row($0) } : nil, actions: actions,
            edits: edits, sidebarShown: shown,
            toggleSidebar: { binding.wrappedValue.toggleSidebar(shown: shown) })
    }

    private var inspecting: Bool { place.showsTools }

    private func exists(_ agent: AgentKey) -> Bool { content.row(agent) != nil }

    /// The open agent, when it has a folder of its own: a provider subagent
    /// has none.
    private var ownAgent: AgentKey? {
        guard place.surface == .agents, let agent = place.agent, content.row(agent)?.native != true else { return nil }
        return agent
    }

    // MARK: - The title row

    /// The frame's top, its parts over the columns under them: over the
    /// rail and sidebar, the sidebar toggle and back and forward; over the
    /// chat, the open agent's toolbar; over the tool column, past a short
    /// divider, the tools' tabs. Every button is centred on the window
    /// buttons' centre line, and the window drags from the rest.
    private func titleRow(_ layout: ColumnLayout) -> some View {
        let left = max(Metrics.rail + layout.sidebar, fullScreen ? Self.leftCluster - Metrics.windowButtons + 12 : Self.leftCluster)
        return HStack(spacing: 0) {
            HStack(spacing: 6) {
                BarButton(
                    symbol: layout.showsSidebar ? .panelLeftClose : .panelLeftOpen,
                    help: layout.showsSidebar ? "Hide sidebar (⌃⌘S)" : "Show sidebar (⌃⌘S)"
                ) {
                    place.toggleSidebar(shown: layout.showsSidebar)
                }
                history
            }
            .padding(.leading, fullScreen ? 12 : Metrics.windowButtons)
            .frame(width: left, alignment: .leading)
            if layout.wide {
                // Only as wide as its words: the tabs have the rest.
                AtMost(width: 420) { chatToolbar(hidden: true) }
                    .padding(.leading, 10)
                    .padding(.trailing, 8)
                    .layoutPriority(1)
            } else {
                chatToolbar(hidden: false)
                    .padding(.leading, 10)
                    .padding(.trailing, 6)
                    .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
            }
            if content.updateReady {
                Button("Restart to Update") { actions.restartToUpdate() }
                    .buttonStyle(AccentButtonStyle())
                    .padding(.trailing, 10)
            }
            if layout.wide {
                Rectangle().fill(Palette.line).frame(width: 1, height: 16)
                toolStrip.frame(maxWidth: .infinity)
            } else if inspecting {
                ToolColumn(layout: layout) {
                    Rectangle().fill(Palette.line).frame(height: 16)
                } content: {
                    toolStrip
                }
            } else {
                toolToggle.padding(.trailing, Self.toggleInset)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        // No drag of its own: one over the whole row takes every press, its
        // buttons' too. The row's empty parts let a press through to the
        // frame under it, which drags the window.
    }

    /// Puts the last button's glyph as far from the window's right edge as
    /// the window's buttons are from its left.
    private static var toggleInset: CGFloat { 4 }

    private var toolStrip: some View {
        ToolStrip(
            tabs: toolTabs, selected: place.tab, select: { place.select($0) }, newTab: { place.show(.newTab) }
        ) {
            HStack(spacing: 2) {
                BarButton(
                    symbol: place.toolsWide ? .minimize2 : .maximize2,
                    help: place.toolsWide ? "Show the chat (⇧⌥⌘I)" : "Expand tools (⇧⌥⌘I)"
                ) { place.toolsWide.toggle() }
                toolToggle
            }
        }
        .padding(.trailing, Self.toggleInset)
    }

    private var toolTabs: [ToolTabItem] {
        let opened = content.opened
        // Terminals in one folder are named alike: the second is "amux 2".
        var named: [String: Int] = [:]
        return place.tabs.map { tab in
            switch tab {
            case .review:
                return ToolTabItem(id: tab, symbol: .review, title: "Review") { opened?.actions.closeReview() }
            case .files(let id):
                let files = opened?.files[id]
                return ToolTabItem(
                    id: tab, symbol: files?.file == nil ? .folder : .fileText, title: files?.title ?? FilesWords.files
                ) { opened?.actions.closeFiles(id) }
            case .terminal(let id):
                let terminal = opened?.terminalTabs[id]
                let name = terminal.map(TerminalWords.name) ?? "Terminal"
                named[name, default: 0] += 1
                let count = named[name, default: 1]
                return ToolTabItem(
                    id: tab, symbol: .terminal, title: count == 1 ? name : "\(name) \(count)",
                    standing: .init(terminal)
                ) { opened?.actions.closeTerminal(id) }
            case .browser(let id):
                return ToolTabItem(id: tab, symbol: .globe, title: opened?.browserTitles[id] ?? "Page") {
                    opened?.actions.closeBrowser(id)
                }
            case .newTab:
                return ToolTabItem(id: tab, symbol: nil, title: "New Tab") { place.close(tab) }
            }
        }
    }

    /// The room the window's buttons, the sidebar toggle and history take.
    private static var leftCluster: CGFloat { Metrics.windowButtons + 3 * 28 + 2 * 6 + 8 }

    /// Shows or hides the tool window.
    @ViewBuilder private var toolToggle: some View {
        if place.offersTools(
            native: ownAgent == nil, previews: content.opened?.previewDevice != nil,
            terminals: content.opened?.terminals?.offered == true) {
            BarButton(
                symbol: .panelRight, help: inspecting ? "Hide tools (⌥⌘I)" : "Show tools (⌥⌘I)", active: inspecting
            ) { place.toolsOpen.toggle() }
        }
    }

    /// Back and forward through the agents opened and the New Agent page.
    private var history: some View {
        HStack(spacing: 6) {
            BarButton(symbol: .arrowLeft, help: "Back (⌘[)", disabled: !place.canGoBack(where: exists)) {
                place.goBack(where: exists)
            }
            BarButton(symbol: .arrowRight, help: "Forward (⌘])", disabled: !place.canGoForward(where: exists)) {
                place.goForward(where: exists)
            }
        }
    }

    // MARK: - The workspace window

    private func workspace(_ layout: ColumnLayout) -> some View {
        HStack(spacing: 0) {
            if layout.showsSidebar {
                HStack(spacing: 0) {
                    surfaceSidebar
                        .frame(width: layout.sidebar - 1)
                        .frame(maxHeight: .infinity)
                        .background(Palette.sidebar)
                        .clipped()
                    ColumnEdge(width: width($storedSidebar), range: Metrics.sidebarRange)
                }
                .transition(Uncovered(edge: .leading))
            }
            if !layout.wide {
                centre
                    .frame(minWidth: ColumnLayout.centre, maxWidth: .infinity)
            }
            if inspecting {
                HStack(spacing: 0) {
                    if !layout.wide {
                        ColumnEdge(width: width($storedInspector), range: Metrics.inspectorRange, trailing: true)
                            .frame(width: 1)
                    }
                    VStack(spacing: 0) {
                        if layout.wide { notices }
                        inspector.frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    .frame(width: layout.wide ? nil : layout.inspector - 1)
                    .frame(maxWidth: layout.wide ? .infinity : nil)
                }
                .transition(Uncovered(edge: .trailing))
            }
        }
    }

    private func width(_ stored: Binding<Double>) -> Binding<CGFloat> {
        Binding(get: { CGFloat(stored.wrappedValue) }, set: { stored.wrappedValue = Double($0) })
    }

    @ViewBuilder private var surfaceSidebar: some View {
        switch place.surface {
        case .agents:
            FleetSidebar(content: content, place: $place, search: $search, actions: actions, edits: edits)
        case .hosts:
            HostsSidebar(content: content, place: $place, actions: actions)
        case .usage:
            UsageSidebar(page: content.usage, place: $place)
        }
    }

    private var centre: some View {
        VStack(spacing: 0) {
            notices
            detail
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()
        }
    }

    /// The open agent as a path: its repository's tile and name, the agent
    /// that started it when it has a parent, and its own name, a menu of
    /// what can be done to it and its relatives; then its host when that is
    /// not this Mac. Else what the centre shows. What it can leave out goes
    /// as the room runs out — the repository's name, then the host — each
    /// only once the whole name would otherwise be cut, and the agent's
    /// name truncates last. With the chat `hidden` behind the tools, the
    /// name says when the agent needs the person.
    @ViewBuilder private func chatToolbar(hidden: Bool) -> some View {
        if place.surface == .agents, let agent = place.agent, let row = content.row(agent) {
            let waits = hidden && row.waitsOnYou
            HStack(spacing: 6) {
                ViewThatFits(in: .horizontal) {
                    agentPath(row, repository: true, host: true, waits: waits)
                    agentPath(row, repository: false, host: true, waits: waits)
                    agentPath(row, repository: false, host: false, waits: waits)
                    agentPath(row, repository: false, host: false, truncating: true, waits: waits)
                }
                if !hidden { Spacer(minLength: 8) }
            }
            .font(.ui(.row))
            .help("\(PlaceNames.host(row.hostName)) · \(PlaceNames.path(row.workingDirectory))")
        } else if place.surface == .agents {
            // Also an agent still being made, which the fleet does not
            // list yet: its chat opened as it was sent for.
            Text("New Agent").font(.ui(.row, weight: .medium))
        } else if place.surface == .hosts, let host = place.host.flatMap(content.device) {
            Text(PlaceNames.host(host.name)).font(.ui(.row, weight: .medium))
        } else if place.surface == .usage {
            Text(content.usage.account(place.account)?.providerName ?? "Overview").font(.ui(.row, weight: .medium))
        }
    }

    /// One variant of the open agent's path, for the toolbar to pick the
    /// fullest that fits; the last truncates the agent's name.
    private func agentPath(
        _ row: FleetRow, repository: Bool, host: Bool, truncating: Bool = false, waits: Bool
    ) -> some View {
        HStack(spacing: 6) {
            RepositoryTile(repository: row.card.repository, size: 16, native: row.native)
            if repository {
                Text(row.card.place)
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .fixedSize()
                separator
            }
            if let parent = content.opened?.family?.parent {
                Button(parent.name.isEmpty ? String(localized: "New agent") : parent.name) { place.agent = parent.agent }
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .fixedSize(horizontal: !truncating, vertical: false)
                    .layoutPriority(-1)
                    .help("Open the agent that started it")
                separator
            }
            Menu {
                AgentMenu(row: row, actions: actions, edits: edits)
                LineageItems(family: content.opened?.family) { place.agent = $0 }
            } label: {
                HStack(spacing: 4) {
                    Text(row.name).fontWeight(.medium).lineLimit(1)
                    if waits { Color.clear.frame(width: NeedsYouMark.size, height: 1).padding(.horizontal, 2) }
                    Icon(.chevronDown, size: 12).foregroundStyle(Palette.textTertiary)
                }
                .padding(.horizontal, 6)
                .frame(height: 28)
                .contentShape(Rectangle())
            }
            .menuStyle(.button)
            .buttonStyle(HoverButtonStyle())
            .menuIndicator(.hidden)
            .fixedSize(horizontal: !truncating, vertical: false)
            .layoutPriority(1)
            // Over the room the menu's words leave it, so a click on it is
            // its own.
            .overlay(alignment: .trailing) {
                if waits {
                    Button { place.toolsWide = false } label: { NeedsYouMark().contentShape(Circle()) }
                        .buttonStyle(.plain)
                        .help("Waiting on you: show the chat")
                        .accessibilityLabel("Waiting on you. Show the chat")
                        .padding(.trailing, 6 + 12 + 4 + 2)
                }
            }
            .padding(.leading, -6)
            if host, row.card.agent.host != content.thisMac?.hostId {
                Text(PlaceNames.host(row.hostName))
                    .font(.ui(.caption, weight: .medium))
                    .foregroundStyle(Palette.textSecondary)
                    .padding(.horizontal, 6)
                    .frame(height: 18)
                    .background(RoundedRectangle(cornerRadius: Radius.tag, style: .continuous).fill(Palette.well))
                    .fixedSize()
                    .padding(.leading, 4)
            }
        }
    }

    private var separator: some View {
        Text("/").foregroundStyle(Palette.textQuaternary)
    }

    @ViewBuilder private var notices: some View {
        if let problem = content.problem {
            Notice(text: problem, symbol: .triangleAlert, tint: Palette.failure, dismiss: actions.dismissProblem)
        }
        // One that has unpaired this Mac since is not "Paired with studio".
        let unpaired = place.surface == .hosts && place.host.flatMap(content.device)?.line == .unpaired
        if let note = content.note, !unpaired {
            Notice(text: note, symbol: .circleCheck, tint: Palette.textSecondary, dismiss: actions.dismissNote)
        }
    }
}

extension MainScreen where Inspector == EmptyView {
    public init(
        content: MainContent, place: Binding<Place>, actions: MainActions = MainActions(),
        @ViewBuilder detail: () -> Detail
    ) {
        self.init(content: content, place: place, actions: actions, detail: detail, inspector: { EmptyView() })
    }
}

/// One line across the top of the centre, about something that happened.
private struct Notice: View {
    let text: String
    let symbol: AmuxIcon
    let tint: Color
    var dismiss: (@MainActor () -> Void)?

    var body: some View {
        HStack(spacing: 8) {
            Icon(symbol, size: 14).foregroundStyle(tint)
            Text(text).foregroundStyle(Palette.textSecondary).textSelection(.enabled)
            Spacer()
            if let dismiss {
                BarButton(symbol: .x, help: "Dismiss", size: 12) { dismiss() }
            }
        }
        .font(.ui(.body))
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(Palette.hover)
    }
}

/// The centre with nothing open in it.
public struct EmptyCentre: View {
    let surface: Surface
    let newAgent: @MainActor () -> Void

    public init(surface: Surface, newAgent: @escaping @MainActor () -> Void = {}) {
        self.surface = surface
        self.newAgent = newAgent
    }

    public var body: some View {
        VStack(spacing: 12) {
            switch surface {
            case .agents:
                Text("Pick an agent, or start one.")
                    .foregroundStyle(Palette.textSecondary)
                Button("New Agent", action: newAgent)
                    .controlSize(.large)
            case .hosts, .usage:
                EmptyView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Its content at the width it asks for, up to `width`.
private struct AtMost: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let offered = ProposedViewSize(width: min(proposal.width ?? width, width), height: proposal.height)
        return subviews.first?.sizeThatFits(offered) ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(
            at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading, proposal: ProposedViewSize(bounds.size))
    }
}

/// A column at the window's `edge` stands still while the chat's edge slides
/// off it, or back over it, so the two never show through each other.
private struct Uncovered: Transition {
    let edge: HorizontalEdge

    /// Under Reduce Motion SwiftUI otherwise fades the column in place,
    /// over a chat that is still there.
    static let properties = TransitionProperties(hasMotion: false)

    func body(content: Content, phase: TransitionPhase) -> some View {
        content.clipShape(Strip(shown: phase.isIdentity ? 1 : 0, edge: edge))
    }

    /// The share of the column against its edge of the window.
    struct Strip: Shape {
        var shown: CGFloat
        let edge: HorizontalEdge

        var animatableData: CGFloat {
            get { shown }
            set { shown = newValue }
        }

        func path(in rect: CGRect) -> Path {
            // At rest the handle that resizes the column reaches past it.
            guard shown < 1 else { return Path(rect.insetBy(dx: -8, dy: 0)) }
            let width = rect.width * max(0, shown)
            return Path(CGRect(
                x: edge == .leading ? rect.minX : rect.maxX - width, y: rect.minY, width: width, height: rect.height))
        }
    }
}

/// The tool column's hairline and what is past it. The title row and the
/// window under it each draw theirs with this, so the short divider between
/// the toolbars stands on the long one between the chat and the tools at
/// any width.
private struct ToolColumn<Edge: View, Content: View>: View {
    let layout: ColumnLayout
    @ViewBuilder let edge: Edge
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: 0) {
            edge.frame(width: 1)
            content.frame(width: layout.inspector - 1)
        }
    }
}

/// How the windows share a frame too narrow for all three columns at their
/// widths: the tool window gives way to its narrowest first, then the
/// sidebar to its own, then the sidebar steps aside, so the chat never
/// drops below a readable width. The window's least width fits the rail,
/// the chat, and the narrowest tool window while it is open
/// (`MainWindowSize.least`).
/// A `wide` tool window has the chat's room too, and the sidebar stays
/// beside it wherever both fit.
/// `width` is the frame's room past the rail and the right-hand gap; the
/// sidebar's and the tool column's widths include their hairlines.
struct ColumnLayout {
    static let centre: CGFloat = 380
    static let narrowestSidebar = Metrics.sidebarRange.lowerBound + 1
    static let narrowestInspector = Metrics.inspectorRange.lowerBound + 1

    let showsSidebar: Bool
    let sidebar: CGFloat
    let inspector: CGFloat
    /// The tool window hides the chat.
    let wide: Bool

    init(width: CGFloat, sidebar: CGFloat, inspector: CGFloat, wide: Bool = false) {
        self.wide = wide && inspector > 0
        let centre = self.wide ? 0 : Self.centre
        let least = inspector > 0 ? Self.narrowestInspector : 0
        showsSidebar = sidebar > 0 && Self.narrowestSidebar + centre + least <= width
        self.sidebar = showsSidebar ? max(Self.narrowestSidebar, min(sidebar, width - centre - least)) : 0
        let room = width - self.sidebar - centre
        self.inspector = inspector > 0 ? max(least, self.wide ? room : min(inspector, room)) : 0
    }
}

/// The smallest the main window goes.
public enum MainWindowSize {
    /// Wide enough for the rail and a readable chat, and the narrowest tool
    /// window beside it while it is open; tall enough for setting up's
    /// screens. Without the tools it fits half a 13-inch screen.
    public static func least(tools: Bool) -> CGSize {
        CGSize(
            width: Metrics.rail + ColumnLayout.centre + (tools ? ColumnLayout.narrowestInspector : 0) + Metrics.gap,
            height: 560)
    }

    /// The window's size the first time it opens.
    public static let first = CGSize(width: 1280, height: 820)
}

/// Opens an agent's rename and delete, which the window asks about in its
/// own alert and sheet whichever menu asked.
struct AgentEdits {
    let rename: @MainActor (FleetRow) -> Void
    let delete: @MainActor (FleetRow) -> Void
}

/// What can be done to an agent: one menu, for its row, its title and the
/// menu bar's Agent menu, so each offers the same things in the same order.
struct AgentMenu: View {
    let row: FleetRow
    let actions: MainActions
    let edits: AgentEdits
    /// In the menu bar, where the items show their shortcuts.
    var menuBar = false

    var body: some View {
        let agent = row.card.agent
        if actions.reveals(agent) {
            Button("Open in \(actions.folderApp())") { actions.openFolder(agent) }
                .keyboardShortcut(menuBar ? KeyboardShortcut("o") : nil)
            Button("Show in Finder") { actions.reveal(agent) }
                .keyboardShortcut(menuBar ? KeyboardShortcut("r", modifiers: [.option, .command]) : nil)
            Divider()
        }
        if row.pinned {
            Button("Unpin") { actions.act(.unfile, agent) }
        } else if row.pinnable {
            Button("Pin") { actions.act(.pin, agent) }
        }
        if row.closed {
            Button("Unsettle") { actions.act(.unfile, agent) }
        } else if row.card.closeHeld {
            Button("Don’t Settle") { actions.act(.cancelClose, agent) }
        } else {
            Button("Settle") { actions.act(.close, agent) }
        }
        Button("Rename…") { edits.rename(row) }
        // A provider subagent goes with its parent, which deletes it.
        if !row.native {
            Divider()
            Button("Delete…", role: .destructive) { edits.delete(row) }
        }
    }
}

/// What the menu bar acts on in the window in front: its open agent, and
/// its sidebar as the window shows it, which the window's width can have
/// set aside for the tools.
public struct MainCommands {
    let row: FleetRow?
    let actions: MainActions
    let edits: AgentEdits
    public let sidebarShown: Bool
    public let toggleSidebar: @MainActor () -> Void
}

extension FocusedValues {
    @Entry public var mainCommands: MainCommands?
}

/// The menu bar's Agent menu: the open agent's menu, or its items greyed
/// out when no agent is open.
public struct AgentCommandItems: View {
    let commands: MainCommands?

    public init(commands: MainCommands?) {
        self.commands = commands
    }

    public var body: some View {
        if let commands, let row = commands.row {
            AgentMenu(row: row, actions: commands.actions, edits: commands.edits, menuBar: true)
        } else {
            Button("Open in Editor") {}
                .keyboardShortcut("o")
                .disabled(true)
            Button("Show in Finder") {}
                .keyboardShortcut("r", modifiers: [.option, .command])
                .disabled(true)
        }
    }
}
