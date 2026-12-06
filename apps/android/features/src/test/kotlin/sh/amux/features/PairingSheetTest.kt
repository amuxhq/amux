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
import sh.amux.uiview.HostGroup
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

    private val laptop = HostView(
        hostId = ByteKey(ByteArray(16) { 4 }),
        link = 0uL,
        name = "laptop",
        local = false,
        trusted = false,
        candidate = true,
        reach = Reach.Online(RouteKind.DIRECT),
        group = HostGroup.LOCAL,
        addrs = listOf("192.168.1.4:4433"),
        relayOnly = false,
        pairingOpen = true,
        current = true,
        providers = emptyList(),
        platform = Platform.MACOS,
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
     * Local only for a candidate discovery found here: an address, not one
     * only the relay reaches. A candidate with no address here reads Relayed,
     * one a paired device announced reads no route, and a paired device reads
     * the route of the group the runtime gave it.
     */
    @Test
    fun headerRouteSaysLocalOnlyForADeviceFoundHere() {
        fun route(machine: HostView, phase: PairingPhaseUi = PairingPhaseUi.Entering) =
            pairingRoute(PairingSheetState(phase = phase, machine = machine))

        assertEquals(PairingRoute.Local, route(laptop))
        val announced = laptop.copy(addrs = emptyList(), reach = Reach.Online(RouteKind.UNSPECIFIED))
        assertEquals(PairingRoute.Relayed, route(announced))
        assertNull(route(announced.copy(through = "desk")))
        assertEquals(PairingRoute.Relayed, route(laptop.copy(relayOnly = true, addrs = emptyList())))
        assertEquals(PairingRoute.Relayed, route(laptop.copy(reach = Reach.Online(RouteKind.RELAY))))
        assertEquals(PairingRoute.Relayed, route(laptop, PairingPhaseUi.NeedsSubscription))

        // A paired device's route is the group the runtime gave it.
        val paired = laptop.copy(candidate = false, trusted = true, addrs = emptyList(), group = HostGroup.DIRECT)
        assertEquals(PairingRoute.Direct, route(paired))
        assertEquals(PairingRoute.Local, route(paired.copy(group = HostGroup.LOCAL)))
        assertEquals(PairingRoute.Ssh, route(paired.copy(group = HostGroup.SSH)))
        assertEquals(PairingRoute.Relayed, route(paired.copy(group = HostGroup.RELAYED)))
        assertNull(route(paired.copy(reach = Reach.Away, group = HostGroup.AWAY)))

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
