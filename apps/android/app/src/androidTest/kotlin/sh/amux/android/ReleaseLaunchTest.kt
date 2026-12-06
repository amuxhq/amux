package sh.amux.android

import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.fail
import org.junit.Test
import sh.amux.appvalues.ProfileView
import sh.amux.appvalues.StartConfig
import sh.amux.bridge.version as bridgeVersion
import sh.amux.core.runtime.Runtime
import sh.amux.core.runtime.RuntimeFailure

/**
 * Runs on the minified release build (`just android release-smoke`), in the
 * app's own process, against the shipping `libamux_app.so`.
 *
 * R8 renames and removes what no Kotlin code names, while JNA/UniFFI finds
 * `UniffiLib` and JNA structures by reflection. A rule missing for any of
 * them builds cleanly and fails only on a phone, so this test takes each path
 * once: start the runtime, take the step that lists its profiles, run an act,
 * and have the bridge refuse a call.
 */
class ReleaseLaunchTest {
    @Test
    fun theShippingBuildStartsStepsActsAndRefusesThroughTheBridge() {
        assertFalse(
            "the shipping library carries no driving tools",
            bridgeVersion().endsWith("+debug-tools"),
        )

        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val dir = File(context.cacheDir, "release-launch").apply {
            deleteRecursively()
            mkdirs()
        }
        val listed = CompletableFuture<List<ProfileView>>()
        val runtime = Runtime.start(
            config = StartConfig(
                dataDir = dir.absolutePath,
                deviceName = "Release Launch",
                autoReports = false,
                discoveryScope = "",
                lan = false,
                lanBind = null,
                logPath = File(dir, "runtime.log").absolutePath,
                relayQuic = null,
                relayRoot = null,
                relayTcp = null,
                telemetry = false,
            ),
            dispatch = { it() },
            onProfilesMoved = { profiles -> if (profiles.isNotEmpty()) listed.complete(profiles) },
            onStopped = { why -> listed.completeExceptionally(IllegalStateException(why)) },
        )
        try {
            val profiles = listed.get(30, TimeUnit.SECONDS)
            assertEquals("a fresh installation holds one profile", 1, profiles.size)

            val created = runBlocking { runtime.createProfile() }.getOrThrow()
            assertNotEquals(profiles.single().id, created.id)

            try {
                runBlocking { runtime.openProfile("no-such-profile-id") {} }
                fail("opening a missing profile must be refused by the bridge")
            } catch (refused: RuntimeFailure) {
                // The bridge's own words: a call R8 broke fails with others.
                assertEquals("the profile is not a profile id", refused.description)
            }
        } finally {
            runtime.stop()
            dir.deleteRecursively()
        }
    }
}
