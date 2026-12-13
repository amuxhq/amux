import AmuxValues
import AmuxWords
import SwiftUI

/// The threads of work the profile reaches, in the runtime's order, with
/// the settled ones behind one row at the foot.
///
/// A row is a family's head: the agent the person started. The agents it
/// started, and the subagents Claude or Codex run for it, are not listed:
/// the head stands for them, saying when one of them needs the person, and
/// they are reached from its chat.
struct FleetSidebar: View {
    let content: MainContent
    @Binding var place: Place
    @Binding var search: String
    let actions: MainActions
    let edits: AgentEdits

    @FocusState private var listFocused: Bool
    @FocusState private var searching: Bool
    /// The bar shows the search field in place of its title.
    @State private var searchShown = false
    @State private var height: CGFloat = 0

    private var fleet: FleetContent { content.fleet }

    var body: some View {
        VStack(spacing: 0) {
            bar
            if order.listsNewAgent {
                NewAgentRow(draft: content.draft, selected: place.agent == nil) {
                    actions.newAgent()
                }
                .padding(.horizontal, 8)
                .padding(.bottom, 2)
            }
            if !place.settled, content.toFinish > 0 {
                FinishSettingUp(count: content.toFinish, actions: actions)
            }
            list
            if !place.settled, search.isEmpty, let offer = content.offer {
                OfferCard(
                    card: offer, pictured: height >= Self.pictured, dismiss: { actions.dismissOffer(offer) },
                    openTrial: actions.openTrial
                )
                // Each makes its own entrance.
                .id(offer)
                .padding(8)
                .transition(.opacity)
            }
            foot
        }
        .animation(.easeOut(duration: 0.25), value: content.offer)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        // The settled agents are gone through from the list, which takes
        // the keys, so Escape leads back.
        .onChange(of: place.settled) { _, settled in
            if settled { listFocused = true }
        }
        // Edit ▸ Find asks for the search from anywhere in the window,
        // showing this sidebar first when it was away.
        .onChange(of: place.finding, initial: true) { _, finding in
            if finding { showSearch() }
        }
    }

    /// The way to the settled agents and, from them, back: one place to
    /// press for both.
    @ViewBuilder private var foot: some View {
        if place.settled {
            FootRow(title: "Agents", count: fleet.live.reduce(0) { $0 + Int($1.families) }, back: true) {
                place.settled = false
            }
            .help("Back (Esc)")
        } else if let settled = fleet.settled {
            FootRow(title: "Settled", count: Int(settled.families), back: false) { place.settled = true }
        }
    }

    /// The shortest sidebar whose offer keeps its picture: under this it
    /// would leave the list two agents.
    private static let pictured: CGFloat = 560

    private var order: SidebarOrder {
        SidebarOrder(fleet: fleet, place: place, searching: !search.isEmpty, selected: selected)
    }

    private var rows: [FleetRow] { order.rows }

    private var working: [FleetRow] { order.working }

