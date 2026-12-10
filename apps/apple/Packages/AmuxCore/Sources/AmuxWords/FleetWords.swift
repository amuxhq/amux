import AmuxPush
import AmuxValues
import Foundation

/// What a fleet row says under its name: the words for the runtime's
/// second line, as every client says them.
public enum FleetWords {
    /// Nil when there is nothing to say (starting, or nothing known yet),
    /// and for what the row's state word already says: that its host is
    /// away, or that it exited with no cause.
    public static func secondLine(_ line: SecondLine, provider: String, now: Date) -> String? {
        switch line {
        case .said(let said): PushWords.body(said, provider: provider, now: now)
        case .step(let step): ChatWords.firstLine(step.words)
        case .lastSaid(let said): said.isEmpty ? nil : said
        case .exited(.failed(let cause)): ChatWords.exited(.failed(cause))
        case .hostRevoked: String(localized: "Unpaired by its device · pair again to reach it")
        case .exited(.finished), .exited(.ended), .blank: nil
        }
    }
}
