package sh.amux.core.runtime

import sh.amux.uiview.DevicePlace
import java.nio.file.Files
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeFalse
import org.junit.Test
import sh.amux.appvalues.AccountBinding
import sh.amux.appvalues.ActResult
import sh.amux.appvalues.FleetDelta
import sh.amux.appvalues.Found
import sh.amux.appvalues.ProfileView
import sh.amux.appvalues.StartConfig
import sh.amux.bridge.AmuxRuntime
import sh.amux.bridge.agentNameProblem
import sh.amux.bridge.attachmentLimit
import sh.amux.bridge.version as bridgeVersion
import sh.amux.bridge.newAgentPick
import sh.amux.bridge.pastesAsAttachment
import sh.amux.uiview.NewAgentChoices
import sh.amux.uiview.NewAgentPick
import sh.amux.wire.AgentNameProblem
import sh.amux.wire.ByteKey
import sh.amux.wire.Catalogue
import sh.amux.wire.OfferedModel

class NativeBridgeJvmTest {
    private val isWindows: Boolean =
        System.getProperty("os.name").orEmpty().lowercase().contains("win")

    @Test
    fun versionIncludesDebugTools() {
        val version = bridgeVersion()
        assertTrue("expected non-empty version with +debug-tools, got '$version'", version.endsWith("+debug-tools"))
    }

    @Test
    fun attachmentLimitMatchesWireContract() {
        assertEquals(64uL * 1024uL * 1024uL, attachmentLimit())
    }

    @Test
    fun statelessHelpersMatchRustBridge() {
        assertNull(agentNameProblem("fix-login"))
        assertEquals(AgentNameProblem.EMPTY, agentNameProblem(""))

        assertTrue(pastesAsAttachment("line\n".repeat(8)))
        assertFalse(pastesAsAttachment("two\nlines"))

        val catalogue = Catalogue(
            models = listOf(
                OfferedModel(
                    value = "claude-sonnet",
                    displayName = "Sonnet",
                    description = "Balanced model",
                    efforts = listOf("medium", "high"),
                    resolvedModel = "claude-sonnet-4",
                    defaultEffort = "high",
                    default = false,
                ),
            ),
            commands = emptyList(),
            permissions = emptyList(),
            modes = emptyList(),
            skills = emptyList(),
            newAgent = null,
        )
        val chosen = NewAgentChoices(model = "claude-sonnet", effort = "high")
        val updated = newAgentPick(catalogue = catalogue, chosen = chosen, pick = NewAgentPick.Model(null))
        assertNull(updated.model)
    }

