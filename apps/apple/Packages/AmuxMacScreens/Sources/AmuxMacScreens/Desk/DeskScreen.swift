import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The main window as the core has it: the rail, the list beside the chat,
/// the chat or the page in the middle, and the tool window, under one title
/// row. What shows where is the core's; how wide each column is, and
/// whether the list fits beside the rest, is the window's, which tells the
/// core.
public struct DeskScreen<Sidebar: View, Detail: View, Inspector: View>: View {
    let mirror: DeskMirror
    let sidebar: Sidebar
    let detail: Detail
    let inspector: Inspector

    @Environment(\.desk) private var desk
    /// The columns' widths as the person last dragged them, kept across
    /// launches.
    @AppStorage("sidebarWidth") private var storedSidebar = Double(Metrics.sidebar)
    @AppStorage("inspectorWidth") private var storedInspector = Double(Metrics.inspector)
    /// In full screen the window's buttons are gone from the title row, and
    /// so is the room the row keeps for them.
    @State private var fullScreen = false

    public init(
        mirror: DeskMirror, @ViewBuilder sidebar: () -> Sidebar, @ViewBuilder detail: () -> Detail,
        @ViewBuilder inspector: () -> Inspector
    ) {
        self.mirror = mirror
        self.sidebar = sidebar()
        self.detail = detail()
        self.inspector = inspector()
    }

    private var frame: Parts<DeskFrame> { mirror.frame }
    private var tools: ToolsView? { frame.tools }
    private var inspecting: Bool { tools?.open == true }

    public var body: some View {
        GeometryReader { window in
            let wanted = frame.sidebar.on
            let layout = ColumnLayout(
                width: window.size.width - Metrics.rail - Metrics.gap,
                sidebar: CGFloat(storedSidebar) + 1,
                inspector: inspecting ? CGFloat(storedInspector) + 1 : 0, wide: tools?.wide == true)
            VStack(spacing: 0) {
                titleRow(layout, sidebar: wanted && layout.showsSidebar)
                    .frame(width: window.size.width - Metrics.gap, height: Metrics.titleRow, alignment: .leading)
                    .clipped()
                HStack(spacing: 0) {
                    DeskRail(mirror: mirror).frame(width: Metrics.rail)
                        // The usage glance is drawn out beside the rail, over the
                        // workspace drawn after it.
                        .zIndex(1)
                    // One rounded window on the frame: the list, the chat and
                    // the tools, hairlines between them.
                    workspace(layout, sidebar: wanted && layout.showsSidebar)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .onFrame()
                }
                .padding(.bottom, Metrics.gap)
            }
            .overlay { GoToFileOverlay(mirror: mirror) }
            // Round both rows, so their columns end at the same edge.
            .padding(.trailing, Metrics.gap)
            .background {
                // The frame stands in for the title bar wherever nothing on
                // it takes the pointer: it drags the window, and a
                // double-click does what the person set for a title bar's.
                Palette.frame.overlay { WindowGround() }
            }
            .ignoresSafeArea(.container, edges: .top)
            .onChange(of: layout.showsSidebar, initial: true) { _, fits in
                desk.send(.sidebar(.fits(fits)))
            }
        }
        .textTiers()
        .windowChrome(fullScreen: $fullScreen)
        // Another chat comes with its own tool window, open or shut, at once:
        // only opening or shutting it slides.
        .transaction(value: frame.chat) {
            $0.animation = nil
            $0.disablesAnimations = true
        }
        .animation(.snappy(duration: 0.2), value: frame.sidebar.on)
        .animation(.snappy(duration: 0.2), value: inspecting)
        .animation(.snappy(duration: 0.2), value: tools?.wide)
        .modifier(AgentQuestions(pages: mirror.shared.pages))
    }

    // MARK: - The title row

