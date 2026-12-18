import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Which agents the screen lists: the fleet, with the closed ones behind
/// one row at its foot, or those closed ones on a page of their own.
public enum HomeScope: Sendable {
    case fleet
    case closed
}

/// The screen the app opens onto.
///
/// A row's only job is to be worth opening or worth skipping. Nothing here
/// decides anything about an agent: a decision belongs to the conversation
/// that owns it, not to a button on a list.
///
/// The title, its subtitle and the buttons beside it are the system
/// navigation bar's: a large title that shrinks as the list scrolls, with
/// glass buttons, the way a chat app's list reads.
public struct AgentsHome: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.design) private var design
    @Environment(\.displayScale) private var displayScale
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.phone) private var phone
    @Environment(\.photographed) private var photographed
    @Environment(\.reducesMotion) private var reducesMotion
    private let mirror: PhoneMirror
    private let scope: HomeScope
    @State private var searchText = ""
    @State private var searchRev: UInt64?
    @State private var dismissed: Set<String> = []
    @State private var discs = AccountDiscs()
    /// Non-observable cache of fleet rows while a pushed page covers the fleet,
    /// so `onDisappear` never triggers a SwiftUI invalidation and streaming into
    /// an open chat does not redraw the list underneath it.
    private final class FrozenRows {
        var covered = false
        var rows: [AgentRow] = []
    }
    @State private var frozen = FrozenRows()
    @State private var resumeTick = 0

    public init(mirror: PhoneMirror, scope: HomeScope = .fleet) {
        self.mirror = mirror
        self.scope = scope
    }

    public var body: some View {
        let _ = resumeTick
        let pages = mirror.shared.pages
        let list = pages.fleet
        let rows: [AgentRow] = if frozen.covered {
            frozen.rows
        } else {
            {
                let live = mirror.shared.agents
                frozen.rows = live
                return live
            }()
        }
        let accounts = pages.accounts
        let account = pages.account
        let devices = pages.devices
        let notifications = pages.notifications
        let network = pages.network
        let offers = mirror.frame.offers
        let notMade = mirror.frame.notMade
        let waiting = mirror.frame.waiting
        let narrowed = list.map { !$0.search.words.text.trimmingCharacters(in: .whitespaces).isEmpty || $0.showAll.shown } ?? false
        let any = !rows.isEmpty || (list?.sections.contains { $0.count > 0 } ?? false) || narrowed
        let sub = subtitle(list: list, any: any)

        TimelineView(.everyMinute) { time in
            let now = time.date
            ZStack {
                Ground()
                VStack(alignment: .leading, spacing: 0) {
                    if scope == .closed {
                        fleet(
                            list: list, rows: rows, account: account, devices: devices,
                            notifications: notifications, offers: offers, notMade: notMade,
                            waiting: waiting, narrowed: narrowed, now: now)
                    } else if any {
                        fleet(
                            list: list, rows: rows, account: account, devices: devices,
                            notifications: notifications, offers: offers, notMade: notMade,
                            waiting: waiting, narrowed: narrowed, now: now)
                    } else if let list {
                        switch list.nothing {
                        case .unknown?, nil:
                            Color.clear
                        case .none(let paired)? where paired:
                            noAgentsYet(
                                account: account, devices: devices, notifications: notifications,
                                offers: offers)
                        case .none?:
                            nothingPairedYet(
                                accounts: accounts, account: account, devices: devices,
                                network: network, now: now)
                        case .noneFound?:
                            fleet(
                                list: list, rows: rows, account: account, devices: devices,
                                notifications: notifications, offers: offers, notMade: notMade,
                                waiting: waiting, narrowed: narrowed, now: now)
                        }
                    } else {
                        Color.clear
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .navigationTitle(scope == .fleet ? String(localized: "Agents") : String(localized: "Settled"))
        .navigationSubtitle(sub)
        .modifier(FleetSearch(
            shown: scope == .fleet && any,
            words: $searchText,
            only: scopeBinding(list),
            scopes: searchScopes(list)))
        .onChange(of: list?.search.rev, initial: true) { _, now in
            guard let list, let now, now != searchRev else { return }
            searchRev = now
            searchText = list.search.words.text
        }
        .onChange(of: searchText) { _, now in
            guard let list, let searchRev, now != list.search.words.text else { return }
            phone.act(fieldTyped(
                field: .agentSearch(list.profile),
                words: AmuxAppCore.Words(text: now, files: []),
                rev: searchRev))
        }
        .toolbar {
            ToolbarItem(placement: .largeSubtitle) {
                LargeSubtitle(text: sub, identifier: "home.subtitle")
            }
            if scope == .fleet {
                ToolbarItem(placement: .topBarLeading) {
                    accountMenu(accounts: accounts, account: account, devices: devices, offers: offers, any: any)
                }
            }
        }
        // A screen is a container of the things on it, not a name for all of
        // them. Without this the system spreads this identifier over every
        // element underneath — the title, the buttons, the rows — so
        // everything on the screen answers to the screen's own name, for
        // VoiceOver and for anything driving the app alike.
        .accessibilityElement(children: .contain)
        .identified(scope == .fleet ? "home" : "settled", value: gateValue(account))
        .onAppear {
            frozen.covered = false
            if frozen.rows != mirror.shared.agents { resumeTick += 1 }
        }
        .onDisappear { frozen.covered = true }
    }

    private func gateValue(_ account: AmuxAppCore.AccountView?) -> String {
        switch account?.account.standing {
        case .pro?, .connecting?, .retrying?, .needsUpdate?: "ready"
        case .free?: "unsubscribed"
        case .noAccount?, .signedOut?, .signInAgain?, nil: "signed-out"
        }
    }

    // MARK: - Header

    @ViewBuilder
    private func accountMenu(
        accounts: AccountsView?,
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        offers: PhoneOffers,
        any: Bool
    ) -> some View {
        let named = accounts?.accounts.filter(\.isNamed) ?? []
        let selected = account?.account.isNamed == true ? account?.account : named.first(where: \.inFront)
        let paired = devices?.rows.contains(where: { $0.place == .paired }) == true || any
        let pictures = named.compactMap(\.pictureURL)
        Menu {
            Section {
                ForEach(named, id: \.profile) { line in
                    accountMenuRow(line)
                }
            }
            if accounts?.add.shown != false {
                Button {
                    if named.isEmpty, let front = accounts?.accounts.first(where: { $0.inFront && $0.signIn.shown }) {
                        phone.press(front.signIn)
                    } else if let add = accounts?.add, add.ready != nil {
                        phone.press(add)
                    } else {
                        phone.act(.accounts(.signIn(nil)))
                    }
                } label: { Label("Add Account", icon: .plus) }
                .identified("accounts.add", label: "Add Account")
            }
            Section {
                if paired {
                    Button { phone.send(.open(.usage)) } label: { Label("Usage", icon: .usage) }
                        .identified("accounts.usage", label: "Usage")
                }
                if offers.settings.shown {
                    Button { phone.press(offers.settings) } label: { Label("Settings", icon: .settings) }
                        .identified("accounts.settings", label: "Settings")
                }
            }
        } label: {
            if let selected {
                disc(selected).accessibilityLabel("Switch account")
            } else {
                Icon(.user).foregroundStyle(design.ink.color).accessibilityLabel("Switch account")
            }
        }
        .task(id: pictures) {
            await discs.load(pictures)
        }
        .accessibilityLabel("Switch account")
        .accessibilityValue(selected?.displayName ?? "")
        .identified("home.accounts", label: "Switch account", value: selected?.displayName ?? "")
    }

    private func accountMenuRow(_ line: ProfileLine) -> some View {
        let picked = Binding(
            get: { line.inFront },
            set: { _ in
                if line.isSignedIn {
                    phone.press(line.switch)
                } else {
                    phone.press(line.signIn)
                }
            })
        let subtitle = line.isSignedIn ? line.subtitleLine : String(localized: "Signed out · tap to sign in")
        return Toggle(isOn: picked) {
            Label {
                Text(line.displayName)
                Text(subtitle)
            } icon: {
                disc(line)
            }
        }
        .identified("account.\(line.email)", label: line.displayName)
    }

    private func disc(_ line: ProfileLine) -> Image {
        Image(uiImage: discs.image(of: line, design: design, scheme: colorScheme, scale: displayScale))
    }

    private func subtitle(list: AgentListView?, any: Bool) -> String {
        guard scope == .fleet, any else { return "" }
        let needYou = list?.needYou ?? 0
        return needYou == 0
            ? String(localized: "Nothing needs you") : "\(needYou) need you"
    }

    // MARK: - The list

    private enum Entry: Identifiable {
        case row(AgentRow, last: Bool)
        case working(Int)
        case line(AgentRow)

        enum ID: Hashable {
            case agent(AgentKey)
            case working
        }

        var id: ID {
            switch self {
            case .row(let row, _), .line(let row): .agent(row.row.id)
            case .working: .working
            }
        }
    }

    private func listedEntries(list: AgentListView?, rows: [AgentRow], narrowed: Bool) -> [Entry] {
        switch scope {
        case .closed:
            let closed = rows.filter { $0.section == .closed }
            return closed.enumerated().map { .row($1, last: $0 == closed.count - 1) }
        case .fleet:
            let main = rows.filter { $0.section != .closed && (narrowed || $0.section != .working) }
            let working = narrowed ? [] : rows.filter { $0.section == .working }
            let workingCount = list?.sections.first(where: { $0.kind == .working }).map { Int($0.count) } ?? working.count
            var entries: [Entry] = main.enumerated().map { .row($1, last: $0 == main.count - 1) }
            if !narrowed, workingCount > 0 {
                entries.append(.working(workingCount))
                entries.append(contentsOf: working.map(Entry.line))
            }
            return entries
        }
    }

    private func fleet(
        list: AgentListView?,
        rows: [AgentRow],
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        notifications: NotificationsView?,
        offers: PhoneOffers,
        notMade: NotMade?,
        waiting: String?,
        narrowed: Bool,
        now: Date
    ) -> some View {
        let entries = listedEntries(list: list, rows: rows, narrowed: narrowed)
        let closedSection = list?.sections.first { $0.kind == .closed }
        let closedRows = rows.filter { $0.section == .closed }
        let strip = callouts(account: account, devices: devices, notifications: notifications)
        return List {
            Group {
                if scope == .fleet, !strip.isEmpty {
                    CalloutStrip(callouts: strip) { action in action() }
                        .padding(.top, Space.xs)
                        .padding(.bottom, Space.s)
                }
                if scope == .fleet, let notMade {
                    notMadeBanner(notMade, openOffer: offers.newAgent)
                        .padding(.horizontal, Space.margin)
                        .padding(.vertical, Space.xs)
                }
                if scope == .fleet, let waiting, offers.newAgent.shown {
                    waitingRow(waiting, openOffer: offers.newAgent)
                }
                if scope == .fleet, narrowed, rows.isEmpty {
                    noMatches(list: list)
                }
                if scope == .closed, entries.isEmpty {
                    nothingClosed
                }
                // At the head of the list, as a chat app keeps its archived
                // chats: there whenever it is wanted, and never under the
                // agents that are.
                if scope == .fleet, !narrowed, let closedSection, closedSection.count > 0 {
                    closedLink(count: Int(closedSection.count))
                }
                ForEach(entries) { entry in
                    switch entry {
                    case .row(let agentRow, let last):
                        swipeable(agentRow, agentRowView(agentRow, now: now), ruled: !last)
                    case .line(let agentRow):
                        swipeable(agentRow, workingRow(agentRow, now: now), ruled: false)
                    case .working(let count):
                        let section = list?.sections.first { $0.kind == .working }
                        WorkingHeading(count: count) {
                            if let fold = section?.fold, fold.ready != nil {
                                phone.press(fold)
                            }
                        }
                    }
                }
                if scope == .fleet, narrowed, !closedRows.isEmpty {
                    heading(Self.title(.closed))
                    ForEach(Array(closedRows.enumerated()), id: \.element.row.id) { index, agentRow in
                        swipeable(agentRow, agentRowView(agentRow, now: now), ruled: index < closedRows.count - 1)
                    }
                }
                Color.clear.frame(height: 120)
            }
            .listRowInsets(EdgeInsets())
            .listRowSeparator(.hidden)
            // Opaque, in the ground's colour: a row moving to its new
            // place slides over the rows it passes, as in any list, and a
            // clear one would show their text through its own.
            .listRowBackground(design.ground.color)
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollIndicators(.hidden)
        .animation(
            photographed || reducesMotion ? nil : Motion.standard,
            value: rows.map(\.row.id))
    }

    private func notMadeBanner(_ notMade: NotMade, openOffer: PhoneOfferView) -> some View {
        HStack(spacing: Space.m) {
            Icon(.triangleAlert, size: 18)
                .foregroundStyle(design.removed.color)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text("“\(notMade.begins)…” wasn’t started")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                    .lineLimit(1)
                Text(PhoneNoticeWords.notStarted(notMade.why))
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: Space.s)
            if notMade.onPage, openOffer.shown {
                Button { phone.press(openOffer) } label: {
                    Text("Open")
                        .designFont(.caption, design)
                        .fontWeight(.semibold)
                        .foregroundStyle(design.onAccent.color)
                        .padding(.horizontal, Space.m)
                        .frame(height: 30)
                        .background(Capsule().fill(design.accent.color))
                }
                .buttonStyle(.amuxControl)
                .identified("home.notMade.open", label: "Open")
            }
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, Space.s)
        .background(RoundedRectangle(cornerRadius: design.metrics.controlRadius).fill(design.sunken.color))
        .identified("home.notMade", value: notMade.begins)
    }

    private func waitingRow(_ begins: String, openOffer: PhoneOfferView) -> some View {
        VStack(spacing: 0) {
            Button { phone.press(openOffer) } label: {
                HStack(alignment: .center, spacing: Space.m) {
                    Icon(.plus, size: 18)
                        .foregroundStyle(design.accent.color)
                        .frame(width: Space.m)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Draft in New Agent")
                            .designFont(.caption, design)
                            .foregroundStyle(design.accent.color)
                        Text(verbatim: begins)
                            .designFont(.body, design)
                            .foregroundStyle(design.inkMuted.color)
                            .lineLimit(1)
                    }
                    Spacer(minLength: Space.xs)
                    Icon(.chevronRight, size: 14)
                        .foregroundStyle(design.inkFaint.color)
                }
                .padding(.vertical, Space.s)
                .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
                .padding(.horizontal, Space.margin)
                .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .identified("home.draft", label: "Draft in New Agent", value: begins)
            rule
        }
    }

    /// A row with what can be done to it from the list: drawn left, closed
    /// (or, once closed, back among the agents, or deleted); drawn right,
    /// pinned or unpinned; held, all of it and a rename.
    private func swipeable(_ agentRow: AgentRow, _ content: some View, ruled: Bool) -> some View {
        content
            .overlay(alignment: .bottom) {
                if ruled { rule }
            }
            // A swipe shows its symbols alone, as Messages does: the
            // words are for VoiceOver, which reads them as the actions'.
            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                trailing(agentRow.menu).labelStyle(.iconOnly)
            }
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                leading(agentRow.menu).labelStyle(.iconOnly)
            }
            .contextMenu { menu(agentRow.menu) }
    }

    @ViewBuilder
    private func trailing(_ menu: AmuxAppCore.AgentMenu) -> some View {
        if menu.putBack.shown {
            Button { phone.press(menu.putBack) } label: {
                Label(String(localized: "Un-settle"), icon: .archiveRestore)
            }
            .tint(design.accent.color)
            .disabled(menu.putBack.ready == nil)
        }
        if menu.delete.shown {
            Button(role: .destructive) { phone.press(menu.delete) } label: {
                Label(String(localized: "Delete"), icon: .trash)
            }
            .disabled(menu.delete.ready == nil)
        }
        if menu.cancelSettle.shown {
            Button { phone.press(menu.cancelSettle) } label: {
                Label(String(localized: "Cancel Settle"), icon: .undo2)
            }
            .disabled(menu.cancelSettle.ready == nil)
        }
        if menu.settle.shown {
            Button { phone.press(menu.settle) } label: {
                Label(String(localized: "Settle"), icon: .settled)
            }
            .tint(design.accent.color)
            .disabled(menu.settle.ready == nil)
        }
    }

    @ViewBuilder
    private func leading(_ menu: AmuxAppCore.AgentMenu) -> some View {
        if menu.unpin.shown {
            Button { phone.press(menu.unpin) } label: {
                Label(String(localized: "Unpin"), icon: .pinOff)
            }
            .tint(.gray)
            .disabled(menu.unpin.ready == nil)
        } else if menu.pin.shown {
            Button { phone.press(menu.pin) } label: {
                Label(String(localized: "Pin"), icon: .pin)
            }
            .tint(.gray)
            .disabled(menu.pin.ready == nil)
        }
    }

    @ViewBuilder
    private func menu(_ menu: AmuxAppCore.AgentMenu) -> some View {
        if menu.unpin.shown {
            Button { phone.press(menu.unpin) } label: { Label("Unpin", icon: .pinOff) }
                .disabled(menu.unpin.ready == nil)
        }
        if menu.pin.shown {
            Button { phone.press(menu.pin) } label: { Label("Pin", icon: .pin) }
                .disabled(menu.pin.ready == nil)
        }
        if menu.rename.shown {
            Button { phone.press(menu.rename) } label: { Label("Rename", icon: .pencil) }
                .disabled(menu.rename.ready == nil)
        }
        if menu.putBack.shown {
            Button { phone.press(menu.putBack) } label: { Label("Un-settle", icon: .archiveRestore) }
                .disabled(menu.putBack.ready == nil)
        }
        if menu.delete.shown {
            Button(role: .destructive) { phone.press(menu.delete) } label: {
                Label("Delete Agent", icon: .trash)
            }
            .disabled(menu.delete.ready == nil)
        }
        if menu.cancelSettle.shown {
            Button { phone.press(menu.cancelSettle) } label: {
                Label("Cancel Settle", icon: .undo2)
            }
            .disabled(menu.cancelSettle.ready == nil)
        }
        if menu.settle.shown {
            Button { phone.press(menu.settle) } label: { Label("Settle", icon: .settled) }
                .disabled(menu.settle.ready == nil)
        }
    }

    /// A quiet heading over a group of rows, where the rows' names start.
    private func heading(_ title: String) -> some View {
        Text(title)
            .designFont(.sectionTitle, design)
            .foregroundStyle(design.inkMuted.color)
            .padding(.leading, Space.margin)
            .padding(.top, Space.l)
            .padding(.bottom, Space.xs)
            .accessibilityAddTraits(.isHeader)
    }

    /// The closed page, empty.
    private var nothingClosed: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Nothing settled")
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
            Explain("Swipe an agent left to settle it once you are done with it.")
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, Space.xl)
        .identified("settled.empty", label: "Nothing settled")
    }

    // MARK: - Narrowing the list

    /// Narrowed to nothing, said as the other empty states are, with the
    /// way back beside it: the filter is the only thing hiding the fleet.
    private func noMatches(list: AgentListView?) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 8) {
                Text("No agents match")
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .identified("home.noMatches", label: "No agents match")
                Explain("Try other words, or another scope.")
            }
            if let showAll = list?.showAll, showAll.shown {
                Button { phone.press(showAll) } label: {
                    ActionLabel("Clear", kind: .outline)
                }
                .buttonStyle(.amuxControl)
                .identified("home.noMatches.clear", label: "Clear")
            }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, Space.xl)
    }

    private func scopeBinding(_ list: AgentListView?) -> Binding<FleetOnly?> {
        Binding(
            get: { list?.scopes.first(where: \.on)?.only },
            set: { wanted in
                if let match = list?.scopes.first(where: { $0.only == wanted }) {
                    phone.press(match.pick)
                }
            })
    }

    private func searchScopes(_ list: AgentListView?) -> [FleetScope] {
        guard let list else { return [] }
        return list.scopes.map { scope in
            switch scope.only {
            case nil:
                return FleetScope(id: "all", title: String(localized: "All"), only: nil)
            case .needsYou?:
                return FleetScope(
                    id: "needsYou",
                    title: list.needYou > 0
                        ? String(localized: "Needs you \(list.needYou)") : String(localized: "Needs you"),
                    only: .needsYou)
            case .working?:
                return FleetScope(id: "working", title: String(localized: "Working"), only: .working)
            case .host(let host)?:
                let name = scope.device ?? KeyText.host(host)
                return FleetScope(id: "host.\(name)", title: PlaceNames.host(name), only: .host(host: host))
            }
        }
    }

    /// The list's hairline: from where a card starts to where its mark
    /// ends, and fainter than a card's edge.
    private var rule: some View {
        Rectangle()
            .fill(design.hairline.color.opacity(0.6))
            .frame(height: design.metrics.hairline)
            .padding(.horizontal, Space.margin)
            .accessibilityHidden(true)
    }

    private func agentRowView(_ agentRow: AgentRow, now: Date) -> some View {
        let row = agentRow.row
        let state = row.state
        let content = AgentRowView(row: row, state: state, now: now)
        return openable(agentRow, state, content, now: now)
            .padding(.horizontal, Space.margin)
    }

    /// An agent at work: its tile and its name, quieter than any agent that
    /// stopped, the heading over it saying the rest.
    private func workingRow(_ agentRow: AgentRow, now: Date) -> some View {
        let row = agentRow.row
        let content = HStack(spacing: Space.s) {
            RepositoryTileView(repository: row.card.repository, native: row.native).opacity(0.5)
            Text(verbatim: row.name)
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
        return openable(agentRow, row.state, content, now: now)
            .padding(.horizontal, Space.margin)
    }

    @ViewBuilder
    private func openable(_ agentRow: AgentRow, _ state: RowState, _ content: some View, now: Date) -> some View {
        let row = agentRow.row
        let key = KeyText.agent(row.id)
        let label = spoken(row, state, now: now)
        if agentRow.menu.open.ready != nil {
            Button { phone.press(agentRow.menu.open) } label: { content }
                .buttonStyle(.amuxPush)
                .accessibilityLabel(label)
                .identified("home.row.\(key)", label: label, value: state.name)
        } else {
            content
                .accessibilityElement(children: .combine)
                .accessibilityLabel(label)
                .identified("home.row.\(key)", label: label, value: state.name)
        }
    }

    /// What a row says to somebody who cannot see it, in the order the row
    /// says it: who, whether it stopped with something new, what and where.
    private func spoken(_ row: FleetRow, _ state: RowState, now: Date) -> String {
        var parts = [row.name]
        if row.pinned { parts.append(String(localized: "pinned")) }
        if row.card.unseen { parts.append(String(localized: "new")) }
        if let said = state.spoken(machine: PlaceNames.host(row.hostName)) { parts.append(said) }
        if row.memberAsks { parts.append(String(localized: "a subagent needs you")) }
        if let second = FleetWords.secondLine(
            row.secondLine, provider: row.card.providerName, now: now
        ) {
            parts.append(second)
        }
        parts.append(row.card.placeAndDevice)
        return parts.joined(separator: ", ")
    }

    /// A section's heading, as every client words it.
    static func title(_ kind: SectionKind) -> String {
        switch kind {
        case .pinned: String(localized: "Pinned")
        case .needsYou: String(localized: "Needs you")
        case .live: String(localized: "Idle")
        case .working: String(localized: "Working")
        case .closed: String(localized: "Settled")
        }
    }

    /// The closed agents, behind one row at the head of the list.
    private func closedLink(count: Int) -> some View {
        let title = "\(Self.title(.closed)) · \(count)"
        return VStack(spacing: 0) {
            Button { phone.send(.open(.settled)) } label: {
                HStack(alignment: .center, spacing: Space.m) {
                    Icon(.archive, size: 20)
                        .foregroundStyle(design.inkMuted.color)
                        .frame(width: Space.m)
                    Text(Self.title(.closed))
                        .designFont(.body, design)
                        .foregroundStyle(design.inkMuted.color)
                    Spacer(minLength: Space.xs)
                    Text("\(count)")
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                }
                .padding(.vertical, Space.m)
                .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                .padding(.horizontal, Space.margin)
                .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .accessibilityLabel(title)
            .accessibilityAddTraits(.isButton)
            .identified("home.settled", label: title, value: "\(count)")
            rule
        }
    }

    // MARK: - Callouts

    private func callouts(
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        notifications: NotificationsView?
    ) -> [Callout<PhoneAction>] {
        var result: [Callout<PhoneAction>] = []
        if let line = account?.account, line.standing == .signInAgain, line.signIn.shown {
            let key = CalloutKey.relayTrouble("Sign in again")
            if !dismissed.contains(key) {
                result.append(Callout(
                    id: key, glyph: .userX,
                    title: String(localized: "Sign in again"),
                    detail: String(localized: "Your sign-in expired"),
                    button: String(localized: "Sign In"),
                    act: PhoneAction("sign-in-again") { phone.press(line.signIn) },
                    identifier: "home.signIn",
                    dismiss: PhoneAction("dismiss.\(key)") { dismissed.insert(key) },
                    working: line.signingIn))
            }
        } else if let away = devices?.rows.first(where: { $0.place == .paired && $0.line == .away }) {
            let host = PlaceNames.host(away.name)
            let key = CalloutKey.subscribeOffer(host)
            if !dismissed.contains(key) {
                result.append(Callout(
                    id: key, glyph: .userX,
                    title: String(localized: "\(host) is away"),
                    detail: String(localized: "Relayed connections need Pro"),
                    button: String(localized: "Subscribe"),
                    act: PhoneAction("subscribe") {
                        if away.getPro.ready != nil {
                            phone.press(away.getPro)
                        } else {
                            phone.send(.open(.pro))
                        }
                    },
                    identifier: "home.subscribe",
                    dismiss: PhoneAction("dismiss.\(key)") { dismissed.insert(key) }))
            }
        }
        if let notifications, notifications.offer, notifications.turnOn.shown,
           !dismissed.contains(CalloutKey.notificationsOffer)
        {
            result.append(Callout(
                id: CalloutKey.notificationsOffer, glyph: .bell,
                title: String(localized: "Get notified"),
                detail: String(localized: "When an agent needs you"),
                button: String(localized: "Turn On"),
                act: PhoneAction("notifications") { phone.press(notifications.turnOn) },
                identifier: "home.callout.notifications",
                dismiss: PhoneAction("dismiss.notifications") { dismissed.insert(CalloutKey.notificationsOffer) }))
        }
        return result
    }

    // MARK: - Nothing to reach yet

    /// Not a splash: the real home screen, empty.
    private func nothingPairedYet(
        accounts: AccountsView?,
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        network: NetworkView?,
        now: Date
    ) -> some View {
        let ready = devices?.rows.filter { $0.place == .ready } ?? []
        let signedIn = account?.account.isSignedIn == true
        return ScrollView {
            VStack(alignment: .leading, spacing: Space.xl) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Pair your first device")
                        .designFont(.screenTitle, design)
                        .foregroundStyle(design.ink.color)
                        .identified("home.empty.firstRun", value: "Pair your first device")
                    Explain("amux runs agents on your devices. Pair one and its agents appear here.")
                        .identified("home.empty.explain")
                }
                .padding(.horizontal, design.metrics.gutter)
                if ready.isEmpty {
                    nothingFound(network: network)
                        .padding(.horizontal, design.metrics.gutter)
                } else {
                    VStack(alignment: .leading, spacing: Space.l) {
                        Surface {
                            LazyVStack(spacing: 0) {
                                ForEach(Array(ready.enumerated()), id: \.element.host) { index, row in
                                    CoreDeviceRow(
                                        row: row, now: now, onHome: true,
                                        end: CoreDeviceRow.offer(row, onHome: true, phone: phone)
                                    ) {
                                        if row.line == .needsPro {
                                            if row.getPro.ready != nil {
                                                phone.press(row.getPro)
                                            } else {
                                                phone.send(.open(.pro))
                                            }
                                        } else {
                                            phone.press(row.pair)
                                        }
                                    }
                                    if index < ready.count - 1 {
                                        Rectangle()
                                            .fill(design.hairline.color)
                                            .frame(height: design.metrics.hairline)
                                            .padding(.leading, design.surfaces.separation == .rule ? 0 : 46)
                                    }
                                }
                            }
                        }
                        if network?.sight == .looking {
                            looking(String(localized: "Looking for more"))
                        }
                    }
                    .padding(.horizontal, design.metrics.gutter)
                }
                if !signedIn {
                    haveAnAccount(accounts: accounts, account: account)
                        .padding(.horizontal, design.metrics.gutter)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 30)
            .padding(.bottom, 120)
        }
        .scrollIndicators(.hidden)
    }

    @ViewBuilder
    private func nothingFound(network: NetworkView?) -> some View {
        switch network?.sight {
        case .unexplained(let look)?:
            LocalNetworkPrimer(identifier: "home.localNetwork") { phone.press(look) }
        case .refused(let openSettings)?:
            LocalNetworkRefused(heading: false, identifier: "home.localNetwork") {
                phone.press(openSettings)
            }
        case .noNetwork(let openSettings)?:
            VStack(alignment: .leading, spacing: 10) {
                Text("No Wi-Fi connection")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Explain("Connect to Wi-Fi so amux can find devices on your local network.")
                if openSettings.shown {
                    Button { phone.press(openSettings) } label: {
                        ActionLabel("Open Settings", kind: .outline)
                    }
                    .buttonStyle(.plain)
                    .identified("home.localNetwork.settings", label: "Open Settings")
                }
            }
        case .failed(let lookAgain)?:
            VStack(alignment: .leading, spacing: 10) {
                Text("amux can’t see this network")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Explain("Searching the local network failed. Try again.")
                if lookAgain.shown {
                    Button { phone.press(lookAgain) } label: {
                        ActionLabel("Try Again", kind: .outline)
                    }
                    .buttonStyle(.plain)
                    .identified("home.localNetwork.retry", label: "Try Again")
                }
            }
        case .looking?, nil:
            VStack(alignment: .leading, spacing: Space.l) {
                looking(String(localized: "Looking on this network"))
                if network?.foundNothing == true || photographed {
                    otherWays(sendLink: network?.sendLink)
                }
            }
        }
    }

    private func looking(_ words: String) -> some View {
        HStack(spacing: 10) {
            StateMark(state: .working)
                .accessibilityHidden(true)
            Text(words)
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .identified("home.empty.looking", value: words)
        }
    }

    private func otherWays(sendLink: AmuxAppCore.Offer?) -> some View {
        Surface {
            VStack(alignment: .leading, spacing: Space.m) {
                Text("Nothing found yet")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Explain("On your computer, open amux and choose Show QR Code, then scan it with this phone’s camera. That works on networks that keep devices apart.")
                HStack(spacing: Space.s) {
                    Explain("No amux there yet?")
                    if let sendLink, sendLink.ready != nil {
                        Button { phone.press(sendLink) } label: {
                            Text("Send yourself the link")
                                .designFont(.detail, design)
                                .fontWeight(.semibold)
                                .foregroundStyle(design.accent.color)
                                .thumbTarget(y: 13)
                        }
                        .buttonStyle(.amuxControl)
                        .identified("home.empty.sendLink", label: "Send yourself the link")
                        .reclaimingThumbTarget(y: 13)
                    } else {
                        ShareLink(item: Self.install) {
                            Text("Send yourself the link")
                                .designFont(.detail, design)
                                .fontWeight(.semibold)
                                .foregroundStyle(design.accent.color)
                                .thumbTarget(y: 13)
                        }
                        .buttonStyle(.amuxControl)
                        .identified("home.empty.sendLink", label: "Send yourself the link")
                        .reclaimingThumbTarget(y: 13)
                    }
                }
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .contain)
        .identified("home.empty.howToPair")
    }

    private static let install = URL(string: "https://amux.sh/get")!

    private func haveAnAccount(accounts: AccountsView?, account: AmuxAppCore.AccountView?) -> some View {
        let signingIn = account?.signingIn != nil
        let signInOffer = account?.account.signIn
        return HStack(spacing: 4) {
            Text("Have an amux account?")
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
            if signingIn {
                SigningIn(font: .detail)
                    .frame(minHeight: 44)
                    .identified("home.empty.signIn", label: SigningIn.title, value: "signing in", enabled: false)
            } else {
                Button {
                    if let signInOffer, signInOffer.ready != nil {
                        phone.press(signInOffer)
                    } else if let add = accounts?.add, add.ready != nil {
                        phone.press(add)
                    } else {
                        phone.act(.accounts(.signIn(nil)))
                    }
                } label: {
                    Text("Sign In")
                        .designFont(.detail, design)
                        .fontWeight(.semibold)
                        .foregroundStyle(design.accent.color)
                        .thumbTarget(y: 13)
                }
                .buttonStyle(.amuxControl)
                .identified("home.empty.signIn", label: "Sign In")
                .reclaimingThumbTarget(y: 13)
            }
        }
    }

    /// Paired, and nothing running yet.
    private func noAgentsYet(
        account: AmuxAppCore.AccountView?,
        devices: DevicesView?,
        notifications: NotificationsView?,
        offers: PhoneOffers
    ) -> some View {
        let strip = callouts(account: account, devices: devices, notifications: notifications)
        return ScrollView {
            if !strip.isEmpty {
                CalloutStrip(callouts: strip) { action in action() }
                    .padding(.top, Space.l)
            }
            VStack(alignment: .leading, spacing: 18) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("No agents yet")
                        .designFont(.screenTitle, design)
                        .foregroundStyle(design.ink.color)
                    Explain("Start an agent on a device and it appears here.")
                        .identified("home.empty.noAgents")
                }
                if offers.newAgent.shown {
                    Button { phone.press(offers.newAgent) } label: {
                        ActionLabel("New Agent", kind: .primary, fill: true)
                    }
                    .buttonStyle(.amuxControl)
                    .accessibilityLabel("New Agent")
                    .identified("home.empty.newAgent", label: "New Agent")
                }
            }
            .padding(.horizontal, design.metrics.gutter)
            .padding(.top, 30)
            .padding(.bottom, 120)
        }
        .scrollIndicators(.hidden)
    }
}

