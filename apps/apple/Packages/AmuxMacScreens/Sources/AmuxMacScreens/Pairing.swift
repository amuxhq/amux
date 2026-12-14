import AmuxValues
import AmuxWords
import AppKit
import CoreImage.CIFilterBuiltins
import SwiftUI

/// A pairing code on show, as the daemon reports it.
public enum ShownCode: Equatable, Sendable {
    /// Asked for, and not answered yet: the first of a screen, or one that
    /// takes the last one's place now `others` is ticked the other way.
    case getting(PairOthers?)
    /// `others` are the person's computers a device pairing by it is paired
    /// with too, when that is on.
    case open(link: String, others: PairOthers)
    /// A device is pairing with it.
    case joining(link: String, PairingDevice)
    /// No code came, or the one showing ended by itself.
    case failed

    public var link: String? {
        switch self {
        case .open(let link, _), .joining(let link, _): link
        case .getting, .failed: nil
        }
    }

    /// What can be ticked beside it.
    public var others: PairOthers? {
        switch self {
        case .getting(let others): others
        case .open(_, let others): others
        case .joining, .failed: nil
        }
    }
}

/// What a device asking this Mac to pair is said to do, on its card and in
/// the notification.
public enum AskWords {
    public static func wants(_ device: String) -> String { "\(device) wants to pair" }
    public static func check(_ device: String, shows digits: String) -> String {
        "Check that \(device) shows \(digits)."
    }
    /// Which profile it asks, when that is not the one on screen.
    static func asks(_ profile: String) -> String { "It asks your \(profile) profile." }
    public static func asks(_ profile: ProfileView) -> String { asks(Words.profileName(profile)) }
}

/// What the pairing screens can ask for.
public struct PairingActions {
    /// Asks a device on the list to pair, by its id's bytes.
    public var pair: @MainActor ([UInt8]) -> Void
    /// They match, on the pairing this Mac started; true also pairs the
    /// device with the person's others.
    public var agree: @MainActor (Bool) -> Void
    /// Withdraws that pairing, or puts away how it ended.
    public var leave: @MainActor () -> Void
    /// Answers a device that asks this Mac.
    public var answer: @MainActor (WaitingAsk, AskAnswer) -> Void
    /// Shows a code; true also pairs whoever scans it with the person's
    /// other computers.
    public var showCode: @MainActor (Bool) -> Void
    public var hideCode: @MainActor () -> Void
    /// Opens the page that subscribes, for a device only Pro reaches.
    public var getPro: @MainActor () -> Void

    public init(
        pair: @escaping @MainActor ([UInt8]) -> Void = { _ in },
        agree: @escaping @MainActor (Bool) -> Void = { _ in },
        leave: @escaping @MainActor () -> Void = {},
        answer: @escaping @MainActor (WaitingAsk, AskAnswer) -> Void = { _, _ in },
        showCode: @escaping @MainActor (Bool) -> Void = { _ in },
        hideCode: @escaping @MainActor () -> Void = {},
        getPro: @escaping @MainActor () -> Void = {}
    ) {
        self.pair = pair
        self.agree = agree
        self.leave = leave
        self.answer = answer
        self.showCode = showCode
        self.hideCode = hideCode
        self.getPro = getPro
    }
}

/// The pairing this Mac started, as the window shows it.
public struct StartedPairing: Equatable, Sendable {
    public var device: [UInt8]
    public var phase: PairingPhase

    /// It has not come to its end.
    var underWay: Bool {
        if case .ended = phase { false } else { true }
    }

    public init(device: [UInt8], phase: PairingPhase) {
        self.device = device
        self.phase = phase
    }
}

/// The Devices surface's centre: the device picked in the sidebar, or the
/// question while the two are pairing; with none picked, how to add one.
public struct DevicesCentre: View {
    let content: MainContent
    let place: Place
    let actions: MainActions
    /// The machine being asked about before it is added over SSH.
    @State private var sheet: SheetMachine?

