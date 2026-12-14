import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// What the device page asks of whoever pushed it.
public enum HostPageAction: Equatable, Sendable {
    case back
    /// Pair with it: for the first time, or again with one that no longer
    /// trusts this phone.
    case pair(HostId)
    /// Keep a device nobody paired out of what is offered, or (false) offer
    /// it again.
    case ignore(HostId, Bool)
    /// The subscription that reaches a device only the relay can see.
    case subscribe
    /// Its files, from its home folder.
    case browse
}

/// One device, opened from its row: how this phone stands with it, and what
/// there is to do about that.
///
/// A paired one says when it was paired and last seen, what it runs, and its
/// key in full, and can be unpaired: the last row, which asks first. One
/// nobody paired says why to pair it, with Ignore in plain sight.
public struct HostPage: View {
    @Environment(\.design) private var design
    private let model: HostsStore
    private let host: HostId
    /// Stops trusting it, answering why not when that failed.
    private let unpair: @MainActor (HostId, Bool) async -> String?
    private let actions: @MainActor (HostPageAction) -> Void
    @State private var confirming: Bool
    @State private var failure: String?

    public init(
        model: HostsStore, host: HostId, confirming: Bool = false,
        unpair: @escaping @MainActor (HostId, Bool) async -> String? = { _, _ in nil },
        actions: @escaping @MainActor (HostPageAction) -> Void
    ) {
        self.model = model
        self.host = host
        self.unpair = unpair
        self.actions = actions
        _confirming = State(initialValue: confirming)
    }