// MARK: - Agent confirmation dialogs (settle / delete / rename)

/// Presents the core's `AgentsView.question` (settle, delete, or rename
/// confirmation) over whichever surface carries it.
public struct AgentQuestionOverlay: View {
    private let agents: AgentsView?

    public init(agents: AgentsView?) {
        self.agents = agents
    }

    public var body: some View {
        Color.clear
            .frame(width: 0, height: 0)
            .allowsHitTesting(false)
            .agentQuestion(agents)
    }
}

extension View {
    /// Attaches the core's agent question dialogs (settle, delete, rename) to
    /// this view.
    public func agentQuestion(_ agents: AgentsView?) -> some View {
        modifier(AgentQuestionDialog(agents: agents))
    }
}

public struct AgentQuestionDialog: ViewModifier {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    private let agents: AgentsView?
    @State private var renameText = ""
    @State private var renameRev: UInt64?
    @FocusState private var renameFocused: Bool

    public init(agents: AgentsView?) {
        self.agents = agents
    }

    private var question: AgentQuestion? { agents?.question }

    private var renaming: (profile: ByteKey, card: FleetCard, name: Given, refused: NotDone?, rename: AmuxAppCore.Offer, cancel: AmuxAppCore.Offer)? {
        guard let agents, case .rename(let card, let name, let refused, let rename, let cancel)? = agents.question else {
            return nil
        }
        return (agents.profile, card, name, refused, rename, cancel)
    }

