package sh.amux.words

/**
 * The names the cards above the fleet are put away by, readable on purpose:
 * a person (or a report) can tell what was dismissed. The Apple clients build
 * the same names (`CalloutKey.swift`).
 *
 * Two kinds. An offer (pair with a device, get notified, subscribe) put away
 * stays away for that subject. A status (the relay in trouble, a device out
 * of reach) put away stays away only while it lasts: once its card is gone
 * the name is forgotten, so the card comes back if the condition does.
 */
object CalloutKey {
    fun pairOffer(device: String): String = "pair-offer:$device"
    const val NOTIFICATIONS_OFFER: String = "notifications-offer"
    fun subscribeOffer(device: String): String = "subscribe-offer:$device"
    fun relayTrouble(words: String): String = "relay-trouble:$words"
    fun unreachable(device: String): String = "unreachable:$device"

    /** Whether [key] names a status, forgotten once its card is gone. */
    fun isStatus(key: String): Boolean = key.startsWith("relay-trouble:") || key.startsWith("unreachable:")

    /** The statuses put away whose cards are gone, to forget. */
    fun cleared(dismissed: Set<String>, showing: Set<String>): Set<String> =
        dismissed.filterTo(mutableSetOf()) { isStatus(it) && it !in showing }
}
