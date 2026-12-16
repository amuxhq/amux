import AmuxAppCore
import AmuxDesign
import AmuxValues
import AmuxWords
import SwiftUI

/// How a machine gets paired, for a screen that has no machine to offer.
///
/// Pairing is always with one particular machine, so it is never a button on
/// its own: a machine on this network is offered by name where it is found,
/// and one that is not found prints a code for the camera.
public struct PairingHint: View {
    @Environment(\.design) private var design

    public init() {}

    public var body: some View {
        Text("Open amux on a device on this network to pair it, or scan the code it shows with the Camera app.")
            .designFont(.detail, design)
            .foregroundStyle(design.inkMuted.color)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// Why nothing on this network can be found, when the reason is that nobody
/// let this app look.
///
/// Said rather than left as an empty list, because the two are
/// indistinguishable on screen and only one of them is fixable: iOS asks once
/// and an app that was refused can never ask again, so the only way back is
/// the system's own settings.
struct LocalNetworkRefused: View {
    @Environment(\.design) private var design
    /// Drawn as the screen's heading when nothing else on it is one.
    let heading: Bool
    let identifier: String
    let openSettings: @MainActor () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("amux can’t see this network")
                .designFont(heading ? .screenTitle : .bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
            Explain("""
                Nobody let amux look at the network this phone is on, so no device on it \
                can be found. Turn on Local Network for amux in Settings.
                """)
            Button { openSettings() } label: {
                ActionLabel("Open Settings", kind: .outline)
            }
            .buttonStyle(.plain)
            .identified("\(identifier).settings", label: "Open Settings")
        }
        .accessibilityElement(children: .contain)
        .identified("\(identifier).refused", value: "amux can’t see this network")
    }
}

/// The bar every pairing screen shares: a way out. Pairing is a short task with an end, so it is a
/// sheet over Hosts, as New Agent is, and closing it at any point writes no
/// trust.
struct PairingChrome: ViewModifier {
    let title: String
    let close: @MainActor () -> Void

    func body(content: Content) -> some View {
        content
            .navigationTitle(title)
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    BarButton(.x, label: String(localized: "Close"), identifier: "pair.close") { close() }
                }
            }
    }
}

extension View {
    func pairingChrome(
        _ title: String, close: @escaping @MainActor () -> Void
    ) -> some View {
        modifier(PairingChrome(title: title, close: close))
    }
}

/// A pairing invitation for a machine this phone cannot see.
///
/// An invitation carrying addresses is dialled on the network this phone is
/// already on and needs nothing else. One carrying none names a machine only
/// the relay has ever seen, and there is no relay without an account — so this
/// is not a refusal and not a failure of the invitation: it is the one missing
/// piece, said plainly, with the invitation kept where it was.
public struct PairNeedsAnAccount: View {
    @Environment(\.design) private var design
    /// Whether the sign-in Sign In started is under way. The browser opens
    /// over this sheet and the sheet stays, so coming back from it finds the
    /// press answered here.
    private let signingIn: Bool
    private let signIn: @MainActor () -> Void
    private let close: @MainActor () -> Void

    public init(
        signingIn: Bool = false,
        signIn: @escaping @MainActor () -> Void = {},
        close: @escaping @MainActor () -> Void = {}
    ) {
        self.signingIn = signingIn
        self.signIn = signIn
        self.close = close
    }

    public var body: some View {
        PairingPanel(
            title: String(localized: "That device is not on this network"),
            detail: String(localized: "Only a relayed connection reaches it, and that needs your amux account. Sign in to pair."),
            identifier: "pair-needs-account.title"
        ) {
            if signingIn {
                WaitingLine(title: SigningIn.title)
                    .identified(
                        "pair-needs-account.signIn", label: SigningIn.title, value: "signing in",
                        enabled: false)
            } else {
                Button { signIn() } label: {
                    ActionLabel("Sign In", kind: .primary, fill: true)
                }
                .buttonStyle(.amuxControl)
                .identified("pair-needs-account.signIn", label: "Sign In")
            }
            Button { close() } label: {
                ActionLabel("Not Now", kind: .outline, fill: true)
            }
            .buttonStyle(.amuxControl)
            .identified("pair-needs-account.cancel", label: "Not Now")
            Explain(String(localized: "Then the pairing goes on from here."))
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .pairingChrome(String(localized: "Pair a Device")) { close() }
        .accessibilityElement(children: .contain)
        .identified("pair-needs-account", value: "not on this network")
    }
}

/// One pairing state as a heading, a sentence under it, and what there is to
/// do at the foot of the sheet. A wait has no buttons and shows the breathing
/// mark beside its heading.
struct PairingPanel<Buttons: View>: View {
    @Environment(\.design) private var design
    let title: String
    let detail: String?
    var waiting = false
    let identifier: String
    @ViewBuilder let buttons: () -> Buttons