    public func body(content: Content) -> some View {
        content
            .overlay(alignment: .bottom) {
                if let question {
                    ZStack(alignment: .bottom) {
                        Color.black.opacity(0.28)
                            .ignoresSafeArea()
                            .contentShape(Rectangle())
                            .onTapGesture { cancel(question) }
                            .accessibilityHidden(true)
                        questionCard(question)
                            .padding(.horizontal, 12)
                            .padding(.bottom, 12)
                    }
                }
            }
            .onChange(of: renaming?.name.rev, initial: true) { _, now in
                guard let r = renaming, let now, now != renameRev else { return }
                renameRev = now
                renameText = r.name.words.text
            }
            .onChange(of: renameText) { _, now in
                guard let r = renaming, let renameRev, now != r.name.words.text else { return }
                let chat = ChatId(profile: r.profile, agent: r.card.agent)
                phone.act(fieldTyped(field: .agentName(chat), words: AmuxAppCore.Words(text: now, files: []), rev: renameRev))
            }
    }

    @ViewBuilder
    private func questionCard(_ question: AgentQuestion) -> some View {
        switch question {
        case .rename(let card, _, let refused, let rename, let cancelOffer):
            let current = cardName(card)
            let trimmed = renameText.trimmingCharacters(in: .whitespacesAndNewlines)
            let problem: AgentNameProblem? = if case .disabled(.notAName(let p)) = rename { p } else { nil }
            VStack(alignment: .leading, spacing: 12) {
                Text(String(localized: "Rename \(current)"))
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                TextField(String(localized: "Name"), text: $renameText)
                    .designFont(.mono, design)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .focused($renameFocused)
                    .submitLabel(.done)
                    .onSubmit { if rename.ready != nil { phone.press(rename) } }
                    .padding(10)
                    .background {
                        RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                            .fill(design.sunken.color)
                    }
                    .identified("chat.rename.field", value: renameText)
                if let problem, !trimmed.isEmpty {
                    Text(ChatWords.nameProblem(problem))
                        .designFont(.detail, design)
                        .foregroundStyle(design.accent.color)
                        .identified("chat.rename.problem", value: "\(problem)")
                } else if let refused {
                    Text(PhoneNoticeWords.notDone(refused))
                        .designFont(.detail, design)
                        .foregroundStyle(design.accent.color)
                }
                ButtonPair {
                    questionButton(String(localized: "Cancel"), kind: .outline, id: "chat.rename.cancel") {
                        phone.press(cancelOffer)
                    }
                    questionButton(
                        String(localized: "Rename"), kind: .primary, id: "chat.rename.confirm",
                        enabled: rename.ready != nil
                    ) { phone.press(rename) }
                }
            }
            .padding(16)
            .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
            .onAppear { renameFocused = true }

        case .settle(let card, let warning, let settle, let cancelOffer):
            let name = cardName(card)
            let cuts = ChatWords.closeCuts(name: name, warning)
            let endsForGood = ChatWords.settleEndsForGood(provider: card.providerName, warning)
            let said = [cuts, endsForGood].compactMap { $0 }.joined(separator: " ")
            VStack(alignment: .leading, spacing: 12) {
                Text(String(localized: "Settle \(name)?"))
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .fixedSize(horizontal: false, vertical: true)
                if let cuts {
                    Text(cuts)
                        .designFont(.detail, design)
                        .foregroundStyle(design.ink.color)
                        .fixedSize(horizontal: false, vertical: true)
                        .identified("chat.settle.cuts", label: cuts)
                }
                consequenceRow(.x, kept: false, String(localized: "Settling stops it now."))
                if let endsForGood {
                    consequenceRow(.x, kept: false, endsForGood)
                    consequenceRow(.check, kept: true, String(localized: "Its chat and edits stay."))
                } else {
                    consequenceRow(.check, kept: true, String(localized: "Its chat and edits stay. A message resumes it."))
                }
                ButtonPair {
                    questionButton(String(localized: "Cancel"), kind: .outline, id: "chat.settle.cancel") {
                        phone.press(cancelOffer)
                    }
                    questionButton(
                        String(localized: "Settle"), kind: .destructive, id: "chat.settle.confirm",
                        enabled: settle.ready != nil
                    ) { phone.press(settle) }
                }
            }
            .padding(16)
            .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
            .identified("chat.settle.card", label: said)

        case .delete(let card, let warning, let delete, let cancelOffer):
            let name = cardName(card)
            let message = DeleteWords.message(descendants: card.descendants, warning: warning)
            VStack(alignment: .leading, spacing: 12) {
                Text(String(localized: "Delete \(name)?"))
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .fixedSize(horizontal: false, vertical: true)
                Text(message)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
                ButtonPair {
                    questionButton(String(localized: "Cancel"), kind: .outline, id: "chat.delete.cancel") {
                        phone.press(cancelOffer)
                    }
                    questionButton(
                        String(localized: "Delete"), kind: .destructive, id: "chat.delete.confirm",
                        enabled: delete.ready != nil
                    ) { phone.press(delete) }
                }
            }
            .padding(16)
            .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
            .identified("chat.delete.card", label: message)
        }
    }

