package sh.amux.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.amux.appcore.StorePlan

class PhoneStoreTest {
    private val base = PhoneStore.OfferCandidate(
        basePlanId = "p1y",
        offerId = null,
        offerToken = "tok-base",
        formattedPrice = "$99.99",
        priceAmountMicros = 99_990_000L,
    )

    @Test
    fun anOfferOnTheBasePlanIsChosenAndItsCheapestFirstYearPriceWins() {
        val legacy = PhoneStore.OfferCandidate(
            basePlanId = "legacy",
            offerId = "old-promo",
            offerToken = "tok-legacy",
            formattedPrice = "$99.99",
            priceAmountMicros = 99_990_000L,
            introFormattedPrice = "$69.99",
            introPriceAmountMicros = 69_990_000L,
        )
        assertEquals("tok-base", PhoneStore.chooseOffer(listOf(base, legacy), "p1y")?.offerToken)

        val intro = base.copy(offerId = "intro-annual", offerToken = "tok-intro", introFormattedPrice = "$79.99", introPriceAmountMicros = 79_990_000L)
        assertEquals("tok-intro", PhoneStore.chooseOffer(listOf(base, legacy, intro), "p1y")?.offerToken)
    }

    @Test
    fun plansAreMonthlyThenYearlyWithWhatTheYearSaves() {
        val monthly = PhoneStore.PricedOffer(PhoneStore.MONTHLY, "$9.99", 9_990_000L)
        val yearly = PhoneStore.PricedOffer(PhoneStore.YEARLY, "$99.99", 99_990_000L)
        assertEquals(
            listOf(
                StorePlan(product = PhoneStore.MONTHLY, yearly = false, price = "$9.99", saving = null),
                StorePlan(product = PhoneStore.YEARLY, yearly = true, price = "$99.99", saving = "Save 17%"),
            ),
            PhoneStore.plans(monthly, yearly),
        )

        val firstYear = yearly.copy(introFormattedPrice = "$79.99", introPriceAmountMicros = 79_990_000L)
        assertEquals("First year $79.99", PhoneStore.plans(monthly, firstYear).last().saving)

        val dearer = PhoneStore.PricedOffer(PhoneStore.YEARLY, "$120.00", 120_000_000L)
        assertNull(PhoneStore.plans(PhoneStore.PricedOffer(PhoneStore.MONTHLY, "$10.00", 10_000_000L), dearer).last().saving)
    }
}