    var body: some View {
        ZStack {
            Ground()
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    if waiting { StateMark(state: .working) }
                    Text(title)
                        .designFont(.screenTitle, design)
                        .foregroundStyle(design.ink.color)
                        .fixedSize(horizontal: false, vertical: true)
                        .identified(identifier, value: title)
                }
                if let detail {
                    Text(detail)
                        .designFont(.body, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 8)
                }
                Spacer(minLength: 22)
                VStack(spacing: 10) { buttons() }
                    .padding(.bottom, 16)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(.horizontal, design.metrics.gutter)
            .padding(.top, 16)
        }
    }
}

/// Pairing with one device, from pressing Pair or scanning its code until the
/// two trust each other.
///
/// Both devices show one number, and a person at each says it is the same: a
/// machine in the middle would make the two differ. A scanned code already
/// proved which device showed it, so then there is no number and nobody to
/// wait for, only the question whether to pair.
public struct PairScreen: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    private let pairing: PairingView
    private let back: @MainActor () -> Void

    public init(pairing: PairingView, back: @escaping @MainActor () -> Void) {
        self.pairing = pairing
        self.back = back
    }

    public var body: some View {
        ZStack {
            Ground()
            VStack(spacing: 0) {
                Spacer(minLength: 16)
                VStack(spacing: 12) {
                    tile
                    Text(title)
                        .designFont(.screenTitle, design)
                        .foregroundStyle(design.ink.color)
                        .fixedSize(horizontal: false, vertical: true)
                        .identified("pair.name", value: name)
                    if let digits { number(digits) }
                    if let detail {
                        Text(detail)
                            .designFont(.body, design)
                            .foregroundStyle(design.inkMuted.color)
                            .fixedSize(horizontal: false, vertical: true)
                            .identified("pair.detail", value: detail)
                    }
                }
                .multilineTextAlignment(.center)
                Spacer(minLength: 16)
                Spacer(minLength: 0)
                VStack(spacing: 12) { foot }
                    .padding(.bottom, 16)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .padding(.horizontal, design.metrics.gutter)
        }
        // The heading in the middle names the device; the bar is a way out.
        .pairingChrome("") { dismiss() }
        .animation(.snappy(duration: 0.2), value: state)
        // A screen is a container of the things on it, not a name for all of
        // them. Without this the system spreads this identifier over every
        // element underneath — the title, the buttons — so everything on the
        // screen answers to the screen's own name, for VoiceOver and for
        // anything driving the app alike.
        .accessibilityElement(children: .contain)
        .identified("pair", value: state)
    }

    private func dismiss() {
        switch pairing.stage {
        case .compare(_, _, _, let no) where no.ready != nil:
            phone.press(no)
        case .asked(let ask) where ask.no.ready != nil:
            phone.press(ask.no)
        default:
            phone.press(pairing.putAway)
        }
        back()
    }

    private var name: String {
        let raw: String =
            if case .asked(let ask) = pairing.stage {
                ask.name
            } else {
                pairing.name
            }
        return raw.isEmpty ? PairingWords.someDevice : PlaceNames.host(raw)
    }

    private var platform: Platform {
        if case .asked(let ask) = pairing.stage {
            return ask.platform
        }
        return pairing.platform
    }

    private var state: String {
        switch pairing.stage {
        case .asking: "connecting"
        case .compare: "comparing"
        case .asked(let ask): ask.waiting ? "waiting" : "comparing"
        case .waiting: "waiting"
        case .paired: "paired"
        case .ended: "ended"
        }
    }

    private var digits: String? {
        switch pairing.stage {
        case .compare(let number, _, _, _), .waiting(let number): number
        case .asked(let ask): ask.number
        default: nil
        }
    }

    private var title: String {
        switch pairing.stage {
        case .paired: String(localized: "Paired with \(name)")
        case .compare(nil, _, _, _): String(localized: "Pair with \(name)?")
        case .asked: String(localized: "\(name) wants to pair")
        case .ended: String(localized: "Not paired with \(name)")
        default: String(localized: "Pairing with \(name)")
        }
    }

    private var detail: String? {
        switch pairing.stage {
        case .asking: nil
        case .compare(nil, _, _, _):
            String(localized: "You scanned its code. This phone can then run agents there as you.")
        case .compare(.some, _, _, _), .waiting(.some), .asked:
            String(localized: "Does \(name) show the same number? Confirm on both.")
        case .waiting(nil): nil
        case .paired:
            String(localized: "Its agents are on your phone now.")
        case .ended(.unreachable, _, _, _):
            PairingWords.ended(.unreachable, with: name) + " "
                + String(localized: "Scan the code on \(name) instead.")
        case .ended(let why, _, _, _):
            PairingWords.ended(why, with: name)
        }
    }

    private var tile: some View {
        let paired = if case .paired = pairing.stage { true } else { false }
        return Icon(paired ? .check : CoreDeviceRow.glyph(platform), size: 30)
            .foregroundStyle(paired ? design.added.color : design.ink.color)
            .frame(width: 68, height: 68)
            .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(design.sunken.color))
            .accessibilityHidden(true)
    }

    private func number(_ digits: String) -> some View {
        Text(digits)
            .font(.system(size: 44, weight: .semibold))
            .monospacedDigit()
            .lineLimit(1)
            .minimumScaleFactor(0.6)
            .foregroundStyle(design.ink.color)
            .padding(.vertical, 4)
            .accessibilityLabel(String(localized: "Number"))
            .accessibilityValue(PairingWords.spoken(digits))
            .identified(
                "pair.number", label: String(localized: "Number"), value: digits.filter(\.isNumber))
    }

    @ViewBuilder
    private var foot: some View {
        switch pairing.stage {
        case .asking:
            WaitingLine(title: String(localized: "Getting a number to compare"))
                .identified("pair.connecting", label: String(localized: "Getting a number to compare"))
            button(String(localized: "Cancel"), .outline, "pair.cancel") { dismiss() }
        case .compare(let digits, let others, let yes, _):
            OthersTick(names: others.names, on: phone.flip(others.on, on: others.turnOn, off: others.turnOff))
            button(
                digits == nil ? String(localized: "Pair") : String(localized: "They Match"),
                .primary, "pair.match", enabled: yes.ready != nil
            ) { phone.press(yes) }
            if digits != nil { nothingThere }
        case .asked(let ask):
            if ask.waiting {
                WaitingLine(title: String(localized: "Waiting for \(name)"))
                    .identified("pair.waiting", label: String(localized: "Waiting for \(name)"))
                nothingThere
            } else {
                OthersTick(
                    names: ask.others.names,
                    on: phone.flip(ask.others.on, on: ask.others.turnOn, off: ask.others.turnOff))
                button(String(localized: "They Match"), .primary, "pair.match", enabled: ask.yes.ready != nil) {
                    phone.press(ask.yes)
                }
                button(String(localized: "Not Now"), .outline, "pair.cancel", enabled: ask.no.ready != nil) {
                    phone.press(ask.no)
                    back()
                }
            }
        case .waiting:
            WaitingLine(title: String(localized: "Waiting for \(name)"))
                .identified("pair.waiting", label: String(localized: "Waiting for \(name)"))
            nothingThere
        case .paired:
            button(String(localized: "Done"), .primary, "pair.done") { dismiss() }
        case .ended(_, let tryAgain, let getPro, _):
            if getPro.shown {
                button(String(localized: "Get Pro"), .primary, "pair.subscribe", enabled: getPro.ready != nil) {
                    phone.press(getPro)
                }
                button(String(localized: "Not Now"), .outline, "pair.back") { dismiss() }
            } else {
                if tryAgain.shown {
                    button(String(localized: "Try Again"), .primary, "pair.again", enabled: tryAgain.ready != nil) {
                        phone.press(tryAgain)
                    }
                }
                button(String(localized: "Close"), .outline, "pair.back") { dismiss() }
            }
        }
    }

    private var nothingThere: some View {
        Text("Nothing on \(name)? Open amux there.")
            .designFont(.detail, design)
            .foregroundStyle(design.inkFaint.color)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func button(
        _ title: String, _ kind: ActionLabel.Kind, _ identifier: String,
        enabled: Bool = true, action: @escaping @MainActor () -> Void
    ) -> some View {
        Button(action: action) { ActionLabel(title, kind: kind, fill: true) }
            .buttonStyle(.amuxControl)
            .disabled(!enabled)
            .identified(identifier, label: title, enabled: enabled)
    }
}

/// "Also pair it with winvm", on or off, over the button that says yes;
/// nothing where there are no others to pair it with.
private struct OthersTick: View {
    @Environment(\.design) private var design
    let names: [String]
    @Binding var on: Bool

    var body: some View {
        if !names.isEmpty {
            let offer = OthersWords.pair.offer(names)
            Toggle(isOn: $on) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(offer)
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                    Text(OthersWords.when(names))
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                }
                .fixedSize(horizontal: false, vertical: true)
            }
            .tint(design.accent.color)
            .oneSwitch("\(offer), \(OthersWords.when(names))", isOn: $on)
            .padding(.horizontal, 4)
            .padding(.bottom, 4)
            .identified("pair.others", value: on ? "on" : "off")
        }
    }
}
