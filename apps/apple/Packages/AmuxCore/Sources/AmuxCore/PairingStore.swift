import AmuxValues
import AmuxWords
import Foundation
import Observation

/// One pairing this person started, by pressing Pair on a device or opening
/// the link its code holds, until the two devices trust each other.
///
/// Both devices show one number, and each person says the two match. The
/// daemon runs the exchange and stores the trust; this holds where it stands
/// and the person's one answer. Leaving it withdraws the ask.
@MainActor
@Observable
public final class PairingStore {
    /// Nil when nothing is being paired.
    public private(set) var phase: PairingPhase?
    public private(set) var target: PairTarget?
    /// The person's other devices they said to pair it with too, by name.
    public private(set) var introducing: [String] = []
    /// The device as this app knew it when it asked, until the device says
    /// its own name.
    @ObservationIgnored private var asked: String?
    @ObservationIgnored private var token: [UInt8] = []

    public init() {}

    /// What to call the device.
    public var name: String? {
        switch phase {
        case .comparing(let device, _, _), .waiting(let device, _), .paired(let device): device.name
        default: asked
        }
    }

    /// The pairing was opened by a code rather than by pressing Pair.
    public var scanned: Bool {
        if case .link = target { true } else { false }
    }

    public func ask(_ target: PairTarget, named name: String?) {
        self.target = target
        asked = name.flatMap { $0.isEmpty ? nil : $0 }
        token = []
        introducing = []
        phase = .connecting
    }

    /// Where the daemon says the pairing stands.
    public func moved(_ progress: PairProgress) {
        guard phase != nil else { return }
        switch progress {
        case .connecting:
            // Where every ask starts already.
            break
        case .compare(let token, let device, let digits, let others):
            self.token = token
            asked = device.name
            phase = .comparing(device, digits: digits, others: others)
        case .paired(let device):
            phase = .paired(device)
        case .ended(let end):
            phase = .ended(end)
        }
    }

    /// The person said yes, with `introduce` to pairing it with their other
    /// devices too: the token that answers the ask, once.
    public func agree(introduce: Bool) -> [UInt8]? {
        guard case .comparing(let device, let digits, let others) = phase else { return nil }
        introducing = introduce ? others.names : []
        phase = .waiting(device, digits: digits)
        return token
    }

    public func leave() {
        phase = nil
        target = nil
        asked = nil
        token = []
        introducing = []
    }
}
