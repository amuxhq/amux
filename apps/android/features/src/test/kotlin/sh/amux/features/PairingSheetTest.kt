package sh.amux.features

import sh.amux.wire.ByteKey

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.fixtures.deviceFixture
import sh.amux.uiview.DeviceLine
import sh.amux.uiview.DevicePlace
import sh.amux.appvalues.HostView
import sh.amux.appvalues.PendingPair
import sh.amux.wire.Platform
import sh.amux.uiview.Reach
import sh.amux.wire.RouteKind

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PairingSheetTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val laptop = deviceFixture(
        hostId = ByteKey(ByteArray(16) { 4 }),
        name = "laptop",
        place = DevicePlace.READY,
        addrs = listOf("192.168.1.4:4433"),
    )

    @Test
    fun pinEntryFiltersPastedSpaceSeparatedSixDigits() {
        val actions = mutableListOf<PairingAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                PairingSheetContent(
                    state = PairingSheetState(
                        digits = "",
                        phase = PairingPhaseUi.Entering,
                        machine = laptop,
                    ),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.PIN_CODE).performTextInput("418 207")
        assertEquals(PairingAction.Digits("418207"), actions.last())
    }

    @Test
    fun confirmingDisplaysFullGroupedFingerprintAndConfirmCancelActions() {
        val fingerprint = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        val pending = PendingPair(
            token = ByteKey(ByteArray(16) { 7 }),
            hostId = laptop.hostId,
            name = "laptop",
            fingerprint = fingerprint,
            expiresAtMs = 1_750_000_240_000L,
            via = RouteKind.DIRECT,
        )
        val actions = mutableListOf<PairingAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                PairingSheetContent(
                    state = PairingSheetState(
                        phase = PairingPhaseUi.Confirming(pending = pending, platformName = "macOS"),
                        machine = laptop,
                        nowMs = 1_750_000_000_000L,
                    ),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.PAIR_CONFIRM_FINGERPRINT).assertIsDisplayed()
        composeRule.onNodeWithText(FingerprintFormat.grouped(fingerprint)).assertIsDisplayed()
        // A direct dial to the laptop discovery found here stays Local, in
        // the header and the line under the name alike.
        composeRule.onNodeWithText("Local").assertIsDisplayed()
        composeRule.onNodeWithText("macOS · Local").assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.PAIR_CONFIRM_TRUST).performClick()
        assertEquals(PairingAction.Confirm(pending), actions.last())

        composeRule.onNodeWithTag(TestTags.PAIR_CONFIRM_ABANDON).performClick()
        assertEquals(PairingAction.Abandon(pending), actions.last())
    }

    @Test
    fun storeFailureScreenShowsCauseAndCallsRelaunch() {
        var relaunched = false
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                StoreFailureScreen(
                    message = "database disk image is malformed",
                    onRelaunch = { relaunched = true },
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.STORE_FAILURE_TITLE).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.STORE_FAILURE_CAUSE).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.STORE_FAILURE_RELAUNCH).performClick()
        assertTrue(relaunched)
    }

    @Test
    fun headerSaysLocalForALaptopFoundOnThisNetwork() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                PairingSheetContent(
                    state = PairingSheetState(phase = PairingPhaseUi.Entering, machine = laptop),
                    onAction = {},
                )
            }
        }

        composeRule.onNodeWithText("Local").assertIsDisplayed()
    }

    /**
     * The route the sheet names is the one the device list read: Local for a
     * device found here, on the account or not, Relayed for one with no
     * address here, and none for one a paired device announced or one out of
     * reach.
     */
    @Test
    fun headerRouteFollowsTheDeviceList() {
        fun route(line: DeviceLine, phase: PairingPhaseUi = PairingPhaseUi.Entering, addrs: List<String> = emptyList()) =
            pairingRoute(PairingSheetState(phase = phase, machine = laptop.copy(line = line, addrs = addrs)))

        assertEquals(PairingRoute.Local, route(DeviceLine.Nearby))
        assertEquals(PairingRoute.Local, route(DeviceLine.OnAccount, addrs = laptop.addrs))
        assertEquals(PairingRoute.Relayed, route(DeviceLine.OnAccount))
        assertNull(route(DeviceLine.Through("desk")))
        assertEquals(PairingRoute.Relayed, route(DeviceLine.Nearby, PairingPhaseUi.NeedsSubscription))
        assertEquals(PairingRoute.Direct, route(DeviceLine.Direct))
        assertEquals(PairingRoute.Ssh, route(DeviceLine.Ssh))
        assertNull(route(DeviceLine.Away))

        val pending = PendingPair(
            token = ByteKey(ByteArray(16) { 7 }),
            hostId = laptop.hostId,
            name = "laptop",
            fingerprint = "00",
            expiresAtMs = 0L,
            via = RouteKind.DIRECT,
        )
        assertEquals(PairingRoute.Local, confirmingRoute(pending, laptop))
        assertEquals(PairingRoute.Direct, confirmingRoute(pending, null))
        assertEquals(PairingRoute.Direct, confirmingRoute(pending, laptop.copy(hostId = ByteKey(ByteArray(16) { 9 }))))
        assertEquals(PairingRoute.Relayed, confirmingRoute(pending.copy(via = RouteKind.RELAY), laptop))
    }
}
