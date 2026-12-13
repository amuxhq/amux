package sh.amux.core.runtime

import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.appvalues.ActAnswer
import sh.amux.appvalues.ActResult
import sh.amux.appvalues.BridgeException
import sh.amux.appvalues.StartConfig
import sh.amux.appvalues.Stepped

class CoreLoopTest {
    private val dummyConfig = StartConfig(
        dataDir = "/tmp/amux-coreloop-test",
        deviceName = "CoreLoop Test",
        lan = false,
        telemetry = false,
        autoReports = false,
    )

    @Test
    fun fatalWatcherWaitErrorReleasesRuntimeAndShutsDownExecutorIdempotently() {
        val stopCalls = AtomicInteger(0)
        val stoppedLatch = CountDownLatch(1)
        val waitRelease = CountDownLatch(1)
        val reportedError = AtomicReference<Throwable?>(null)

        val bridge = object : CoreLoopBridge {
            override fun runtimeStart(config: StartConfig): Any = 42L

            override fun runtimeStop(handle: Any) {
                assertEquals(42L, handle)
                stopCalls.incrementAndGet()
                stoppedLatch.countDown()
            }

            override fun runtimeWaitWake(handle: Any, timeoutMs: Int): Int {
                waitRelease.await(5, TimeUnit.SECONDS)
                throw BridgeException.Message("wake fd failed")
            }

            override fun runtimeInterruptWake(handle: Any) {
                waitRelease.countDown()
            }

            override fun runtimeStep(handle: Any): Stepped? = null
        }

        val loop = CoreLoop(
            onError = { err -> reportedError.compareAndSet(null, err) },
            bridge = bridge,
        )
        assertEquals(42L, loop.start(dummyConfig))
        assertTrue(loop.isRunning())

        val pendingAct = loop.submitAct { 99uL }

        waitRelease.countDown()
        assertTrue("fatal watcher exit must release native runtime", stoppedLatch.await(5, TimeUnit.SECONDS))
        loop.awaitWatcherExit(5_000L)

        val answer = pendingAct.get(5, TimeUnit.SECONDS)
        assertEquals(CoreLoop.STOPPED_RESULT, answer)
        assertTrue(reportedError.get() is BridgeException)
        assertNull(loop.handle)
        assertFalse(loop.isRunning())
        assertTrue("executor must shut down on fatal watcher exit", loop.isExecutorShutdown)
        assertEquals(1, stopCalls.get())

        // Subsequent stop() must be a clean idempotent no-op without double-stopping.
        loop.stop()
        assertEquals(1, stopCalls.get())
        assertNull(loop.handle)
        assertFalse(loop.isRunning())
    }

    @Test
    fun fatalStepBridgeExceptionReleasesRuntimeAndShutsDownExecutor() {
        val stopCalls = AtomicInteger(0)
        val stoppedLatch = CountDownLatch(1)
        val stepCalls = AtomicInteger(0)
        val wakeCount = AtomicInteger(0)
        val reportedError = AtomicReference<Throwable?>(null)

        val bridge = object : CoreLoopBridge {
            override fun runtimeStart(config: StartConfig): Any = 77L

            override fun runtimeStop(handle: Any) {
                assertEquals(77L, handle)
                stopCalls.incrementAndGet()
                stoppedLatch.countDown()
            }

            override fun runtimeWaitWake(handle: Any, timeoutMs: Int): Int {
                return if (wakeCount.incrementAndGet() == 1) 1 else -1
            }

            override fun runtimeInterruptWake(handle: Any) = Unit

            override fun runtimeStep(handle: Any): Stepped? {
                // Initial step in start() succeeds; watcher-triggered step fails fatally.
                if (stepCalls.incrementAndGet() == 1) {
                    return null
                }
                throw BridgeException.Message("native runtime panicked")
            }
        }

        val stoppedBecause = CompletableFuture<String>()
        val loop = CoreLoop(
            onError = { err -> reportedError.compareAndSet(null, err) },
            onStopped = { reason -> stoppedBecause.complete(reason) },
            bridge = bridge,
        )
        assertEquals(77L, loop.start(dummyConfig))

        assertTrue("fatal step error must release native runtime", stoppedLatch.await(5, TimeUnit.SECONDS))
        assertEquals("native runtime panicked", stoppedBecause.get(5, TimeUnit.SECONDS))
        loop.awaitWatcherExit(5_000L)
        assertTrue(reportedError.get() is BridgeException)
        assertNull(loop.handle)
        assertFalse(loop.isRunning())
        assertTrue(loop.isExecutorShutdown)
        assertEquals(1, stopCalls.get())

        loop.stop()
        assertEquals(1, stopCalls.get())
    }

    @Test
    fun listenerErrorInStepStillAnswersTicketsAndKeepsLoopRunning() {
        val firstWake = CountDownLatch(1)
        val secondWake = CountDownLatch(1)
        val stopRang = CountDownLatch(1)
        val waits = AtomicInteger(0)
        val steps = AtomicInteger(0)
        val errors = mutableListOf<Throwable>()
        val stopped = AtomicReference<String?>(null)

        val bridge = object : CoreLoopBridge {
            override fun runtimeStart(config: StartConfig): Any = 5L
            override fun runtimeStop(handle: Any) = Unit

            override fun runtimeWaitWake(handle: Any, timeoutMs: Int): Int {
                val gate = when (waits.incrementAndGet()) {
                    1 -> firstWake
                    2 -> secondWake
                    else -> stopRang
                }
                assertTrue(gate.await(5, TimeUnit.SECONDS))
                return 1
            }

            override fun runtimeInterruptWake(handle: Any) {
                stopRang.countDown()
            }

            override fun runtimeStep(handle: Any): Stepped? = when (steps.incrementAndGet()) {
                1 -> null
                2 -> Stepped(
                    profiles = emptyList(),
                    fleets = emptyList(),
                    chats = emptyList(),
                    signInOffers = emptyList(),
                    onboarding = emptyList(),
                    asks = emptyList(),
                    pairing = emptyList(),
                    invites = emptyList(),
                    answers = listOf(ActAnswer(ticket = 99uL, result = ActResult.Unit)),
                )
                else -> Stepped(
                    profiles = null,
                    fleets = emptyList(),
                    chats = emptyList(),
                    signInOffers = emptyList(),
                    onboarding = emptyList(),
                    asks = emptyList(),
                    pairing = emptyList(),
                    invites = emptyList(),
                    answers = listOf(ActAnswer(ticket = 100uL, result = ActResult.Text("ok"))),
                )
            }
        }

        val loop = CoreLoop(
            onProfilesMoved = { throw IllegalStateException("listener boom") },
            onError = { synchronized(errors) { errors.add(it) } },
            onStopped = { stopped.set(it) },
            bridge = bridge,
        )
        loop.start(dummyConfig)

        val first = loop.submitAct { 99uL }
        firstWake.countDown()
        assertEquals(ActResult.Unit, first.get(5, TimeUnit.SECONDS))
        assertTrue(loop.isRunning())
        assertTrue(synchronized(errors) { errors.single() } is IllegalStateException)

        val second = loop.submitAct { 100uL }
        secondWake.countDown()
        assertEquals(ActResult.Text("ok"), second.get(5, TimeUnit.SECONDS))

        loop.stop()
        assertFalse(loop.isRunning())
        assertEquals("a stop asked for is not a stop by itself", null, stopped.get())
    }
}
