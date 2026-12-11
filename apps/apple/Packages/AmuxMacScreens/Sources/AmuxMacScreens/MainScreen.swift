import AmuxValues
import AmuxWords
import SwiftUI

/// The fleet as the sidebar lists it.
public struct FleetContent: Sendable {
    /// The runtime's sections, in its order, settled agents among them.
    public var sections: [FleetSection]
    /// Whether the runtime has said what it lists: until then an empty list
    /// is not yet read.
    public var loaded: Bool
    /// The clock ages are read against.
    public var now: Date

    public init(sections: [FleetSection] = [], loaded: Bool = true, now: Date = Date()) {
        self.sections = sections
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
    /// How many setting-up steps the window offers to finish.
    public var toFinish: UInt32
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
    /// The open agent's branch, changes, relatives and actions, for the
    /// bars around its chat.
    public var opened: OpenAgentBar?

    public init(
        profiles: [ProfileView], profile: String? = nil, fleet: FleetContent = FleetContent(),
        hosts: [HostView] = [], thisMac: HostView? = nil, toFinish: UInt32 = 0,
        usage: UsagePage = UsagePage(), problem: String? = nil,
        note: String? = nil, signingIn: Bool = false, signInCode: String? = nil,
        updateReady: Bool = false,
        member: @escaping @MainActor (AgentKey) -> FleetRow? = { _ in nil },
        head: @escaping @MainActor (AgentKey) -> AgentKey? = { _ in nil }, opened: OpenAgentBar? = nil
    ) {
        self.profiles = profiles
        self.profile = profile ?? profiles.first?.id
        self.fleet = fleet
        self.hosts = hosts
        self.thisMac = thisMac
        self.toFinish = toFinish
        self.usage = usage
        self.problem = problem
        self.note = note
        self.signingIn = signingIn
        self.signInCode = signInCode
        self.updateReady = updateReady
        self.member = member
        self.head = head
        self.opened = opened
    }

    var current: ProfileView? { profiles.first { $0.id == profile } }

    /// An agent's row, whether the sidebar lists it or a family's head
    /// stands for it there.
    @MainActor public func row(_ agent: AgentKey) -> FleetRow? {
        fleet.row(agent) ?? member(agent)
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
    public var restartToUpdate: @MainActor () -> Void
    public var newAgent: @MainActor () -> Void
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
    /// Whether the agent's folder is on this Mac, for Show in Finder.
    public var reveals: @MainActor (AgentKey) -> Bool
    /// The agent's folder in Finder.
    public var reveal: @MainActor (AgentKey) -> Void
    /// Stops trusting a paired device, by its id's bytes.
    public var unpair: @MainActor ([UInt8]) -> Void

    public init(
        openProfile: @escaping @MainActor (String) -> Void = { _ in },
        signIn: @escaping @MainActor () -> Void = {},
        cancelSignIn: @escaping @MainActor () -> Void = {},
        signOut: @escaping @MainActor () -> Void = {},
        finishSettingUp: @escaping @MainActor () -> Void = {},
        dismissFinishing: @escaping @MainActor () -> Void = {},
        restartToUpdate: @escaping @MainActor () -> Void = {},
        newAgent: @escaping @MainActor () -> Void = {},
        search: @escaping @MainActor (String) -> Void = { _ in },
        act: @escaping @MainActor (AgentAct, AgentKey) -> Void = { _, _ in },
        deleteWarning: @escaping DeleteWarningAsk = { _ in .failure(DeleteUnasked()) },
        dismissProblem: @escaping @MainActor () -> Void = {},
        dismissNote: @escaping @MainActor () -> Void = {},
        reveals: @escaping @MainActor (AgentKey) -> Bool = { _ in false },
        reveal: @escaping @MainActor (AgentKey) -> Void = { _ in },
        unpair: @escaping @MainActor ([UInt8]) -> Void = { _ in }
    ) {
        self.openProfile = openProfile
        self.signIn = signIn
        self.cancelSignIn = cancelSignIn
        self.signOut = signOut
        self.finishSettingUp = finishSettingUp
        self.dismissFinishing = dismissFinishing
        self.restartToUpdate = restartToUpdate
        self.newAgent = newAgent
        self.search = search
        self.act = act
        self.deleteWarning = deleteWarning
        self.dismissProblem = dismissProblem
        self.dismissNote = dismissNote
        self.reveals = reveals
        self.reveal = reveal
        self.unpair = unpair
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
                inspector: inspecting ? inspectorWidth + 1 : 0)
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
        .transaction(value: place.agent) { $0.animation = nil }
        .animation(.snappy(duration: 0.2), value: place.sidebar)
        .animation(.snappy(duration: 0.2), value: place.changes)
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

    private var inspecting: Bool { content.showsTools(place) }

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
            chatToolbar()
                .padding(.leading, 10)
                .padding(.trailing, 6)
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
            if content.updateReady {
                Button("Restart to Update") { actions.restartToUpdate() }
                    .buttonStyle(AccentButtonStyle())
                    .padding(.trailing, 10)
            }
            if inspecting {
                ToolColumn(layout: layout) {
                    Rectangle().fill(Palette.line).frame(height: 16)
                } content: {
                    ToolStrip(
                        tabs: toolTabs, selected: toolTabs.firstIndex { $0.tool == shownTool } ?? 0,
                        select: { if $0 == .review { place.showReview() } else { place.tool = $0 } }
                    ) {
                        toolToggle
                    }
                    .padding(.trailing, Self.toggleInset)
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

    private var shownTool: Tool {
        place.shownTool(native: ownAgent == nil, file: content.opened?.file != nil)
    }

    /// The tools the open agent has: its review, unless it has no folder to
    /// review, and the file opened from its chat. While both stand, the
    /// review's tab has no close of its own: the tools toggle shuts both.
    private var toolTabs: [ToolTabItem] {
        let file = content.opened?.file
        var tabs: [ToolTabItem] = []
        if ownAgent != nil {
            let close: @MainActor () -> Void = { place.changes = false }
            tabs.append(ToolTabItem(
                tool: .review, symbol: .review, title: "Review", counts: nil, close: file == nil ? close : nil))
        }
        if let file {
            tabs.append(ToolTabItem(
                tool: .file, symbol: .fileText, title: file, counts: nil,
                close: { content.opened?.actions.closeFile() }))
        }
        return tabs
    }

    /// The room the window's buttons, the sidebar toggle and history take.
    private static var leftCluster: CGFloat { Metrics.windowButtons + 3 * 28 + 2 * 6 + 8 }

    /// Shows or hides the tool window; while it is hidden, the open agent's
    /// change counts ride on it, so what the window would show is in view.
    @ViewBuilder private var toolToggle: some View {
        if ownAgent != nil || content.opened?.file != nil {
            Button {
                place.changes.toggle()
            } label: {
                HStack(spacing: 6) {
                    if !inspecting, let changes = content.opened?.changes, changes.files > 0 {
                        ChangeCounts(changes: changes).font(.ui(.meta)).offset(y: 1)
                    }
                    Icon(.panelRight, size: 16, optical: false)
                        .foregroundStyle(inspecting ? AnyShapeStyle(.primary) : AnyShapeStyle(Palette.textSecondary))
                }
                .padding(.horizontal, 6)
                .frame(minWidth: 28)
                .frame(height: 26)
                .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle(active: inspecting))
            .help(inspecting ? "Hide tools (⌥⌘I)" : "Show tools (⌥⌘I)")
            .accessibilityLabel(inspecting ? "Hide tools" : "Show tools")
        }
    }

    /// Back and forward through the agents opened.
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
                surfaceSidebar
                    .frame(width: layout.sidebar - 1)
                    .frame(maxHeight: .infinity)
                    .background(Palette.sidebar)
                    .clipped()
                ColumnEdge(width: width($storedSidebar), range: Metrics.sidebarRange)
            }
            centre
                .frame(minWidth: ColumnLayout.centre, maxWidth: .infinity)
            if inspecting {
                ToolColumn(layout: layout) {
                    ColumnEdge(width: width($storedInspector), range: Metrics.inspectorRange, trailing: true)
                } content: {
                    inspector.frame(maxHeight: .infinity)
                }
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
    /// what can be done to it and its relatives; then its branch, and its
    /// host when that is not this Mac. Else what the centre shows. What it
    /// can leave out goes as the room runs out — the repository's name,
    /// then the host, then the branch — each only once the whole name
    /// would otherwise be cut, and the agent's name truncates last.
    @ViewBuilder private func chatToolbar() -> some View {
        if place.surface == .agents, let agent = place.agent, let row = content.row(agent) {
            HStack(spacing: 6) {
                ViewThatFits(in: .horizontal) {
                    agentPath(row, repository: true, host: true, branch: true)
                    agentPath(row, repository: false, host: true, branch: true)
                    agentPath(row, repository: false, host: false, branch: true)
                    agentPath(row, repository: false, host: false, branch: false)
                    agentPath(row, repository: false, host: false, branch: false, truncating: true)
                }
                Spacer(minLength: 8)
            }
            .font(.ui(.row))
            .help("\(PlaceNames.host(row.hostName)) · \(PlaceNames.path(row.workingDirectory))")
        } else if place.surface == .agents, place.agent == nil {
            Text("New Agent").font(.ui(.row, weight: .medium))
        } else if place.surface == .hosts, let id = place.host,
            let host = ([content.thisMac].compactMap { $0 } + content.hosts).first(where: { $0.hostId == id })
        {
            Text(PlaceNames.host(host.name)).font(.ui(.row, weight: .medium))
        } else if place.surface == .usage {
            Text(content.usage.account(place.account)?.providerName ?? "Overview").font(.ui(.row, weight: .medium))
        }
    }

    /// One variant of the open agent's path, for the toolbar to pick the
    /// fullest that fits; the last truncates the agent's name.
    private func agentPath(
        _ row: FleetRow, repository: Bool, host: Bool, branch: Bool, truncating: Bool = false
    ) -> some View {
        HStack(spacing: 6) {
            RepositoryTile(repository: row.card.repository, size: 16, native: row.native)
            if repository {
                Text(row.card.repository?.name ?? FleetCardFace.folder(row))
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .fixedSize()
                separator
            }
            if let parent = content.opened?.family?.parent {
                Button(parent.name.isEmpty ? "agent" : parent.name) { place.agent = parent.agent }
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
            .padding(.leading, -6)
            if branch, let name = content.opened?.branch ?? row.branch, !name.isEmpty {
                HStack(spacing: 4) {
                    Icon(.gitBranch, size: 12)
                    Text(name).font(.mono(.small)).lineLimit(1).fixedSize()
                }
                .foregroundStyle(Palette.textTertiary)
                .padding(.leading, 4)
                // The smaller monospaced line, centred, sits above the
                // title's baseline; this puts them on one.
                .offset(y: 1)
                .help("Branch \(name)")
            }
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
        if let note = content.note {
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
            case .hosts:
                Text("Pick a device to see how it’s connected.")
                    .foregroundStyle(Palette.textSecondary)
            case .usage:
                EmptyView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
/// `width` is the frame's room past the rail and the right-hand gap; the
/// sidebar's and the tool column's widths include their hairlines.
struct ColumnLayout {
    static let centre: CGFloat = 380
    static let narrowestSidebar = Metrics.sidebarRange.lowerBound + 1
    static let narrowestInspector = Metrics.inspectorRange.lowerBound + 1

    let showsSidebar: Bool
    let sidebar: CGFloat
    let inspector: CGFloat

    init(width: CGFloat, sidebar: CGFloat, inspector: CGFloat) {
        let least = inspector > 0 ? Self.narrowestInspector : 0
        showsSidebar = sidebar > 0 && Self.narrowestSidebar + Self.centre + least <= width
        self.sidebar = showsSidebar ? max(Self.narrowestSidebar, min(sidebar, width - Self.centre - least)) : 0
        self.inspector = inspector > 0 ? max(least, min(inspector, width - self.sidebar - Self.centre)) : 0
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
            Button("Show in Finder") {}
                .keyboardShortcut("r", modifiers: [.option, .command])
                .disabled(true)
        }
    }
}

extension MainContent {
    /// Whether the window shows the tools at `place`: the changes in the
    /// open agent's own folder, which a provider subagent does not have, or
    /// a file opened from its chat.
    @MainActor public func showsTools(_ place: Place) -> Bool {
        place.showsTools(native: native(place), file: opened?.file != nil)
    }

    @MainActor public func shownTool(_ place: Place) -> Tool {
        place.shownTool(native: native(place), file: opened?.file != nil)
    }

    @MainActor private func native(_ place: Place) -> Bool { place.agent.flatMap { row($0) }?.native == true }
}