    private func consequenceRow(_ glyph: AmuxIcon, kept: Bool, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(glyph, size: 15)
                .foregroundStyle(kept ? design.inkMuted.color : design.accent.color)
            Text(text)
                .designFont(.detail, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func questionButton(
        _ title: String, kind: ActionLabel.Kind, id: String, enabled: Bool = true,
        action: @escaping @MainActor () -> Void
    ) -> some View {
        Button(action: action) {
            ActionLabel(title, kind: kind, fill: true)
        }
        .buttonStyle(.amuxControl)
        .disabled(!enabled)
        .identified(id, label: title, enabled: enabled)
    }

    private func cancel(_ question: AgentQuestion) {
        switch question {
        case .settle(_, _, _, let cancel),
             .rename(_, _, _, _, let cancel),
             .delete(_, _, _, let cancel):
            phone.press(cancel)
        }
    }

    private func cardName(_ card: FleetCard) -> String {
        card.name.isEmpty ? String(localized: "New agent") : card.name
    }
}

/// One agent as a card of three lines, as every client draws it
/// (`FleetCardFace`): where it works, with its status's mark at the right;
/// its name; then the agent's own words for where it stands, with its
/// provider's mark at the right.
///
/// Only an agent that needs the person, or stopped with something they have
/// not seen, has its name in full ink. Needing the person is the one loud
/// colour on the screen.
struct AgentRowView: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    let row: FleetRow
    let state: RowState
    let now: Date

    var body: some View {
        let face = FleetCardFace(row: row, now: now)
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                RepositoryTileView(repository: row.card.repository, native: row.native)
                Text(verbatim: face.place)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .lineLimit(1)
                if face.pinned {
                    Icon(.pin, size: 12)
                        .foregroundStyle(design.inkFaint.color)
                        .accessibilityLabel(String(localized: "Pinned"))
                }
                Spacer(minLength: Space.xs)
                status(face)
            }
            Text(verbatim: face.name)
                .designFont(.identifier, design)
                .foregroundStyle(design.ink.color.opacity(face.dimmed ? 0.75 : 1))
                .lineLimit(1)
            HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                third(face)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let provider = face.provider {
                    ProviderMarkView(provider: provider.id, name: provider.name, size: 13)
                        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
                }
            }
        }
        .padding(.vertical, Space.m)
        .frame(maxWidth: .infinity, minHeight: 64, alignment: .leading)
        .contentShape(Rectangle())
    }

    @ViewBuilder private func status(_ face: FleetCardFace) -> some View {
        if let status = face.status {
            Icon(Self.symbol(status.mark), size: 14)
                .foregroundStyle(color(status.tone))
                .frame(width: 22, height: 22)
                .background {
                    if status.mark == .needsYou { Circle().fill(color(status.tone).opacity(0.14)) }
                }
                .padding(.vertical, -3)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
                .accessibilityLabel(status.word)
        }
    }

    @ViewBuilder private func third(_ face: FleetCardFace) -> some View {
        if let words = face.words {
            Text(withCode(words.text))
                .designFont(.detail, design)
                .foregroundStyle(color(words.tone))
                // What an agent is asking is worth a second line; what it
                // is doing is a glance.
                .lineLimit(state.needsYou || typeSize.isAccessibilitySize ? 2 : 1)
                .reported("home.row.\(KeyText.agent(row.id)).second")
        }
    }

    static func symbol(_ mark: FleetCardFace.Mark) -> AmuxIcon {
        switch mark {
        case .needsYou: .needsYou
        case .working: .working
        case .done: .done
        case .failed: .failed
        case .offline: .offline
        }
    }

    private func withCode(_ text: String) -> AttributedString {
        var words = AttributedString(text)
        if let code, !code.isEmpty, let range = words.range(of: code) {
            words[range].font = design.font(.mono, at: typeSize)
        }
        return words
    }

    private var code: String? {
        switch row.secondLine {
        case .said(.ask(_, let wants, _, _)):
            switch wants {
            case .run(let command): ChatWords.firstLine(command)
            case .change(let path, let files, _) where files <= 1: path
            default: nil
            }
        case .step(let step) where step.code:
            ChatWords.firstLine(step.words)
        default:
            nil
        }
    }

    private func color(_ tone: FleetCardFace.Tone) -> Color {
        switch tone {
        case .you: design.accent.color
        case .working: design.inkFaint.color
        case .done: design.ink.color
        case .failure: design.removed.color
        case .caution: design.accent.color
        case .quiet: design.inkMuted.color
        case .faint: design.inkFaint.color
        }
    }
}