    public var body: some View {
        ZStack(alignment: .topLeading) {
            Ground()
            if let view = model.known(host), view.unpaired {
                offered(view)
            } else {
                ScrollView {
                    if let view = model.known(host) {
                        content(view)
                    } else {
                        // Unpaired here or elsewhere, or gone from the
                        // network: it has left the list this page was
                        // opened from.
                        Explain(String(localized: "This device is no longer on your list."))
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, design.metrics.gutter)
                            .padding(.top, 8)
                            .identified("host.gone")
                    }
                }
                .scrollIndicators(.hidden)
            }
        }
        .backBar()
        .alert(
            String(localized: "Couldn’t unpair it"),
            isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } }),
            presenting: failure
        ) { _ in
            Button("OK", role: .cancel) {}
        } message: { why in
            Text("It can still reach this phone. \(why)")
        }
        .accessibilityElement(children: .contain)
        .identified("host", value: model.known(host)?.name ?? "")
    }

    /// A device nobody paired: what it is, what pairing gives, and the two
    /// things to do with it.
    private func offered(_ view: HostView) -> some View {
        VStack(spacing: 0) {
            Spacer()
            VStack(spacing: 12) {
                Icon(DeviceRow.glyph(view), size: 30)
                    .foregroundStyle(design.ink.color)
                    .frame(width: 68, height: 68)
                    .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(design.sunken.color))
                    .accessibilityHidden(true)
                Text(view.name)
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .identified("host.name", value: view.name)
                Text([view.platform?.name, DeviceWords.line(view, now: model.now)]
                    .compactMap { $0 }.joined(separator: " · "))
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .identified("host.reach", value: view.line.name)
                Text(view.line == .needsPro
                    ? String(localized: "Only a relayed connection reaches it, and relayed connections need Pro.")
                    : String(localized: "Pair to see its agents here and start new ones on it."))
                    .designFont(.body, design)
                    .foregroundStyle(design.inkMuted.color)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .identified("host.meaning")
            }
            Spacer()
            Spacer()
            VStack(spacing: 10) {
                if view.place == .ignored {
                    Button { actions(.ignore(host, false)) } label: {
                        ActionLabel(String(localized: "Restore"), kind: .primary, fill: true)
                    }
                    .identified("host.restore", label: String(localized: "Restore"))
                } else {
                    if view.line == .needsPro {
                        Button { actions(.subscribe) } label: {
                            ActionLabel(String(localized: "Get Pro"), kind: .primary, fill: true)
                        }
                        .identified("host.subscribe", label: String(localized: "Get Pro"))
                    } else {
                        Button { actions(.pair(host)) } label: {
                            ActionLabel(String(localized: "Pair"), kind: .primary, fill: true)
                        }
                        .identified("host.pair", label: String(localized: "Pair"))
                    }
                    Button { actions(.ignore(host, true)) } label: {
                        ActionLabel(String(localized: "Ignore"), kind: .outline, fill: true)
                    }
                    .identified("host.ignore", label: String(localized: "Ignore"))
                }
            }
            .buttonStyle(.amuxControl)
            .padding(.bottom, 16)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, design.metrics.gutter)
    }

    private func content(_ view: HostView) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 4) {
                Text(view.name)
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .identified("host.name", value: view.name)
                Text(DeviceWords.status(view, now: model.now))
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .identified("host.reach", value: view.line.name)
                if let meaning = DeviceWords.meaning(view) {
                    Explain(meaning)
                        .padding(.top, 4)
                        .identified("host.meaning", value: meaning)
                }
            }
            // A device that dropped this phone is still on its list; pairing
            // again is the way back, and the first thing to offer.
            if view.line == .unpaired {
                Button { actions(.pair(host)) } label: {
                    ActionLabel(String(localized: "Pair Again"), kind: .primary, fill: true)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel(String(localized: "Pair Again with \(view.name)"))
                .identified("host.pairAgain", label: String(localized: "Pair Again"))
            }
            // Away is the one a subscription reaches: offered here, where
            // somebody looking at it wants to use it.
            if view.line == .away {
                Button { actions(.subscribe) } label: {
                    ActionLabel(String(localized: "Subscribe"), kind: .primary, fill: true)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel(String(localized: "Subscribe to reach \(view.name)"))
                .identified("host.subscribe", label: String(localized: "Subscribe"))
            }
            if view.line != .unpaired {
                Surface {
                    Button { actions(.browse) } label: {
                        FieldRow(label: FilesWords.browse, glyph: .folder)
                    }
                    .buttonStyle(.amuxRow)
                    .identified("host.files", label: FilesWords.browse)
                }
            }
            Surface {
                VStack(spacing: 0) {
                    ForEach(Array(facts(view).enumerated()), id: \.element.id) { index, fact in
                        if index > 0 { rule }
                        factRow(fact)
                    }
                }
            }
            Surface { unpairRow(view) }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, 8)
        .padding(.bottom, 40)
    }

    /// One that already unpaired this phone is taken off the list with
    /// nothing to ask: nothing is lost that is not lost already.
    private func unpairRow(_ view: HostView) -> some View {
        let gone = view.line == .unpaired
        let others = view.unpairOthers
        let verb = gone ? String(localized: "Remove From List") : String(localized: "Unpair This Device")
        return Button { if gone { end(othersToo: false) } else { confirming = true } } label: {
            FieldRow(label: verb, chevron: false, tint: design.removed.color)
        }
        .buttonStyle(.amuxRow)
        .accessibilityLabel(gone ? String(localized: "Remove \(view.name)") : String(localized: "Unpair \(view.name)"))
        .identified("host.revoke", label: verb)
        // On the row, not the page: the system draws the dialog as a popover
        // pointing at the view that holds it.
        .confirmationDialog(
            String(localized: "Unpair \(view.name)?"), isPresented: $confirming, titleVisibility: .visible
        ) {
            // A system dialog holds no tick, so the choice is in the buttons.
            if others.isEmpty {
                Button(String(localized: "Unpair"), role: .destructive) { end(othersToo: false) }
                    .accessibilityIdentifier("host.revoke.confirm")
            } else {
                Button(String(localized: "Unpair Everywhere"), role: .destructive) { end(othersToo: true) }
                    .accessibilityIdentifier("host.revoke.everywhere")
                Button(String(localized: "Unpair This Phone Only"), role: .destructive) { end(othersToo: false) }
                    .accessibilityIdentifier("host.revoke.confirm")
            }
        } message: {
            let words = DeviceWords.unpairing(view, now: model.now)
            Text(others.isEmpty ? words : "\(words)\n\n\(everywhere(others))")
        }
    }

    private func everywhere(_ others: [String]) -> String {
        String(localized: "If you unpair it everywhere, \(OthersWords.unpair.will(others))")
    }

    /// Unpairs it and leaves the page, which is about a device no longer on
    /// the list, or stays to say that it did not work.
    private func end(othersToo: Bool) {
        Task {
            if let why = await unpair(host, othersToo) { failure = why } else { actions(.back) }
        }
    }

    /// Under the row's words, not its edge, as Settings rules its rows.
    private var rule: some View {
        Rectangle()
            .fill(design.hairline.color)
            .frame(height: design.metrics.hairline)
            .padding(.leading, 14)
    }

    /// A fact on one line beside its label, or under it when it runs to
    /// several, as an address list or a key does.
    @ViewBuilder
    private func factRow(_ fact: Fact) -> some View {
        Group {
            if fact.stacked {
                VStack(alignment: .leading, spacing: 4) {
                    Text(fact.label)
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                    Text(fact.value)
                        .designFont(fact.mono ? .monoSmall : .body, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            } else {
                FieldRow(label: fact.label, value: fact.value, mono: fact.mono, chevron: false)
            }
        }
        .accessibilityElement(children: .combine)
        .identified("host.fact.\(fact.id)", label: fact.label, value: fact.value)
    }

    private struct Fact: Identifiable {
        let id: String
        let label: String
        let value: String
        var mono = false
        var stacked = false
    }

    private func facts(_ view: HostView) -> [Fact] {
        var facts: [Fact] = []
        if let paired = DeviceWords.paired(view, now: model.now) {
            facts.append(Fact(id: "paired", label: String(localized: "Paired"), value: paired))
        }
        if let seen = DeviceWords.lastSeen(view, now: model.now) {
            facts.append(Fact(id: "last-seen", label: String(localized: "Last seen"), value: seen))
        }
        if let platform = view.platform?.name {
            facts.append(Fact(id: "platform", label: String(localized: "Platform"), value: platform))
        }
        if let version = view.version {
            facts.append(Fact(id: "version", label: String(localized: "Version"), value: version, mono: true))
        }
        // Keyed by the provider's id, which no two rows share; the name is
        // only the label, and a person's own agents may share one. Only an
        // agent the host has asked says whether it is signed in.
        for offered in view.providers where !offered.provider.isEmpty {
            guard let signedIn = offered.signedIn else { continue }
            facts.append(Fact(
                id: "provider.\(offered.provider)", label: offered.name,
                value: signedIn ? String(localized: "Signed in") : String(localized: "Not signed in")))
        }
        // The dial's own error names an address and a status code, which say
        // nothing a person can act on. A machine that dropped this phone has
        // its reason said above it; any other failed dial is said in words.
        if !view.online, view.line != .unpaired, let error = view.lastDialError, !error.isEmpty {
            facts.append(Fact(
                id: "last-error", label: String(localized: "Last try"),
                value: String(localized: "Could not connect")))
        }
        if !view.addrs.isEmpty {
            facts.append(Fact(
                id: "addresses", label: String(localized: "Addresses"),
                value: view.addrs.joined(separator: "\n"), mono: true, stacked: true))
        }
        if let peer = model.devices.first(where: { $0.hostId == view.hostId }) {
            facts.append(Fact(
                id: "fingerprint", label: String(localized: "Fingerprint"),
                value: Fingerprint.grouped(peer.fingerprint), mono: true, stacked: true))
        }
        return facts
    }
}
