import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The devices beside the middle, while Devices is in front: devices asking
/// to pair, then the profile's devices as the core places them, this Mac,
/// the ones it is paired with, the ones ready to pair, and at the foot one
/// row for the ones put out of sight.
public struct DevicesSidebarPart: View {
    let mirror: DeskMirror
    let active: Bool
    @Environment(\.desk) private var desk
    @State private var showsIgnored = false
    @State private var kept: DevicesView?

    public init(mirror: DeskMirror, active: Bool = true) {
        self.mirror = mirror
        self.active = active
    }

    public var body: some View {
        let pages = mirror.shared.pages
        let live = active ? pages.devices : nil
        let devices = live ?? kept
        VStack(spacing: 0) {
            // Where the agents' bar starts its search, in its weight.
            WindowBar(leading: 14, rule: false) {
                Text("Devices").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                Spacer()
                if let devices, devices.addDevice.shown {
                    BarButton(symbol: .plus, help: "Add a device", disabled: devices.addDevice.ready == nil) {
                        desk.press(devices.addDevice)
                    }
                    .whyNot(devices.addDevice.why)
                }
            }
            if let devices {
                TimelineView(.everyMinute) { time in
                    VStack(spacing: 0) {
                        list(devices, around: pages.devicesAround, now: time.date)
                        ignored(devices, now: time.date)
                    }
                }
            } else {
                Spacer()
            }
        }
        .onChange(of: live, initial: true) { _, now in
            if let now { kept = now }
        }
    }