/// The heading over the agents at work, at the list's end: "Working 3".
private struct WorkingHeading: View {
    @Environment(\.design) private var design
    let count: Int
    var onTap: (@MainActor () -> Void)? = nil

    var body: some View {
        let words = String(localized: "Working") + " · \(count)"
        let row = HStack(spacing: Space.m) {
            Icon(.working, size: 20)
                .frame(width: Space.m)
            Text("Working").designFont(.body, design)
            Spacer(minLength: Space.xs)
            Text("\(count)").monospacedDigit().designFont(.caption, design)
        }
        .foregroundStyle(design.inkMuted.color)
        .frame(minHeight: 48)
        .padding(.horizontal, Space.margin)
        .padding(.top, Space.s)
        .contentShape(Rectangle())

        Group {
            if let onTap {
                Button(action: onTap) { row }.buttonStyle(.plain)
            } else {
                row
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(words)
        .accessibilityAddTraits(.isHeader)
        .identified("home.working", label: words, value: "\(count)")
    }
}

/// A repository's tile: the first and last letter of its name in white on
/// its colour, the same for every checkout of it on every client. An agent
/// outside any folder a tile can name gets a plain folder, and a provider
/// subagent, which has no folder, its provider's bot.
struct RepositoryTileView: View {
    @Environment(\.design) private var design
    let repository: Repository?
    var native = false
    var size: CGFloat = 16

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
        Group {
            if let repository {
                Text(verbatim: repository.mark.uppercased())
                    .font(.system(size: max(7, size * 0.5), weight: .bold, design: .rounded))
                    .tracking(-0.2)
                    .foregroundStyle(.white)
                    .frame(width: size, height: size)
                    .background(shape.fill(ProviderMarkView.color(repository.colour)))
            } else {
                Icon(native ? .agent : .folder, size: (size * 0.5) * 1.3, fixed: true)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: size, height: size)
                    .background(shape.fill(design.sunken.color))
            }
        }
        // A graphic, not words: centred on the line's words rather than
        // offering its letters' baseline as the line's.
        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
        .accessibilityHidden(true)
    }
}

