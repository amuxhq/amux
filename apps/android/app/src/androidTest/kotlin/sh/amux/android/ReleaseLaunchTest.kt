package sh.amux.android

import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.appcore.HostNews
import sh.amux.appphone.PhoneConfig
import sh.amux.appphone.Showing
import sh.amux.appvalues.StartConfig
import sh.amux.bridge.PhoneApp
import sh.amux.bridge.Woken
import sh.amux.bridge.phoneStart
import sh.amux.bridge.version as bridgeVersion

/**
 * Runs on the minified release build (`just android release-smoke`), in the
 * app's own process, against the shipping `libamux_app.so`.
 *
 * R8 renames and removes what no Kotlin code names, while JNA/UniFFI finds
 * `UniffiLib` and JNA structures by reflection. A rule missing for any of
 * them builds cleanly and fails only on a phone, so this test takes each path
 * once: start the phone core, take its first screen with its profile, and stop
 * cleanly.
 */
class ReleaseLaunchTest {
    @Test
    fun theShippingBuildStartsStepsActsAndStopsThroughTheBridge() {
        assertFalse(
            "the shipping library carries no driving tools",
            bridgeVersion().endsWith("+debug-tools"),
        )

        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val dir = File(context.cacheDir, "release-launch").apply {
            deleteRecursively()
            mkdirs()
        }
        val app: PhoneApp = phoneStart(
            StartConfig(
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
            PhoneConfig(newAgent = Showing.PAGE, settings = Showing.PAGE, systemBack = true),
        )
        try {
            val first = app.take()
            assertNotNull("the phone core starts with its whole screen", first.opened)
            app.kept("accounts", null)
            var delivered = first.opened?.pages?.fleet != null
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(30)
            while (!delivered && System.nanoTime() < deadline) {
                val remainingMs = TimeUnit.NANOSECONDS.toMillis(deadline - System.nanoTime()).coerceAtLeast(1)
                if (app.waitWake(remainingMs.toInt()) == Woken.STOPPED) break
                if (!app.pump()) continue
                val next = app.take()
                if (next.opened?.pages?.fleet != null || next.shared.isNotEmpty()) {
                    delivered = true
                }
            }
            assertTrue("the phone core delivered its first screen", delivered)
            assertNotNull(app.host(HostNews.Version("0.0.0-smoke")))
            assertNotNull(app.waitWake(10))
            assertNotNull(app.take())
        } finally {
            app.stop()
            dir.deleteRecursively()
        }
    }
}
