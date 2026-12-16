import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// One device, opened from its row: how this phone stands with it, and what
/// there is to do about that.
///
/// A paired one says when it was paired and last seen, what it runs, and its
/// coding tools, and can be unpaired: the last row, which asks first. One
/// nobody paired says why to pair it, with Ignore in plain sight.
public struct HostPage: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    private let mirror: PhoneMirror
    private let host: ByteKey
    private let back: @MainActor () -> Void

    public init(mirror: PhoneMirror, host: ByteKey, back: @escaping @MainActor () -> Void = {}) {
        self.mirror = mirror
        self.host = host
        self.back = back
    }

    public var body: some View {
        let devices = mirror.shared.pages.devices
        let row = devices?.rows.first(where: { $0.host == host })
        let unpairQuestion = devices?.unpair.flatMap { $0.host == host ? $0 : nil }

        TimelineView(.everyMinute) { time in
            let now = time.date
            ZStack(alignment: .topLeading) {
                Ground()
                if let row, row.place == .ready || row.place == .ignored {
                    offered(row, now: now)
                } else {
                    ScrollView {
                        if let row {
                            content(row, unpairQuestion: unpairQuestion, now: now)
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
        }
        .backBar()
        .alert(
            String(localized: "Couldn’t unpair it"),
            isPresented: Binding(
                get: { unpairQuestion?.failed != nil },
                set: { if !$0, let q = unpairQuestion { phone.press(q.cancel) } }),
            presenting: unpairQuestion?.failed
        ) { _ in
            Button("OK", role: .cancel) {
                if let q = unpairQuestion { phone.press(q.cancel) }
            }
        } message: { why in
            Text("It can still reach this phone. \(PhoneNoticeWords.notTaken(why))")
        }
        .accessibilityElement(children: .contain)
        .identified("host", value: row?.name ?? "")
    }

    /// A device nobody paired: what it is, what pairing gives, and the two
    /// things to do with it.
    private func offered(_ row: AmuxAppCore.DeviceRow, now: Date) -> some View {
        let name = PlaceNames.host(row.name)
        return VStack(spacing: 0) {
            Spacer()
            VStack(spacing: 12) {
                Icon(CoreDeviceRow.glyph(row.platform), size: 30)
                    .foregroundStyle(design.ink.color)
                    .frame(width: 68, height: 68)
                    .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(design.sunken.color))
                    .accessibilityHidden(true)
                Text(name)
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .identified("host.name", value: name)
                Text([row.platform.name, DeviceWords.status(row, now: now)]
                    .compactMap { $0 }.joined(separator: " · "))
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .identified("host.reach", value: row.line.name)
                Text(row.line == .needsPro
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
                if row.restore.shown {
                    Button { phone.press(row.restore) } label: {
                        ActionLabel(String(localized: "Restore"), kind: .primary, fill: true)
                    }
                    .disabled(row.restore.ready == nil)
                    .identified("host.restore", label: String(localized: "Restore"), enabled: row.restore.ready != nil)
                } else {
                    if row.line == .needsPro {
                        Button {
                            if row.getPro.ready != nil {
                                phone.press(row.getPro)
                            } else {
                                phone.send(.open(.pro))
                            }
                        } label: {
                            ActionLabel(String(localized: "Get Pro"), kind: .primary, fill: true)
                        }
                        .identified("host.subscribe", label: String(localized: "Get Pro"))
                    } else if row.pair.shown {
                        Button { phone.press(row.pair) } label: {
                            ActionLabel(String(localized: "Pair"), kind: .primary, fill: true)
                        }
                        .disabled(row.pair.ready == nil)
                        .identified("host.pair", label: String(localized: "Pair"), enabled: row.pair.ready != nil)
                    }
                    if row.ignore.shown {
                        Button { phone.press(row.ignore) } label: {
                            ActionLabel(String(localized: "Ignore"), kind: .outline, fill: true)
                        }
                        .disabled(row.ignore.ready == nil)
                        .identified("host.ignore", label: String(localized: "Ignore"), enabled: row.ignore.ready != nil)
                    }
                }
            }
            .buttonStyle(.amuxControl)
            .padding(.bottom, 16)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, design.metrics.gutter)
    }

    private func content(
        _ row: AmuxAppCore.DeviceRow, unpairQuestion: UnpairQuestion?, now: Date
    ) -> some View {
        let name = PlaceNames.host(row.name)
        let facts = self.facts(row, now: now)
        return VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 4) {
                Text(name)
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .identified("host.name", value: name)
                Text(DeviceWords.status(row, now: now))
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .identified("host.reach", value: row.line.name)
                if let meaning = DeviceWords.meaning(row) {
                    Explain(meaning)
                        .padding(.top, 4)
                        .identified("host.meaning", value: meaning)
                }
            }
            // A device that dropped this phone is still on its list; pairing
            // again is the way back, and the first thing to offer.
            if row.line == .unpaired, row.pair.shown {
                Button { phone.press(row.pair) } label: {
                    ActionLabel(String(localized: "Pair Again"), kind: .primary, fill: true)
                }
                .buttonStyle(.amuxControl)
                .disabled(row.pair.ready == nil)
                .accessibilityLabel(String(localized: "Pair Again with \(name)"))
                .identified("host.pairAgain", label: String(localized: "Pair Again"), enabled: row.pair.ready != nil)
            }
            // Away is the one a subscription reaches: offered here, where
            // somebody looking at it wants to use it.
            if row.line == .away {
                Button {
                    if row.getPro.ready != nil {
                        phone.press(row.getPro)
                    } else {
                        phone.send(.open(.pro))
                    }
                } label: {
                    ActionLabel(String(localized: "Subscribe"), kind: .primary, fill: true)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel(String(localized: "Subscribe to reach \(name)"))
                .identified("host.subscribe", label: String(localized: "Subscribe"))
            }
            if row.files.shown || row.newAgent.shown {
                Surface {
                    VStack(spacing: 0) {
                        if row.files.shown {
                            Button { phone.press(row.files) } label: {
                                FieldRow(label: FilesWords.browse, glyph: .folder)
                            }
                            .buttonStyle(.amuxRow)
                            .disabled(row.files.ready == nil)
                            .identified("host.files", label: FilesWords.browse, enabled: row.files.ready != nil)
                        }
                        if row.files.shown && row.newAgent.shown { rule }
                        if row.newAgent.shown {
                            Button { phone.press(row.newAgent) } label: {
                                FieldRow(label: FilesWords.newAgentHere, glyph: .plus)
                            }
                            .buttonStyle(.amuxRow)
                            .disabled(row.newAgent.ready == nil)
                            .identified("host.newAgent", label: FilesWords.newAgentHere, enabled: row.newAgent.ready != nil)
                        }
                    }
                }
            }
            if !facts.isEmpty {
                Surface {
                    VStack(spacing: 0) {
                        ForEach(Array(facts.enumerated()), id: \.element.id) { index, fact in
                            if index > 0 { rule }
                            factRow(fact)
                        }
                    }
                }
            }
            if row.unpair.shown || row.remove.shown {
                Surface { unpairRow(row, question: unpairQuestion, now: now) }
            }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, 8)
        .padding(.bottom, 40)
    }

    /// One that already unpaired this phone is taken off the list with
    /// nothing to ask: nothing is lost that is not lost already.
    private func unpairRow(
        _ row: AmuxAppCore.DeviceRow, question: UnpairQuestion?, now: Date
    ) -> some View {
        let name = PlaceNames.host(row.name)
        let gone = row.remove.shown && !row.unpair.shown
        let verb = gone ? String(localized: "Remove From List") : String(localized: "Unpair This Device")
        let offer = gone ? row.remove : row.unpair
        let asking = question != nil && question?.failed == nil
        return Button { phone.press(offer) } label: {
            FieldRow(label: verb, chevron: false, tint: design.removed.color)
        }
        .buttonStyle(.amuxRow)
        .disabled(offer.ready == nil)
        .accessibilityLabel(gone ? String(localized: "Remove \(name)") : String(localized: "Unpair \(name)"))
        .identified("host.revoke", label: verb, enabled: offer.ready != nil)
        // On the row, not the page: the system draws the dialog as a popover
        // pointing at the view that holds it.
        .confirmationDialog(
            String(localized: "Unpair \(name)?"),
            isPresented: Binding(
                get: { asking },
                set: { if !$0, asking, let q = question { phone.press(q.cancel) } }),
            titleVisibility: .visible,
            presenting: question
        ) { q in
            // A system dialog holds no tick, so the choice is in the buttons.
            if q.others.isEmpty {
                Button(String(localized: "Unpair"), role: .destructive) {
                    phone.press(q.unpair)
                }
                .accessibilityIdentifier("host.revoke.confirm")
            } else {
                Button(String(localized: "Unpair Everywhere"), role: .destructive) {
                    if !q.othersToo { phone.press(q.turnOn) }
                    phone.press(q.unpair)
                }
                .accessibilityIdentifier("host.revoke.everywhere")
                Button(String(localized: "Unpair This Phone Only"), role: .destructive) {
                    if q.othersToo { phone.press(q.turnOff) }
                    phone.press(q.unpair)
                }
                .accessibilityIdentifier("host.revoke.confirm")
            }
            Button(String(localized: "Cancel"), role: .cancel) { phone.press(q.cancel) }
        } message: { q in
            let words = unpairingWords(row, now: now)
            Text(q.others.isEmpty ? words : "\(words)\n\n\(everywhere(q.others))")
        }
    }

    private func unpairingWords(_ row: AmuxAppCore.DeviceRow, now: Date) -> String {
        let name = PlaceNames.host(row.name)
        var parts: [String] = []
        let paired = DeviceWords.paired(row, now: now).map { String(localized: "Paired \($0.lowercased())") }
        let last: String? =
            row.reach.online
            ? String(localized: "connected now")
            : DeviceWords.lastSeen(row, now: now).map { String(localized: "seen \($0.lowercased())") }
        let facts = [paired, last].compactMap { $0 }.joined(separator: ", ")
        if !facts.isEmpty {
            parts.append(facts.prefix(1).uppercased() + facts.dropFirst() + ".")
        }
        let runsAgents = row.platform != .ios && row.platform != .android
        parts.append(
            runsAgents
                ? String(localized: "\(name) can no longer reach \(DeviceWords.here), and its agents leave your list.")
                : String(localized: "\(name) can no longer reach \(DeviceWords.here)."))
        parts.append(String(localized: "To undo this, pair again."))
        return parts.joined(separator: " ")
    }

    private func everywhere(_ others: [String]) -> String {
        String(localized: "If you unpair it everywhere, \(OthersWords.unpair.will(others))")
    }

    /// Under the row's words, not its edge, as Settings rules its rows.
    private var rule: some View {
        Rectangle()
            .fill(design.hairline.color)
            .frame(height: design.metrics.hairline)
            .padding(.leading, 14)
    }

    /// A fact on one line beside its label, or under it when it runs to
    /// several, as an address list does.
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

    private func facts(_ row: AmuxAppCore.DeviceRow, now: Date) -> [Fact] {
        var facts: [Fact] = []
        if let paired = DeviceWords.paired(row, now: now) {
            facts.append(Fact(id: "paired", label: String(localized: "Paired"), value: paired))
        }
        if let seen = DeviceWords.lastSeen(row, now: now) {
            facts.append(Fact(id: "last-seen", label: String(localized: "Last seen"), value: seen))
        }
        if let platform = row.platform.name {
            facts.append(Fact(id: "platform", label: String(localized: "Platform"), value: platform))
        }
        if let version = row.version, !version.isEmpty {
            facts.append(Fact(id: "version", label: String(localized: "Version"), value: version, mono: true))
        }
        if let signedIn = row.signedIn {
            facts.append(Fact(
                id: "account", label: String(localized: "amux account"),
                value: signedIn ? String(localized: "Signed in") : String(localized: "Not signed in")))
        }
        for tool in row.tools where !tool.provider.isEmpty {
            let value: String =
                switch tool.state {
                case .signedIn: String(localized: "Signed in")
                case .signedOut: String(localized: "Not signed in")
                case .notInstalled: String(localized: "Not installed")
                }
            facts.append(Fact(id: "provider.\(tool.provider)", label: tool.name, value: value))
        }
        if !row.reach.online, row.line != .unpaired, let error = row.lastError, !error.isEmpty {
            facts.append(Fact(
                id: "last-error", label: String(localized: "Last try"),
                value: String(localized: "Could not connect")))
        }
        if !row.addresses.isEmpty {
            facts.append(Fact(
                id: "addresses", label: String(localized: "Addresses"),
                value: row.addresses.joined(separator: "\n"), mono: true, stacked: true))
        }
        return facts
    }
}
