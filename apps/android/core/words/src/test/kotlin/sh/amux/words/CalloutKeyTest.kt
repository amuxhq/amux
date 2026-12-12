package sh.amux.words

import org.junit.Assert.assertEquals
import org.junit.Test

/** When a put-away card's name is forgotten, so the card can come back. */
class CalloutKeyTest {
    @Test
    fun aStatusIsForgottenOnlyWhenItsConditionEnds() {
        val away = CalloutKey.unreachable("studio")
        val dismissed = setOf(away, CalloutKey.NOTIFICATIONS_OFFER)
        // A launch's first frames know nothing yet: no condition has held,
        // so nothing has ended.
        assertEquals(emptySet<String>(), CalloutKey.ended(dismissed, was = emptySet(), now = emptySet()))
        // Still out of reach, card drawn or not.
        assertEquals(emptySet<String>(), CalloutKey.ended(dismissed, was = setOf(away), now = setOf(away)))
        // Reached again: forgotten, so the card comes back next time.
        assertEquals(setOf(away), CalloutKey.ended(dismissed, was = setOf(away), now = emptySet()))
    }

    @Test
    fun anOfferPutAwayStaysAway() {
        val offer = CalloutKey.subscribeOffer("desk")
        assertEquals(emptySet<String>(), CalloutKey.ended(setOf(offer), was = setOf(offer), now = emptySet()))
    }
}