    public init(content: MainContent, place: Place, actions: MainActions = MainActions()) {
        self.content = content
        self.place = place
        self.actions = actions
    }

    public var body: some View {
        centre.sheet(item: $sheet) { machine in
            AddMachineSheet(machine, account: account, others: content.ssh.others, add: actions.ssh.add) { sheet = nil }
        }
    }

    /// The account a machine can be signed in to.
    private var account: String? {
        content.current.flatMap { $0.account.binding == .signedIn ? $0.account.email : nil }
    }

    @ViewBuilder private var centre: some View {
        if let id = place.host {
            if let ask = content.asks.first(where: { $0.device.hostId == id && $0.profile == content.profile }) {
                AskedPage(ask: ask, answer: actions.pairing.answer)
            } else if let started = content.started, started.device == id {
                let device = content.device(id)
                let machine = device.flatMap { content.ssh.machine(named: $0.name) }
                StartedPage(
                    name: device.map { PlaceNames.host($0.name) } ?? PairingWords.someDevice,
                    icon: device.map(HostWords.symbol) ?? .laptop, started: started, actions: actions.pairing,
                    overSsh: machine.map { machine in { sheet = SheetMachine(machine) } })
            } else if let host = content.device(id), place.browsingFiles, let files = actions.files(id) {
                FilesPane(tab: files, context: looking(through: host)).id(id)
            } else if let host = content.device(id) {
                HostPage(
                    host: host, now: content.fleet.now, unpair: actions.unpair, ignore: actions.ignore,
                    pairing: actions.pairing,
                    runThere: content.ssh.added.flatMap { $0.hostId == id ? $0.runThere : nil },
                    browse: { actions.showFiles(true) }, newAgent: { actions.newAgentOn($0, nil) })
                .id(id)
            } else {
                adding
            }
        } else {
            adding
        }
    }

    /// What can be done with a device's files from its own page.
    private func looking(through host: HostView) -> FilesContext {
        var context = FilesContext(device: DevicePlaces(host: host).name, back: { actions.showFiles(false) })
        if host.local { context.here = actions.here }
        if host.providers.contains(where: \.installed) {
            context.newAgent = { actions.newAgentOn(host.hostId, $0) }
        }
        return context
    }

    @ViewBuilder private var adding: some View {
        if let machine = content.ssh.adding {
            AddingPage(adding: machine, actions: actions.ssh)
        } else {
            AddDevicePage(
                code: content.code, machines: content.ssh.offered(beside: content.ready), actions: actions.pairing
            ) { sheet = $0 }
        }
    }
}

