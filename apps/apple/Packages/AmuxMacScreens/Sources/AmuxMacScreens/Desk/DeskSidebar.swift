import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The list of agents beside the chat: the New Agent row, the agents in the
/// core's order, those at work in a line each at the foot, and the way to
/// the settled ones and back. The list takes the arrow keys, and the core
/// opens the chat each comes to.
public struct DeskSidebar: View {
    let mirror: DeskMirror
    let active: Bool
    @Environment(\.desk) private var desk
    @FocusState private var listFocused: Bool
    @FocusState private var searching: Bool
    @State private var height: CGFloat = 0
    @State private var keptList: AgentListView?
    @State private var keptSide: SidebarView?

    public init(mirror: DeskMirror, active: Bool = true) {
        self.mirror = mirror
        self.active = active
    }

    public var body: some View {
        let side = active ? mirror.frame.sidebar : (keptSide ?? mirror.frame.sidebar)
        let liveList = active ? mirror.shared.pages.fleet : nil
        let list = liveList ?? keptList
        Group {
            if let list {
                VStack(spacing: 0) {
                    bar(list, side)
                    if side.newAgent.shown {
                        NewAgentRow(
                            waiting: active ? mirror.frame.waiting : nil,
                            selected: side.lit == nil && (active ? mirror.frame.chat == nil : false)
                        ) {
                            desk.press(side.newAgent)
                        }
                        .padding(.horizontal, 8)
                        .padding(.bottom, 2)
                    }
                    agents(list, side)
                    foot(list, side)
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
                .modifier(SidebarKeys(back: side.showOthers, listFocused: $listFocused, active: active))
            } else {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .onChange(of: liveList, initial: true) { _, now in
            if let now { keptList = now }
        }
        .onChange(of: side, initial: true) { _, now in
            if active { keptSide = now }
        }
    }

    // MARK: - The bar

    @ViewBuilder private func bar(_ list: AgentListView, _ side: SidebarView) -> some View {
        if side.settled {
            WindowBar(leading: 14, rule: false) {
                Text("Settled").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                Spacer()
            }
        } else if side.search {
            WindowBar(leading: 8, rule: false) {
                GivenSearch(
                    given: list.search, field: .agentSearch(list.profile), focused: $searching,
                    submit: { desk.press(list.openFirst) },
                    down: { desk.send(.sidebar(.intoList)) },
                    leave: { desk.send(.sidebar(.leaveSearch)) }
                )
                // Mounted only while drawn, so the core's asking for the
                // keys here brings the field up before it takes them.
                .keysTarget(.field(.agentSearch(list.profile)), focused: $searching, active: active)
            }
        } else {
            WindowBar(leading: 8, rule: false) {
                Button { desk.send(.sidebar(.find)) } label: {
                    HStack(spacing: 8) {
                        Icon(.search, size: 16).foregroundStyle(Palette.textSecondary)
                        Text("Search").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 6)
                    .frame(height: 28)
                    .contentShape(Rectangle())
                }
                .buttonStyle(HoverButtonStyle())
                .help("Search agents (⌘F)")
            }
        }
    }

    /// The shortest sidebar whose offer keeps its picture: under this it
    /// would leave the list two agents.
    private static let pictured: CGFloat = 560

    // MARK: - The rows

    private func agents(_ list: AgentListView, _ side: SidebarView) -> some View {
        let rows = mirror.shared.agents
        let working = list.sections.first { $0.kind == .working }
        let listed = rows.filter { $0.section != .working }
        let atWork = rows.filter { $0.section == .working }
        return ScrollViewReader { reader in
            VStack(spacing: 0) {
                if listed.isEmpty {
                    if atWork.isEmpty {
                        empty(list, side).frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        Spacer(minLength: 0)
                    }
                } else {
                    ScrollView {
                        // One flat list, so a row keeps its identity when it
                        // moves between sections and redraws in its new place.
                        LazyVStack(alignment: .leading, spacing: 2) {
                            ForEach(listed, id: \.row.card.agent) { row in
                                item(row, side.settled ? .settled : .card, side)
                            }
                        }
                        .padding(.horizontal, 8)
                        .padding(.top, 4)
                        .padding(.bottom, 8)
                    }
                    .scrollIndicators(.automatic)
                }
                SetupOfferCard(mirror: mirror, pictured: height >= Self.pictured)
                if let working { atWorkRows(working, atWork, side) }
            }
            .focusable(active)
            .focusEffectDisabled()
            .focused($listFocused)
            .onChange(of: side.lit) { _, now in
                if let now { reader.scrollTo(now) }
            }
        }
    }

    /// The agents at work, which are not news until they stop: a line each
    /// under their heading, fixed at the foot so finding one never takes
    /// scrolling past the rest. Past a third of the sidebar they scroll on
    /// their own.
    private func atWorkRows(_ section: AgentSection, _ rows: [AgentRow], _ side: SidebarView) -> some View {
        let under: CGFloat = 6
        let tall = CGFloat(rows.count) * (FleetRowView.line + 2) - 2 + under
        return VStack(spacing: 0) {
            Rectangle().fill(Palette.line).frame(height: 1)
            WorkingHeading(count: Int(section.count), open: !section.folded) {
                withAnimation(.snappy(duration: 0.2)) { desk.press(section.fold) }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            if !rows.isEmpty {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(rows, id: \.row.card.agent) { item($0, .working, side) }
                    }
                    .padding(.horizontal, 8)
                    .padding(.bottom, under)
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(height: min(tall, max(height / 3, FleetRowView.line + under)))
            }
        }
    }

    private func item(_ row: AgentRow, _ shape: FleetRowView.Shape, _ side: SidebarView) -> some View {
        // Bucket `now` to 10-second steps so unrelated rows stay equal across
        // rapid streaming updates instead of busting SwiftUI's diff every frame.
        let now = Date(timeIntervalSinceReferenceDate: floor(Date().timeIntervalSinceReferenceDate / 10) * 10)
        return FleetRowView(
            row: row.row, now: now, selected: side.lit == row.row.card.agent, quick: quick(row.menu),
            shape: shape
        )
        .equatable()
        .id(row.row.card.agent)
        .onTapGesture {
            desk.press(row.menu.open)
            listFocused = true
        }
        .contextMenu { AgentMenuItems(row.menu) }
    }

    /// What a row offers under the pointer: pinning and settling, the two
    /// things done to many rows in a row.
    private func quick(_ menu: AmuxAppCore.AgentMenu) -> [QuickAction] {
        let desk = desk
        let offered: [(Offer, AmuxIcon, String)] = [
            (menu.unpin, .pinOff, "Unpin"), (menu.pin, .pin, "Pin"), (menu.putBack, .archiveRestore, "Unsettle"),
            (menu.settle, .settled, "Settle"),
        ]
        return offered.compactMap { offer, symbol, help in
            offer.ready == nil ? nil : QuickAction(symbol: symbol, help: help) { desk.press(offer) }
        }
    }

    @ViewBuilder private func empty(_ list: AgentListView, _ side: SidebarView) -> some View {
        switch list.nothing {
        case .unknown?:
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
        default:
            VStack(spacing: 12) {
                // No agent anywhere yet: the places the first few will take.
                if case .none? = list.nothing, !side.settled { PlacesToCome().padding(.bottom, 4) }
                Text(emptyWords(list, side))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textTertiary)
                    .multilineTextAlignment(.center)
                Spacer()
            }
            .padding(.horizontal, 8)
            .padding(.top, 14)
            .frame(maxWidth: .infinity)
        }
    }

    private func emptyWords(_ list: AgentListView, _ side: SidebarView) -> String {
        if side.settled { return "Nothing settled yet." }
        if case .noneFound? = list.nothing { return "No agents match “\(list.search.words.text)”." }
        return "Your agents will show up here."
    }

    // MARK: - The foot

    /// The way to the settled agents and, from them, back: one place to
    /// press for both.
    @ViewBuilder private func foot(_ list: AgentListView, _ side: SidebarView) -> some View {
        let settled = list.sections.first { $0.kind == .closed }.map { Int($0.count) } ?? 0
        let others = list.sections.filter { $0.kind != .closed }.reduce(0) { $0 + Int($1.count) }
        if side.showOthers.shown {
            FootRow(title: "Agents", count: others, back: true) { desk.press(side.showOthers) }
                .help("Back (Esc)")
        } else if side.showSettled.shown {
            FootRow(title: "Settled", count: settled, back: false) { desk.press(side.showSettled) }
        }
    }
}

/// The keys the list takes: the arrows walk it, opening the chat each
/// comes to, and Escape leaves the settled agents. Where the core wants
/// the keys in the list, they go once it is on screen.
private struct SidebarKeys: ViewModifier {
    let back: DeskOffer
    var listFocused: FocusState<Bool>.Binding
    let active: Bool
    @Environment(\.desk) private var desk

    func body(content: Content) -> some View {
        content
            .onKeyPress(.upArrow) { active ? walk(.up) : .ignored }
            .onKeyPress(.downArrow) { active ? walk(.down) : .ignored }
            .onKeyPress(.escape) {
                guard active, listFocused.wrappedValue, back.ready != nil else { return .ignored }
                desk.press(back)
                return .handled
            }
            .keysTarget(.agents, focused: listFocused, active: active)
    }

    private func walk(_ arrow: Walk) -> KeyPress.Result {
        guard listFocused.wrappedValue else { return .ignored }
        desk.send(.sidebar(.walk(arrow)))
        return .handled
    }
}

/// The search, its words the core's: each edit goes to it, and words it
/// changes come back in.
private struct GivenSearch: View {
    let given: Given
    let field: FieldId
    var focused: FocusState<Bool>.Binding
    let submit: () -> Void
    let down: () -> Void
    let leave: () -> Void
    @Environment(\.desk) private var desk
    @State private var text = ""
    @State private var rev: UInt64?

    var body: some View {
        SearchField(text: $text, focused: focused, submit: submit, down: down, leave: leave)
            .onChange(of: given.rev, initial: true) { _, now in
                guard now != rev else { return }
                rev = now
                text = given.words.text
            }
            .onChange(of: text) { _, now in
                guard let rev, now != given.words.text else { return }
                desk.act(fieldTyped(field: field, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
            }
    }
}
