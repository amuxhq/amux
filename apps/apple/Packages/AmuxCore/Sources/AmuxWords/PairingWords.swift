import AmuxValues
import Foundation

/// Where a pairing this person started stands.
public enum PairingPhase: Equatable, Sendable {
    /// Reaching the device.
    case connecting
    /// The person's turn. Both screens show `digits`; a scanned code
    /// already proved the device, so it has none.
    case comparing(PairingDevice, digits: String?)
    /// They said yes, and the other device's person has not yet.
    case waiting(PairingDevice, digits: String?)
    case paired(PairingDevice)
    case ended(PairEnd)
}

/// What pairing says, the same on the phone and the Mac.
public enum PairingWords {
    /// Why a pairing this device started came to nothing.
    ///
    /// A person who said not now and one who ignores this device read the
    /// same, so being ignored is never given away.
    public static func ended(_ end: PairEnd, with device: String) -> String {
        switch end {
        case .saidNo: String(localized: "\(device) said no.")
        case .busy: String(localized: "\(device) is pairing with another device. Try again in a minute.")
        case .unanswered: String(localized: "Nobody answered on \(device).")
        case .unreachable:
            String(localized: "\(device) isn’t answering. It may be asleep, or amux isn’t running there.")
        case .tooOld: String(localized: "Update amux on \(device) to pair.")
        case .needsPro:
            String(localized: "Only a relayed connection reaches \(device), and relayed connections need Pro.")
        case .alreadyPaired(let words): words
        case .codeUsed: String(localized: "That code no longer works. Show a new one on \(device).")
        case .thisDevice: String(localized: "That code is this device’s own.")
        case .withdrawn: String(localized: "The request was withdrawn.")
        case .failed(let words):
            words.isEmpty
                ? String(localized: "Pairing with \(device) didn’t work.")
                : String(localized: "Pairing with \(device) didn’t work: \(words).")
        }
    }

    /// Asking the same device again can come out differently.
    public static func worthAnother(_ end: PairEnd) -> Bool {
        switch end {
        case .saidNo, .busy, .unanswered, .unreachable, .withdrawn, .failed: true
        case .tooOld, .needsPro, .alreadyPaired, .codeUsed, .thisDevice: false
        }
    }

    /// Where nobody named the device yet.
    public static var someDevice: String { String(localized: "the device") }

    /// A number as a screen reader says it: digit by digit, not as hundreds
    /// of thousands.
    public static func spoken(_ digits: String) -> String {
        digits.filter(\.isNumber).map(String.init).joined(separator: " ")
    }
}