    /// The window bar over the list: what it lists, and search; the search
    /// field in its place while it is used; or what the settled agents are.
    @ViewBuilder private var bar: some View {
        if place.settled {
            // Where the search starts, in its weight.
            WindowBar(leading: 14, rule: false) {
                Text("Settled").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                Spacer()
            }
        } else if searchShown || !search.isEmpty {
            WindowBar(leading: 8, rule: false) {
                SearchField(
                    text: $search, focused: $searching,
                    submit: openFirstMatch,
                    down: enterResults,
                    leave: leaveSearch
                )
                    .onChange(of: search) { _, words in actions.search(words) }
                    .onChange(of: searching) { _, focused in
                        if !focused, search.isEmpty { searchShown = false }
                    }
            }
        } else {
            WindowBar(leading: 8, rule: false) {
                Button(action: showSearch) {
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
                .help("Search (⌘F)")
                if !working.isEmpty {
                    WorkingToggle(count: working.count, shown: place.working) {
                        withAnimation(.snappy(duration: 0.2)) { place.working.toggle() }
                    }
                }
            }
        }
    }

    private func showSearch() {
        place.found()
        searchShown = true
        Task { @MainActor in searching = true }
    }

    /// Return in the search opens the first agent it found, its composer
    /// taking the keys as a click on its row would give them.
    private func openFirstMatch() {
        guard let first = rows.first else { return }
        place.open(first.card.agent, browsing: false)
    }

    /// The down arrow in the search goes on into what it found: the first
    /// match, unless the open agent is among them. The list takes the keys
    /// and the chat it opens leaves them there.
    private func enterResults() {
        listFocused = true
        if let selected, rows.contains(where: { $0.card.agent == selected }) {
            place.browsing = true
        } else if let first = rows.first {
            place.open(first.card.agent, browsing: true)
        }
    }

    /// Escape in the search clears it and leaves it for the list.
    private func leaveSearch() {
        search = ""
        searchShown = false
        listFocused = true
    }

    @ViewBuilder private var list: some View {
        if rows.isEmpty {
            empty.frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ScrollViewReader { reader in
                ScrollView {
                    // One flat list, so a row keeps its identity when it
                    // moves between sections and redraws in its new place.
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(entries) { entry in
                            switch entry {
                            case .title(_, let text): SectionTitle(text: text, first: entry.id == entries.first?.id)
                            case .row(let row): item(row)
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.top, 4)
                    .padding(.bottom, 8)
                }
                .scrollIndicators(.automatic)
                .focusable()
                .focusEffectDisabled()
                .focused($listFocused)
                // The keys went elsewhere, or the list did.
                .onChange(of: listFocused) { _, focused in
                    if !focused { place.browsing = false }
                }
                .onDisappear { place.browsing = false }
                .onKeyPress(.upArrow) { step(-1) }
                .onKeyPress(.downArrow) { step(1) }
                // Escape leaves the settled agents only while the list has
                // the keys: elsewhere it belongs to whatever has them, an
                // ask or a comment being written.
                .onKeyPress(.escape) {
                    guard place.settled else { return .ignored }
                    place.settled = false
                    return .handled
                }
                // However the selection moved (a click, the arrows, the
                // menu bar's Next Agent), its row is brought into view.
                .onChange(of: selected) { _, now in
                    if let now { reader.scrollTo(Entry.ID.row(now)) }
                }
            }
        }
    }

    /// What the list draws: the section headings and their rows, in order.
    private enum Entry: Identifiable {
        case title(SectionKind, String)
        case row(FleetRow)

        enum ID: Hashable {
            case title(SectionKind)
            case row(AgentKey)
        }

        var id: ID {
            switch self {
            case .title(let kind, _): .title(kind)
            case .row(let row): .row(row.card.agent)
            }
        }
    }

    private var entries: [Entry] {
        if place.settled { return rows.map(Entry.row) }
        return fleet.live.flatMap { section in
            (title(section).map { [Entry.title(section.kind, $0)] } ?? [])
                + section.rows.filter { !order.hidden($0) }.map(Entry.row)
        }
    }

    private func item(_ row: FleetRow) -> some View {
        FleetRowView(
            row: row, now: fleet.now, selected: selected == row.card.agent,
            quick: quick(row), slim: place.settled
        )
        .onTapGesture {
            place.open(row.card.agent, browsing: false)
            // Its question is in the chat, so the chat shows, the one
            // already open included.
            if row.waitsOnYou { place.toolsWide = false }
            listFocused = true
        }
        .contextMenu { AgentMenu(row: row, actions: actions, edits: edits) }
    }

    /// The row lit for the open agent: its own, or its family head's.
    private var selected: AgentKey? { place.agent.flatMap(content.listed) }

    /// A heading over a section: none. The runtime's order says it, the
    /// pinned rows carry a pin and the ones that need the person say so in
    /// their status, so the list reads as one inbox.
    private func title(_ section: FleetSection) -> String? { nil }

    /// Moves the selection up or down the list, as arrow keys do in a
    /// sidebar, keeping the keys here: the chat it opens leaves its
    /// composer alone, so the next arrow goes on down the list.
    private func step(_ by: Int) -> KeyPress.Result {
        guard let next = order.step(by) else { return .ignored }
        place.open(next.agent, browsing: true)
        return .handled
    }

    /// What a row offers under the pointer: pinning and settling, the two
    /// things done to many rows in a row.
    private func quick(_ row: FleetRow) -> [QuickAction] {
        let agent = row.card.agent
        var quick: [QuickAction] = []
        if row.pinned {
            quick.append(QuickAction(symbol: .pinOff, help: "Unpin") { actions.act(.unfile, agent) })
        } else if row.pinnable {
            quick.append(QuickAction(symbol: .pin, help: "Pin") { actions.act(.pin, agent) })
        }
        if row.closed {
            quick.append(QuickAction(symbol: .archiveRestore, help: "Unsettle") { actions.act(.unfile, agent) })
        } else if !row.card.closeHeld {
            quick.append(QuickAction(symbol: .settled, help: "Settle") { actions.act(.close, agent) })
        }
        return quick
    }


    @ViewBuilder private var empty: some View {
        if !fleet.loaded {
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            VStack(spacing: 12) {
                // No agent anywhere yet: the places the first few will take.
                if !place.settled, search.isEmpty { PlacesToCome().padding(.bottom, 4) }
                Text(emptyWords)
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

    private var emptyWords: String {
        if place.settled { return "Nothing settled yet." }
        if !search.isEmpty { return "No agents match “\(search)”." }
        return "Your agents will show up here."
    }
}

/// Where the first agents' rows will stand, fading out down the sidebar.
private struct PlacesToCome: View {
    var body: some View {
        VStack(spacing: 8) {
            ForEach([1, 0.65, 0.3], id: \.self) { shows in
                HStack(spacing: 10) {
                    RoundedRectangle(cornerRadius: 5, style: .continuous).frame(width: 18, height: 18)
                    VStack(alignment: .leading, spacing: 7) {
                        Capsule().frame(width: 112, height: 5)
                        Capsule().frame(width: 72, height: 4).opacity(0.6)
                    }
                    Spacer(minLength: 0)
                }
                .foregroundStyle(Palette.well)
                .padding(.horizontal, 12)
                .frame(height: 52)
                .overlay(
                    RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
                        .strokeBorder(Palette.edge, style: StrokeStyle(lineWidth: 1, dash: [4, 4])))
                .opacity(shows)
            }
        }
        .accessibilityHidden(true)
    }
}

/// The way to the New Agent page, over the agents: "New agent" while
/// nothing is written there, else what is, so a message begun and left is
/// in sight and a click away.
struct NewAgentRow: View {
    /// Read here, so typing on the page draws this row again and not the
    /// window.
    let draft: @MainActor () -> Draft?
    let selected: Bool
    let open: () -> Void
    @State private var hovering = false

    var body: some View {
        let written = draft().flatMap(Self.line)
        let shape = RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
        Button(action: open) {
            HStack(spacing: 8) {
                Icon(.newAgent, size: 16).foregroundStyle(Palette.textSecondary)
                Text(written ?? "New agent")
                    .font(.ui(.row, weight: .medium))
                    .lineLimit(1)
                Spacer(minLength: 6)
                Text(written == nil ? "⌘N" : "Draft")
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textTertiary)
            }
            .padding(.horizontal, 10)
            .frame(height: 34)
            .background(shape.fill(selected ? Palette.selection : (hovering ? Palette.hover : .clear)))
            .overlay(shape.strokeBorder(selected ? Palette.selectionRing : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help("New agent (⌘N)")
        .accessibilityLabel(written.map { "New agent, draft: \($0)" } ?? "New agent")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    /// What is written on one line, its attachments by their names; nil
    /// while nothing is.
    static func line(_ draft: Draft) -> String? {
        guard !draft.isBlank else { return nil }
        let words = draft.parts.map { part in
            switch part {
            case .text(let words): String(words.prefix(200))
            case .attachment(.text(let name, _)): name
            case .attachment(let attachment): attachment.blob?.name ?? ""
            }
        }
        return words.joined().split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }
}

/// Where a step through the sidebar lands: the New Agent page, or an agent.
public enum SidebarStop: Equatable, Sendable {
    case newAgent
    case agent(AgentKey)

    public var agent: AgentKey? {
        if case .agent(let agent) = self { agent } else { nil }
    }
}

/// The agents the sidebar lists, in its order, under the New Agent page's
/// row. The list draws from it and the menu bar's Next Agent and Previous
/// Agent step through it, so both go through the same rows whether or not
/// the sidebar shows.
public struct SidebarOrder {
    let fleet: FleetContent
    let place: Place
    /// A search narrows the fleet, and shows everything it finds.
    let searching: Bool
    /// The row lit for the open agent: its own, or its family head's.
    let selected: AgentKey?

    public init(fleet: FleetContent, place: Place, searching: Bool, selected: AgentKey?) {
        self.fleet = fleet
        self.place = place
        self.searching = searching
        self.selected = selected
    }

    /// Whether the New Agent page's row stands over the list: not over the
    /// settled agents, nor over what a search finds.
    var listsNewAgent: Bool { !place.settled && !searching }

    /// The heads, in order: the runtime lists a family by its head alone.
    var rows: [FleetRow] {
        if place.settled { return fleet.settled?.rows ?? [] }
        return heads.filter { !hidden($0) }
    }

    private var heads: [FleetRow] { fleet.live.flatMap(\.rows) }

    /// The heads at work, which are not news until they stop: left out of
    /// the list unless the person shows them, with the toggle in the bar.
    /// A pinned head stays where the person put it, a family with a member
    /// waiting on the person stays in view, and a search shows everything
    /// it finds.
    var working: [FleetRow] { heads.filter(atWork) }

    /// Whether a head is left out of the list, by the rule every client
    /// keeps (`FleetRow.hiddenAtWork`). The open agent's never is: the row
    /// lit for what the centre shows stays, or the arrow keys would have
    /// nowhere to go on from.
    func hidden(_ row: FleetRow) -> Bool {
        row.hiddenAtWork(showing: place.working, searching: searching, open: selected)
    }

    private func atWork(_ row: FleetRow) -> Bool { !searching && row.atWork }

    /// The row `by` on from the lit one, held at the ends; with none lit,
    /// the first going down and the last going up.
    public func step(_ by: Int) -> SidebarStop? {
        let stops = (listsNewAgent ? [.newAgent] : []) + rows.map { SidebarStop.agent($0.card.agent) }
        guard !stops.isEmpty else { return nil }
        let lit = place.agent == nil ? .newAgent : selected.map(SidebarStop.agent)
        let at = lit.flatMap(stops.firstIndex)
        return stops[at.map { min(max($0 + by, 0), stops.count - 1) } ?? (by > 0 ? 0 : stops.count - 1)]
    }
}

/// Each of these is one change to the place. Inside a key's handler a
/// binding reads what it held before the key, so of two changes made
/// through it in a row the second undoes the first.
extension Place {
    /// Opens `agent`, or the New Agent page for none, from the list: with
    /// the arrow keys (`browsing`), which stay there, or by choosing it, its
    /// composer taking the keys.
    public mutating func open(_ agent: AgentKey?, browsing: Bool) {
        self.browsing = browsing
        self.agent = agent
    }

    /// The sidebar took Find.
    mutating func found() {
        finding = false
        settled = false
    }

    /// Edit ▸ Find: the agents' search, the agents sidebar shown to hold
    /// it and its live agents listed, the field focused once it shows.
    public mutating func find() {
        surface = .agents
        sidebar = true
        settled = false
        finding = true
    }
}

extension FleetRow {
    /// The agent itself waits on the person, rather than one it started.
    public var waitsOnYou: Bool { card.state == .needsYou && !memberAsks }
}

extension EnvironmentValues {
    /// `Place.browsing`, for the composer of the chat open beside the list.
    @Entry var browsingList = false
}

/// Something a row offers under the pointer.
struct QuickAction {
    let symbol: AmuxIcon
    let help: String
    let action: () -> Void
}

/// A thread of work as a card of three lines: where it works (its
/// repository's monogram and name, its device too when the list spans
/// more than one, a pin when pinned) with its status, or else its age, at
/// the right; its name; then the agent's own words for where it stands,
/// with the provider's glyph at the right. Every row is the same height,
/// so the list reads evenly.
struct FleetRowView: View {
    let row: FleetRow
    let now: Date
    let selected: Bool
    var quick: [QuickAction] = []
    /// One line: a settled agent, out of the way.
    var slim = false

    @State private var hovering = false

    var body: some View {
        if slim { slimBody } else { fullBody }
    }

    private var slimBody: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            RepositoryTile(repository: row.card.repository, size: 14, native: row.native, quiet: true)
            Text(row.name)
                .font(.ui(.row))
                .foregroundStyle(Palette.text.opacity(0.75))
                .lineLimit(1)
            Spacer(minLength: 4)
            trailing
        }
        .padding(.horizontal, 10)
        .frame(height: 36)
        .background(ground(selected: selected))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .help(described)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isSelected, .isButton] : .isButton)
    }

    private func ground(selected: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
        return shape.fill(selected ? Palette.selection : (hovering ? Palette.hover : .clear))
            .overlay(shape.strokeBorder(selected ? Palette.selectionRing : .clear))
    }

    private var face: FleetCardFace { FleetCardFace(row: row, now: now) }

    private var fullBody: some View {
        let face = self.face
        return VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                RepositoryTile(repository: row.card.repository, size: 14, native: row.native)
                Text(face.place)
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                if face.pinned {
                    Icon(.pin, size: 11).foregroundStyle(Palette.textTertiary)
                }
                Spacer(minLength: 4)
                trailing(face)
            }
            .frame(height: 16)
            Text(face.name)
                .font(.ui(.row, weight: face.dimmed ? .regular : .medium))
                .foregroundStyle(face.dimmed ? Palette.text.opacity(0.75) : Palette.text)
                .lineLimit(1)
                .frame(height: 20)
            HStack(spacing: 6) {
                thirdLine(face)
                Spacer(minLength: 4)
                if let provider = face.provider {
                    if let glyph = ProviderMark.glyph(provider.id) {
                        // In the provider's own colour, as people know it.
                        Icon(glyph, size: 12, brand: true)
                            .foregroundStyle(Palette.textTertiary)
                            .help(provider.name)
                    } else {
                        Text(provider.name)
                            .font(.ui(.meta))
                            .foregroundStyle(Palette.textTertiary)
                            .lineLimit(1)
                            .layoutPriority(-1)
                    }
                }
            }
            .frame(height: 16)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ground(selected: selected))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .help(described)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isSelected, .isButton] : .isButton)
    }

