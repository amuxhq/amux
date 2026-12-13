import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// What happened on the Devices tab. The screen navigates nowhere and
/// reaches nothing; it says what the person did and the shell decides where
/// that leads.
public enum HostsAction: Equatable, Sendable {
    case open(HostId)
    /// Pair with a device on the list.
    case pair(HostId)
    /// Keep a device out of what is offered, or (false) offer it again.
    case ignore(HostId, Bool)
    /// The list came in front of the person, or left: what is new on it is
    /// looked at from then.
    case looking(Bool)
    /// Take the person to this app's own page in the system's settings, which
    /// is the only place a refused local network can be granted again. The app
    /// cannot ask a second time.
    case openSystemSettings
    /// Offer the subscription that reaches a device only the relay reaches.
    case subscribe
    /// The person read why amux looks at this network and asked it to look,
    /// which is when iOS asks for local network access.
    case lookOnNetwork
}

/// The devices agents run on, as the shared list places them: the paired
/// ones, the ones ready to pair, and one row for the ones put out of sight.
///
/// Each row says what the device is and how this phone is reaching it,
/// because that explains latency a person would otherwise blame on the app:
/// a relay hop feels different from a link on the same desk. One that cannot
/// be reached says since when, or why.
public struct HostsTab: View {
    @Environment(\.design) private var design
    @Environment(\.photographed) private var photographed
    @Environment(\.reducesMotion) private var reducesMotion
    @Environment(\.scenePhase) private var phase
    private let model: HostsStore
    private let actions: @MainActor (HostsAction) -> Void
    @State private var showsIgnored: Bool
    @State private var shown = false

    public init(
        model: HostsStore, showsIgnored: Bool = false, actions: @escaping @MainActor (HostsAction) -> Void
    ) {
        self.model = model
        self.actions = actions
        _showsIgnored = State(initialValue: showsIgnored)
    }

    public var body: some View {
        ZStack {
            Ground()
            if model.hosts.isEmpty && model.ready.isEmpty && model.ignored.isEmpty {
                empty
            } else {
                list
            }
        }
        .navigationTitle("Devices")
        .navigationSubtitle(subtitle)
        .toolbar {
            ToolbarItem(placement: .largeSubtitle) {
                LargeSubtitle(text: subtitle, identifier: "hosts.subtitle")
            }
        }
        .onAppear { shown = true }
        .onDisappear { shown = false }
        // Looked at only while it is really in front of somebody: the tab
        // keeps its screen under the others, and the app keeps both while
        // it is away.
        .onChange(of: looking, initial: true) { _, looking in actions(.looking(looking)) }
        // A screen is a container of the things on it, not a name for all of
        // them. Without this the system spreads this identifier over every
        // element underneath — the title, the buttons, the rows — so
        // everything on the screen answers to the screen's own name, for
        // VoiceOver and for anything driving the app alike.
        .accessibilityElement(children: .contain)
        .identified("hosts", value: subtitle)
    }

    private var looking: Bool { shown && phase == .active }

    /// "2 reachable · 1 needs Pro · 2 offline", and only the parts that are
    /// true.
    ///
    /// Reachable counts the devices something can actually be started on. One
    /// that needs Pro is counted apart rather than folded into either: it is
    /// not reachable, and calling it offline would claim it is not there.
    private var subtitle: String {
        guard !model.hosts.isEmpty else { return "" }
        // One still being dialled as the app comes forward counts as
        // reachable, as it was when the app was put away, rather than
        // dropping to offline for the moment the dial takes.
        let reachable = model.hosts.count { $0.online || $0.line == .connecting }
        let away = model.hosts.count { $0.line == .away }
        let lost = model.hosts.count - reachable - away
        var parts: [String] = []
        if reachable > 0 { parts.append(String(localized: "\(reachable) reachable")) }
        if away > 0 { parts.append(away == 1 ? String(localized: "1 needs Pro") : String(localized: "\(away) need Pro")) }
        if lost > 0 { parts.append(String(localized: "\(lost) offline")) }
        return parts.joined(separator: " · ")
    }

    // MARK: - The list