/// How a working agent's mark moves. Several, while one is chosen.
public enum WorkingMark: String, CaseIterable, Sendable {
    /// A dot that slowly swells and fades, like breathing.
    case breathing
    /// Three small dots that rise in turn, as a chat app shows typing.
    case typing
    /// A short arc travelling round a faint ring.
    case orbit
    /// A ring that fills and empties.
    case filling
}

private struct WorkingMarkKey: EnvironmentKey {
    static let defaultValue = WorkingMark.breathing
}

extension EnvironmentValues {
    public var workingMark: WorkingMark {
        get { self[WorkingMarkKey.self] }
        set { self[WorkingMarkKey.self] = newValue }
    }
}

/// A state's mark by the state's name, for a catalogue to show every mark.
public struct StateMarkSample: View {
    let state: String
    public init(_ state: String) { self.state = state }
    public var body: some View { StateMark(state: sampled) }

    private var sampled: RowState {
        switch state {
        case "needs-you": .needsYou
        case "working": .working
        case "away": .hostAway
        case "stopped": .exited(.finished)
        default: .idle
        }
    }
}

/// An agent's state as a mark, in the column a chat list keeps for a face.
///
/// Needs you is the only filled, coloured mark on the screen. Working moves,
/// so a list of agents at work is visibly alive; for a reader who asked for
/// less motion it only fades in and out, since a still mark would say
/// nothing is happening, and it holds still only in front of a camera. Idle
/// is an empty ring, and a machine out of reach or a stopped agent is
/// fainter still.
struct StateMark: View {
    @Environment(\.design) private var design
    @Environment(\.photographed) private var photographed
    @Environment(\.reducesMotion) private var reducesMotion
    @Environment(\.workingMark) private var working
    let state: RowState

