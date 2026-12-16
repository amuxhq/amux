package sh.amux.core.runtime

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class NetworkWatchTest {
    @Test
    fun networkChangeDebouncerTellsDefaultNetworkChangesOncePerBurst() = runTest {
        var notifications = 0
        val debouncer = NetworkChangeDebouncer(scope = this, debounceMs = 250L)
        debouncer.start(network = 100L) { notifications += 1 }

        // Registering repeats the network the watch started on.
        debouncer.available(network = 100L)
        advanceTimeBy(500L)
        assertEquals(0, notifications)

        // A handover (lost, then another network) is told once.
        debouncer.lost(network = 100L)
        advanceTimeBy(50L)
        debouncer.available(network = 200L)
        advanceTimeBy(300L)
        assertEquals(1, notifications)

        // Losing a network that is not the default tells nothing.
        debouncer.lost(network = 100L)
        advanceTimeBy(300L)
        assertEquals(1, notifications)

        // Coming back after none is a change.
        debouncer.lost(network = 200L)
        advanceTimeBy(300L)
        assertEquals(2, notifications)
        debouncer.available(network = 300L)
        advanceTimeBy(300L)
        assertEquals(3, notifications)

        // Nothing is told after a stop, even a burst already waiting.
        debouncer.lost(network = 300L)
        debouncer.stop()
        advanceTimeBy(300L)
        assertEquals(3, notifications)
    }
}
