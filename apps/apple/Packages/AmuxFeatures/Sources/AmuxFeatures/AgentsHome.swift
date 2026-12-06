import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// What happened on the Agents home. The screen never navigates and never
/// reaches the network; it says what the person did and the shell decides
/// where that leads.
public enum HomeAction: Equatable, Sendable {
    case open(AgentKey)
    /// List only the agents this keeps: typed words, a state or a host.
    case filter(FleetFilter)
    /// Lists or folds away a family's members.
    case toggleFamily(AgentKey)
    /// Done with it: stops it when live; a message resumes it.
    case close(AgentKey)
    /// Takes back a close held while the agent's host is out of reach.
    case cancelClose(AgentKey)
    /// Keeps an agent with no parent at the top of the list.
    case pin(AgentKey)
    /// Files it back as open: its pin taken away, or reopened without
    /// resuming it.
    case unfile(AgentKey)
    /// Removes a closed agent for good, once the person has confirmed it,
    /// keeping any uncommitted changes in a workspace that goes with it.
    case delete(AgentKey)
    /// Removes a closed agent for good, agreeing to lose the uncommitted
    /// changes its confirmation named.
    case deleteDiscardingChanges(AgentKey)
    case rename(AgentKey, String)
    /// The closed agents, on a page of their own.
    case showClosed
    case newAgent
    case switchAccount(AccountId)
    case addAccount
    case signIn
    /// Sign back into one account this phone lists, from its row.
    case signInAgain(AccountId)
    case subscribe
    /// Raise the settings sheet from the account menu.
    case openSettings
    /// Pair with a machine this phone has found. There is no pairing without
    /// one: a code is typed for a particular machine, and a machine that has
    /// not been found is reached by scanning the code it prints instead.
    case pair(HostId)
    /// Take the person to this app's page in the system's settings, the only
    /// place a refused local network can be granted again.
    case openSystemSettings
    /// Ask iOS to show a notification when an agent needs you.
    case turnOnNotifications
    /// Put a card above the list away, by its name (`CalloutKey`). An offer
    /// stays away; a status stays away while it lasts.
    case dismiss(String)
    /// Forget statuses put away whose cards are gone, so they come back if
    /// their conditions do.
    case forget(Set<String>)
    case openExceptions
    /// The list was pulled, or the screen came back into view. Only then may
    /// the ordering regroup.
    case refresh
    /// The person read why amux looks at this network and asked it to look,
    /// which is when iOS asks for local network access.
    case lookOnNetwork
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
/// Which agents the screen lists: the fleet, with the closed ones behind
/// one row at its foot, or those closed ones on a page of their own.
public enum HomeScope: Sendable {
    case fleet
    case closed
}

public struct AgentsHome: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.design) private var design
    @Environment(\.displayScale) private var displayScale
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.photographed) private var photographed
    @Environment(\.reducesMotion) private var reducesMotion
    @Environment(\.scenePhase) private var phase
    private let store: FleetStore
    /// The fleet as it stood when something covered this screen: a chat
    /// pushed over it, another tab. Shown instead of the live fleet until
    /// the screen is back, so nothing under the cover is redrawn.
    @State private var covered: FleetStore?
    private var model: FleetStore { covered ?? store }
    private let accounts: AccountRegistry
    /// The machines, for the one thing this screen says about them: a phone
    /// with no agents yet is a phone that has not paired, and what it has
    /// found on its network is the shortest way out of that.
    private let hosts: HostsStore
    /// Whether to offer notifications above the list: iOS has not asked,
    /// and nobody has put the offer away.
    private let offerNotifications: Bool
    /// The cards above the list the person put away, by name.
    private let dismissed: Set<String>
    /// Whether a sign-in is under way, so the Sign In this screen offers says
    /// so in its place rather than looking as if the press was dropped.
    private let signingIn: Bool
    private let actions: @MainActor (HomeAction) -> Void
    /// Asks what deleting an agent does to its workspace, for the delete's
    /// dialog to say.
    private let deleteWarning: @MainActor (AgentKey) async -> Result<DeleteWarning?, RuntimeFailure>
    /// What settling an agent costs, by the fleet's shared rule: whether
    /// to ask first, and what the question says.
    private let settleWarning: @MainActor (AgentKey) -> SettleWarning?
    private let scope: HomeScope
    /// The fold is view state, not fleet state: opening it is a thing this
    /// screen is doing, and coming back to the screen starts it closed again.
    /// Whether the account switcher is out. View state for the same reason,
    /// and handed in only so a capture can ask for the panel: which accounts
    /// this phone has is a fact, having the list open is not.
    /// What the list is narrowed to: words typed into the search field, and
    /// the chip chosen under it.
    @State private var words = ""
    @State private var only: FleetOnly?
    /// The offer that has stood long enough to be made; see `offer`.
    @State private var offered: Offer?
    @State private var discs = AccountDiscs()
    /// A row's close or delete being asked about, and a rename being typed.
    @State private var confirming: Confirming?
    /// A delete's question to the agent's host about what its worktree
    /// holds, while its dialog waits on the answer; see `DeleteAsking`.
    @State private var asking: Task<Void, Never>?
    @State private var renaming: FleetRow?
    @State private var newName = ""
    /// Whether the agents at work are listed. They are not news until they
    /// stop, so the list leaves them out unless the person asks; the answer
    /// is kept across launches.
    @AppStorage("fleet.showsWorking") private var showsWorking = false
    /// How the bar offers that: the shipped look, or the other one for a
    /// catalogue to compare.
    private let workingControl: WorkingControl

    public init(
        model: FleetStore,
        accounts: AccountRegistry,
        hosts: HostsStore,
        offerNotifications: Bool = false,
        dismissed: Set<String> = [],
        signingIn: Bool = false,
        scope: HomeScope = .fleet,
        workingControl: WorkingControl = .chip,
        defaults: UserDefaults = .standard,
        deleteWarning: (@MainActor (AgentKey) async -> Result<DeleteWarning?, RuntimeFailure>)? = nil,
        settleWarning: @escaping @MainActor (AgentKey) -> SettleWarning? = { _ in nil },
        actions: @escaping @MainActor (HomeAction) -> Void
    ) {
        self.scope = scope
        self.workingControl = workingControl
        _showsWorking = AppStorage(wrappedValue: false, "fleet.showsWorking", store: defaults)
        self.deleteWarning = deleteWarning ?? { _ in await DeleteWords.unasked() }
        self.settleWarning = settleWarning
        self.store = model
        self.accounts = accounts
        self.hosts = hosts
        self.offerNotifications = offerNotifications
        self.dismissed = dismissed
        self.signingIn = signingIn
        self.actions = actions
        // Picked up from the fleet so the list comes back narrowed as it was
        // left, rather than with an empty field over a filtered list.
        _words = State(initialValue: model.filter.words)
        _only = State(initialValue: model.filter.only)
    }

    public var body: some View {
        home
            .onChange(of: clearedStatuses, initial: true) { _, cleared in
                if !cleared.isEmpty { actions(.forget(cleared)) }
            }
    }

    private var home: some View {
        ZStack {
            Ground()
            VStack(alignment: .leading, spacing: 0) {
                // The list whenever there is one. An account is never what
                // decides this: a phone that is signed out and paired with a
                // machine on its own network has a fleet worth reading, and a
                // phone that remembers agents it cannot refresh has one too.
                // A machine it cannot reach is marked on its rows, and an
                // account that would reach it is offered above them.
                //
                // Without agents, what is worth saying depends on whether this
                // phone has a machine at all. One that has paired is not a
                // phone with nothing paired, and offering to pair again there
                // would say the pairing it just did never happened.
                if scope == .closed {
                    fleet
                } else if !model.rows.isEmpty || filtering {
                    fleet
                } else if !model.loaded {
                    // A reopened app draws before its saved hosts are read;
                    // saying nothing is paired then would be untrue a moment
                    // later, so nothing is said until it is known.
                    Color.clear
                } else if !model.machines.isEmpty {
                    noAgentsYet
                } else {
                    nothingPairedYet
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
        .navigationTitle(scope == .fleet ? String(localized: "Agents") : String(localized: "Settled"))
        .navigationSubtitle(subtitle)
        // Pulled down from under the title, as a chat app's search is. It
        // matches what a row says, as the terminal's filter does, and offers
        // the narrowings as the field's scopes. Only over a list: an empty
        // phone has nothing to search.
        .modifier(FleetSearch(
            shown: scope == .fleet && (!model.rows.isEmpty || filtering), words: $words,
            only: $only, scopes: scopes))
        .onChange(of: filter) { _, filter in actions(.filter(filter)) }
        .toolbar {
            ToolbarItem(placement: .largeSubtitle) {
                LargeSubtitle(text: subtitle, identifier: "home.subtitle")
            }
            if scope == .fleet {
                ToolbarItem(placement: .topBarLeading) {
                    accountMenu
                }
            }
            if scope == .fleet && atWork > 0 && !filtering {
                ToolbarItem(placement: .topBarTrailing) {
                    workingToggle
                }
            }
            if scope == .fleet && offersNewAgent {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { actions(.newAgent) } label: { Image(systemName: "plus").foregroundStyle(design.onAccent.color) }
                        .buttonStyle(.glassProminent)
                        .tint(design.accent.color)
                        .accessibilityLabel("New Agent")
                        .identified("home.newAgent", label: "New Agent")
                }
            }
        }
        .onAppear {
            covered = nil
            actions(.refresh)
        }
        .onDisappear { covered = store.still() }
        // Signing in is offered once a machine has stood out of reach for a
        // while on screen: a reopened app reads every machine unreached until
        // it has dialled them. Away is certain when it is read, so its offer
        // is made at once and kept by the fleet.
        .task(id: OfferWait(offer: signInOffer, active: phase == .active)) {
            offered = nil
            guard let signInOffer, phase == .active else { return }
            try? await Task.sleep(for: Self.offerPatience)
            if !Task.isCancelled { offered = signInOffer }
        }
        // Ages count while the list is on screen, as the terminal's do. A
        // compared picture holds its clock still.
        .task(id: photographed) {
            guard !photographed else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                model.refreshOrder(now: Date())
            }
        }
        .confirmationDialog(
            confirming?.title ?? "", isPresented: Binding(
                get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
            titleVisibility: .visible, presenting: confirming
        ) { asked in
            switch asked {
            case .close:
                Button(String(localized: "Settle"), role: .destructive) { actions(asked.confirmed) }
                    .identified("home.settle.confirm", label: String(localized: "Settle"))
            case .delete:
                Button(String(localized: "Delete"), role: .destructive) { actions(asked.confirmed) }
                    .identified("home.delete.confirm", label: String(localized: "Delete"))
            }
            Button(String(localized: "Cancel"), role: .cancel) {}
        } message: { asked in
            Text(asked.message)
        }
        .onDisappear { asking?.cancel() }
        .alert(
            String(localized: "Rename Agent"),
            isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })
        ) {
            TextField(String(localized: "Name"), text: $newName)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button(String(localized: "Cancel"), role: .cancel) {}
            Button(String(localized: "Rename")) {
                if let row = renaming { actions(.rename(row.id, newName)) }
            }
        }
        // A screen is a container of the things on it, not a name for all of
        // them. Without this the system spreads this identifier over every
        // element underneath — the title, the buttons, the rows — so
        // everything on the screen answers to the screen's own name, for
        // VoiceOver and for anything driving the app alike.
        .accessibilityElement(children: .contain)
        .identified(scope == .fleet ? "home" : "settled", value: accounts.gate.name)
    }

    // MARK: - Header

    /// Whether anybody is signed in on this phone. An account listed with Sign
    /// In beside it is remembered, not signed in.
    private var signedIn: Bool { accounts.accounts.contains(where: \.signedIn) }

    /// Whether New Agent is offered: once any machine is paired, whether or
    /// not one is answering yet. A reopened app reads every machine unreached
    /// until its links come up, and a button that appeared a moment after the
    /// list did was the app saying it had not connected. New Agent greys the
    /// machines out of reach and picks one as it comes back.
    private var offersNewAgent: Bool { !model.machines.isEmpty }

    /// What the switcher asked for, in the words this screen speaks.
    ///
    /// Switching, adding and signing back in all leave the screen, because
    /// none of them is something a list can do.
    private func switcher(_ action: AccountsAction) {
        switch action {
        case .select(let id): actions(.switchAccount(id))
        case .add: actions(.addAccount)
        case .signIn(let id): actions(.signInAgain(id))
        // Nothing else reaches this screen: the rest of an account's actions
        // live under You, where there is room to state what they do.
        case .signOut, .remove, .confirmRemoval, .cancelRemoval, .delete, .subscription,
             .appearance, .shareUsage, .autoReports, .notifications, .support, .report,
             .exportDump:
            break
        }
    }

    /// The accounts, in the system's own menu hung from the disc: each by its
    /// own disc and name, with what this phone knows of it under where the
    /// system draws a second line, the one on screen ticked, and a signed-out
    /// one dimmed and offering to sign back in; then Settings. The discs are
    /// what make the accounts read as people rather than as more commands,
    /// and keep them in one column: without them, the one account not ticked
    /// sits out at the menu's edge where its title would be. Always there,
    /// since it is also the way to the settings.
    ///
    /// The disc is the account on the bar's plain glass, the same circle as
    /// the + across from it: its picture, or its initials on the accent until
    /// that arrives or where it has none. The glass is the menu's, which
    /// grows into the menu and shrinks back from it, so the account sits
    /// inside it rather than painted over it. With no account signed in
    /// there is nobody to name, so it is a person on the same glass: hollow
    /// rather than absent, because not having a usable account yet is a
    /// state, not a hole.
    @ViewBuilder
    private var accountMenu: some View {
        if let entry = accounts.selectedAccount {
            accountMenu {
                disc(entry).accessibilityLabel("Switch account")
            }
        } else {
            accountMenu { Image(systemName: "person").accessibilityLabel("Switch account") }
        }
    }

    /// A toggle rather than a picker for its tick beside the disc: every tap
    /// reaches it, the ticked account's too, which signs back in when it is
    /// signed out.
    private func accountRow(_ entry: AccountEntry) -> some View {
        let picked = Binding(
            get: { entry.id == accounts.selected },
            set: { _ in switcher(entry.signedIn ? .select(entry.id) : .signIn(entry.id)) })
        let line = entry.signedIn ? entry.line : String(localized: "Signed out · tap to sign in")
        return Toggle(isOn: picked) {
            Label {
                Text(entry.name)
                Text(line)
            } icon: {
                disc(entry)
            }
        }
        .identified("account.\(entry.account.email)", label: entry.name)
    }

    private func disc(_ entry: AccountEntry) -> Image {
        Image(uiImage: discs.image(of: entry, design: design, scheme: colorScheme, scale: displayScale))
    }

    private func accountMenu(@ViewBuilder label: () -> some View) -> some View {
        Menu {
            Section {
                ForEach(accounts.accounts) { entry in accountRow(entry) }
            }
            Button { switcher(.add) } label: { Label("Add Account", systemImage: "plus") }
                .identified("accounts.add", label: "Add Account")
            // Everything else about accounts and this phone, where there is
            // room to say what each thing does.
            Section {
                Button { actions(.openSettings) } label: { Label("Settings", systemImage: "gearshape") }
                    .identified("accounts.settings", label: "Settings")
            }
        } label: {
            label()
        }
        .task(id: accounts.accounts.compactMap(\.account.picture)) {
            await discs.load(accounts.accounts.compactMap(\.account.picture))
        }
        .accessibilityLabel("Switch account")
        // The account the fleet is of, said where the person changes it: the
        // title no longer carries it.
        .accessibilityValue(accounts.selectedAccount?.name ?? "")
        .identified("home.accounts", label: "Switch account", value: accounts.selectedAccount?.name ?? "")
    }

    /// Under the title, only what needs saying: how many agents need the
    /// person, and on an empty phone why it is empty. A calm fleet has no
    /// subtitle; the list says the rest. Whose fleet it is goes unsaid: the
    /// account's disc beside the title says it, and two accounts a person
    /// holds tend to carry the same name.
    private var subtitle: String {
        guard scope == .fleet else { return "" }
        // Narrowed to nothing is still a fleet: the counts are the fleet's,
        // not the filter's.
        //
        // Never empty over a list. A subtitle that comes and goes changes the
        // large title's height, and one that changes while a chat covers the
        // fleet leaves the bar collapsed on the way back, its edge effect
        // drawn at the taller title's height over the first row and taking
        // its taps.
        if !model.rows.isEmpty || filtering {
            return model.needYou == 0
                ? String(localized: "Nothing needs you") : "\(model.needYou) need you"
        }
        // An empty phone says so in its own heading, under the title.
        return ""
    }

    // MARK: - The list

    private var sections: [FleetSection] { model.sections }

    /// The agents not closed, in one list: the pinned at the top, then the
    /// ones that need the person, then the rest.
    private var live: [FleetRow] {
        let rows = sections.filter { $0.kind != .closed }.flatMap(\.rows)
        var shown: [FleetRow] = []
        var hiding = false
        for row in rows {
            // A hidden head takes the members listed under it.
            if row.depth == 0 {
                hiding = row.hiddenAtWork(showing: showsWorking, searching: filtering, open: nil)
            }
            if !hiding { shown.append(row) }
        }
        return shown
    }

    /// The heads at work the list can leave out, counted for the bar.
    private var atWork: Int {
        sections.filter { $0.kind != .closed }.flatMap(\.rows).filter(\.atWork).count
    }

    /// Shows or hides the agents at work: "Working 3", the rows' own word
    /// rather than a glyph to learn, filled while they are listed; or, for
    /// comparison, the system's filter glyph with the count on it.
    @ViewBuilder private var workingToggle: some View {
        let said = showsWorking
            ? String(localized: "Hide agents at work") : String(localized: "Show \(atWork) agents at work")
        switch workingControl {
        case .chip:
            if showsWorking {
                Button { showsWorking.toggle() } label: {
                    Text("Working \(atWork)").monospacedDigit()
                }
                .buttonStyle(.glassProminent)
                .tint(design.inkMuted.color)
                .accessibilityLabel(said)
                .identified("home.working", label: said, value: "shown")
            } else {
                Button { showsWorking.toggle() } label: {
                    Text("Working \(atWork)").monospacedDigit().foregroundStyle(design.ink.color)
                }
                .accessibilityLabel(said)
                .identified("home.working", label: said, value: "hidden")
            }
        case .filter:
            Button { showsWorking.toggle() } label: {
                Image(systemName: showsWorking
                    ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
                    .foregroundStyle(showsWorking ? design.accent.color : design.ink.color)
            }
            .badge(showsWorking ? 0 : atWork)
            .accessibilityLabel(said)
            .identified("home.working", label: said, value: showsWorking ? "shown" : "hidden")
        }
    }

    /// What the list holds: on the fleet, every agent not closed, and the
    /// closed ones too while a search is finding them; on the closed
    /// page, only those.
    private var listed: [FleetRow] {
        switch scope {
        case .fleet: live
        case .closed: model.closed?.rows ?? []
        }
    }

    /// Names a machine on a row only when there is more than one to tell
    /// apart.
    private var namesHosts: Bool { Set(model.rows.map(\.hostName)).count > 1 }

    private var fleet: some View {
        let listed = self.listed
        // The system's list, for the system's row actions: a swipe that
        // gives way to its main action when drawn far enough, and a press
        // that holds for the rest. Lazy as a list is, so only the rows on
        // screen are laid out: the list is read again several times a second
        // while an agent works, and it stays in place under an open chat.
        return List {
            Group {
                if scope == .fleet && !callouts.isEmpty {
                    CalloutStrip(callouts: callouts, act: actions)
                        .padding(.top, Space.xs)
                        .padding(.bottom, Space.s)
                }
                if filtering && model.rows.isEmpty { noMatches }
                if scope == .closed && listed.isEmpty { nothingClosed }
                // At the head of the list, as a chat app keeps its archived
                // chats: there whenever it is wanted, and never under the
                // agents that are.
                if scope == .fleet, !filtering, let closed = model.closed { closedLink(closed) }
                ForEach(Array(listed.enumerated()), id: \.element.id) { index, row in
                    swipeable(row, last: index == listed.count - 1)
                }
                if scope == .fleet, filtering, let closed = model.closed {
                    // Found by the search, under the rest, as a chat app
                    // finds archived chats.
                    heading(Self.title(.closed))
                    ForEach(Array(closed.rows.enumerated()), id: \.element.id) { index, row in
                        swipeable(row, last: index == closed.rows.count - 1)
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
        .refreshable { actions(.refresh) }
        // Keyed on which rows are where and nothing else. A row is
        // equatable over its whole card, so animating on the sections
        // themselves would set the list moving every time an agent changed
        // its headline or aged by a minute. Safe because regrouping only
        // happens on a refresh, which is something the reader did.
        .animation(
            photographed || reducesMotion ? nil : Motion.standard,
            value: sections.map { $0.rows.map(\.id) })
    }

    /// A row with what can be done to it from the list: drawn left, closed
    /// (or, once closed, back among the agents, or deleted); drawn right,
    /// pinned or unpinned; held, all of it and a rename.
    private func swipeable(_ row: FleetRow, last: Bool) -> some View {
        agentRow(row)
            .overlay(alignment: .bottom) {
                if !last { rule(row) }
            }
            // A swipe shows its symbols alone, as Messages does: the
            // words are for VoiceOver, which reads them as the actions'.
            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                trailing(row).labelStyle(.iconOnly)
            }
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                leading(row).labelStyle(.iconOnly)
            }
            .contextMenu { menu(row) }
    }

    @ViewBuilder
    private func trailing(_ row: FleetRow) -> some View {
        if row.closed {
            Button { actions(.unfile(row.id)) } label: {
                Label(String(localized: "Un-settle"), systemImage: "tray.and.arrow.up")
            }
            .tint(design.accent.color)
            // A provider subagent goes with its parent, which deletes it.
            if row.deletable {
                Button(role: .destructive) { delete(row) } label: {
                    Label(String(localized: "Delete"), systemImage: "trash")
                }
            }
        } else if row.card.closeHeld {
            Button { actions(.cancelClose(row.id)) } label: {
                Label(String(localized: "Cancel Settle"), systemImage: "arrow.uturn.backward")
            }
        } else {
            Button { close(row) } label: {
                Label(String(localized: "Settle"), systemImage: "checkmark.circle")
            }
            .tint(design.accent.color)
        }
    }

    @ViewBuilder
    private func leading(_ row: FleetRow) -> some View {
        if row.pinnable {
            if row.pinned {
                Button { actions(.unfile(row.id)) } label: {
                    Label(String(localized: "Unpin"), systemImage: "pin.slash")
                }
                .tint(.gray)
            } else {
                Button { actions(.pin(row.id)) } label: {
                    Label(String(localized: "Pin"), systemImage: "pin")
                }
                .tint(.gray)
            }
        }
    }

    @ViewBuilder
    private func menu(_ row: FleetRow) -> some View {
        if row.pinnable {
            if row.pinned {
                Button { actions(.unfile(row.id)) } label: { Label("Unpin", systemImage: "pin.slash") }
            } else {
                Button { actions(.pin(row.id)) } label: { Label("Pin", systemImage: "pin") }
            }
        }
        Button {
            newName = row.card.handle
            renaming = row
        } label: { Label("Rename", systemImage: "pencil") }
        if row.closed {
            Button { actions(.unfile(row.id)) } label: { Label("Un-settle", systemImage: "tray.and.arrow.up") }
            if row.deletable {
                Button(role: .destructive) { delete(row) } label: {
                    Label("Delete Agent", systemImage: "trash")
                }
            }
        } else if row.card.closeHeld {
            Button { actions(.cancelClose(row.id)) } label: {
                Label("Cancel Settle", systemImage: "arrow.uturn.backward")
            }
        } else {
            Button { close(row) } label: { Label("Settle", systemImage: "checkmark.circle") }
        }
    }

    /// Asks before deleting, saying what goes with the agent as its host
    /// says it now.
    private func delete(_ row: FleetRow) {
        asking?.cancel()
        asking = Task {
            await DeleteAsking().run(
                .deleting(row), ask: deleteWarning, showing: { confirming }, show: { confirming = $0 })
        }
    }

    /// Closes at once, or asks first when that would cut work short or end
    /// a conversation its program cannot reopen.
    private func close(_ row: FleetRow) {
        if let warning = settleWarning(row.id), warning.asks {
            confirming = .close(
                row, cuts: ChatWords.closeCuts(name: row.name, warning),
                endsForGood: ChatWords.settleEndsForGood(provider: row.card.providerName, warning))
        } else {
            actions(.close(row.id))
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
    private var noMatches: some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 8) {
                Text("No agents match")
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .identified("home.noMatches", label: "No agents match")
                Explain("Try other words, or another scope.")
            }
            Button {
                words = ""
                only = nil
            } label: {
                ActionLabel("Clear", kind: .outline)
            }
            .buttonStyle(.amuxControl)
            .identified("home.noMatches.clear", label: "Clear")
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, Space.xl)
    }

    private var filter: FleetFilter { FleetFilter(words: words, only: only) }

    private var filtering: Bool {
        !words.trimmingCharacters(in: .whitespaces).isEmpty || only != nil
    }

    /// One state or one machine at a time, as a chat app's folders are:
    /// everything, what needs you, what is working, and each machine when
    /// the list spans more than one. Offered as the search field's scopes,
    /// so they are out of the way until somebody goes looking.
    private var scopes: [FleetScope] {
        var scopes = [
            FleetScope(id: "all", title: String(localized: "All"), only: nil),
            FleetScope(
                id: "needsYou",
                title: model.needYou > 0
                    ? String(localized: "Needs you \(model.needYou)") : String(localized: "Needs you"),
                only: .needsYou),
            FleetScope(id: "working", title: String(localized: "Working"), only: .working),
        ]
        // Counted from the machines rather than the rows, so a list narrowed
        // to one machine still offers the others.
        if model.machines.count > 1 {
            scopes += model.machines.map { host in
                FleetScope(
                    id: "host.\(host.name)", title: PlaceNames.host(host.name), only: .host(host: host.hostId))
            }
        }
        return scopes
    }

    /// A hairline under a row, starting where its text does.
    private func rule(_ row: FleetRow) -> some View { rule(indent: indent(row)) }

    /// The list's hairline: from where a card starts to where its age
    /// ends, and fainter than a card's edge. It only says where one row
    /// stops, so it stays inside the text it divides, as a chat app's list
    /// draws it, rather than running off the screen's edge.
    private func rule(indent: CGFloat) -> some View {
        Rectangle()
            .fill(design.hairline.color.opacity(0.6))
            .frame(height: design.metrics.hairline)
            .padding(.leading, Space.margin + indent)
            .padding(.trailing, Space.margin)
            .accessibilityHidden(true)
    }

    /// Members sit in under their head, one step per level.
    private func indent(_ row: FleetRow) -> CGFloat { CGFloat(row.depth) * AgentRowView.textInset }

    /// A row, indented under its family's head, with the head's control for
    /// listing its members under its age.
    private func agentRow(_ row: FleetRow) -> some View {
        let state = row.state
        let heads = row.depth == 0 && row.children > 0
        let content = AgentRowView(
            row: row, state: state, hostShown: !namesHosts, now: model.orderedAt, leavesRoomTrailing: heads)
        return openable(row, state, content)
            .overlay(alignment: .bottomTrailing) {
                if heads { family(row) }
            }
            .padding(.leading, Space.margin + indent(row))
            .padding(.trailing, Space.margin)
    }

    // An agent of a kind this build has no chat for is listed and not
    // offered to open. A button that led to a chat of which not one row
    // could be read would be a worse answer than the row saying so where it
    // stands.
    @ViewBuilder
    private func openable(_ row: FleetRow, _ state: RowState, _ content: AgentRowView) -> some View {
        if row.readable {
            Button { actions(.open(row.id)) } label: { content }
                .buttonStyle(.amuxPush)
                .accessibilityLabel(spoken(row, state))
                .identified("home.row.\(row.id)", label: spoken(row, state), value: state.name)
        } else {
            content
                .accessibilityElement(children: .combine)
                .accessibilityLabel(spoken(row, state))
                .identified("home.row.\(row.id)", label: spoken(row, state), value: state.name)
        }
    }

    /// How many agents a head started, and the control that lists them, in
    /// the row's trailing column under its age.
    private func family(_ row: FleetRow) -> some View {
        let said = row.expanded
            ? "Hide \(row.children) started by \(row.name)"
            : "Show \(row.children) started by \(row.name)"
        return Button { actions(.toggleFamily(row.id)) } label: {
            HStack(spacing: Space.xs) {
                if row.speaksForAMember { NeedsYouDot() }
                Text("\(row.children)")
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                Image(systemName: "chevron.down")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(design.inkFaint.color)
                    .rotationEffect(.degrees(row.expanded ? 180 : 0))
            }
            .padding(.leading, Space.m)
            .padding(.vertical, Space.m)
            .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .accessibilityLabel(said)
        .identified(
            "home.family.\(row.id)", label: said, value: row.expanded ? "expanded" : "folded")
    }

    /// What a row says to somebody who cannot see it, in the order the row
    /// says it: who, what, where, how long, and what it needs.
    private func spoken(_ row: FleetRow, _ state: RowState) -> String {
        var parts = [row.name]
        if row.pinned { parts.append(String(localized: "pinned")) }
        if let said = state.spoken(machine: PlaceNames.host(row.hostName)) { parts.append(said) }
        if let second = FleetWords.secondLine(
            row.secondLine, provider: row.card.providerName, now: model.orderedAt,
            backgroundJobs: row.card.backgroundJobs
        ) {
            parts.append(second.text)
        }
        if row.speaksForAMember { parts.append("a subagent needs you") }
        parts.append([PlaceNames.host(row.hostName), row.workingDirectory]
            .joined(separator: ", "))
        parts.append(row.age(at: model.orderedAt) + " ago")
        return parts.joined(separator: ", ")
    }

    /// A section's heading, as every client words it.
    static func title(_ kind: SectionKind) -> String {
        switch kind {
        case .pinned: String(localized: "Pinned")
        case .needsYou: String(localized: "Needs you")
        case .live: String(localized: "Live")
        case .closed: String(localized: "Settled")
        }
    }

    /// The closed agents, behind one row at the head of the list, as a chat
    /// app keeps its archive: drawn as a row, so it reads as a place to go
    /// rather than a section that unfolds. At the foot it was out of reach
    /// below a long list, and the row it costs the agents under it is a
    /// short one. Not revealed by pulling down: that already brings the
    /// search and a refresh.
    private func closedLink(_ section: FleetSection) -> some View {
        let title = "\(Self.title(section.kind)) · \(section.families)"
        return VStack(spacing: 0) {
            Button { actions(.showClosed) } label: {
                HStack(alignment: .center, spacing: Space.m) {
                    Image(systemName: "archivebox")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(design.inkMuted.color)
                        .frame(width: AgentRowView.markColumn)
                    // A way to somewhere, not an agent: it reads quieter
                    // than the names under it.
                    Text(Self.title(section.kind))
                        .designFont(.body, design)
                        .foregroundStyle(design.inkMuted.color)
                    Spacer(minLength: Space.xs)
                    // The count alone, as a chat app's archive row has it:
                    // a row at the head of a list already reads as a way in.
                    Text("\(section.families)")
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
            .identified("home.settled", label: title, value: "\(section.families)")
            rule(indent: 0)
        }
    }

    /// What this account could do to reach a machine it cannot: subscribe,
    /// for a machine the relay would carry if the plan paid for it, or sign
    /// in, on a phone with no account and a machine out of reach.
    ///
    /// Away is certain once it is read, and the fleet keeps the machine it
    /// last read away until it is reached, so that offer is made at once and
    /// stays across leaving the screen and putting the app away. Signing in
    /// waits `offerPatience`: a reopened app reads every machine unreached
    /// until it has dialled them, and an offer made then would be wrong.
    private var offer: Offer? {
        // Once the account pays, the machine held away is reached through
        // the relay as soon as it answers; there is nothing left to buy.
        if signedIn { return hosts.account?.pro == true ? nil : model.heldAway.map(Offer.subscribe) }
        return signInOffer
    }

    private var signInOffer: Offer? {
        signedIn ? nil : model.unreachableHost.map(Offer.signIn)
    }

    /// Longer than a link on the local network takes to come up, by a margin.
    static let offerPatience: Duration = .seconds(5)

    /// The offer to show: a captured screen shows its state at once.
    private var shownOffer: Offer? {
        if photographed { return offer }
        if case .subscribe? = offer { return offer }
        return offered.flatMap { $0 == offer ? $0 : nil }
    }

    /// Above the list, only what the person can do something about. A
    /// machine out of reach is not one: its ring says so on its rows, the
    /// composer says so in its chats and the hosts tab says why, and a card
    /// for it came and went at every launch while the phone dialled.
    private var notice: Callout<HomeAction>? {
        if signedIn, let trouble = model.relayTrouble {
            let act: HomeAction = model.relay == .signInAgain ? .signIn : .openExceptions
            return Callout(
                id: CalloutKey.relayTrouble(trouble), glyph: glyph(for: act), title: trouble, detail: nil,
                button: nil, act: act, identifier: "home.callout.exceptions",
                dismiss: .dismiss(CalloutKey.relayTrouble(trouble)), working: act == .signIn && signingIn)
        }
        switch shownOffer {
        case .subscribe(let host)?:
            return Callout(
                id: CalloutKey.subscribeOffer(host), glyph: glyph(for: .subscribe),
                title: String(localized: "\(host) is away"),
                detail: String(localized: "Relayed connections need Pro"),
                button: String(localized: "Subscribe"), act: .subscribe,
                identifier: "home.subscribe", dismiss: .dismiss(CalloutKey.subscribeOffer(host)))
        case .signIn(let host)?:
            return Callout(
                id: CalloutKey.unreachable(host), glyph: glyph(for: .signIn),
                title: String(localized: "\(host) is out of reach"),
                detail: String(localized: "Sign in to reach it through the relay"),
                button: String(localized: "Sign In"), act: .signIn,
                identifier: "home.signIn", dismiss: .dismiss(CalloutKey.unreachable(host)), working: signingIn)
        case nil:
            return nil
        }
    }

    /// What the list asks of the person before its rows: pairing a machine
    /// found nearby, then whatever stands between the phone and the fleet,
    /// then notifications, which are worth having and never in the way.
    ///
    /// Notifications are offered here, once a machine is paired, rather than
    /// asked for at launch: iOS asks once, and the question makes sense only
    /// to somebody with agents that could need them.
    private var callouts: [Callout<HomeAction>] {
        shownCallouts.filter { !dismissed.contains($0.id) }
    }

    /// Every card the list would stand above its rows, put away or not,
    /// each named by the key that puts it away.
    private var shownCallouts: [Callout<HomeAction>] {
        var callouts = found.compactMap { host -> Callout<HomeAction>? in
            guard let id = host.id else { return nil }
            let offer = PairOffer(host, pro: hosts.account?.pro)
            let key = CalloutKey.pairOffer("\(id)")
            return Callout(
                id: key, glyph: offer.waiting ? "laptopcomputer" : "plus.circle",
                title: offer.title, detail: offer.detail, button: offer.button,
                act: offer.subscribe ? .subscribe : .pair(id), identifier: "home.callout.pair.\(host.name)",
                dismiss: .dismiss(key), inert: offer.waiting)
        }
        if let notice { callouts.append(notice) }
        if offerNotifications {
            callouts.append(Callout(
                id: CalloutKey.notificationsOffer, glyph: "bell",
                title: String(localized: "Get notified"),
                detail: String(localized: "When an agent needs you"),
                button: String(localized: "Turn On"), act: .turnOnNotifications,
                identifier: "home.callout.notifications",
                dismiss: .dismiss(CalloutKey.notificationsOffer)))
        }
        return callouts
    }

    /// The statuses put away whose cards are gone: forgotten, so each comes
    /// back if its condition does.
    private var clearedStatuses: Set<String> {
        CalloutKey.cleared(dismissed, showing: Set(shownCallouts.map(\.id)))
    }

    /// What the line is about: a link that is down, or an account that would
    /// open one.
    private func glyph(for act: HomeAction) -> String {
        switch act {
        case .signIn, .subscribe: "person.slash"
        default: "wifi.slash"
        }
    }

    // MARK: - Nothing to reach yet

    /// Not a splash: the real home screen, empty.
    ///
    /// A splash would teach that this is a service you subscribe to; an empty
    /// list teaches that it is a client for machines you own. So the one
    /// action is pairing, and an account is offered under it, quietly, as
    /// what pairing is not: reaching those machines when you are not on their
    /// network.
    ///
    /// A machine this phone has found leads, as the card the Hosts tab draws
    /// for it: there is nothing to type and nothing to sign into, and the
    /// machine is right there. Without one, the screen says it is still
    /// looking — it updates itself when a machine turns up — and what to do
    /// on the computer, which is where both steps happen.
    ///
    /// There is no Pair button of its own. Pairing is always with a particular
    /// machine: one this phone has found is offered by name, and one it has
    /// not found prints a code to scan. A button that opened a keypad for no
    /// machine at all led to a code that could not be sent anywhere.
    private var nothingPairedYet: some View {
        ScrollView {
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
                // A machine that can be paired is one this phone can reach:
                // found on this network, or announced by the relay or a paired
                // machine. The cards are the whole of what there is to pair
                // with.
                if !pairable.isEmpty {
                    CalloutStrip(callouts: pairable, act: actions)
                } else {
                    VStack(alignment: .leading, spacing: Space.xl) {
                        if !hosts.networkExplained {
                            LocalNetworkPrimer(identifier: "home.localNetwork") {
                                actions(.lookOnNetwork)
                            }
                        } else if hosts.localNetwork == .denied {
                            LocalNetworkRefused(heading: false, identifier: "home.localNetwork") {
                                actions(.openSystemSettings)
                            }
                        } else {
                            looking
                        }
                        steps
                    }
                    .padding(.horizontal, design.metrics.gutter)
                }
                if !signedIn {
                    haveAnAccount.padding(.horizontal, design.metrics.gutter)
                }
            }
            .padding(.top, 30)
            .padding(.bottom, 120)
        }
        .scrollIndicators(.hidden)
    }

    /// Every machine this phone knows of and has not paired, as the Hosts
    /// tab offers them.
    private var pairable: [Callout<HomeAction>] {
        found.compactMap { host in
            guard let id = host.id else { return nil }
            let offer = PairOffer(host, pro: hosts.account?.pro)
            return Callout(
                id: "pair.\(host.name)", glyph: offer.waiting ? "laptopcomputer" : "plus.circle",
                title: offer.title, detail: offer.detail, button: offer.button,
                act: offer.subscribe ? .subscribe : .pair(id),
                identifier: offer.identifier("home", "\(id)"), inert: offer.waiting)
        }
    }

    /// That the screen is not finished: browsing runs while the app is
    /// open, and a machine that starts advertising appears here by itself.
    private var looking: some View {
        HStack(spacing: 10) {
            // The words alone are the element: an element's frame follows
            // what is drawn, and the breathing mark's scale would move its
            // edge with every breath.
            StateMark(state: .working)
                .accessibilityHidden(true)
            Text("Looking on this network…")
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .identified("home.empty.looking", value: "Looking on this network…")
        }
    }

    /// What to do on the computer, in order. Both steps happen there, so
    /// nothing here is a command to copy; the one thing worth carrying across
    /// is the install page, sent by whatever reaches that computer: AirDrop
    /// to the Mac on the desk is the quick way. Once amux there opens its
    /// pairing, this phone, still on this screen, sees it and offers to pair.
    private var steps: some View {
        VStack(alignment: .leading, spacing: Space.l) {
            step(1) {
                VStack(alignment: .leading, spacing: Space.m) {
                    Text("Get amux on the device your agents will run on.")
                    ShareLink(item: Self.install) {
                        ActionLabel("Send Link", kind: .outline)
                    }
                    .buttonStyle(.amuxControl)
                    .identified("home.empty.sendLink", label: "Send Link")
                }
            }
            step(2) {
                Text("Open amux there, and this phone offers to pair.")
            }
        }
        .accessibilityElement(children: .contain)
        .identified("home.empty.howToPair")
    }

    /// amux.sh's install page: on a Mac the app first and the terminal's
    /// command second, on Linux or Windows that platform's command.
    private static let install = URL(string: "https://amux.sh/get")!

    private func step(_ number: Int, @ViewBuilder _ content: () -> some View) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.m) {
            Text(verbatim: "\(number)")
                .designFont(.caption, design)
                .fontWeight(.semibold)
                .foregroundStyle(design.ink.color)
                .frame(width: 24, height: 24)
                .background(Circle().fill(design.sunken.color))
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
            content()
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    /// An account, offered under pairing as what it adds rather than as a
    /// step: amux is free on the network this phone is on.
    ///
    /// Sign In opens the browser itself, and says it is signing in where it
    /// was until the sign-in has ended.
    private var haveAnAccount: some View {
        HStack(spacing: 4) {
            Text("Have an amux account?")
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
            if signingIn {
                SigningIn(font: .detail)
                    .frame(minHeight: 44)
                    .identified("home.empty.signIn", label: SigningIn.title, value: "signing in", enabled: false)
            } else {
                Button { actions(.signIn) } label: {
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
    ///
    /// The phone has done the part that needed doing, so the screen says what
    /// comes next rather than offering to pair again. Starting an agent is the
    /// one action; the callouts say why no machine would run it, as they do
    /// above a list.
    private var noAgentsYet: some View {
        ScrollView {
            if !callouts.isEmpty {
                CalloutStrip(callouts: callouts, act: actions)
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
                if offersNewAgent {
                    Button { actions(.newAgent) } label: {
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

    /// The machines this phone knows of and has not paired with, offered
    /// above the list as well as on the Hosts tab: this is where somebody is
    /// looking when one turns up.
    private var found: [HostView] { hosts.discovered }
}

extension FleetGate {
    /// The state's own word, for a capture and a door query to agree on.
    public var name: String {
        switch self {
        case .ready: "ready"
        case .signedOut: "signed-out"
        case .unsubscribed: "unsubscribed"
        }
    }
}

/// One agent as a card of three lines, as every client draws it
/// (`FleetCardFace`): where it works, with its status or else its age at the
/// right; its name; then what it is doing or asking while it is live, else
/// its branch and device, with its provider's mark at the right.
///
/// The status is words, not a mark to learn: "Needs you" is the one loud
/// colour on the screen, "Working 4m" counts up in the working ink, and an
/// agent at rest shows how long ago it last moved.
struct AgentRowView: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    let row: FleetRow
    let state: RowState
    /// Whether the device goes without saying: the list spans one.
    let hostShown: Bool
    let now: Date
    /// Whether a control sits over the trailing end of the third line.
    var leavesRoomTrailing = false

    /// How far a member sits in under its head, per step of depth.
    static let textInset: CGFloat = Space.l

    var body: some View {
        let face = FleetCardFace(row: row, now: now, hostShown: hostShown)
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                RepositoryTileView(repository: row.card.repository, native: row.native)
                Text(verbatim: face.repository)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .lineLimit(1)
                if face.pinned {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(design.inkFaint.color)
                        .accessibilityLabel(String(localized: "Pinned"))
                }
                Spacer(minLength: Space.xs)
                status(face)
            }
            Text(verbatim: face.name)
                .designFont(.identifier, design)
                .foregroundStyle(face.dimmed ? design.inkMuted.color : design.ink.color)
                .lineLimit(1)
            HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                third(face)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let provider = face.provider {
                    ProviderMarkView(provider: provider.id, name: provider.name, size: 13)
                        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
                }
            }
            .padding(.trailing, leavesRoomTrailing ? 40 : 0)
        }
        .padding(.vertical, Space.m)
        .frame(maxWidth: .infinity, minHeight: 64, alignment: .leading)
        .contentShape(Rectangle())
    }

    /// The status the age gives way to, else the age.
    @ViewBuilder private func status(_ face: FleetCardFace) -> some View {
        if let status = face.status {
            HStack(spacing: 3) {
                if let mark = status.mark {
                    Image(systemName: Self.symbol(mark))
                        .font(.system(size: 10, weight: .semibold))
                }
                Text(verbatim: status.text(at: now))
                    .monospacedDigit()
            }
            .designFont(.caption, design)
            .foregroundStyle(color(status.tone))
            .lineLimit(1)
            .fixedSize()
            // A count moves with the clock: a compared screenshot masks it.
            .reported("home.row.\(row.id).status.volatile")
        } else {
            Text(verbatim: row.age(at: now))
                .designFont(.caption, design)
                .foregroundStyle(design.inkFaint.color)
                .lineLimit(1)
                .fixedSize()
                // An age moves with the clock: a compared screenshot masks it.
                .reported("home.row.\(row.id).age.volatile")
        }
    }

    @ViewBuilder private func third(_ face: FleetCardFace) -> some View {
        if let doing = face.doing {
            Text(withCode(doing.text))
                .designFont(.detail, design)
                .foregroundStyle(color(doing.tone))
                // What an agent is asking is worth a second line; what it
                // is doing is a glance.
                .lineLimit(state.needsYou || row.speaksForAMember || typeSize.isAccessibilitySize ? 2 : 1)
                .reported("home.row.\(row.id).second")
        } else {
            Text(verbatim: face.place)
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(1)
                .truncationMode(.middle)
                .reported("home.row.\(row.id).second")
        }
    }

    static func symbol(_ mark: FleetCardFace.Mark) -> String {
        switch mark {
        case .needsYou: "hand.raised.fill"
        case .failed: "exclamationmark.circle.fill"
        case .offline: "icloud.slash"
        }
    }

    /// The words with the command or path in them set in the code face, as
    /// a terminal or an editor would show it, so it reads as something to
    /// run or open and not as prose.
    private func withCode(_ text: String) -> AttributedString {
        var words = AttributedString(text)
        if let code, !code.isEmpty, let range = words.range(of: code) {
            words[range].font = design.font(.mono)
        }
        return words
    }

    /// The command or path the third line names, if it names one.
    private var code: String? {
        switch row.secondLine {
        case .said(.ask(_, let wants, _, _)):
            switch wants {
            case .run(let command): ChatWords.firstLine(command)
            case .change(let path, let files, _) where files <= 1: path
            default: nil
            }
        case .step(let line):
            if case .running = line.activity.kind, let step = line.step { ChatWords.firstLine(step) } else { nil }
        default:
            nil
        }
    }

    private func color(_ tone: FleetCardFace.Tone) -> Color {
        switch tone {
        case .you: design.accent.color
        // Work going on is the normal state, and reads as plain words.
        case .working: design.inkMuted.color
        case .failure: design.removed.color
        case .caution: design.accent.color
        case .quiet: design.inkMuted.color
        case .faint: design.inkFaint.color
        }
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
                Image(systemName: native ? "cpu" : "folder")
                    .font(.system(size: size * 0.5, weight: .semibold))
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

/// How the fleet's bar offers showing the agents at work.
public enum WorkingControl: String, CaseIterable, Sendable {
    /// "Working 3", filled while they are listed.
    case chip
    /// The system's filter glyph, lit while they are listed, the count on it.
    case filter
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
/// so a list of agents at work is visibly alive; it holds still in front of
/// a camera and for a reader who asked for less motion. Idle is an empty
/// ring, and a machine out of reach or a stopped agent is fainter still.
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
                Working(style: working, still: photographed || reducesMotion)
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

    /// Moving, each style is a Core Animation leaf (``WorkingMotion``), so a working
    /// fleet costs the main thread nothing between frames; still, for a
    /// camera or a reader who asked for less motion, it is drawn once, at a
    /// fixed instant of the same curves.
    private struct Working: View {
        @Environment(\.design) private var design
        let style: WorkingMark
        let still: Bool

        var body: some View {
            Group {
                if still {
                    drawn(at: 0.25)
                } else {
                    WorkingMotion(kind: .mark(style), ink: design.ink, ring: design.hairline)
                }
            }
            // The typing dots run a little wider than the mark's column.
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

        /// The faint ring a stroked border drew: inside the mark's bounds.
        private func ring(in context: inout GraphicsContext, size: CGSize, color: Color) {
            context.stroke(
                Path(ellipseIn: MarkMotion.ringBounds(size)), with: .color(color),
                lineWidth: MarkMotion.stroke)
        }

        /// A trimmed circle turned about the centre.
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

    /// Breathing: swells and fades over 2.2 s.
    static let breathPeriod = 2.2
    static func breath(at t: Double) -> Double { (sin(t * .pi / 1.1) + 1) / 2 }
    static func breathScale(_ phase: Double) -> CGFloat { 0.55 + 0.45 * phase }
    static func breathOpacity(_ phase: Double) -> Double { 0.35 + 0.5 * phase }

    /// Typing: three dots rising in turn, each every 0.83 s.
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

    /// Orbit: a fifth of the ring going round every 1.4 s.
    static let orbitPeriod = 1.4
    static let orbitArc = 0.22
    static func orbitTurn(at t: Double) -> Double {
        t.truncatingRemainder(dividingBy: orbitPeriod) / orbitPeriod * 2 * .pi
    }

    /// Filling: the ring fills over 1.2 s and empties over the next 1.2.
    static let fillingPeriod = 2.4
    static func filling(at t: Double) -> (start: Double, end: Double) {
        let phase = t.truncatingRemainder(dividingBy: fillingPeriod) / fillingPeriod
        return phase < 0.5 ? (0, phase * 2) : ((phase - 0.5) * 2, 1)
    }

    /// Where a ring's stroke runs: inside the mark's bounds.
    static func ringBounds(_ size: CGSize) -> CGRect {
        CGRect(origin: .zero, size: size).insetBy(dx: stroke / 2, dy: stroke / 2)
    }
}


// MARK: - Offers

/// What the home may offer a person whose account cannot reach a machine.
enum Offer: Equatable {
    /// The relay would carry it on a paid plan.
    case subscribe(String)
    /// This phone has no account, and the machine is out of reach.
    case signIn(String)
}

/// What an offer waits on: the offer itself, and the app on screen.
private struct OfferWait: Equatable {
    let offer: Offer?
    let active: Bool
}

// MARK: - Callouts

/// Something a list asks of the person, above its rows.
struct Callout<Action: Equatable>: Identifiable, Equatable {
    let id: String
    let glyph: String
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
    /// Only says something: there is nothing to press yet, so it is drawn
    /// without a button, a chevron or a press.
    var inert = false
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

/// The fleet's search field, there only while there is a fleet to search.
/// Each account's disc, drawn into an image: its picture, or its initials on
/// the accent until that arrives or where it has none, dimmed while it is
/// signed out.
///
/// An image is the one label the bar sets in a glass circle the size of its
/// other buttons. Text or a drawn view gets a capsule sized to it, and a menu
/// grows out of that glass and shrinks back into it, so a disc as a view
/// shows as an oblong, and one painted over the glass leaves the glass's own
/// colour showing on every open and close. A menu row takes an image as its
/// icon too, so the menu's discs are the same pictures.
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
    /// The last disc drawn for each account and what it was drawn from: the
    /// screen is drawn again on every fleet update, and a disc almost never
    /// changes.
    @ObservationIgnored private var drawn: [AccountId: (of: Drawn, image: UIImage)] = [:]

    func image(of entry: AccountEntry, design: Design, scheme: ColorScheme, scale: CGFloat) -> UIImage {
        let picture = entry.account.picture.flatMap { pictures[$0] }
        let wanted = Drawn(
            initials: InitialsDisc.initials(of: entry.name),
            picture: picture == nil ? nil : entry.account.picture,
            signedIn: entry.signedIn, scheme: scheme, scale: scale)
        if let drawn = drawn[entry.id], drawn.of == wanted { return drawn.image }
        let renderer = ImageRenderer(content: face(wanted, picture: picture, design: design)
            .environment(\.colorScheme, scheme))
        renderer.scale = scale
        let image = (renderer.uiImage ?? UIImage()).withRenderingMode(.alwaysOriginal)
        drawn[entry.id] = (wanted, image)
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

/// What the list is asking the person about one row before it acts.
/// How a delete's dialog comes up when what goes with the worktree has to
/// be asked of the agent's host first, as it does for an agent with no
/// process.
///
/// A system dialog that is up never redraws: its words and its buttons stay
/// as they were put up. So the dialog goes up on the answer when the answer
/// comes within `patience`. When it doesn't, the dialog goes up saying it is
/// checking, and confirming that one agrees to lose nothing; when the answer
/// comes, that dialog is put away and the answered one put up in its place,
/// unless the person has already closed it.
@MainActor
struct DeleteAsking {
    var patience: Duration = .milliseconds(300)
    /// Long enough for a dialog put away to have gone before the next goes up.
    var swap: Duration = .milliseconds(400)

    func run(
        _ opened: Confirming,
        ask: @MainActor (AgentKey) async -> Result<DeleteWarning?, RuntimeFailure>,
        showing: () -> Confirming?,
        show: @escaping @MainActor (Confirming?) -> Void
    ) async {
        guard let agent = opened.asking else { return show(opened) }
        let checking = Task { @MainActor [patience] () -> Bool in
            try? await Task.sleep(for: patience)
            guard !Task.isCancelled else { return false }
            show(opened)
            return true
        }
        let answer = await withTaskCancellationHandler {
            await ask(agent)
        } onCancel: {
            checking.cancel()
        }
        checking.cancel()
        let checked = await checking.value
        guard !Task.isCancelled else { return }
        if checked {
            // Closed by the person, with either button: nothing more to say.
            guard showing()?.id == opened.id else { return }
            show(nil)
            try? await Task.sleep(for: swap)
            guard !Task.isCancelled else { return }
        }
        show(opened.answered(answer, for: agent))
    }
}

enum Confirming: Identifiable {
    /// A close that would cut work short, with what it cuts, or end for
    /// good a conversation its program cannot reopen.
    case close(FleetRow, cuts: String?, endsForGood: String?)
    /// A delete, with what it says goes with the workspace. A dialog is put
    /// up on one value and keeps it, so what confirming agrees to is what
    /// the dialog drew, never what the fleet says since.
    case delete(FleetRow, warning: DeleteWarning?)

    /// A delete's dialog as it opens: checking with the agent's host what
    /// the delete takes with it.
    static func deleting(_ row: FleetRow) -> Confirming {
        .delete(row, warning: .checking)
    }

    var id: String {
        switch self {
        case .close(let row, _, _): "settle.\(row.id)"
        case .delete(let row, _): "delete.\(row.id)"
        }
    }

    /// The agent whose workspace the dialog is waiting to hear about.
    var asking: AgentKey? {
        if case .delete(let row, let warning) = self, DeleteWords.awaitsAnswer(warning) { row.id } else { nil }
    }

    /// The dialog once what deleting `agent` does is answered. A dialog about
    /// another agent, or no longer checking, stays as it is.
    func answered(_ answer: Result<DeleteWarning?, RuntimeFailure>, for agent: AgentKey) -> Confirming {
        guard case .delete(let row, let warning) = self, row.id == agent else { return self }
        return .delete(row, warning: DeleteWords.answered(warning, with: answer))
    }

    var title: String {
        switch self {
        case .close(let row, _, _): String(localized: "Settle \(row.name)?")
        case .delete(let row, _): String(localized: "Delete \(row.name)?")
        }
    }

    var message: String {
        switch self {
        case .close(_, let cuts, let endsForGood?):
            ([cuts].compactMap { $0 } + [String(localized: "Settling stops it now."), endsForGood,
                String(localized: "Its chat and edits stay.")]).joined(separator: " ")
        case .close(_, let cuts, nil):
            String(localized: "\(cuts ?? "") Settling stops it now. Its chat and edits stay, and a message resumes it.")
        case .delete(let row, let warning):
            DeleteWords.message(descendants: row.card.descendants, warning: warning)
        }
    }

    /// What confirming asks for: a delete loses uncommitted changes only
    /// when this message named them.
    var confirmed: HomeAction {
        switch self {
        case .close(let row, _, _): .close(row.id)
        case .delete(let row, let warning):
            DeleteWords.discards(warning) ? .deleteDiscardingChanges(row.id) : .delete(row.id)
        }
    }
}

/// A callout as a card: a quiet surface with its mark, its words and its
/// button, and a close mark at its end when it can be put away.
private struct CalloutCard<Action: Equatable>: View {
    @Environment(\.design) private var design
    let callout: Callout<Action>
    let act: (Action) -> Void

    private var identifier: String { callout.identifier ?? "home.callout.\(callout.id)" }

    var body: some View {
        if callout.inert, let dismiss = callout.dismiss {
            HStack(spacing: 0) {
                face
                    .padding(.leading, Space.m)
                    .accessibilityElement(children: .combine)
                    .identified(identifier, label: callout.title, value: callout.detail)
                close(dismiss)
            }
            .frame(minHeight: 60)
            .background(surface)
        } else if callout.inert {
            face
                .padding(.horizontal, Space.m)
                .frame(minHeight: 60)
                .background(surface)
                .accessibilityElement(children: .combine)
                .identified(identifier, label: callout.title, value: callout.detail)
        } else if let dismiss = callout.dismiss {
            // Two buttons side by side on one surface: a button inside
            // another's label would take every press as the outer one's.
            HStack(spacing: 0) {
                Button { act(callout.act) } label: {
                    face.padding(.leading, Space.m).contentShape(Rectangle())
                }
                .buttonStyle(.amuxControl)
                .identified(identifier, label: callout.title)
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
            Image(systemName: "xmark")
                .font(.system(size: 12, weight: .semibold))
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
                    Image(systemName: callout.glyph)
                        .font(.system(size: 18, weight: .medium))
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
            } else if !callout.inert {
                Image(systemName: "chevron.right")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(design.inkFaint.color)
            }
        }
        .frame(minHeight: 60)
    }
}
