package sh.amux.shell

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Coming back from the background, a page can reload a moment before the
 * link to its device has returned, and fail as unreachable. The failure
 * says the page loads again once the device is back, and it does.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class RetryWhenBackTest {
    @Test
    fun aPageTheDeviceCouldNotBeReachedForLoadsOnceItIsBack() = runTest {
        val online = MutableStateFlow(false)
        var failing = true
        var reloads = 0
        val retry = RetryWhenBack(backgroundScope, online, { failing }, { reloads++ })

        retry.unreachable()
        advanceTimeBy(60_000)
        assertEquals("nothing is tried while the device is away", 0, reloads)

        online.value = true
        runCurrent()
        advanceTimeBy(RetryWhenBack.FIRST_MS - 1)
        assertEquals("the first try waits its pause", 0, reloads)
        advanceTimeBy(2)
        assertEquals("then the page loads again", 1, reloads)

        // The listing read the link as up before it was: the try fails too,
        // and the next waits twice as long.
        retry.unreachable()
        runCurrent()
        advanceTimeBy(RetryWhenBack.FIRST_MS * 2 - 1)
        assertEquals(1, reloads)
        advanceTimeBy(2)
        assertEquals(2, reloads)

        // The page loaded: the waits start over, and a page no longer
        // failing is left alone.
        failing = false
        retry.loaded()
        retry.unreachable()
        runCurrent()
        advanceTimeBy(RetryWhenBack.MOST_MS)
        assertEquals(2, reloads)
    }

    @Test
    fun aClosedPageIsNotTriedAgain() = runTest {
        val online = MutableStateFlow(false)
        var reloads = 0
        val retry = RetryWhenBack(backgroundScope, online, { true }, { reloads++ })
        retry.unreachable()
        retry.cancel()
        online.value = true
        advanceTimeBy(RetryWhenBack.MOST_MS * 2)
        assertEquals(0, reloads)
    }
}
