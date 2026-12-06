import Foundation

/// The names the cards above the fleet are put away by, readable on
/// purpose: a person (or a report) can tell what was dismissed. Android
/// builds the same names (`CalloutKey.kt`).
///
/// Two kinds. An offer (pair with a device, get notified, subscribe) put
/// away stays away for that subject. A status (the relay in trouble, a
/// device out of reach) put away stays away only while it lasts: once the
/// condition is seen to end the name is forgotten, so the card comes back
/// if the condition does. Its card going is not enough: a card waits out
/// its patience, hides while the app is away, and every card is missing
/// from the first frame of a launch, before anything is known.
public enum CalloutKey {
    public static func pairOffer(_ device: String) -> String { "pair-offer:\(device)" }
    public static let notificationsOffer = "notifications-offer"
    public static func subscribeOffer(_ device: String) -> String { "subscribe-offer:\(device)" }
    public static func relayTrouble(_ words: String) -> String { "relay-trouble:\(words)" }
    public static func unreachable(_ device: String) -> String { "unreachable:\(device)" }

    /// Whether `key` names a status, forgotten once its condition ends.
    public static func isStatus(_ key: String) -> Bool {
        key.hasPrefix("relay-trouble:") || key.hasPrefix("unreachable:")
    }

    /// The statuses put away whose conditions held a moment ago (`was`)
    /// and no longer do (`now`), to forget.
    public static func ended(_ dismissed: Set<String>, was: Set<String>, now: Set<String>) -> Set<String> {
        dismissed.filter { isStatus($0) && was.contains($0) && !now.contains($0) }
    }
}
