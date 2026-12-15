package sh.amux.android

import android.app.Activity
import android.content.Context
import com.android.billingclient.api.AcknowledgePurchaseParams
import com.android.billingclient.api.BillingClient
import com.android.billingclient.api.BillingClient.BillingResponseCode
import com.android.billingclient.api.BillingClientStateListener
import com.android.billingclient.api.BillingFlowParams
import com.android.billingclient.api.BillingResult
import com.android.billingclient.api.PendingPurchasesParams
import com.android.billingclient.api.ProductDetails
import com.android.billingclient.api.Purchase
import com.android.billingclient.api.PurchasesUpdatedListener
import com.android.billingclient.api.QueryProductDetailsParams
import com.android.billingclient.api.QueryPurchasesParams
import com.android.billingclient.api.acknowledgePurchase
import com.android.billingclient.api.queryProductDetails
import com.android.billingclient.api.queryPurchasesAsync
import kotlin.coroutines.resume
import kotlin.math.roundToInt
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import sh.amux.appcore.Seller
import sh.amux.appcore.SignedPurchase
import sh.amux.appcore.StoreNews
import sh.amux.appcore.StorePlan

/**
 * Google Play's side of buying Pro, as the phone's core asks for it: what
 * Play sells, its own sheet to buy in, what this Play account already
 * bought, and finishing a purchase once the account service has it.
 *
 * A purchase is never finished here of its own accord: one Play has
 * acknowledged is one it stops offering, so it waits until the core says
 * the service took it.
 *
 * Everything runs on the main thread, where Play calls back and its sheet
 * must be raised.
 */