    private func list(_ devices: DevicesView, around: DevicesAround, now: Date) -> some View {
        let rows = devices.rows
        let here = rows.filter { $0.place == .thisDevice }
        let paired = rows.filter { $0.place == .paired }
        let ready = rows.filter { $0.place == .ready }
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(around.asks, id: \.token) { ask in
                    PairingAskCard(ask: ask).padding(.top, 6)
                }
                ForEach(Array(around.failed.enumerated()), id: \.offset) { _, failed in
                    AskFailedLine(failed: failed)
                }
                // This Mac's row says so itself.
                ForEach(here, id: \.host) { row in item(row, open: devices.open, now: now).padding(.top, 6) }
                if !paired.isEmpty {
                    SectionTitle(text: "Paired", first: here.isEmpty)
                    ForEach(paired, id: \.host) { row in item(row, open: devices.open, now: now) }
                }
                if !ready.isEmpty {
                    SectionTitle(text: "Ready to pair", first: here.isEmpty && paired.isEmpty)
                    ForEach(ready, id: \.host) { row in
                        item(row, open: devices.open, now: now) {
                            ActButton("Pair", row.pair).buttonStyle(PillButtonStyle(small: true))
                        }
                    }
                }
                if !devices.loading, !here.isEmpty, paired.isEmpty, ready.isEmpty {
                    // Nothing paired yet: setup's picture of this Mac with
                    // a phone's place beside it, still.
                    VStack(spacing: 10) {
                        SetupDrawing(scene: .welcome, at: SetupDrawing.held).frame(maxWidth: 220)
                        Text("Devices you pair show up here.")
                            .font(.ui(.meta))
                            .foregroundStyle(Palette.textTertiary)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 9)
                    .padding(.top, 22)
                }
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
        }
        .overlay {
            if devices.loading, rows.isEmpty { ProgressView().controlSize(.small) }
        }
    }

    /// The ones put out of sight, one row until it is pressed.
    @ViewBuilder private func ignored(_ devices: DevicesView, now: Date) -> some View {
        let ignored = devices.rows.filter { $0.place == .ignored }
        if !ignored.isEmpty {
            VStack(spacing: 2) {
                Rectangle().fill(Palette.line).frame(height: 1)
                Button { showsIgnored.toggle() } label: {
                    HStack(spacing: 8) {
                        Icon(.ban, size: 14)
                        Text("Ignored")
                        Spacer()
                        Text("\(ignored.count)").monospacedDigit()
                    }
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .padding(.horizontal, 10)
                    .frame(height: 30)
                    .contentShape(Rectangle())
                }
                .buttonStyle(HoverButtonStyle())
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .accessibilityLabel("Ignored, \(ignored.count)")
                .accessibilityValue(showsIgnored ? "Shown" : "Hidden")
                if showsIgnored {
                    VStack(spacing: 2) {
                        ForEach(ignored, id: \.host) { row in
                            item(row, open: devices.open, now: now) {
                                ActButton("Restore", row.restore).buttonStyle(PillButtonStyle(small: true))
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.bottom, 8)
                }
            }
        }
    }

    private func item(
        _ row: DeviceRow, open: ByteKey?, now: Date, @ViewBuilder trailing: () -> some View = { EmptyView() }
    ) -> some View {
        let selected = open == row.host
        return HostRow(row: row, now: now, selected: selected, trailing: trailing)
            // A lazy stack keeps the old row, dot, button and all, for a
            // device that moves to another section under the same identity.
            .id("\(row.place) \(row.host)")
            .onTapGesture { desk.press(row.open) }
            .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { desk.press(row.open) }
            .contextMenu {
                menuItem("Pair", row.pair)
                menuItem("Restore", row.restore)
                menuItem("Ignore", row.ignore)
                menuItem("Unpair…", row.unpair, role: .destructive)
                menuItem("Remove", row.remove, role: .destructive)
            }
    }

    @ViewBuilder private func menuItem(_ title: String, _ offer: Offer, role: ButtonRole? = nil) -> some View {
        if offer.shown {
            Button(title, role: role) { desk.press(offer) }.disabled(offer.ready == nil).whyNot(offer.why)
        }
    }
}

/// The middle of Devices: a pairing while one is on screen, a machine being
/// added over SSH, the device picked in the list, or how to add one; a
/// device's files over all of it while they are looked through.
public struct DevicesPart: View {
    let mirror: DeskMirror
    let active: Bool
    @Environment(\.desk) private var desk
    @State private var kept: DevicesView?

    public init(mirror: DeskMirror, active: Bool = true) {
        self.mirror = mirror
        self.active = active
    }

    public var body: some View {
        let device = active ? mirror.frame.device : nil
        let live = active ? mirror.shared.pages.devices : nil
        let devices = live ?? kept
        Group {
            if let device {
                DeviceFilesPart(device: device, mirror: mirror)
            } else if let devices {
                VStack(spacing: 0) {
                    if let problem = devices.problem { ProblemLine(problem: problem) }
                    middle(devices)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .sheet(isPresented: desk.shown(active && devices.unpair != nil, putAway: devices.unpair?.cancel)) {
                    if let question = devices.unpair { UnpairSheet(question: question) }
                }
                .sheet(isPresented: desk.shown(active && devices.choosing != nil, putAway: devices.choosing?.cancel)) {
                    if let choices = devices.choosing { AddMachineSheet(choices: choices, profile: devices.profile) }
                }
            } else {
                Color.clear
            }
        }
        .onChange(of: live, initial: true) { _, now in
            if let now { kept = now }
        }
    }

    @ViewBuilder private func middle(_ devices: DevicesView) -> some View {
        if let pairing = devices.pairing {
            PairingStagePage(pairing: pairing)
        } else if let adding = devices.adding {
            AddingPage(adding: adding, profile: devices.profile)
        } else if let open = devices.open, let row = devices.rows.first(where: { $0.host == open }) {
            TimelineView(.everyMinute) { time in
                HostPage(row: row, now: time.date)
            }
            .id(row.host)
        } else {
            AddDevicePage(devices: devices)
        }
    }
}

/// One line across the top of the middle: a change to the list that was not
/// made, until it is put away.
private struct ProblemLine: View {
    let problem: DevicesProblem
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(spacing: 8) {
            Icon(.triangleAlert, size: 14).foregroundStyle(Palette.failure)
            Text(words).foregroundStyle(Palette.textSecondary).textSelection(.enabled)
            Spacer()
            if problem.putAway.shown {
                BarButton(symbol: .x, help: "Dismiss", size: 12) { desk.press(problem.putAway) }
            }
        }
        .font(.ui(.body))
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(Palette.hover)
    }

    private var words: String {
        let name = PlaceNames.host(problem.name)
        let what =
            switch problem.change {
            case .ignore: "\(name) wasn’t ignored"
            case .restore: "\(name) wasn’t restored"
            case .remove: "\(name) wasn’t removed"
            }
        return "\(what): \(NotTakenWords.why(problem.why))"
    }
}
