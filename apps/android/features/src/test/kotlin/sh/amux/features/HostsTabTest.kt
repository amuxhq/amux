package sh.amux.features

import sh.amux.wire.ByteKey

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertContentDescriptionContains
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.testsupport.DoorReading
import sh.amux.fixtures.deviceFixture
import sh.amux.appcore.DevicePlace
import sh.amux.appvalues.HostView
import sh.amux.appcore.Reach
import sh.amux.wire.RouteKind

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class HostsTabTest {
    @get:Rule
    val composeRule = createComposeRule()

    private fun host(
        index: Int,
        name: String,
        reach: Reach = Reach.Online(RouteKind.DIRECT),
        place: DevicePlace = DevicePlace.PAIRED,
    ): HostView = deviceFixture(
        hostId = ByteKey(ByteArray(16) { index.toByte() }),
        name = name,
        place = place,
        reach = reach,
        addrs = if (place == DevicePlace.PAIRED) emptyList() else listOf("192.168.1.$index:4433"),
    )

    @Test
    fun rendersEmptyStateWhenNoHostsOrFound() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostsTab(state = HostsTabState(), onAction = {})
            }
        }
        composeRule.onNodeWithTag(TestTags.HOSTS_EMPTY).assertIsDisplayed()
        composeRule.onNodeWithText("No devices yet").assertIsDisplayed()
    }

    @Test
    fun listsPairedThenReadyWithIgnoredFoldedAway() {
        val desk = host(1, "desk")
        val away = host(3, "mini", Reach.Away)
        val laptop = host(5, "laptop", place = DevicePlace.READY)
        val work = host(6, "work", place = DevicePlace.IGNORED)

        val actions = mutableListOf<HostsAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostsTab(
                    state = HostsTabState(hosts = listOf(desk, away), ready = listOf(laptop), ignored = listOf(work)),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.hostsRow(away.hostId)).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.hostsPair(laptop.hostId)).performClick()
        assertEquals(HostsAction.Pair(laptop.hostId), actions.last())
        composeRule.onNodeWithTag(TestTags.hostsRow(laptop.hostId)).performClick()
        assertEquals(HostsAction.Open(laptop.hostId), actions.last())
        composeRule.onNodeWithTag(TestTags.hostsRow(desk.hostId)).performClick()
        assertEquals(HostsAction.Open(desk.hostId), actions.last())
        // Named by the device's id, as the journeys address it on every client.
        assertEquals("hosts.row.01010101-0101-0101-0101-010101010101", TestTags.hostsRow(desk.hostId))

        composeRule.onNodeWithTag(TestTags.hostsRestore(work.hostId)).assertDoesNotExist()
        composeRule.onNodeWithTag(TestTags.HOSTS_IGNORED).performClick()
        composeRule.onNodeWithTag(TestTags.hostsRestore(work.hostId)).performClick()
        assertEquals(HostsAction.Ignore(work.hostId, ignored = false), actions.last())
    }

    @Test
    fun swipingAReadyDeviceIgnoresIt() {
        val laptop = host(5, "laptop", place = DevicePlace.READY)
        val actions = mutableListOf<HostsAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostsTab(state = HostsTabState(ready = listOf(laptop)), onAction = { actions += it })
            }
        }
        composeRule.onNodeWithTag(TestTags.hostsRow(laptop.hostId)).performTouchInput { swipeLeft() }
        composeRule.waitForIdle()
        assertEquals(listOf<HostsAction>(HostsAction.Ignore(laptop.hostId, ignored = true)), actions)
    }

    /**
     * A paired device reached directly on the network both are on reads
     * Local, on its row and to somebody who cannot see it; one reached
     * directly across networks still reads Direct, and one through the
     * relay Relayed.
     */
    @Test
    fun pairedDeviceOnThisNetworkReadsLocal() {
        val desk = host(1, "desk", Reach.Online(RouteKind.LOCAL))
        val studio = host(2, "studio", Reach.Online(RouteKind.DIRECT))
        val build = host(3, "build", Reach.Online(RouteKind.RELAY))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostsTab(state = HostsTabState(hosts = listOf(desk, studio, build)), onAction = {})
            }
        }

        composeRule.onNodeWithText("macOS · Local").assertIsDisplayed()
        composeRule.onNodeWithText("macOS · Direct").assertIsDisplayed()
        composeRule.onNodeWithText("macOS · Relayed").assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.hostsRow(desk.hostId))
            .assertContentDescriptionContains("desk, macOS · Local")
        composeRule.onNodeWithTag(TestTags.hostsRow(studio.hostId))
            .assertContentDescriptionContains("studio, macOS · Direct")
        composeRule.onNodeWithTag(TestTags.hostsRow(build.hostId))
            .assertContentDescriptionContains("build, macOS · Relayed")
    }

    /**
     * A device row says itself once: its description is what TalkBack
     * speaks in place of the name and status text merged up from inside it,
     * and the journeys' door reads the row as TalkBack does.
     */
    @Test
    fun aDeviceRowIsHeardAndReadOnce() {
        val desk = host(1, "desk", Reach.Online(RouteKind.LOCAL))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostsTab(state = HostsTabState(hosts = listOf(desk)), onAction = {})
            }
        }

        val row = composeRule.onNodeWithTag(TestTags.hostsRow(desk.hostId)).fetchSemanticsNode()
        assertEquals(
            listOf("desk, macOS · Local"),
            row.config.getOrNull(SemanticsProperties.ContentDescription),
        )
        assertEquals("desk, macOS · Local", DoorReading.label(row))
    }
}