    @Test
    fun embeddedRuntimeCoreLoopAndFleetOpeningRoundTrip() {
        assumeFalse("wake_fd watcher requires Unix", isWindows)
        val tempDir = Files.createTempDirectory("amux-android-jni-test").toFile()
        try {
            val initialProfiles = CompletableFuture<List<ProfileView>>()
            CoreLoop(
                onProfilesMoved = { profiles ->
                    if (!initialProfiles.isDone && profiles.isNotEmpty()) {
                        initialProfiles.complete(profiles)
                    }
                },
            ).use { loop ->
                val config = StartConfig(
                    dataDir = tempDir.absolutePath,
                    deviceName = "Android JVM Test",
                    lan = false,
                    telemetry = false,
                    autoReports = false,
                )
                val runtime = loop.start(config) as AmuxRuntime

                val profiles = initialProfiles.get(10, TimeUnit.SECONDS)
                assertEquals("fresh installation should host one default profile", 1, profiles.size)
                val defaultProfile = profiles.single()
                assertTrue(defaultProfile.id.isNotBlank())
                assertEquals(AccountBinding.UNBOUND, defaultProfile.account.binding)

                val profile = loop.blocking { runtime.openProfile(defaultProfile.id) }
                try {
                    val fleetId = profile.fleetId()
                    assertTrue("expected positive fleet id", fleetId > 0uL)

                    val fleetDelta = profile.fleetOpening()
                    val hosts = fleetDelta.hosts
                    assertNotNull("fleetOpening should include hosts", hosts)
                    assertTrue(
                        "hosts should include local device",
                        hosts!!.any { it.name == "Android JVM Test" },
                    )
                    assertNotNull("fleetOpening should include FleetView", fleetDelta.view)

                    val rosterAnswer = loop.submitAct { profile.roster() }.get(10, TimeUnit.SECONDS)
                    val roster = Bridge.expectRoster(rosterAnswer).getOrThrow()
                    assertEquals("Android JVM Test", roster.identity.name)
                    assertTrue("expected non-empty host id", roster.identity.hostId.isNotEmpty())
                    assertTrue("expected non-empty fingerprint", roster.identity.fingerprint.isNotBlank())
                    assertTrue("fresh profile should have no paired peers", roster.peers.isEmpty())
                } finally {
                    loop.blocking {
                        profile.shutdown()
                        profile.close()
                    }
                }
            }
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun watchFleetReceivesWakeDrivenFleetDelta() {
        assumeFalse("wake_fd watcher requires Unix", isWindows)
        val tempDir = Files.createTempDirectory("amux-android-fleet-delta").toFile()
        try {
            val initialProfiles = CompletableFuture<List<ProfileView>>()
            CoreLoop(
                onProfilesMoved = { profiles ->
                    if (!initialProfiles.isDone && profiles.isNotEmpty()) {
                        initialProfiles.complete(profiles)
                    }
                },
            ).use { loop ->
                val runtime = loop.start(
                    StartConfig(
                        dataDir = tempDir.absolutePath,
                        deviceName = "Fleet Delta Test",
                        lan = false,
                        telemetry = false,
                        autoReports = false,
                    ),
                ) as AmuxRuntime
                val defaultProfile = initialProfiles.get(10, TimeUnit.SECONDS).single()
                val profile = loop.blocking { runtime.openProfile(defaultProfile.id) }
                try {
                    val fleetId = profile.fleetId()
                    profile.fleetOpening()
                    val received = CompletableFuture<FleetDelta>()
                    loop.watchFleet(fleetId) { event ->
                        if (
                            event is FleetEvent.Fleet &&
                            !received.isDone &&
                            event.delta.hosts?.any { it.name == "Desk Mac" && it.place == DevicePlace.READY } == true
                        ) {
                            received.complete(event.delta)
                        }
                    }

                    loop.blocking {
                        runtime.discovered(
                            listOf(
                                Found(
                                    hostId = ByteKey(ByteArray(16) { 7 }),
                                    name = "Desk Mac",
                                    addrs = listOf("127.0.0.1:41999"),
                                    scope = "",
                                    os = "macos",
                                ),
                            ),
                        )
                    }

                    val delta = received.get(10, TimeUnit.SECONDS)
                    val hosts = delta.hosts
                    assertNotNull("wake-driven FleetEvent.Fleet should carry updated hosts", hosts)
                    assertTrue(
                        "discovered host should appear in FleetEvent.Fleet delta",
                        hosts!!.any { it.name == "Desk Mac" && it.place == DevicePlace.READY },
                    )
                } finally {
                    loop.blocking {
                        profile.shutdown()
                        profile.close()
                    }
                }
            }
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun submitActThrowingStartCompletesExceptionallyPromptlyAndPostStopReturnsStopped() {
        assumeFalse("wake_fd watcher requires Unix", isWindows)
        val tempDir = Files.createTempDirectory("amux-android-act-throw").toFile()
        try {
            val loop = CoreLoop()
            loop.use {
                it.start(
                    StartConfig(
                        dataDir = tempDir.absolutePath,
                        deviceName = "Act Throw Test",
                        lan = false,
                        telemetry = false,
                        autoReports = false,
                    ),
                )

                val failing = it.submitAct {
                    throw IllegalStateException("start boom")
                }
                try {
                    failing.get(5, TimeUnit.SECONDS)
                    fail("expected ExecutionException")
                } catch (expected: ExecutionException) {
                    assertTrue(
                        "expected IllegalStateException cause, got ${expected.cause}",
                        expected.cause is IllegalStateException,
                    )
                    assertEquals("start boom", expected.cause?.message)
                }
            }

            val afterStop = loop.submitAct { 42uL }.get(5, TimeUnit.SECONDS)
            assertEquals(CoreLoop.STOPPED_RESULT, afterStop)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun asyncDispatchAppliesDeltaStrictlyBeforeActFutureCompletes() {
        assumeFalse("wake_fd watcher requires Unix", isWindows)
        val tempDir = Files.createTempDirectory("amux-android-delta-order").toFile()
        val uiExecutor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "test-ui").apply { isDaemon = true }
        }
        try {
            val initialProfiles = CompletableFuture<List<ProfileView>>()
            val gateActive = AtomicBoolean(false)
            val dispatchQueued = CountDownLatch(1)
            val releaseDispatch = CountDownLatch(1)
            val events = CopyOnWriteArrayList<String>()
            val latestProfiles = AtomicReference<List<ProfileView>>(emptyList())

            CoreLoop(
                dispatch = { block ->
                    uiExecutor.execute {
                        if (gateActive.compareAndSet(true, false)) {
                            dispatchQueued.countDown()
                            releaseDispatch.await(5, TimeUnit.SECONDS)
                        }
                        block()
                    }
                },
                onProfilesMoved = { profiles ->
                    latestProfiles.set(profiles)
                    if (!initialProfiles.isDone && profiles.isNotEmpty()) {
                        initialProfiles.complete(profiles)
                    }
                    if (profiles.size == 2) {
                        events.add("profiles:2")
                    }
                },
            ).use { loop ->
                val runtime = loop.start(
                    StartConfig(
                        dataDir = tempDir.absolutePath,
                        deviceName = "Delta Order Test",
                        lan = false,
                        telemetry = false,
                        autoReports = false,
                    ),
                ) as AmuxRuntime
                assertEquals(1, initialProfiles.get(10, TimeUnit.SECONDS).size)

                gateActive.set(true)
                val createFuture = loop.submitAct { runtime.createProfile() }
                val observedOrder = createFuture.thenApply { result ->
                    events.add("answer")
                    latestProfiles.get().size to result
                }

                assertTrue("expected step dispatch to arrive on UI thread", dispatchQueued.await(10, TimeUnit.SECONDS))
                assertFalse(
                    "act future must not complete before queued UI dispatch applies deltas",
                    createFuture.isDone,
                )

                releaseDispatch.countDown()
                val (profileCountAtAnswer, answer) = observedOrder.get(10, TimeUnit.SECONDS)
                assertEquals(2, profileCountAtAnswer)
                assertTrue("expected Profile answer for createProfile, got $answer", answer is ActResult.Profile)
                val firstProfiles2 = events.indexOf("profiles:2")
                val answerIndex = events.indexOf("answer")
                assertTrue("expected profiles:2 before answer, got $events", firstProfiles2 in 0 until answerIndex)
            }
        } finally {
            uiExecutor.shutdownNow()
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun stopCalledInsideCoreCallbackCompletesPromptlyWithoutDeadlock() {
        assumeFalse("wake_fd watcher requires Unix", isWindows)
        val tempDir = Files.createTempDirectory("amux-android-core-stop").toFile()
        try {
            val initialProfiles = CompletableFuture<List<ProfileView>>()
            val stopDurationMs = CompletableFuture<Long>()
            val loopRef = AtomicReference<CoreLoop>()

            val loop = CoreLoop(
                onProfilesMoved = { profiles ->
                    if (!initialProfiles.isDone && profiles.isNotEmpty()) {
                        initialProfiles.complete(profiles)
                    }
                },
            )
            loopRef.set(loop)
            loop.use {
                val runtime = it.start(
                    StartConfig(
                        dataDir = tempDir.absolutePath,
                        deviceName = "Core Stop Test",
                        lan = false,
                        telemetry = false,
                        autoReports = false,
                    ),
                ) as AmuxRuntime
                val defaultProfile = initialProfiles.get(10, TimeUnit.SECONDS).single()
                val profile = it.blocking { runtime.openProfile(defaultProfile.id) }
                try {
                    val fleetId = profile.fleetId()
                    profile.fleetOpening()

                    it.watchFleet(fleetId) { event ->
                        if (event is FleetEvent.Fleet && !stopDurationMs.isDone) {
                            val startedAt = System.nanoTime()
                            loopRef.get().stop()
                            val elapsedMs = TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - startedAt)
                            stopDurationMs.complete(elapsedMs)
                        }
                    }

                    it.blocking {
                        runtime.discovered(
                            listOf(
                                Found(
                                    hostId = ByteKey(ByteArray(16) { 9 }),
                                    name = "Stop Trigger Host",
                                    addrs = listOf("127.0.0.1:41998"),
                                    scope = "",
                                    os = "macos",
                                ),
                            ),
                        )
                    }

                    val elapsedMs = stopDurationMs.get(10, TimeUnit.SECONDS)
                    assertTrue(
                        "stop() from inside a watcher-driven core callback should not hit the 5s watcher join timeout (took ${elapsedMs}ms)",
                        elapsedMs < 2_000L,
                    )
                } finally {
                    profile.shutdown()
                    profile.close()
                }
            }
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun watcherSurfacesCallbackErrorsThroughOnError() {
        assumeFalse("wake_fd watcher requires Unix", isWindows)
        val tempDir = Files.createTempDirectory("amux-android-watcher-error").toFile()
        try {
            val initialProfiles = CompletableFuture<List<ProfileView>>()
            val reportedError = CompletableFuture<Throwable>()
            CoreLoop(
                onProfilesMoved = { profiles ->
                    if (!initialProfiles.isDone && profiles.isNotEmpty()) {
                        initialProfiles.complete(profiles)
                    }
                },
                onError = { error ->
                    if (!reportedError.isDone) {
                        reportedError.complete(error)
                    }
                },
            ).use { loop ->
                val runtime = loop.start(
                    StartConfig(
                        dataDir = tempDir.absolutePath,
                        deviceName = "Watcher Error Test",
                        lan = false,
                        telemetry = false,
                        autoReports = false,
                    ),
                ) as AmuxRuntime
                val defaultProfile = initialProfiles.get(10, TimeUnit.SECONDS).single()
                val profile = loop.blocking { runtime.openProfile(defaultProfile.id) }
                try {
                    val fleetId = profile.fleetId()
                    profile.fleetOpening()
                    loop.watchFleet(fleetId) { event ->
                        if (event is FleetEvent.Fleet) {
                            throw IllegalStateException("listener failed")
                        }
                    }

                    loop.blocking {
                        runtime.discovered(
                            listOf(
                                Found(
                                    hostId = ByteKey(ByteArray(16) { 11 }),
                                    name = "Error Trigger Host",
                                    addrs = listOf("127.0.0.1:41997"),
                                    scope = "",
                                    os = "macos",
                                ),
                            ),
                        )
                    }

                    val error = reportedError.get(10, TimeUnit.SECONDS)
                    assertTrue("expected IllegalStateException, got $error", error is IllegalStateException)
                    assertEquals("listener failed", error.message)
                } finally {
                    loop.blocking {
                        profile.shutdown()
                        profile.close()
                    }
                }
            }
        } finally {
            tempDir.deleteRecursively()
        }
    }
}
