package sh.amux.words

/**
 * The names the cards above the fleet are put away by, readable on purpose:
 * a person (or a report) can tell what was dismissed. The Apple clients build
 * the same names (`CalloutKey.swift`).
 *
 * Two kinds. An offer (pair with a device, get notified, subscribe) put away
 * stays away for that subject. A status (the relay in trouble, a device out
 * of reach) put away stays away only while it lasts: once the condition is
 * seen to end the name is forgotten, so the card comes back if the condition
 * does. Its card going is not enough: every card is missing from the first
 * frame of a launch, before anything is known.
 */
object CalloutKey {
    fun pairOffer(device: String): String = "pair-offer:$device"
    const val NOTIFICATIONS_OFFER: String = "notifications-offer"
    fun subscribeOffer(device: String): String = "subscribe-offer:$device"
    fun relayTrouble(words: String): String = "relay-trouble:$words"
    fun unreachable(device: String): String = "unreachable:$device"

    /** Whether [key] names a status, forgotten once its condition ends. */
    fun isStatus(key: String): Boolean = key.startsWith("relay-trouble:") || key.startsWith("unreachable:")

    /**
     * The statuses put away whose conditions held a moment ago ([was]) and
     * no longer do ([now]), to forget.
     */
    fun ended(dismissed: Set<String>, was: Set<String>, now: Set<String>): Set<String> =
        dismissed.filterTo(mutableSetOf()) { isStatus(it) && it in was && it !in now }
}