class PhoneStore(
    context: Context,
    /** The activity Play's sheet goes over; none while the app is put away. */
    private val activity: () -> Activity?,
    private val tell: (StoreNews) -> Unit,
) : PurchasesUpdatedListener {
    private class Priced(val details: ProductDetails, val offerToken: String)

    /** A refusal of the store's, in its words; closed when it sells nothing here at all. */
    private class Refused(val words: String, val closed: Boolean = false) : Exception(words)

    private val scope = MainScope()
    private val connecting = Mutex()
    private val client: BillingClient = BillingClient.newBuilder(context.applicationContext)
        .setListener(this)
        .enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().enablePrepaidPlans().build())
        .enableAutoServiceReconnection()
        .build()

    /** What each product is sold as, from Play's last prices. */
    private var priced: Map<String, Priced> = emptyMap()

    /** Each purchase's token by its id, which is how the core names it to finish. */
    private val tokens = mutableMapOf<String, String>()

    /** Play's answer to the sheet that is up. */
    private var sheet: CompletableDeferred<Pair<BillingResult, List<Purchase>>>? = null

    fun plans() = answer { StoreNews.Plans(prices()) }

    fun buy(product: String) = answer { bought(product) }

    fun restore() = answer { restored() }

    fun finish(id: String) {
        val token = tokens[id] ?: return
        scope.launch {
            // Play acknowledges it too once the account service checks the
            // token with it, so one not acknowledged here is not lost.
            runCatching {
                connect()
                client.acknowledgePurchase(AcknowledgePurchaseParams.newBuilder().setPurchaseToken(token).build())
            }
        }
    }

    /**
     * Purchases Play still holds unfinished, as from a run that ended
     * before the account service had them. Play being out of reach as the
     * app starts is nothing to tell: the next start asks again.
     */
    fun unfinished() {
        scope.launch {
            runCatching { connect(); purchases() }.getOrNull()
                ?.filter { it.purchaseState == Purchase.PurchaseState.PURCHASED && !it.isAcknowledged }
                ?.forEach { purchase -> signed(purchase)?.let { tell(StoreNews.Bought(it)) } }
        }
    }

    override fun onPurchasesUpdated(result: BillingResult, purchases: MutableList<Purchase>?) {
        val waiting = sheet
        sheet = null
        if (waiting != null) {
            waiting.complete(result to purchases.orEmpty())
            return
        }
        // With no sheet up, this is a purchase approved later, as by a parent.
        if (result.responseCode != BillingResponseCode.OK) return
        purchases.orEmpty()
            .filter { it.purchaseState == Purchase.PurchaseState.PURCHASED && !it.isAcknowledged }
            .forEach { purchase -> signed(purchase)?.let { tell(StoreNews.Bought(it)) } }
    }

    private fun answer(work: suspend () -> StoreNews) {
        scope.launch {
            val news = try {
                work()
            } catch (refused: Refused) {
                if (refused.closed) StoreNews.Closed(refused.words) else StoreNews.Failed(refused.words)
            }
            tell(news)
        }
    }

    private suspend fun prices(): List<StorePlan> {
        connect()
        val products = PRODUCTS.map {
            QueryProductDetailsParams.Product.newBuilder().setProductId(it).setProductType(BillingClient.ProductType.SUBS).build()
        }
        val result = client.queryProductDetails(QueryProductDetailsParams.newBuilder().setProductList(products).build())
        result.billingResult.refusal()?.let { throw it }
        val details = result.productDetailsList.orEmpty().associateBy { it.productId }
        val next = mutableMapOf<String, Priced>()
        val monthly = details[MONTHLY]?.let { offer(it, MONTHLY_BASE_PLAN, next) }
        val yearly = details[YEARLY]?.let { offer(it, YEARLY_BASE_PLAN, next) }
        priced = next
        return plans(monthly, yearly)
    }

    private suspend fun bought(product: String): StoreNews {
        connect()
        val offer = priced[product] ?: run { prices(); priced[product] }
            ?: throw Refused("That plan is not available on Google Play right now.")
        val activity = activity() ?: throw Refused("Could not open Google Play right now.")
        val params = BillingFlowParams.newBuilder()
            .setProductDetailsParamsList(
                listOf(BillingFlowParams.ProductDetailsParams.newBuilder().setProductDetails(offer.details).setOfferToken(offer.offerToken).build()),
            )
            .build()
        val waiting = CompletableDeferred<Pair<BillingResult, List<Purchase>>>()
        sheet = waiting
        val launched = client.launchBillingFlow(activity, params)
        val (result, purchases) = if (launched.responseCode == BillingResponseCode.OK) {
            waiting.await()
        } else {
            if (sheet === waiting) sheet = null
            launched to emptyList()
        }
        return when (result.responseCode) {
            BillingResponseCode.OK -> {
                val purchase = purchases.firstOrNull { it.products.any(PRODUCTS::contains) } ?: purchases.firstOrNull()
                when (purchase?.purchaseState) {
                    Purchase.PurchaseState.PURCHASED ->
                        signed(purchase)?.let(StoreNews::Bought) ?: throw Refused("Google Play returned an unexpected purchase.")
                    Purchase.PurchaseState.PENDING -> StoreNews.Pending
                    else -> StoreNews.Cancelled
                }
            }
            BillingResponseCode.USER_CANCELED -> StoreNews.Cancelled
            // Bought with this Play account already, as on another phone.
            BillingResponseCode.ITEM_ALREADY_OWNED -> restored()
            else -> throw result.refusal()!!
        }
    }

    private suspend fun restored(): StoreNews {
        connect()
        val purchase = purchases()
            .filter { it.purchaseState == Purchase.PurchaseState.PURCHASED }
            .sortedBy { it.isAcknowledged }
            .firstNotNullOfOrNull(::signed)
        return purchase?.let(StoreNews::Bought) ?: StoreNews.NothingToRestore
    }

    private suspend fun purchases(): List<Purchase> {
        val result = client.queryPurchasesAsync(QueryPurchasesParams.newBuilder().setProductType(BillingClient.ProductType.SUBS).build())
        result.billingResult.refusal()?.let { throw it }
        return result.purchasesList
    }

    private suspend fun connect() {
        connecting.withLock {
            if (client.isReady) return
            val result = suspendCancellableCoroutine { going ->
                client.startConnection(object : BillingClientStateListener {
                    override fun onBillingSetupFinished(result: BillingResult) {
                        if (going.isActive) going.resume(result)
                    }

                    override fun onBillingServiceDisconnected() {
                        if (going.isActive) going.resume(BillingResult.newBuilder().setResponseCode(BillingResponseCode.SERVICE_DISCONNECTED).build())
                    }
                })
            }
            result.refusal()?.let { throw it }
        }
    }

    /** The purchase as the account service checks it, its token kept to finish it by. */
    private fun signed(purchase: Purchase): SignedPurchase? {
        val token = purchase.purchaseToken.trim().takeIf { it.isNotEmpty() } ?: return null
        val product = purchase.products.firstOrNull(PRODUCTS::contains)
            ?: purchase.products.firstOrNull()?.takeIf { it.isNotBlank() }
            ?: return null
        val id = purchase.orderId?.takeIf { it.isNotBlank() } ?: token
        tokens[id] = token
        return SignedPurchase(store = Seller.GOOGLE_PLAY, id = id, product = product, signed = token)
    }

    private fun offer(details: ProductDetails, basePlan: String, into: MutableMap<String, Priced>): PricedOffer? {
        val offers = details.subscriptionOfferDetails.orEmpty().mapNotNull { offer ->
            val phases = offer.pricingPhases.pricingPhaseList
            val recurring = phases.lastOrNull { it.priceAmountMicros > 0L } ?: phases.lastOrNull() ?: return@mapNotNull null
            val intro = phases.firstOrNull()?.takeIf { phases.size > 1 && it.priceAmountMicros < recurring.priceAmountMicros }
            OfferCandidate(
                basePlanId = offer.basePlanId,
                offerId = offer.offerId,
                offerToken = offer.offerToken,
                formattedPrice = recurring.formattedPrice,
                priceAmountMicros = recurring.priceAmountMicros,
                introFormattedPrice = intro?.formattedPrice,
                introPriceAmountMicros = intro?.priceAmountMicros,
            )
        }
        val chosen = chooseOffer(offers, basePlan) ?: return null
        into[details.productId] = Priced(details, chosen.offerToken)
        return PricedOffer(
            productId = details.productId,
            formattedPrice = chosen.formattedPrice,
            priceAmountMicros = chosen.priceAmountMicros,
            introFormattedPrice = chosen.introFormattedPrice,
            introPriceAmountMicros = chosen.introPriceAmountMicros,
        )
    }

    internal data class OfferCandidate(
        val basePlanId: String,
        val offerId: String?,
        val offerToken: String,
        val formattedPrice: String,
        val priceAmountMicros: Long,
        val introFormattedPrice: String? = null,
        val introPriceAmountMicros: Long? = null,
    )

    internal data class PricedOffer(
        val productId: String,
        val formattedPrice: String,
        val priceAmountMicros: Long,
        val introFormattedPrice: String? = null,
        val introPriceAmountMicros: Long? = null,
    )

    internal companion object {
        const val MONTHLY = "amux_pro_monthly"
        const val YEARLY = "amux_pro_yearly"
        val PRODUCTS = listOf(MONTHLY, YEARLY)
        const val MONTHLY_BASE_PLAN = "p1m"
        const val YEARLY_BASE_PLAN = "p1y"

        /**
         * Play lists only the offers this Play account may have, so the
         * cheapest discounted one on the base plan (a first-year price, say)
         * is the one it gets; the plain base plan where none applies.
         */
        fun chooseOffer(offers: List<OfferCandidate>, basePlan: String): OfferCandidate? {
            if (offers.isEmpty()) return null
            val candidates = offers.filter { it.basePlanId == basePlan }.ifEmpty { offers }
            return candidates.filter { it.offerId != null && it.introPriceAmountMicros != null }.minByOrNull { it.introPriceAmountMicros!! }
                ?: candidates.firstOrNull { it.offerId == null }
                ?: candidates.first()
        }

        fun plans(monthly: PricedOffer?, yearly: PricedOffer?): List<StorePlan> {
            val yearlySaving = when {
                yearly?.introFormattedPrice != null ->
                    if (yearly.introPriceAmountMicros == 0L) "Free trial included" else "First year ${yearly.introFormattedPrice}"
                monthly != null && yearly != null && monthly.priceAmountMicros > 0L -> {
                    val twelveMonths = monthly.priceAmountMicros * 12.0
                    val percent = ((twelveMonths - yearly.priceAmountMicros) / twelveMonths * 100.0).roundToInt()
                    if (percent >= 1) "Save $percent%" else null
                }
                else -> null
            }
            val monthlySaving = monthly?.introFormattedPrice?.let { intro ->
                if (monthly.introPriceAmountMicros == 0L) "Free trial included" else "First month $intro"
            }
            return listOfNotNull(
                monthly?.let { StorePlan(product = it.productId, yearly = false, price = it.formattedPrice, saving = monthlySaving) },
                yearly?.let { StorePlan(product = it.productId, yearly = true, price = it.formattedPrice, saving = yearlySaving) },
            )
        }

        /** Why Play would not, in words for the person; none where it did. */
        private fun BillingResult.refusal(): Refused? = when (responseCode) {
            BillingResponseCode.OK -> null
            BillingResponseCode.BILLING_UNAVAILABLE, BillingResponseCode.FEATURE_NOT_SUPPORTED ->
                Refused("Google Play Billing is not available on this device. Manage your plan at amux.sh.", closed = true)
            BillingResponseCode.SERVICE_UNAVAILABLE, BillingResponseCode.SERVICE_DISCONNECTED, BillingResponseCode.NETWORK_ERROR ->
                Refused("Could not reach Google Play right now. Check your connection and try again.")
            else -> Refused(
                debugMessage.trim().takeIf { it.isNotEmpty() }?.let { "Google Play could not complete that request: $it" }
                    ?: "Google Play could not complete that request. Try again in a moment.",
            )
        }
    }
}