    /// The frame's top, its parts over the columns under them: over the
    /// rail and sidebar, the sidebar toggle and back and forward; over the
    /// chat, the open agent's name and menu; over the tool column, past a
    /// short divider, the tools' tabs.
    private func titleRow(_ layout: ColumnLayout, sidebar: Bool) -> some View {
        let menu = frame.menu
        let shown = sidebar ? layout.sidebar : 0
        let left = max(
            Metrics.rail + shown,
            fullScreen ? Self.leftCluster - Metrics.windowButtons + 12 : Self.leftCluster)
        return HStack(spacing: 0) {
            HStack(spacing: 6) {
                BarButton(
                    symbol: sidebar ? .panelLeftClose : .panelLeftOpen,
                    help: sidebar ? "Hide sidebar (⌃⌘S)" : "Show sidebar (⌃⌘S)"
                ) { desk.press(menu.sidebar) }
                BarButton(symbol: .arrowLeft, help: menu.back.why.map(ChatWords.why) ?? "Back (⌘[)", disabled: menu.back.ready == nil) {
                    desk.press(menu.back)
                }
                BarButton(symbol: .arrowRight, help: menu.forward.why.map(ChatWords.why) ?? "Forward (⌘])", disabled: menu.forward.ready == nil) {
                    desk.press(menu.forward)
                }
            }
            .padding(.leading, fullScreen ? 12 : Metrics.windowButtons)
            .frame(width: left, alignment: .leading)
            if layout.wide {
                AtMost(width: 420) { TitleName(mirror: mirror, hidden: true) }
                    .padding(.leading, 10)
                    .padding(.trailing, 8)
                    .layoutPriority(1)
            } else {
                TitleName(mirror: mirror, hidden: false)
                    .padding(.leading, 10)
                    .padding(.trailing, 6)
                    .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
            }
            if let update = mirror.shared.pages.update {
                ActButton(update.restart) { Text("Restart to Update") }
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
                toolToggle.padding(.trailing, 4)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The room the window's buttons, the sidebar toggle and history take.
    private static var leftCluster: CGFloat { Metrics.windowButtons + 3 * 28 + 2 * 6 + 8 }

    @ViewBuilder private var toolStrip: some View {
        if let tools {
            ToolStrip(
                tabs: ToolTabNames.items(tools, chat: mirror.chat, desk: desk), selected: tools.tabs.first(where: \.front)?.id,
                select: { id in if let tab = tools.tabs.first(where: { $0.id == id }) { desk.press(tab.show) } },
                newTab: { desk.press(tools.newTab) }
            ) {
                HStack(spacing: 2) {
                    BarButton(
                        symbol: tools.wide ? .minimize2 : .maximize2,
                        help: tools.wide ? "Show the chat (⇧⌥⌘I)" : "Expand tools (⇧⌥⌘I)"
                    ) { desk.press(frame.menu.wide) }
                    toolToggle
                }
            }
            .padding(.trailing, 4)
        }
    }

    /// Shows or hides the tool window.
    @ViewBuilder private var toolToggle: some View {
        if frame.menu.tools.shown {
            BarButton(
                symbol: .panelRight,
                help: frame.menu.tools.why.map(ChatWords.why) ?? (inspecting ? "Hide tools (⌥⌘I)" : "Show tools (⌥⌘I)"),
                active: inspecting,
                disabled: frame.menu.tools.ready == nil
            ) { desk.press(frame.menu.tools) }
        }
    }

    // MARK: - The workspace window

    private func workspace(_ layout: ColumnLayout, sidebar shows: Bool) -> some View {
        HStack(spacing: 0) {
            if shows {
                HStack(spacing: 0) {
                    sidebar
                        .frame(width: layout.sidebar - 1)
                        .frame(maxHeight: .infinity)
                        .background(Palette.sidebar)
                        .clipped()
                    ColumnEdge(width: width($storedSidebar), range: Metrics.sidebarRange)
                }
                .transition(Uncovered(edge: .leading))
            }
            if !layout.wide {
                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .clipped()
                    .frame(minWidth: ColumnLayout.centre, maxWidth: .infinity)
            }
            if inspecting {
                HStack(spacing: 0) {
                    if !layout.wide {
                        ColumnEdge(width: width($storedInspector), range: Metrics.inspectorRange, trailing: true)
                            .frame(width: 1)
                    }
                    inspector.frame(maxWidth: .infinity, maxHeight: .infinity)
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
}

/// What the title row says over the middle: the open agent's place and
/// name, a menu of what can be done to it, and its device when that is
/// not this Mac; else what the middle shows.
private struct TitleName: View {
    let mirror: DeskMirror
    /// The chat is behind the tools, so the name says when the agent needs
    /// the person.
    let hidden: Bool
    @Environment(\.desk) private var desk

    var body: some View {
        let frame = mirror.frame
        switch frame.rail {
        case .agents:
            if let chat = mirror.chat {
                agent(chat.parts.agent, in: chat.id)
            } else {
                Text("New Agent").font(.ui(.row, weight: .medium))
            }
        case .devices:
            Text("Devices").font(.ui(.row, weight: .medium))
        case .usage:
            Text("Usage").font(.ui(.row, weight: .medium))
        }
    }

    @ViewBuilder private func agent(_ agent: AgentView, in chat: ChatId) -> some View {
        let card = agent.card
        let waits = hidden && card?.state == .needsYou
        HStack(spacing: 6) {
            if let card {
                RepositoryTile(repository: card.repository, size: 16, native: card.native)
                Text(card.place)
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .layoutPriority(-1)
                Text("/").foregroundStyle(Palette.textQuaternary)
            }
            if let parent = agent.parent {
                Button(parent.name.isEmpty ? String(localized: "New agent") : parent.name) {
                    desk.send(.openChat(ChatId(profile: chat.profile, agent: parent.agent)))
                }
                .buttonStyle(.plain)
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .layoutPriority(-1)
                .help("Open the agent that started it")
                Text("/").foregroundStyle(Palette.textQuaternary)
            }
            Menu {
                if let menu = agent.menu { AgentMenuItems(menu) }
            } label: {
                HStack(spacing: 4) {
                    Text(agent.name).fontWeight(.medium).lineLimit(1)
                    if waits { NeedsYouMark().padding(.horizontal, 2) }
                    Icon(.chevronDown, size: 12).foregroundStyle(Palette.textTertiary)
                }
                .padding(.horizontal, 6)
                .frame(height: 28)
                .contentShape(Rectangle())
            }
            .menuStyle(.button)
            .buttonStyle(HoverButtonStyle())
            .menuIndicator(.hidden)
            .disabled(agent.menu == nil)
            .fixedSize()
            .layoutPriority(1)
            .padding(.leading, -6)
            if let card, !card.host.isEmpty, card.hostReach != .online(.local) {
                Text(PlaceNames.host(card.host))
                    .font(.ui(.caption, weight: .medium))
                    .foregroundStyle(Palette.textSecondary)
                    .padding(.horizontal, 6)
                    .frame(height: 18)
                    .background(RoundedRectangle(cornerRadius: Radius.tag, style: .continuous).fill(Palette.well))
                    .fixedSize()
                    .padding(.leading, 4)
            }
            if !hidden { Spacer(minLength: 8) }
        }
        .font(.ui(.row))
    }
}

/// The frame's left column: Agents and Devices as tiles, the one in front
/// drawn as a small window of the same stuff as the windows beside it, with
/// usage, Settings and the profile at its foot. It has no ground of its
/// own: it is the frame, and the window drags from its empty part.
struct DeskRail: View {
    let mirror: DeskMirror
    @Environment(\.desk) private var desk

    var body: some View {
        let frame = mirror.frame
        let menu = frame.menu
        let pages = mirror.shared.pages
        VStack(spacing: 8) {
            RailTile(
                symbol: .home, title: "Agents", shortcut: 1, selected: frame.rail == .agents,
                waiting: (pages.agents?.needYou ?? 0) > 0
            ) { desk.press(menu.agents) }
            RailTile(
                symbol: .devices, title: "Devices", shortcut: 2, selected: frame.rail == .devices,
                waiting: !pages.devicesAround.asks.isEmpty || pages.devicesAround.new
            ) { desk.press(menu.devices) }
            Spacer()
            UsageRailButton(mirror: mirror)
            RailTile(symbol: .settings, title: "Settings", shortcut: nil, selected: false, waiting: false) {
                desk.press(menu.settings)
            }
            ProfileMenu(pages: pages)
                .frame(width: Metrics.railButton, height: Metrics.railButton)
                .padding(.bottom, Metrics.gap)
        }
        // The first button centres on the sidebar's search row.
        .padding(.top, (Metrics.bar - Metrics.railButton) / 2)
        .frame(width: Metrics.railButton)
        .frame(maxHeight: .infinity)
        .frame(width: Metrics.rail)
    }
}

private struct RailTile: View {
    let symbol: AmuxIcon
    let title: String
    let shortcut: Int?
    let selected: Bool
    /// Something there waits for the person.
    let waiting: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Icon(symbol, size: 18, solid: selected)
                .foregroundStyle(selected ? AnyShapeStyle(.primary) : AnyShapeStyle(Palette.textTertiary))
                .frame(width: Metrics.railButton, height: Metrics.railButton)
                .background(
                    RoundedRectangle(cornerRadius: Radius.rail, style: .continuous)
                        .fill(selected || hovering ? Palette.hover : .clear))
                .contentShape(Rectangle())
                .overlay(alignment: .topTrailing) {
                    // A dot and nothing to read: the list says how many.
                    if waiting {
                        Circle().fill(Palette.accent)
                            .frame(width: 8, height: 8)
                            .overlay(Circle().stroke(Palette.frame, lineWidth: 1.5))
                            .offset(x: -5, y: 5)
                    }
                }
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(shortcut.map { "\(title) (⌘\($0))" } ?? title)
        .accessibilityLabel(waiting ? "\(title), waiting for you" : title)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The profile in front's picture: switches profiles, and signs in or out.
private struct ProfileMenu: View {
    let pages: Parts<Pages>

    var body: some View {
        let lines = pages.accounts?.accounts ?? pages.account.map { [$0.account] } ?? []
        let front = lines.first(where: \.inFront) ?? pages.account?.account
        Menu {
            if let front {
                Section(front.email.isEmpty ? Self.name(front) : front.email) {
                    if let signing = pages.account?.signingIn {
                        Text(signing.code.map { "Signing in (\($0.code))…" } ?? "Signing in…")
                        ActButton("Cancel Sign In", signing.cancel)
                    }
                    ActButton("Sign In…", front.signIn)
                    ActButton("Sign Out", front.signOut)
                }
            }
            if lines.count > 1 {
                Section("Profiles") {
                    ForEach(lines, id: \.profile) { line in
                        ActButton(line.switch) {
                            Text(Self.name(line)) + Text(line.inFront ? "  ✓" : "")
                        }
                    }
                }
            }
        } label: {
            ProfilePicture(url: front?.pictureUrl ?? "", name: front.map(Self.name) ?? "?", size: 24)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(front.map(Self.name) ?? "Profile")
        .accessibilityLabel("Profile: \(front.map(Self.name) ?? "none")")
    }

    static func name(_ line: ProfileLine) -> String { line.name.isEmpty ? line.label : line.name }
}

/// An account's picture, or its initial while there is none.
struct ProfilePicture: View {
    let url: String
    let name: String
    var size: CGFloat = 28

    var body: some View {
        AsyncImage(url: URL(string: url)) { image in
            image.resizable().scaledToFill()
        } placeholder: {
            Text(String(name.prefix(1)).uppercased())
                .font(.system(size: size * 0.42, weight: .semibold, design: .rounded))
                .foregroundStyle(.primary)
                // Rounded capitals centred by their line sit high.
                .offset(y: size * 0.04)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Palette.raised)
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .overlay(Circle().strokeBorder(Palette.line))
    }
}

/// What the core asks before it settles, renames or deletes an agent, asked
/// the same whichever menu asked for it.
private struct AgentQuestions: ViewModifier {
    let pages: Parts<Pages>
    @Environment(\.desk) private var desk

    func body(content: Content) -> some View {
        let question = pages.agents?.question
        content
            .alert(title(question), isPresented: asking(question, settle: true)) {
                if case .settle(_, _, let settle, let cancel)? = question {
                    Button("Cancel", role: .cancel) { desk.press(cancel) }
                    Button("Settle", role: .destructive) { desk.press(settle) }
                }
            } message: {
                if case .settle(let card, let warning, _, _)? = question { Text(Self.settling(card, warning)) }
            }
            .sheet(isPresented: asking(question, settle: false)) {
                switch question {
                case .rename(let card, let name, let refused, let rename, let cancel)?:
                    RenameSheet(profile: pages.agents?.profile ?? ByteKey(), card: card, name: name, refused: refused, rename: rename, cancel: cancel)
                case .delete(let card, let warning, let delete, let cancel)?:
                    DeleteSheet(card: card, warning: warning, delete: delete, cancel: cancel)
                default:
                    EmptyView()
                }
            }
    }

    /// What settling it cuts short, and whether its conversation can go on.
    static func settling(_ card: FleetCard, _ warning: SettleWarning) -> String {
        let cuts = ChatWords.closeCuts(name: card.name, warning)
        let after =
            ChatWords.settleEndsForGood(provider: card.providerName, warning)
            ?? "Its chat and edits stay, and a message resumes it."
        return [cuts, "Settling stops it now.", after].compactMap { $0 }.joined(separator: " ")
    }

    private func title(_ question: AgentQuestion?) -> String {
        if case .settle(let card, _, _, _)? = question { return "Settle \(card.name)?" }
        return "Settle?"
    }

    /// The alert holds settling; the sheet renaming and deleting. Putting
    /// either away is the core's cancel.
    private func asking(_ question: AgentQuestion?, settle: Bool) -> Binding<Bool> {
        let shown: Bool =
            switch question {
            case .settle?: settle
            case .rename?, .delete?: !settle
            case nil: false
            }
        return Binding(
            get: { shown },
            set: { now in
                guard !now, shown else { return }
                switch question {
                case .settle(_, _, _, let cancel)?, .rename(_, _, _, _, let cancel)?, .delete(_, _, _, let cancel)?:
                    desk.press(cancel)
                case nil: break
                }
            })
    }
}