    static let size: CGFloat = 10

    var body: some View {
        Group {
            switch state {
            case .needsYou:
                Circle().fill(design.accent.color)
            case .working, .starting:
                Working(style: working, still: photographed, reduced: reducesMotion)
            case .idle:
                Circle().strokeBorder(design.inkFaint.color, lineWidth: 1.5)
            case .hostAway, .hostOffline:
                Circle().strokeBorder(
                    design.inkFaint.color, style: StrokeStyle(lineWidth: 1.5, dash: [2, 2.2]))
            case .exited, .settled, .unsupported:
                Circle().fill(design.hairline.color)
            }
        }
        .frame(width: Self.size, height: Self.size)
        .accessibilityHidden(true)
    }

    private struct Working: View {
        @Environment(\.design) private var design
        let style: WorkingMark
        let still: Bool
        let reduced: Bool

        var body: some View {
            Group {
                if still {
                    drawn(at: 0.25)
                } else {
                    WorkingMotion(kind: .mark(style), ink: design.ink, ring: design.hairline, reduced: reduced)
                }
            }
            .frame(width: style == .typing ? 14 : nil)
        }

        private func drawn(at t: Double) -> some View {
            let ink = design.ink.color
            let hairline = design.hairline.color
            let style = style
            return Canvas { context, size in
                let center = CGPoint(x: size.width / 2, y: size.height / 2)
                switch style {
                case .breathing:
                    let phase = MarkMotion.breath(at: t)
                    let side = min(size.width, size.height) * MarkMotion.breathScale(phase)
                    let dot = CGRect(
                        x: center.x - side / 2, y: center.y - side / 2, width: side, height: side)
                    context.fill(
                        Path(ellipseIn: dot),
                        with: .color(ink.opacity(MarkMotion.breathOpacity(phase))))
                case .typing:
                    for dot in 0..<3 {
                        let phase = MarkMotion.typing(dot, at: t)
                        let place = MarkMotion.typingDot(dot, phase: phase, center: center)
                        context.fill(
                            Path(ellipseIn: place),
                            with: .color(ink.opacity(MarkMotion.typingOpacity(phase))))
                    }
                case .orbit:
                    ring(in: &context, size: size, color: hairline)
                    arc(in: &context, size: size, from: 0, to: MarkMotion.orbitArc,
                        turn: MarkMotion.orbitTurn(at: t), color: ink)
                case .filling:
                    ring(in: &context, size: size, color: hairline)
                    let (start, end) = MarkMotion.filling(at: t)
                    arc(in: &context, size: size, from: start, to: end, turn: -.pi / 2, color: ink)
                }
            }
        }

        private func ring(in context: inout GraphicsContext, size: CGSize, color: Color) {
            context.stroke(
                Path(ellipseIn: MarkMotion.ringBounds(size)), with: .color(color),
                lineWidth: MarkMotion.stroke)
        }

        private func arc(
            in context: inout GraphicsContext, size: CGSize, from: Double, to: Double,
            turn: Double, color: Color
        ) {
            var turned = context
            turned.translateBy(x: size.width / 2, y: size.height / 2)
            turned.rotate(by: .radians(turn))
            turned.translateBy(x: -size.width / 2, y: -size.height / 2)
            turned.stroke(
                Path(ellipseIn: MarkMotion.ringBounds(size)).trimmedPath(from: from, to: to),
                with: .color(color), style: StrokeStyle(lineWidth: MarkMotion.stroke, lineCap: .round))
        }
    }
}

/// The working marks' motion, as functions of the reference-date clock: what
/// the still frame draws at one instant and ``WorkingMotion`` animates over a period.
enum MarkMotion {
    static let stroke: CGFloat = 1.5

    static let breathPeriod = 2.2
    static func breath(at t: Double) -> Double { (sin(t * .pi / 1.1) + 1) / 2 }
    static func breathScale(_ phase: Double) -> CGFloat { 0.55 + 0.45 * phase }
    static func breathOpacity(_ phase: Double) -> Double { 0.35 + 0.5 * phase }

    static let typingPeriod = 1 / 1.2
    static let typingDiameter: CGFloat = 2.6
    static func typing(_ dot: Int, at t: Double) -> Double {
        (sin((t * 2.4 - Double(dot) * 0.7) * .pi) + 1) / 2
    }
    static func typingOpacity(_ phase: Double) -> Double { 0.3 + 0.7 * phase }
    static func typingDot(_ dot: Int, phase: Double, center: CGPoint) -> CGRect {
        let spacing: CGFloat = 1.5
        let row = 3 * typingDiameter + 2 * spacing
        return CGRect(
            x: center.x - row / 2 + CGFloat(dot) * (typingDiameter + spacing),
            y: center.y - typingDiameter / 2 - 1.5 * phase,
            width: typingDiameter, height: typingDiameter)
    }

    static let orbitPeriod = 1.4
    static let orbitArc = 0.22
    static func orbitTurn(at t: Double) -> Double {
        t.truncatingRemainder(dividingBy: orbitPeriod) / orbitPeriod * 2 * .pi
    }

    static let fillingPeriod = 2.4
    static func filling(at t: Double) -> (start: Double, end: Double) {
        let phase = t.truncatingRemainder(dividingBy: fillingPeriod) / fillingPeriod
        return phase < 0.5 ? (0, phase * 2) : ((phase - 0.5) * 2, 1)
    }