/// The ways to add a device.
struct AddDevicePage: View {
    let code: ShownCode?
    let machines: [SshMachine]
    let actions: PairingActions
    let add: @MainActor (SheetMachine) -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                Text("Add a device").font(.ui(.heading, weight: .semibold))
                Titled("Your phone") { phone }
                SshGroup(machines: machines, open: add)
                Text("A computer running amux on this network, or on your account, is listed under Ready to pair.")
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 2)
            }
            .font(.ui(.body))
            .frame(maxWidth: 620, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
        // The code works only while it can be seen.
        .onDisappear { if code != nil { actions.hideCode() } }
    }

    @ViewBuilder private var phone: some View {
        if let code {
            PairingCodeRow(
                code: code, size: 150,
                detail: "It gets amux if the phone doesn’t have it. If it does, they pair.", again: actions.showCode)
            .padding(16)
        } else {
            HStack(spacing: 12) {
                DeviceTile(icon: .phone)
                VStack(alignment: .leading, spacing: 2) {
                    Text("iPhone or Android").font(.ui(.row, weight: .medium))
                    Text("Gets the app, then pairs").font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
                Spacer(minLength: 12)
                Button("Show QR Code") { actions.showCode(true) }.buttonStyle(PillButtonStyle())
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
        }
    }
}

/// A pairing code and what scanning it does.
struct PairingCodeRow: View {
    let code: ShownCode
    let size: CGFloat
    let detail: LocalizedStringKey
    /// Shows another code, with whether it pairs the device with the
    /// person's other computers too.
    let again: @MainActor (Bool) -> Void

    var body: some View {
        HStack(alignment: .center, spacing: 24) {
            PairingCode(code: code, size: size)
            VStack(alignment: .leading, spacing: 4) {
                switch code {
                case .joining(_, let device):
                    WaitingWords("\(device.name) is pairing")
                case .failed:
                    Text("There’s no code to show.").font(.ui(.row, weight: .medium))
                    Button("Try Again") { again(true) }.buttonStyle(PillButtonStyle(small: true)).padding(.top, 4)
                case .getting, .open:
                    Text("Scan with the phone’s camera").font(.ui(.row, weight: .medium))
                    Text(detail).foregroundStyle(Palette.textSecondary)
                    if let others = code.others {
                        OthersTick(names: others.names, on: Binding(get: { others.on }, set: again))
                            .padding(.top, 10)
                    }
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: 260, alignment: .leading)
        }
    }
}

/// The pairing this Mac started, from reaching the device to how it ended.
/// Paired, the device's own page takes its place.
struct StartedPage: View {
    let name: String
    let icon: AmuxIcon
    let started: StartedPairing
    let actions: PairingActions
    /// Adds it over SSH, which needs nobody there, where SSH reaches it.
    let overSsh: (@MainActor () -> Void)?
    /// The person's own choice, where it is not the one offered.
    @State private var introduce: Bool?

    var body: some View {
        PairingPage(icon: icon) {
            switch started.phase {
            case .connecting, .paired:
                PairingTitle("Connecting to \(name)")
                WaitingWords("Getting a number to compare")
                Button("Cancel") { actions.leave() }
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
            case .comparing(_, let digits, let others):
                compare(digits)
                OthersTick(
                    names: others.names, on: Binding(get: { introduce ?? others.on }, set: { introduce = $0 }))
                HStack(spacing: 8) {
                    Button("They Match") { actions.agree(introduce ?? others.on) }
                        .buttonStyle(PillButtonStyle(prominent: true))
                    Button("Cancel") { actions.leave() }
                        .buttonStyle(PillButtonStyle())
                        .keyboardShortcut(.cancelAction)
                }
                nothingThere
            case .waiting(_, let digits):
                compare(digits)
                WaitingWords("Waiting for \(name)")
                Button("Cancel") { actions.leave() }
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                nothingThere
            case .ended(let end):
                Text(PairingWords.ended(end, with: name))
                    .font(.ui(.title))
                    .multilineTextAlignment(.center)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 380)
                HStack(spacing: 8) {
                    if end == .needsPro {
                        Button("Get Pro") { actions.getPro() }
                            .buttonStyle(PillButtonStyle(prominent: true))
                    } else if PairingWords.worthAnother(end) {
                        Button("Try Again") { actions.pair(started.device) }
                            .buttonStyle(PillButtonStyle(prominent: true))
                    }
                    if end == .unanswered, let overSsh {
                        Button("Add over SSH…", action: overSsh).buttonStyle(PillButtonStyle())
                    }
                    Button("Back") { actions.leave() }
                        .buttonStyle(PillButtonStyle())
                        .keyboardShortcut(.cancelAction)
                }
            }
        }
    }

    @ViewBuilder private func compare(_ digits: String?) -> some View {
        PairingTitle("Pairing with \(name)")
        if let digits { PairingNumber(digits: digits) }
        Question("Does \(name) show the same number?\nConfirm on both.")
    }

    private var nothingThere: some View {
        Text("Nothing on \(name)? Open amux there.")
            .font(.ui(.meta))
            .foregroundStyle(Palette.textTertiary)
    }
}

/// A device asking this Mac, opened from the list: the same question as the
/// card there, asked as the pairing started here asks it.
struct AskedPage: View {
    let ask: WaitingAsk
    let answer: @MainActor (WaitingAsk, AskAnswer) -> Void
    @State private var introduce: Bool?

    var body: some View {
        let name = PlaceNames.host(ask.device.name)
        PairingPage(icon: HostWords.symbol(ask.device.platform)) {
            PairingTitle(AskWords.wants(name))
            PairingNumber(digits: ask.digits)
            Question("Does \(name) show the same number?\nConfirm on both.")
            if ask.answered {
                WaitingWords("Waiting for \(name)")
            } else {
                AskTick(ask: ask, introduce: $introduce)
                HStack(spacing: 8) {
                    Button("They Match") { answer(ask, ask.yes(introduce)) }
                        .buttonStyle(PillButtonStyle(prominent: true))
                    Button("Not Now") { answer(ask, .notNow) }.buttonStyle(PillButtonStyle())
                }
            }
        }
    }
}

/// A device asking this Mac to pair, at the top of the device list whatever
/// is open beside it.
struct PairingAskCard: View {
    let ask: WaitingAsk
    /// The profile it asked, when that is not the one on screen.
    let profile: String?
    let answer: @MainActor (WaitingAsk, AskAnswer) -> Void
    @State private var introduce: Bool?

    var body: some View {
        let name = PlaceNames.host(ask.device.name)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Icon(HostWords.symbol(ask.device.platform), size: 16)
                Text(AskWords.wants(name)).font(.ui(.row, weight: .semibold)).lineLimit(2)
            }
            PairingNumber(digits: ask.digits, size: .heading)
            VStack(alignment: .leading, spacing: 4) {
                if let profile { Text(AskWords.asks(profile)).fontWeight(.medium) }
                Text(
                    "Pair only if you just started this on \(name) and it shows this number. It can then run agents here as you.")
                .foregroundStyle(Palette.textSecondary)
            }
            .font(.ui(.meta))
            .fixedSize(horizontal: false, vertical: true)
            if ask.answered {
                WaitingWords("Waiting for \(name)")
            } else {
                AskTick(ask: ask, introduce: $introduce)
                HStack(spacing: 6) {
                    Button("They Match") { answer(ask, ask.yes(introduce)) }
                        .buttonStyle(PillButtonStyle(prominent: true, small: true))
                    Button("Not Now") { answer(ask, .notNow) }
                        .buttonStyle(PillButtonStyle(small: true))
                    Spacer(minLength: 0)
                    InlineLink("Ignore") { answer(ask, .ignore) }
                        .font(.ui(.meta))
                }
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.edge))
        .accessibilityElement(children: .contain)
    }
}

