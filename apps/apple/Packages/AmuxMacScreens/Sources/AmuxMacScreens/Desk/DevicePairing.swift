import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// The ways to add a device: a code for a phone to scan, and the machines
/// SSH reaches.
struct AddDevicePage: View {
    let devices: DevicesView

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                Text("Add a device").font(.ui(.heading, weight: .semibold))
                Titled("Your phone") { phone }
                SshGroup(machines: devices.ssh)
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
    }

    @ViewBuilder private var phone: some View {
        if let code = devices.code {
            CodeOnShow(code: code, size: 150).padding(16)
        } else {
            HStack(spacing: 12) {
                DeviceTile(icon: .phone)
                VStack(alignment: .leading, spacing: 2) {
                    Text("iPhone or Android").font(.ui(.row, weight: .medium))
                    Text("Gets the app, then pairs").font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
                Spacer(minLength: 12)
                ActButton("Show QR Code", devices.showCode).buttonStyle(PillButtonStyle())
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
        }
    }
}

/// A code another device scans to pair, and what scanning it does.
struct CodeOnShow: View {
    let code: CodeView
    let size: CGFloat
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(alignment: .center, spacing: 24) {
            PairingCode(link: code.link, joining: code.joining != nil, size: size)
            VStack(alignment: .leading, spacing: 4) {
                if let paired = code.paired {
                    Text(PairingWords.paired(PlaceNames.host(paired), will: [])).font(.ui(.row, weight: .medium))
                } else if let joining = code.joining {
                    WaitingWords("\(PlaceNames.host(joining)) is pairing")
                } else {
                    Text("Scan with the phone’s camera").font(.ui(.row, weight: .medium))
                    Text("It gets amux if the phone doesn’t have it. If it does, they pair.")
                        .foregroundStyle(Palette.textSecondary)
                    OthersChoice(others: code.others).padding(.top, 10)
                }
                ActButton(code.paired == nil ? "Hide Code" : "Done", code.close)
                    .buttonStyle(PillButtonStyle(small: true))
                    .padding(.top, 10)
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: 260, alignment: .leading)
        }
        // The code works only while it can be seen.
        .onDisappear { desk.press(code.close) }
    }
}

/// "Also pair it with winvm", ticked as the core has it.
struct OthersChoice: View {
    let others: Others
    @Environment(\.desk) private var desk

    var body: some View {
        OthersTick(names: others.names, on: desk.flip(others.on, on: others.turnOn, off: others.turnOff))
    }
}

/// A pairing on screen, from reaching the device to how it ended.
struct PairingStagePage: View {
    let pairing: PairingView

    var body: some View {
        let name = PlaceNames.host(pairing.name)
        switch pairing.stage {
        case .asked(let ask):
            AskedPage(ask: ask)
        case let stage:
            PairingPage(icon: HostWords.symbol(pairing.platform)) {
                switch stage {
                case .asking, .asked:
                    PairingTitle("Connecting to \(name)")
                    WaitingWords("Getting a number to compare")
                    cancel(pairing.putAway)
                case .compare(let number, let others, let yes, let no):
                    PairingTitle("Pairing with \(name)")
                    if let number { PairingNumber(digits: number) }
                    PairingQuestion("Does \(name) show the same number?\nConfirm on both.")
                    OthersChoice(others: others)
                    HStack(spacing: 8) {
                        ActButton("They Match", yes).buttonStyle(PillButtonStyle(prominent: true))
                        cancel(no)
                    }
                    nothingThere(name)
                case .waiting(let number):
                    PairingTitle("Pairing with \(name)")
                    // Still up for the person at the other device to compare.
                    if let number { PairingNumber(digits: number) }
                    WaitingWords("Waiting for \(name)")
                    cancel(pairing.putAway)
                    nothingThere(name)
                case .paired:
                    PairingTitle(PairingWords.paired(name, will: []))
                    ActButton("Done", pairing.putAway)
                        .buttonStyle(PillButtonStyle(prominent: true))
                        .keyboardShortcut(.defaultAction)
                case .ended(let why, let tryAgain, let getPro, let addOverSsh):
                    Text(PairingWords.ended(why, with: name))
                        .font(.ui(.title))
                        .multilineTextAlignment(.center)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: 380)
                    HStack(spacing: 8) {
                        ActButton("Get Pro", getPro).buttonStyle(PillButtonStyle(prominent: true))
                        ActButton("Try Again", tryAgain).buttonStyle(PillButtonStyle(prominent: true))
                        ActButton("Add over SSH", addOverSsh).buttonStyle(PillButtonStyle())
                        ActButton("Back", pairing.putAway)
                            .buttonStyle(PillButtonStyle())
                            .keyboardShortcut(.cancelAction)
                    }
                }
            }
        }
    }

    private func cancel(_ offer: Offer) -> some View {
        ActButton("Cancel", offer).buttonStyle(PillButtonStyle()).keyboardShortcut(.cancelAction)
    }

    private func nothingThere(_ name: String) -> some View {
        Text("Nothing on \(name)? Open amux there.")
            .font(.ui(.meta))
            .foregroundStyle(Palette.textTertiary)
    }
}