    /// The system's grouped list, for the system's row actions: a swipe
    /// ignores a device.
    private var list: some View {
        List {
            // First, because it is the reason the list under it is short:
            // nothing found on a network nobody let this app look at is not
            // a fact about the network.
            if model.localNetwork == .denied {
                refusedNetwork
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
            }
            if let away {
                CalloutStrip(callouts: [away], act: actions)
                    .padding(.horizontal, -design.metrics.gutter)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
            }
            if !model.hosts.isEmpty {
                Section {
                    ForEach(model.hosts) { host in
                        row(host, .opens(new: host.fresh))
                    }
                }
            }
            if !model.ready.isEmpty {
                Section {
                    ForEach(model.ready) { host in
                        row(host, DeviceRow.offer(
                            host, pair: { actions(.pair($0)) }, subscribe: { actions(.subscribe) }))
                            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                                Button { ignore(host, true) } label: {
                                    Label(String(localized: "Ignore"), icon: .ban)
                                }
                                .tint(.gray)
                            }
                            .contextMenu {
                                Button { ignore(host, true) } label: {
                                    Label(String(localized: "Ignore"), icon: .ban)
                                }
                            }
                    }
                } header: {
                    Text("Ready to pair")
                        .designFont(.detail, design)
                        .fontWeight(.semibold)
                        .foregroundStyle(design.inkMuted.color)
                        .textCase(nil)
                        .identified("hosts.ready", value: "\(model.ready.count)")
                }
            }
            if !model.ignored.isEmpty {
                Section {
                    ignoredRow
                    if showsIgnored {
                        ForEach(model.ignored) { host in
                            row(host, .button(
                                String(localized: "Restore"), identifier: "hosts.restore.\(DeviceRow.key(host))"
                            ) { ignore(host, false) })
                        }
                    }
                }
            }
            Color.clear.frame(height: 80)
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .contentMargins(.horizontal, design.metrics.gutter, for: .scrollContent)
        .contentMargins(.top, 6, for: .scrollContent)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollIndicators(.hidden)
        .animation(
            photographed || reducesMotion ? nil : Motion.standard,
            value: [model.hosts, model.ready, model.ignored].map { $0.map(\.id) })
    }

    private func row(_ host: HostView, _ end: DeviceRow.End) -> some View {
        DeviceRow(host: host, now: model.now, end: end) {
            if let id = host.id { actions(.open(id)) }
        }
        .inDeviceList(design)
    }

    private var ignoredRow: some View {
        Button {
            withAnimation(photographed || reducesMotion ? nil : Motion.standard) { showsIgnored.toggle() }
        } label: {
            HStack(spacing: 11) {
                Icon(.ban, size: 18)
                    .foregroundStyle(design.inkFaint.color)
                    .frame(width: 22)
                Text("Ignored")
                    .designFont(.body, design)
                    .foregroundStyle(design.inkMuted.color)
                Spacer(minLength: 6)
                Text(verbatim: "\(model.ignored.count)")
                    .designFont(.body, design)
                    .foregroundStyle(design.inkMuted.color)
                Icon(.chevronRight, size: 14)
                    .foregroundStyle(design.inkFaint.color)
                    .rotationEffect(.degrees(showsIgnored ? 90 : 0))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxRow)
        .accessibilityLabel(String(localized: "Ignored, \(model.ignored.count)"))
        .accessibilityValue(showsIgnored ? String(localized: "Shown") : String(localized: "Hidden"))
        .identified("hosts.ignored", value: "\(model.ignored.count)")
        .inDeviceList(design)
    }

    private func ignore(_ host: HostView, _ ignored: Bool) {
        if let id = host.id { actions(.ignore(id, ignored)) }
    }

    /// A paired device only a paid plan reaches, with the subscription that
    /// reaches it, as the Agents list offers it.
    private var away: Callout<HostsAction>? {
        guard let account = model.account, account.pro != true, let away = model.awayHost else { return nil }
        return Callout(
            id: "subscribe", glyph: .userX,
            title: String(localized: "\(away.name) is away"),
            detail: String(localized: "Relayed connections need Pro"),
            button: String(localized: "Subscribe"), act: .subscribe,
            identifier: "hosts.subscribe")
    }

    private var refusedNetwork: some View {
        LocalNetworkRefused(heading: model.hosts.isEmpty, identifier: "hosts.localNetwork") {
            actions(.openSystemSettings)
        }
    }

    /// Nothing paired and nothing found, drawn as the agent list's first run
    /// is. It is not an error and it is not a failure of this phone: amux is
    /// free on the network it is on, and what has not happened yet is a host
    /// running there.
    ///
    /// When the network was refused, that is the headline instead: "no hosts
    /// yet" would be a claim this app is in no position to make. Pairing from
    /// a code shown on the computer still works either way.
    private var empty: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                if model.localNetwork == .denied {
                    refusedNetwork
                } else {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("No devices yet")
                            .designFont(.screenTitle, design)
                            .foregroundStyle(design.ink.color)
                            .identified("hosts.empty", value: "No devices yet")
                        Explain("A device running amux on this network appears here, ready to pair.")
                    }
                    if !model.networkExplained {
                        LocalNetworkPrimer(identifier: "hosts.localNetwork") {
                            actions(.lookOnNetwork)
                        }
                    }
                }
                PairingHint()
                    .identified("hosts.empty.howToPair")
            }
            .padding(.horizontal, design.metrics.gutter)
            .padding(.top, 30)
            .padding(.bottom, 120)
        }
        .scrollIndicators(.hidden)
    }
}

extension View {
    /// A row of the system's grouped list on this app's own surface.
    fileprivate func inDeviceList(_ design: Design) -> some View {
        listRowInsets(EdgeInsets())
            .listRowBackground(design.raised.color)
            .listRowSeparatorTint(design.hairline.color)
            .alignmentGuide(.listRowSeparatorLeading) { _ in 47 }
    }
}