    /// The agent's own words; nothing when it has said nothing yet.
    @ViewBuilder private func thirdLine(_ face: FleetCardFace) -> some View {
        if let words = face.words {
            Text(words.text)
                .font(.ui(.meta))
                .foregroundStyle(color(words.tone))
                .lineLimit(1)
                .truncationMode(.tail)
        }
    }

    @ViewBuilder private var trailing: some View { trailing(face) }

    /// Under the pointer, the row's own actions; else its status where it
    /// has one worth saying, else its age.
    @ViewBuilder private func trailing(_ face: FleetCardFace) -> some View {
        if hovering, !quick.isEmpty {
            HStack(spacing: 0) {
                ForEach(Array(quick.enumerated()), id: \.offset) { _, action in
                    Button(action: action.action) {
                        Icon(action.symbol, size: 13)
                            .foregroundStyle(Palette.textSecondary)
                            .frame(width: 20, height: 18)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(HoverButtonStyle())
                    .help(action.help)
                    .accessibilityLabel(action.help)
                }
            }
            // Buttons with no words: centred on the row's words, not hung
            // from their baseline.
            .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
        } else if let status = face.status, let mark = status.mark {
            // A state that needs something is drawn, not said: the icon
            // names it, the colour says how urgent, and the third line says
            // the rest.
            Icon(Self.icon(mark), size: 14, optical: false)
                .foregroundStyle(color(status.tone))
                .frame(width: 22, height: 22)
                .background {
                    if mark == .needsYou { Circle().fill(color(status.tone).opacity(0.14)) }
                }
                .padding(.vertical, -3)
                // Centred over the provider's 12-point mark below, the
                // circle reaching into the row's margin.
                .padding(.trailing, -5)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
                .help(status.word)
                .accessibilityLabel(status.word)
        } else if let status = face.status {
            HStack(spacing: 4) {
                if status.since != nil {
                    TimelineView(.periodic(from: .now, by: 1)) { context in
                        Text(status.text(at: context.date))
                            .monospacedDigit()
                    }
                } else {
                    Text(status.word)
                }
            }
            // Work going on is the normal state and reads as plain words.
            .font(.ui(.meta))
            .foregroundStyle(color(status.tone))
            .lineLimit(1)
        } else {
            Text(row.age(at: now))
                .font(.ui(.meta))
                .foregroundStyle(Palette.textTertiary)
                .monospacedDigit()
        }
    }

    private static func icon(_ mark: FleetCardFace.Mark) -> AmuxIcon {
        switch mark {
        case .needsYou: .needsYou
        case .failed: .failed
        case .offline: .offline
        }
    }

    /// The row in full, for the tooltip, its name first: the one line the
    /// row cuts short.
    private var described: String {
        [row.name, face.words?.text ?? "", "\(PlaceNames.host(row.hostName)) · \(PlaceNames.path(row.workingDirectory))"]
            .filter { !$0.isEmpty }.joined(separator: "\n")
    }

    private func color(_ tone: FleetCardFace.Tone) -> Color {
        switch tone {
        case .you: Palette.you
        case .working: Palette.working
        case .failure: Palette.failure
        case .caution: Palette.caution
        case .quiet: Palette.textSecondary
        case .faint: Palette.textTertiary
        }
    }
}

/// The row at the sidebar's foot, under a hairline, that swaps the list for
/// the other one: "Settled 4 ›", and from there "‹ Agents 5".
private struct FootRow: View {
    let title: String
    let count: Int
    /// The list is the one gone back to, so its arrow comes first.
    let back: Bool
    let open: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            Rectangle().fill(Palette.line).frame(height: 1)
            Button(action: open) {
                HStack(spacing: 6) {
                    if back { arrow(.chevronLeft) }
                    Text(title)
                    Spacer()
                    Text("\(count)").foregroundStyle(Palette.textTertiary).monospacedDigit()
                    if !back { arrow(.chevronRight) }
                }
                .font(.ui(.meta, weight: .medium))
                .foregroundStyle(Palette.textSecondary)
                .padding(.horizontal, 10)
                .frame(height: 30)
                .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        }
    }