/// A device asking this profile, opened from the list: the same question as
/// the card there, asked as a pairing started here asks it.
struct AskedPage: View {
    let ask: AskView

    var body: some View {
        let name = PlaceNames.host(ask.name)
        PairingPage(icon: HostWords.symbol(ask.platform)) {
            PairingTitle(AskWords.wants(name))
            PairingNumber(digits: ask.number)
            PairingQuestion("Does \(name) show the same number?\nConfirm on both.")
            if ask.waiting {
                WaitingWords("Waiting for \(name)")
            } else {
                OthersChoice(others: ask.others)
                HStack(spacing: 8) {
                    ActButton("They Match", ask.yes).buttonStyle(PillButtonStyle(prominent: true))
                    ActButton("Not Now", ask.no).buttonStyle(PillButtonStyle())
                }
            }
        }
    }
}

/// A device asking to pair, at the top of the device list whatever is open
/// beside it.
struct PairingAskCard: View {
    let ask: AskView
    @Environment(\.desk) private var desk

    var body: some View {
        let name = PlaceNames.host(ask.name)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Icon(HostWords.symbol(ask.platform), size: 16)
                Text(AskWords.wants(name)).font(.ui(.row, weight: .semibold)).lineLimit(2)
            }
            PairingNumber(digits: ask.number, size: .heading)
            VStack(alignment: .leading, spacing: 4) {
                if let profile = ask.otherProfile { Text(AskWords.asks(profile)).fontWeight(.medium) }
                Text(
                    "Pair only if you just started this on \(name) and it shows this number. It can then run agents here as you.")
                .foregroundStyle(Palette.textSecondary)
            }
            .font(.ui(.meta))
            .fixedSize(horizontal: false, vertical: true)
            if ask.waiting {
                WaitingWords("Waiting for \(name)")
            } else {
                OthersChoice(others: ask.others)
                HStack(spacing: 6) {
                    ActButton("They Match", ask.yes).buttonStyle(PillButtonStyle(prominent: true, small: true))
                    ActButton("Not Now", ask.no).buttonStyle(PillButtonStyle(small: true))
                    Spacer(minLength: 0)
                    if ask.ignore.shown {
                        InlineLink("Ignore") { desk.press(ask.ignore) }
                            .font(.ui(.meta))
                            .disabled(ask.ignore.ready == nil)
                            .whyNot(ask.ignore.why)
                    }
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

/// A yes to a device's ask that did not pair, said where the ask was until
/// it is put away.
struct AskFailedLine: View {
    let failed: AskFailed
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(.triangleAlert, size: 12).foregroundStyle(Palette.failure)
            Text(PairingWords.ended(failed.why, with: PlaceNames.host(failed.name)))
                .foregroundStyle(Palette.textSecondary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if failed.putAway.shown {
                BarButton(symbol: .x, help: "Dismiss", size: 12, disabled: failed.putAway.ready == nil) {
                    desk.press(failed.putAway)
                }
                .whyNot(failed.putAway.why)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
            }
        }
        .font(.ui(.meta))
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
    }
}