/// "Also pair it with winvm", ticked or not, where there are others to pair
/// it with.
struct OthersTick: View {
    var what = OthersWords.pair
    let names: [String]
    @Binding var on: Bool

    var body: some View {
        if !names.isEmpty {
            Toggle(isOn: $on) { Choice(title: what.offer(names), detail: OthersWords.when(names)) }
                .toggleStyle(AccentCheckbox())
                .font(.ui(.body))
        }
    }
}

/// The tick on a device's ask; `introduce` is the person's own choice, where
/// it is not the one offered.
struct AskTick: View {
    let ask: WaitingAsk
    @Binding var introduce: Bool?

    var body: some View {
        OthersTick(
            names: ask.others.names, on: Binding(get: { introduce ?? ask.others.on }, set: { introduce = $0 }))
    }
}

extension WaitingAsk {
    /// They match, with the tick as it stands.
    func yes(_ introduce: Bool?) -> AskAnswer { .pair(introduce: introduce ?? others.on) }
}

/// One thing in the middle of the centre: the device, and what is happening
/// with it.
private struct PairingPage<Content: View>: View {
    let icon: AmuxIcon
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 16) {
            DeviceTile(icon: icon, size: 56)
            content
        }
        .font(.ui(.body))
        .padding(Metrics.gutter)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A kind of device on a plain tile.
struct DeviceTile: View {
    let icon: AmuxIcon
    var size: CGFloat = 28

    var body: some View {
        Icon(icon, size: size * 0.56, optical: false)
            .foregroundStyle(Palette.textSecondary)
            .frame(width: size, height: size)
            .background(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).fill(Palette.well))
            .overlay(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).strokeBorder(Palette.line))
    }
}

