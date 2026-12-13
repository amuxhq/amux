package sh.amux.core.runtime

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.uiview.ActivityRange
import sh.amux.uiview.ActivitySummary
import sh.amux.uiview.ActivityView
import sh.amux.uiview.ResetRedeemed
import sh.amux.uiview.UsageView
import sh.amux.uiview.UsedView
import sh.amux.wire.ByteKey

private val nothing = ActivitySummary(
    used = UsedView(tokens = 0uL, outputTokens = 0uL, unpriced = false, workMs = 0uL),
    bars = emptyList(), providers = emptyList(), models = emptyList(), repositories = emptyList(), agents = emptyList(),
)

@OptIn(ExperimentalCoroutinesApi::class)
class UsageStoreTest {
    private class Devices : UsageSource {
        var view = UsageView(nearest = null, accounts = emptyList(), activityMark = 1uL)
        val asked = mutableListOf<ActivityRange>()
        var refreshed = 0
        val redeemed = mutableListOf<String>()
        var redeeming: CompletableDeferred<Unit>? = null

        override fun usage() = view

        override suspend fun activity(range: ActivityRange, zone: String): Result<ActivityView> {
            asked += range
            return Result.success(
                ActivityView(range = range, all = nothing, accounts = emptyList(), devices = 1u, missing = emptyList()),
            )
        }

        override suspend fun refreshLimits(): Result<Unit> {
            refreshed += 1
            return Result.success(Unit)
        }

        override suspend fun redeemReset(account: ByteKey, credit: String): Result<ResetRedeemed> {
            redeemed += credit
            redeeming?.await()
            return Result.success(ResetRedeemed.RESET)
        }
    }

    private val codex = ByteKey(byteArrayOf(2))

    private fun TestScope.store(devices: Devices) =
        UsageStore(backgroundScope, clock = { 0L }, zone = { "UTC" }).apply { attach(devices) }

    @Test
    fun theLimitsAskNothingOfAnyoneUntilAPageIsOpen() = runTest {
        val devices = Devices()
        val store = store(devices)
        store.read()
        runCurrent()
        assertEquals(devices.view, store.state.value.usage)
        assertTrue(devices.asked.isEmpty())

        store.opened()
        runCurrent()
        assertEquals(listOf(ActivityRange.WEEK), devices.asked)
        assertEquals(1, devices.refreshed)
        assertEquals(ActivityRange.WEEK, store.state.value.activity?.range)
    }

    @Test
    fun anOpenPageAsksAgainWhenADeviceSaysItsTotalsMoved() = runTest {
        val devices = Devices()
        val store = store(devices)
        store.opened()
        runCurrent()
        store.read()
        runCurrent()
        assertEquals("nothing moved", 1, devices.asked.size)

        devices.view = devices.view.copy(activityMark = 2uL)
        store.read()
        runCurrent()
        assertEquals(2, devices.asked.size)

        store.closed()
        devices.view = devices.view.copy(activityMark = 3uL)
        store.read()
        runCurrent()
        assertEquals("no page shows it", 2, devices.asked.size)
    }

    @Test
    fun aRangeAnsweredBeforeShowsWhileItIsAskedAgain() = runTest {
        val devices = Devices()
        val store = store(devices)
        store.opened()
        runCurrent()
        store.choose(ActivityRange.TODAY)
        assertNull(store.state.value.activity)
        runCurrent()
        store.choose(ActivityRange.WEEK)
        assertEquals(ActivityRange.WEEK, store.state.value.activity?.range)
        runCurrent()
        assertEquals(listOf(ActivityRange.WEEK, ActivityRange.TODAY, ActivityRange.WEEK), devices.asked)
    }

    @Test
    fun oneResetIsRedeemedAtATime() = runTest {
        val devices = Devices().apply { redeeming = CompletableDeferred() }
        val store = store(devices)
        var first: Result<ResetRedeemed>? = null
        backgroundScope.launch { first = store.redeem(codex, "first") }
        runCurrent()
        assertTrue(store.state.value.redeeming)
        assertTrue(store.redeem(codex, "first").isFailure)
        assertEquals(listOf("first"), devices.redeemed)

        devices.redeeming?.complete(Unit)
        runCurrent()
        assertEquals(ResetRedeemed.RESET, first?.getOrNull())
        assertFalse(store.state.value.redeeming)
    }
}
