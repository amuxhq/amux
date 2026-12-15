import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The devices agents run on, as the core's list places them: the paired
/// ones, the ones ready to pair, and one row for the ones put out of sight.
///
/// Each row says what the device is and how this phone is reaching it,
/// because that explains latency a person would otherwise blame on the app:
/// a relay hop feels different from a link on the same desk. One that cannot
/// be reached says since when, or why.
public struct HostsTab: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    @Environment(\.photographed) private var photographed
    @Environment(\.reducesMotion) private var reducesMotion
    private let mirror: PhoneMirror
    @State private var showsIgnored: Bool

    public init(mirror: PhoneMirror, showsIgnored: Bool = false) {
        self.mirror = mirror
        _showsIgnored = State(initialValue: showsIgnored)
    }

    public var body: some View {
        let devices = mirror.shared.pages.devices
        let network = mirror.shared.pages.network
        let rows = devices?.rows ?? []
        let paired = rows.filter { $0.place == .paired }
        let ready = rows.filter { $0.place == .ready }
        let ignored = rows.filter { $0.place == .ignored }
        let sub = subtitle(paired)

        TimelineView(.everyMinute) { time in
            let now = time.date
            ZStack {
                Ground()
                if let devices, !devices.loading, paired.isEmpty, ready.isEmpty, ignored.isEmpty {
                    empty(network: network)
                } else if devices != nil {
                    list(paired: paired, ready: ready, ignored: ignored, network: network, now: now)
                }
            }
        }
        .navigationTitle("Devices")
        .navigationSubtitle(sub)
        .toolbar {
            ToolbarItem(placement: .largeSubtitle) {
                LargeSubtitle(text: sub, identifier: "hosts.subtitle")
            }
        }
        .alert(
            devices?.problem?.name ?? "",
            isPresented: phone.shown(devices?.problem != nil, putAway: devices?.problem?.putAway),
            presenting: devices?.problem
        ) { problem in
            Button(String(localized: "OK"), role: .cancel) { phone.press(problem.putAway) }
        } message: { problem in
            Text(PhoneNoticeWords.notTaken(problem.why))
        }
        // A screen is a container of the things on it, not a name for all of
        // them. Without this the system spreads this identifier over every
        // element underneath — the title, the buttons, the rows — so
        // everything on the screen answers to the screen's own name, for
        // VoiceOver and for anything driving the app alike.
        .accessibilityElement(children: .contain)
        .identified("hosts", value: sub)
    }

    /// "2 reachable · 1 needs Pro · 2 offline", and only the parts that are
    /// true.
    ///
    /// Reachable counts the devices something can actually be started on. One
    /// that needs Pro is counted apart rather than folded into either: it is
    /// not reachable, and calling it offline would claim it is not there.
    private func subtitle(_ paired: [AmuxAppCore.DeviceRow]) -> String {
        guard !paired.isEmpty else { return "" }
        // One still being dialled as the app comes forward counts as
        // reachable, as it was when the app was put away, rather than
        // dropping to offline for the moment the dial takes.
        let reachable = paired.count { $0.reach.online || $0.line == .connecting }
        let away = paired.count { $0.line == .away }
        let lost = paired.count - reachable - away
        var parts: [String] = []
        if reachable > 0 { parts.append(String(localized: "\(reachable) reachable")) }
        if away > 0 { parts.append(away == 1 ? String(localized: "1 needs Pro") : String(localized: "\(away) need Pro")) }
        if lost > 0 { parts.append(String(localized: "\(lost) offline")) }
        return parts.joined(separator: " · ")
    }

    // MARK: - The list

    /// The system's grouped list, for the system's row actions: a swipe
    /// ignores a device.
    private func list(
        paired: [AmuxAppCore.DeviceRow],
        ready: [AmuxAppCore.DeviceRow],
        ignored: [AmuxAppCore.DeviceRow],
        network: NetworkView?,
        now: Date
    ) -> some View {
        let awayCallout = awayCallout(paired)
        return List {
            // First, because it is the reason the list under it is short:
            // nothing found on a network nobody let this app look at is not
            // a fact about the network.
            if case .refused(let openSettings)? = network?.sight {
                LocalNetworkRefused(heading: paired.isEmpty, identifier: "hosts.localNetwork") {
                    phone.press(openSettings)
                }
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets())
            }
            if let awayCallout {
                CalloutStrip(callouts: [awayCallout]) { action in action() }
                    .padding(.horizontal, -design.metrics.gutter)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
            }
            if !paired.isEmpty {
                Section {
                    ForEach(paired, id: \.host) { device in
                        deviceRow(device, now: now, end: .opens(new: device.new))
                    }
                }
            }
            if !ready.isEmpty {
                Section {
                    ForEach(ready, id: \.host) { device in
                        let key = KeyText.host(device.host)
                        deviceRow(device, now: now, end: CoreDeviceRow.offer(device, onHome: false, phone: phone))
                            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                                if device.ignore.shown {
                                    Button { phone.press(device.ignore) } label: {
                                        Label(String(localized: "Ignore"), icon: .ban)
                                    }
                                    .tint(.gray)
                                    .accessibilityIdentifier("hosts.ignore.\(key)")
                                }
                            }
                            .contextMenu {
                                if device.ignore.shown {
                                    Button { phone.press(device.ignore) } label: {
                                        Label(String(localized: "Ignore"), icon: .ban)
                                    }
                                    .identified("hosts.ignore.\(key)", label: String(localized: "Ignore"))
                                }
                            }
                    }
                } header: {
                    Text("Ready to pair")
                        .designFont(.detail, design)
                        .fontWeight(.semibold)
                        .foregroundStyle(design.inkMuted.color)
                        .textCase(nil)
                        .identified("hosts.ready", value: "\(ready.count)")
                }
            }
            if !ignored.isEmpty {
                Section {
                    ignoredRow(count: ignored.count)
                    if showsIgnored {
                        ForEach(ignored, id: \.host) { device in
                            deviceRow(
                                device, now: now,
                                end: .button(
                                    String(localized: "Restore"),
                                    identifier: "hosts.restore.\(KeyText.host(device.host))",
                                    enabled: device.restore.ready != nil
                                ) { phone.press(device.restore) })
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
            value: [paired, ready, ignored].map { $0.map(\.host) })
    }

    private func deviceRow(_ device: AmuxAppCore.DeviceRow, now: Date, end: CoreDeviceRow.End) -> some View {
        CoreDeviceRow(row: device, now: now, end: end) {
            phone.press(device.open)
        }
        .inDeviceList(design)
    }

    private func ignoredRow(count: Int) -> some View {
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
                Text(verbatim: "\(count)")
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
        .accessibilityLabel(String(localized: "Ignored, \(count)"))
        .accessibilityValue(showsIgnored ? String(localized: "Shown") : String(localized: "Hidden"))
        .identified("hosts.ignored", value: "\(count)")
        .inDeviceList(design)
    }

    /// A paired device only a paid plan reaches, with the subscription that
    /// reaches it, as the Agents list offers it.
    private func awayCallout(_ paired: [AmuxAppCore.DeviceRow]) -> Callout<PhoneAction>? {
        guard let away = paired.first(where: { $0.line == .away }) else { return nil }
        return Callout(
            id: "subscribe", glyph: .userX,
            title: String(localized: "\(PlaceNames.host(away.name)) is away"),
            detail: String(localized: "Relayed connections need Pro"),
            button: String(localized: "Subscribe"),
            act: PhoneAction("hosts.subscribe") {
                if away.getPro.ready != nil {
                    phone.press(away.getPro)
                } else {
                    phone.send(.open(.pro))
                }
            },
            identifier: "hosts.subscribe")
    }

    /// Nothing paired and nothing found, drawn as the agent list's first run
    /// is. It is not an error and it is not a failure of this phone: amux is
    /// free on the network it is on, and what has not happened yet is a host
    /// running there.
    private func empty(network: NetworkView?) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                switch network?.sight {
                case .refused(let openSettings)?:
                    LocalNetworkRefused(heading: true, identifier: "hosts.localNetwork") {
                        phone.press(openSettings)
                    }
                case .noNetwork(let openSettings)?:
                    VStack(alignment: .leading, spacing: 10) {
                        Text("No Wi-Fi connection")
                            .designFont(.screenTitle, design)
                            .foregroundStyle(design.ink.color)
                        Explain("Connect to Wi-Fi so amux can find devices on your local network.")
                        if openSettings.shown {
                            Button { phone.press(openSettings) } label: {
                                ActionLabel("Open Settings", kind: .outline)
                            }
                            .buttonStyle(.plain)
                            .identified("hosts.localNetwork.settings", label: "Open Settings")
                        }
                    }
                case .failed(let lookAgain)?:
                    VStack(alignment: .leading, spacing: 10) {
                        Text("amux can’t see this network")
                            .designFont(.screenTitle, design)
                            .foregroundStyle(design.ink.color)
                        Explain("Searching the local network failed. Try again.")
                        if lookAgain.shown {
                            Button { phone.press(lookAgain) } label: {
                                ActionLabel("Try Again", kind: .outline)
                            }
                            .buttonStyle(.plain)
                            .identified("hosts.localNetwork.retry", label: "Try Again")
                        }
                    }
                case .unexplained(let look)?:
                    VStack(alignment: .leading, spacing: 8) {
                        Text("No devices yet")
                            .designFont(.screenTitle, design)
                            .foregroundStyle(design.ink.color)
                            .identified("hosts.empty", value: "No devices yet")
                        Explain("A device running amux on this network appears here, ready to pair.")
                    }
                    LocalNetworkPrimer(identifier: "hosts.localNetwork") {
                        phone.press(look)
                    }
                case .looking?, nil:
                    VStack(alignment: .leading, spacing: 8) {
                        Text("No devices yet")
                            .designFont(.screenTitle, design)
                            .foregroundStyle(design.ink.color)
                            .identified("hosts.empty", value: "No devices yet")
                        Explain("A device running amux on this network appears here, ready to pair.")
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

/// One device on a list, driven by `AmuxAppCore.DeviceRow`: what it is, its
/// name, and how it stands with this phone, with the one thing there is to do
/// about it at the end of the row.
///
/// The Devices tab and the empty home screen draw the same row, so a device
/// found before anything is paired looks as it will once something is.
struct CoreDeviceRow: View {
    enum End {
        case opens(new: Bool)
        case button(String, identifier: String, enabled: Bool = true, act: @MainActor () -> Void)
    }

    @Environment(\.design) private var design
    let row: AmuxAppCore.DeviceRow
    let now: Date
    /// On the empty home rather than the Devices tab. Home stays drawn behind
    /// that tab, so the two lists' rows go by names of their own.
    var onHome = false
    let end: End
    let open: @MainActor () -> Void

    private var present: Bool {
        switch row.place {
        case .thisDevice, .ready: true
        case .paired: row.reach.online || row.line == .connecting
        case .ignored: false
        }
    }

    var body: some View {
        let name = PlaceNames.host(row.name)
        let line = Self.line(row, now: now)
        let spoken = "\(name), \(line)"
        HStack(spacing: 10) {
            Button { open() } label: {
                HStack(spacing: 11) {
                    Icon(Self.glyph(row.platform), size: 20)
                        .foregroundStyle(present ? design.inkMuted.color : design.inkFaint.color)
                        .frame(width: 22)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(name)
                            .designFont(.identifier, design)
                            .foregroundStyle(present ? design.ink.color : design.inkMuted.color)
                            .lineLimit(1)
                        Text(line)
                            .designFont(.detail, design)
                            .foregroundStyle(design.inkMuted.color)
                    }
                    Spacer(minLength: 6)
                    if case .opens(let isNew) = end {
                        if isNew { NeedsYouDot() }
                        Icon(.chevronRight, size: 14).foregroundStyle(design.inkFaint.color)
                    }
                }
                .padding(.leading, 14)
                .padding(.trailing, opens ? 14 : 0)
                .padding(.vertical, 12)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .accessibilityLabel(spoken)
            .identified("\(onHome ? "home.device" : "hosts.row").\(KeyText.host(row.host))", label: spoken, value: row.line.name)
            if case .button(let title, let identifier, let enabled, let act) = end {
                Button { act() } label: {
                    Text(title)
                        .designFont(.detail, design)
                        .fontWeight(.semibold)
                        .foregroundStyle(design.ink.color)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 32)
                        .background(Capsule().fill(design.sunken.color))
                        .thumbTarget(y: 6)
                }
                .buttonStyle(.amuxControl)
                .disabled(!enabled)
                .accessibilityLabel("\(title) \(name)")
                .identified(identifier, label: "\(title) \(name)", enabled: enabled)
                .reclaimingThumbTarget(y: 6)
            }
        }
        .padding(.trailing, opens ? 0 : 14)
    }

    private var opens: Bool { if case .opens = end { true } else { false } }

    /// A row's second line: platform + status for paired devices, else the
    /// status alone.
    static func line(_ row: AmuxAppCore.DeviceRow, now: Date) -> String {
        DeviceWords.line(row, now: now)
    }

    static func glyph(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .linux: .server
        case .ios, .android: .phone
        case .windows, .macos, .unspecified, nil: .desktop
        }
    }

    /// What can be done with a device nobody paired: pair it, or, when only
    /// the relay reaches it and the plan does not carry that, subscribe.
    @MainActor
    static func offer(_ row: AmuxAppCore.DeviceRow, onHome: Bool = false, phone: PhoneDoing) -> End {
        let key = KeyText.host(row.host)
        if row.line == .needsPro {
            return .button(
                String(localized: "Get Pro"),
                identifier: "\(onHome ? "home" : "hosts").subscribe.\(key)"
            ) {
                if row.getPro.ready != nil {
                    phone.press(row.getPro)
                } else {
                    phone.send(.open(.pro))
                }
            }
        }
        return .button(
            String(localized: "Pair"),
            identifier: "\(onHome ? "home" : "hosts").pair.\(key)",
            enabled: row.pair.ready != nil
        ) {
            phone.press(row.pair)
        }
    }
}

/// An equatable closure wrapper for `Callout<PhoneAction>`.
struct PhoneAction: Equatable {
    let id: String
    let run: @MainActor () -> Void

    init(_ id: String, _ run: @escaping @MainActor () -> Void) {
        self.id = id
        self.run = run
    }

    @MainActor func callAsFunction() { run() }

    static func == (lhs: Self, rhs: Self) -> Bool { lhs.id == rhs.id }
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