private struct PairingTitle: View {
    let words: String

    init(_ words: String) { self.words = words }

    var body: some View {
        Text(words)
            .font(.ui(.heading, weight: .semibold))
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }
}

private struct Question: View {
    let words: LocalizedStringKey

    init(_ words: LocalizedStringKey) { self.words = words }

    var body: some View {
        Text(words)
            .font(.ui(.title))
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The number both devices show, in two groups of three as people read it.
struct PairingNumber: View {
    let digits: String
    var size: TextSize = .number

    var body: some View {
        Text(digits)
            .font(.mono(size, weight: .semibold))
            .textSelection(.enabled)
            .accessibilityLabel(PairingWords.spoken(digits))
    }
}

/// The code, dimmed under a spinner while a phone is pairing with it: it
/// has done its work, and scanning it again would not help.
struct PairingCode: View {
    let code: ShownCode?
    let size: CGFloat

    var body: some View {
        if let link = code?.link {
            QRCode(link: link)
                .frame(width: size, height: size)
                .opacity(joining ? 0.3 : 1)
                .overlay {
                    if joining {
                        ProgressView()
                            .controlSize(.small)
                            .frame(width: 44, height: 44)
                            .background(Circle().fill(Palette.raised))
                            .elevation(.raised)
                    }
                }
                .animation(.easeOut(duration: 0.2), value: joining)
                .accessibilityLabel("QR code to pair your phone, or get amux from the App Store or Google Play")
        } else {
            RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous)
                .fill(Palette.well)
                .frame(width: size, height: size)
                .overlay { if code != .failed { ProgressView().controlSize(.regular) } }
        }
    }

    private var joining: Bool {
        if case .joining = code { true } else { false }
    }
}

/// The pairing link as a QR code, drawn by Core Image eight pixels to a
/// module and scaled to fit without smoothing, black on white whatever the
/// appearance, so a phone's camera reads it. Drawn a module to a pixel, a
/// renderer that smooths anyway (as offscreen rendering does) blurs every
/// edge; at eight the smoothing is a sliver.
private struct QRCode: View {
    let link: String

    var body: some View {
        if let image = Self.image(link) {
            Image(decorative: image, scale: 1)
                .interpolation(.none)
                .resizable()
                .scaledToFit()
                .padding(10)
                .background(.white, in: RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous).strokeBorder(Palette.line))
        }
    }

    private static let context = CIContext()

    static func image(_ text: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage?
            .transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        else { return nil }
        return context.createCGImage(output, from: output.extent)
    }
}

/// Something under way that the screen waits on.
struct WaitingWords: View {
    let words: LocalizedStringKey

    init(_ words: LocalizedStringKey) { self.words = words }

    var body: some View {
        HStack(spacing: 8) {
            Pulse()
            Text(words).foregroundStyle(Palette.textSecondary)
        }
        .font(.ui(.meta))
    }
}

/// The one blue dot on a screen that waits: something live.
private struct Pulse: View {
    @Environment(\.accessibilityReduceMotion) private var reducesMotion
    @State private var out = false

    var body: some View {
        Circle()
            .fill(Palette.accent)
            .frame(width: 7, height: 7)
            .background(
                Circle()
                    .stroke(Palette.accent.opacity(out ? 0 : 0.5), lineWidth: 1)
                    .scaleEffect(out ? 2.6 : 1))
            .onAppear {
                guard !reducesMotion else { return }
                withAnimation(.easeOut(duration: 1.6).repeatForever(autoreverses: false)) { out = true }
            }
    }
}

/// A link in the words: underlined, in the words' own colour.
struct InlineLink: View {
    let title: String
    let action: @MainActor () -> Void

    init(_ title: String, action: @escaping @MainActor () -> Void) {
        self.title = title
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Text(title).underline(color: Palette.textQuaternary)
        }
        .buttonStyle(.plain)
        .foregroundStyle(Palette.text)
        .pointerStyle(.link)
    }
}