    static func ringBounds(_ size: CGSize) -> CGRect {
        CGRect(origin: .zero, size: size).insetBy(dx: stroke / 2, dy: stroke / 2)
    }
}

// MARK: - Callouts

/// Something a list asks of the person, above its rows.
struct Callout<Action: Equatable>: Identifiable, Equatable {
    let id: String
    let glyph: AmuxIcon
    let title: String
    let detail: String?
    /// The verb on its button, when it has one; otherwise the whole callout
    /// is the button.
    let button: String?
    let act: Action
    /// What a driver names its card by.
    var identifier: String?
    /// Putting the callout away, for one the person may decline; drawn as a
    /// close mark at its end.
    var dismiss: Action? = nil
    /// Whether what it asks for is under way: its mark breathes in place of
    /// its glyph and a second press does nothing.
    var working = false
}

/// The callouts: one takes the full width; more than one narrow so the next
/// one shows at the edge, saying the strip slides.
struct CalloutStrip<Action: Equatable>: View {
    let callouts: [Callout<Action>]
    let act: (Action) -> Void

    var body: some View {
        if callouts.count == 1, let only = callouts.first {
            CalloutCard(callout: only, act: act).padding(.horizontal, Space.margin)
        } else {
            ScrollView(.horizontal) {
                HStack(spacing: Space.s) {
                    ForEach(callouts) { callout in
                        CalloutCard(callout: callout, act: act)
                            .containerRelativeFrame(.horizontal) { width, _ in
                                (width - Space.margin * 2) * 0.86
                            }
                    }
                }
                .scrollTargetLayout()
            }
            .contentMargins(.horizontal, Space.margin, for: .scrollContent)
            .scrollTargetBehavior(.viewAligned)
            .scrollIndicators(.hidden)
        }
    }
}

/// Each account's disc, drawn into an image: its picture, or its initials on
/// the accent until that arrives or where it has none, dimmed while it is
/// signed out.
@MainActor @Observable
final class AccountDiscs {
    /// The widest image the bar still sets in its 44-point circle; past this
    /// the glass widens into a capsule.
    static let size: CGFloat = 32

    private struct Drawn: Equatable {
        let initials: String
        let picture: URL?
        let signedIn: Bool
        let scheme: ColorScheme
        let scale: CGFloat
    }

    private var pictures: [URL: UIImage] = [:]
    @ObservationIgnored private var drawn: [ByteKey: (of: Drawn, image: UIImage)] = [:]

    func image(of line: ProfileLine, design: Design, scheme: ColorScheme, scale: CGFloat) -> UIImage {
        let url = line.pictureURL
        let picture = url.flatMap { pictures[$0] }
        let wanted = Drawn(
            initials: InitialsDisc.initials(of: line.displayName),
            picture: picture == nil ? nil : url,
            signedIn: line.isSignedIn, scheme: scheme, scale: scale)
        if let cached = drawn[line.profile], cached.of == wanted { return cached.image }
        let renderer = ImageRenderer(content: face(wanted, picture: picture, design: design)
            .environment(\.colorScheme, scheme))
        renderer.scale = scale
        let image = (renderer.uiImage ?? UIImage()).withRenderingMode(.alwaysOriginal)
        drawn[line.profile] = (wanted, image)
        return image
    }

    /// Fetches the accounts' pictures; until one arrives, or where it cannot,
    /// its disc keeps the initials.
    func load(_ urls: [URL]) async {
        for url in urls where pictures[url] == nil {
            guard let (data, _) = try? await URLSession.shared.data(from: url),
                  let image = UIImage(data: data)
            else { continue }
            pictures[url] = image
        }
    }

    private func face(_ drawn: Drawn, picture: UIImage?, design: Design) -> some View {
        Group {
            if let picture {
                Image(uiImage: picture).resizable().scaledToFill()
            } else {
                Text(drawn.initials)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(design.onAccent.color)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(design.accent.color)
            }
        }
        .frame(width: Self.size, height: Self.size)
        .clipShape(Circle())
        .opacity(drawn.signedIn ? 1 : 0.5)
    }
}

private struct FleetSearch: ViewModifier {
    let shown: Bool
    @Binding var words: String
    @Binding var only: FleetOnly?
    let scopes: [FleetScope]

    func body(content: Content) -> some View {
        if shown {
            content
                .searchable(
                    text: $words, placement: .navigationBarDrawer(displayMode: .automatic),
                    prompt: Text("Search"))
                .searchScopes($only, activation: .onSearchPresentation) {
                    ForEach(scopes) { scope in
                        Text(scope.title)
                            .tag(scope.only)
                            .identified("home.scope.\(scope.id)", label: scope.title)
                    }
                }
        } else {
            content
        }
    }
}

/// One way the search narrows the list.
struct FleetScope: Identifiable {
    let id: String
    let title: String
    let only: FleetOnly?
}

/// A callout as a card: a quiet surface with its mark, its words and its
/// button, and a close mark at its end when it can be put away.
private struct CalloutCard<Action: Equatable>: View {
    @Environment(\.design) private var design
    let callout: Callout<Action>
    let act: (Action) -> Void

    private var identifier: String { callout.identifier ?? "home.callout.\(callout.id)" }

    var body: some View {
        if let dismiss = callout.dismiss {
            // Two buttons side by side on one surface: a button inside
            // another's label would take every press as the outer one's.
            HStack(spacing: 0) {
                Button {
                    guard !callout.working else { return }
                    act(callout.act)
                } label: {
                    face.padding(.leading, Space.m).contentShape(Rectangle())
                }
                .buttonStyle(.amuxControl)
                .identified(
                    identifier, label: callout.title, value: callout.working ? "working" : nil,
                    enabled: !callout.working)
                close(dismiss)
            }
            .frame(minHeight: 60)
            .background(surface)
        } else {
            Button {
                // Under way already: a second press would only be refused,
                // and a card dimmed to say so cannot be read.
                guard !callout.working else { return }
                act(callout.act)
            } label: {
                face
                    .padding(.horizontal, Space.m)
                    .frame(minHeight: 60)
                    .background(surface)
                    .contentShape(RoundedRectangle(cornerRadius: design.metrics.controlRadius))
            }
            .buttonStyle(.amuxControl)
            .identified(
                identifier, label: callout.title, value: callout.working ? "working" : nil,
                enabled: !callout.working)
        }
    }

    private var surface: some View {
        RoundedRectangle(cornerRadius: design.metrics.controlRadius).fill(design.sunken.color)
    }

    /// The close mark at the card's end, which puts it away.
    private func close(_ dismiss: Action) -> some View {
        Button { act(dismiss) } label: {
            Icon(.x, size: 16)
                .foregroundStyle(design.inkFaint.color)
                .frame(width: 44, height: 60)
                .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .accessibilityLabel(String(localized: "Dismiss"))
        .identified("\(identifier).dismiss", label: String(localized: "Dismiss"))
    }

    private var face: some View {
        HStack(spacing: Space.m) {
            Group {
                if callout.working {
                    StateMark(state: .working).accessibilityHidden(true)
                } else {
                    Icon(callout.glyph, size: 23)
                        .foregroundStyle(design.inkMuted.color)
                }
            }
            .frame(width: 24)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(callout.title)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                    .lineLimit(1)
                if let detail = callout.detail {
                    Text(detail)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                        .lineLimit(1)
                }
            }
            Spacer(minLength: Space.s)
            if let button = callout.button {
                Text(button)
                    .designFont(.caption, design)
                    .fontWeight(.semibold)
                    .foregroundStyle(design.onAccent.color)
                    .padding(.horizontal, Space.m)
                    .frame(height: 30)
                    .background(Capsule().fill(design.accent.color))
            } else {
                Icon(.chevronRight, size: 16)
                    .foregroundStyle(design.inkFaint.color)
            }
        }
        .frame(minHeight: 60)
    }
}
