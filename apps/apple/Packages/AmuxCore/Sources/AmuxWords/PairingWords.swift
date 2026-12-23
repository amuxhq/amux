import AmuxValues
import Foundation

/// Where a pairing this person started stands.
public enum PairingPhase: Equatable, Sendable {
    /// Reaching the device.
    case connecting
    /// The person's turn. Both screens show `digits`; a scanned code
    /// already proved the device, so it has none.
    /// `others` are the person's devices that can pair with it too.
    case comparing(PairingDevice, digits: String?, others: PairOthers)
    /// They said yes, and the other device's person has not yet.
    case waiting(PairingDevice, digits: String?)
    case paired(PairingDevice)
    case ended(PairEnd)
}

/// What a person can have done for their other devices as they pair or
/// unpair one: the offer, and the line once they took it up. None of the
/// words is for no names.
public enum OthersWords {
    /// Pair it with them too.
    case pair
    /// Have them forget it too.
    case unpair

    /// "Also pair it with iPhone and winvm".
    public func offer(_ names: [String]) -> String {
        let names = Self.listed(names)
        return switch self {
        case .pair: String(localized: "Also pair it with \(names)")
        case .unpair: String(localized: "Unpair it from \(names) too")
        }
    }

    /// When it happens: each is told once it is connected, which may be now
    /// or days away.
    public static func when(_ names: [String]) -> String {
        names.count == 1
            ? String(localized: "When \(listed(names)) is next on") : String(localized: "Each when it’s next on")
    }

    /// "iPhone and winvm will pair with it when they’re next on."
    public func will(_ names: [String]) -> String {
        let listed = Self.listed(names)
        return switch (self, names.count) {
        case (.pair, 1): String(localized: "\(listed) will pair with it when it’s next on.")
        case (.pair, _): String(localized: "\(listed) will pair with it when they’re next on.")
        case (.unpair, 1): String(localized: "\(listed) will unpair it too when it’s next on.")
        case (.unpair, _): String(localized: "\(listed) will unpair it too when they’re next on.")
        }
    }

    private static func listed(_ names: [String]) -> String {
        names.map(PlaceNames.host).formatted(.list(type: .and))
    }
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

    /// "Paired with studio", and who else will pair with it.
    public static func paired(_ device: String, will others: [String]) -> String {
        let paired = String(localized: "Paired with \(device)")
        return others.isEmpty ? paired : "\(paired). \(OthersWords.pair.will(others))"
    }

    /// What is suggested of a device just paired whose name another has.
    public static func nameTaken(_ device: String) -> String {
        String(
            localized: "You have another device called \(device). Renaming one, in its settings, tells them apart.")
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