    private func arrow(_ symbol: AmuxIcon) -> some View {
        Icon(symbol, size: 12).foregroundStyle(Palette.textTertiary)
    }
}

/// Shows or hides the agents at work, which are not news until they stop:
/// "2 working", in the rows' own word rather than a glyph to learn, lit
/// while they are shown. The agent open in the centre stays listed either
/// way.
private struct WorkingToggle: View {
    let count: Int
    let shown: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            Text("Working \(count)")
                .font(.ui(.meta, weight: .medium))
                .monospacedDigit()
                // Smaller than "Search" beside it, so centred it rides a
                // point above that word's baseline; this puts them on one.
                .offset(y: 1)
            .foregroundStyle(shown ? Palette.text : Palette.textSecondary)
            .padding(.horizontal, 7)
            .frame(height: 28)
            .background(
                RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                    .fill(shown ? Palette.selection : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .help(shown ? "Hide the agents at work" : (count == 1 ? "Show the agent at work" : "Show the \(count) agents at work"))
        .accessibilityLabel(shown ? "Hide agents at work" : "Show \(count) agents at work")
    }
}

/// Search as a plain row, the field showing only once it is used, so an
/// idle sidebar holds rows, not an empty box. Return, the down arrow and
/// Escape go to what it searches, where it says what they do; Escape
/// otherwise clears it.
struct SearchField: View {
    @Binding var text: String
    var prompt = "Search"
    var focused: FocusState<Bool>.Binding?
    /// Return: open the first of what it found.
    var submit: (() -> Void)?
    /// The down arrow: go on into what it found.
    var down: (() -> Void)?
    /// The up arrow, where the arrows move through what it found.
    var up: (() -> Void)?
    /// The shortcut that reaches it, shown while it is empty and unfocused.
    var hint: String? = "⌘F"
    /// Escape: clear it and leave it.
    var leave: (() -> Void)?
    @FocusState private var own: Bool
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 8) {
            Icon(.search, size: 15)
                .foregroundStyle(Palette.textSecondary)
                .frame(width: 18)
            field
                .textFieldStyle(.plain)
                .font(.ui(.body))
                .onSubmit { submit?() }
                .onKeyPress(.downArrow) {
                    guard let down else { return .ignored }
                    down()
                    return .handled
                }
                .onKeyPress(.upArrow) {
                    guard let up else { return .ignored }
                    up()
                    return .handled
                }
                .onKeyPress(.escape) {
                    text = ""
                    leave?()
                    return .handled
                }
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Icon(.x, size: 12).foregroundStyle(Palette.textTertiary)
                }
                .buttonStyle(.plain)
                .help("Clear search")
            } else if !isFocused, let hint {
                Text(hint).font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 28)
        .background(
            RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
                .fill(isFocused || !text.isEmpty ? Palette.well : (hovering ? Palette.hover : .clear)))
        .onHover { hovering = $0 }
    }

    @ViewBuilder private var field: some View {
        if let focused {
            TextField(prompt, text: $text).focused(focused)
        } else {
            TextField(prompt, text: $text).focused($own)
        }
    }

    private var isFocused: Bool { focused?.wrappedValue ?? own }
}

/// "Finish setting up", with the steps left, until they are done or it is
/// dismissed: an ordinary sidebar row, its dismiss shown under the pointer.
private struct FinishSettingUp: View {
    let count: UInt32
    let actions: MainActions
    @State private var hovering = false

    var body: some View {
        SidebarAction(symbol: .listChecks, title: "Finish setting up", count: hovering ? nil : Int(count)) {
            actions.finishSettingUp()
        }
        .overlay(alignment: .trailing) {
            if hovering {
                BarButton(symbol: .x, help: "Don’t show again", size: 12) { actions.dismissFinishing() }
                    .padding(.trailing, 2)
            }
        }
        .onHover { hovering = $0 }
        .padding(.horizontal, 8)
    }
}
