package sh.amux.features

import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.getValue
import sh.amux.wire.ByteKey

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.fixtures.deviceFixture
import sh.amux.appcore.DevicePlace
import sh.amux.appvalues.HostView
import sh.amux.appcore.Offline
import sh.amux.wire.Platform
import sh.amux.appcore.Reach
import sh.amux.wire.RouteKind
import sh.amux.appvalues.Capabilities
import sh.amux.appvalues.HostProvider

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class HostPageTest {
    @get:Rule
    val composeRule = createComposeRule()

    private fun host(
        reach: Reach = Reach.Online(RouteKind.DIRECT),
        addrs: List<String> = listOf("192.168.1.10:4433", "fe80::1:4433"),
        providers: List<HostProvider> = listOf(
            hostProvider("claude", "Claude", "Run claude and sign in with /login.", signedIn = true),
            hostProvider("codex", "Codex", "Run codex login.", signedIn = false),
        ),
        lastDialError: String? = null,
        place: DevicePlace = DevicePlace.PAIRED,
    ): HostView = deviceFixture(
        hostId = ByteKey(ByteArray(16) { 7 }),
        name = "desk",
        place = place,
        reach = reach,
        addrs = addrs,
        providers = providers,
        lastDialError = lastDialError,
        pairedAtMs = NOW_MS - DAY_MS,
        lastSeenMs = NOW_MS - DAY_MS,
        platform = Platform.MACOS,
        version = "0.9.4",
    )

    private fun hostProvider(id: String, name: String, hint: String, signedIn: Boolean?): HostProvider = HostProvider(
        provider = id,
        name = name,
        signInHint = hint,
        version = "",
        capabilities = Capabilities(stopsJob = true, resumable = true, sendsNow = true, images = true, passesUnknownCommands = true),
        signedIn = signedIn,
    )

    @Test
    fun rendersGoneStateWhenHostIsNull() {
        val actions = mutableListOf<HostPageAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(
                    state = HostPageState(host = null),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(HostPageTags.GONE).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.BACK).performClick()
        assertEquals(HostPageAction.Back, actions.single())
    }

    @Test
    fun rendersDetailsProvidersCopyableAddressesAndFingerprintAndRevokeFlow() {
        val sampleHost = host()
        val fingerprint = "abcdef0123456789abcdef0123456789"
        val actions = mutableListOf<HostPageAction>()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(
                    state = HostPageState(
                        host = sampleHost,
                        fingerprint = fingerprint,
                        canOfferSignIn = true,
                    ),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithText("desk").assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.REACH).assertIsDisplayed()
            .assertTextEquals("Connected · Direct")
        composeRule.onNodeWithText("macOS").assertIsDisplayed()
        composeRule.onNodeWithText("0.9.4").assertIsDisplayed()

        // Providers section
        composeRule.onNodeWithTag(HostPageTags.providerRow("claude")).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.providerRow("codex")).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("Signed in").assertIsDisplayed()
        composeRule.onNodeWithText("Not signed in").assertIsDisplayed()

        // Copy address shows Copied feedback and emits action
        composeRule.onNodeWithTag(HostPageTags.addressRow(0)).performScrollTo().performClick()
        assertEquals(HostPageAction.CopyAddress("192.168.1.10:4433"), actions.last())
        composeRule.onNodeWithTag(HostPageTags.COPIED_BADGE, useUnmergedTree = true).assertIsDisplayed()

        // Copy fingerprint emits action
        composeRule.onNodeWithTag(HostPageTags.FINGERPRINT_ROW).performScrollTo().performClick()
        assertEquals(HostPageAction.CopyFingerprint(fingerprint), actions.last())
        composeRule.onNodeWithTag(HostPageTags.COPIED_BADGE, useUnmergedTree = true).assertIsDisplayed()

        // Sign-in offer
        composeRule.onNodeWithTag(HostPageTags.OFFER_SIGN_IN).performScrollTo().performClick()
        assertEquals(HostPageAction.OfferSignIn(sampleHost.hostId), actions.last())

        // A device that still has this phone paired offers nothing to pair again.
        composeRule.onNodeWithTag(HostPageTags.PAIR_AGAIN).assertDoesNotExist()

        // Revoke opens confirmation dialog; cancel does not emit Revoke; confirm emits Revoke.
        composeRule.onNodeWithTag(HostPageTags.REVOKE).performScrollTo().performClick()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_CANCEL).performClick()
        assertTrue(actions.none { it is HostPageAction.Revoke })

        composeRule.onNodeWithTag(HostPageTags.REVOKE).performScrollTo().performClick()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_CONFIRM).performClick()
        assertEquals(HostPageAction.Revoke(sampleHost.hostId), actions.last())
    }

    @Test
    fun unpairingOffersToHaveTheOthersForgetItToo() {
        val lost = host(reach = Reach.Away, addrs = emptyList(), providers = emptyList())
            .copy(unpairOthers = listOf("winvm"))
        val actions = mutableListOf<HostPageAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(state = HostPageState(host = lost, nowMs = NOW_MS), onAction = { actions += it })
            }
        }

        composeRule.onNodeWithTag(HostPageTags.REVOKE).performScrollTo().performClick()
        composeRule.onNodeWithText("Unpair it from winvm too").assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_CONFIRM).performClick()
        assertEquals(HostPageAction.Revoke(lost.hostId, othersToo = true), actions.last())

        composeRule.onNodeWithTag(HostPageTags.REVOKE).performScrollTo().performClick()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_OTHERS).performClick()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_CONFIRM).performClick()
        assertEquals(HostPageAction.Revoke(lost.hostId, othersToo = false), actions.last())
    }

    @Test
    fun rendersAwaySubscribeAndOfflineLastSeenDetails() {
        val actions = mutableListOf<HostPageAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Dark, photographed = true) {
                HostPage(
                    state = HostPageState(
                        host = host(reach = Reach.Away, addrs = emptyList(), providers = emptyList()),
                    ),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(HostPageTags.MEANING).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.SUBSCRIBE).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.SUBSCRIBE).performClick()
        assertEquals(HostPageAction.Subscribe, actions.single())
    }

    @Test
    fun aDevicesFilesOpenWhileItCanBeReached() {
        val actions = mutableListOf<HostPageAction>()
        var state by mutableStateOf(HostPageState(host = host()))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) { HostPage(state = state, onAction = { actions += it }) }
        }
        composeRule.onNodeWithTag(HostPageTags.BROWSE).performScrollTo().performClick()
        assertEquals(listOf<HostPageAction>(HostPageAction.BrowseFiles(host().hostId)), actions)
        state = HostPageState(host = host(reach = Reach.Offline(Offline.PLAIN)))
        composeRule.onNodeWithTag(HostPageTags.BROWSE).assertDoesNotExist()
    }

    @Test
    fun rendersOfflineLastSeenAndDialErrorFact() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(
                    state = HostPageState(
                        host = host(
                            reach = Reach.Offline(Offline.PLAIN),
                            addrs = emptyList(),
                            providers = emptyList(),
                            lastDialError = "connection refused",
                        ),
                        nowMs = NOW_MS,
                    ),
                    onAction = {},
                )
            }
        }

        composeRule.onNodeWithTag(HostPageTags.REACH).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.REACH).assertTextEquals("Offline · seen yesterday")
        composeRule.onNodeWithTag(HostPageTags.FACT_PAIRED).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.FACT_LAST_SEEN).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.FACT_LAST_TRY).assertIsDisplayed()
        composeRule.onNodeWithText("Could not connect").assertIsDisplayed()
    }

    @Test
    fun offersPairAgainFirstOnlyOnceTheDeviceUnpairedThisPhone() {
        val revoked = host(reach = Reach.Offline(Offline.REVOKED), addrs = emptyList(), providers = emptyList())
        val actions = mutableListOf<HostPageAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(state = HostPageState(host = revoked, nowMs = NOW_MS), onAction = { actions += it })
            }
        }

        composeRule.onNodeWithTag(HostPageTags.PAIR_AGAIN).assertIsDisplayed().performClick()
        assertEquals(HostPageAction.Pair(revoked.hostId), actions.single())
        // Nothing more is lost, so nothing is asked.
        composeRule.onNodeWithTag(HostPageTags.REVOKE).performScrollTo().performClick()
        assertEquals(HostPageAction.Revoke(revoked.hostId), actions.last())
    }

    @Test
    fun aDeviceNobodyPairedIsPairedOrIgnored() {
        val laptop = host(place = DevicePlace.READY)
        val actions = mutableListOf<HostPageAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(state = HostPageState(host = laptop, nowMs = NOW_MS), onAction = { actions += it })
            }
        }

        composeRule.onNodeWithText("macOS · Nearby").assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.PAIR).performClick()
        composeRule.onNodeWithTag(HostPageTags.IGNORE).performClick()
        assertEquals(
            listOf(HostPageAction.Pair(laptop.hostId), HostPageAction.Ignore(laptop.hostId, ignored = true)), actions,
        )
        composeRule.onNodeWithTag(HostPageTags.REVOKE).assertDoesNotExist()
    }

    /** Somebody unpairing a lost phone has to know whether it worked. */
    @Test
    fun aFailedUnpairSaysWhy() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(
                    state = HostPageState(host = host(), nowMs = NOW_MS, unpairFailure = "nothing is running"),
                    onAction = {},
                )
            }
        }
        composeRule.onNodeWithTag(HostPageTags.REVOKE_FAILED).assertIsDisplayed()
        composeRule.onNodeWithText("It can still reach this phone. nothing is running").assertIsDisplayed()
    }

    /** A paired device reached directly on the network both are on reads Local. */
    @Test
    fun pairedDeviceOnThisNetworkReadsConnectedLocal() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                HostPage(state = HostPageState(host = host(reach = Reach.Online(RouteKind.LOCAL))), onAction = {})
            }
        }

        composeRule.onNodeWithTag(HostPageTags.REACH).assertTextEquals("Connected · Local")
    }

    private companion object {
        const val NOW_MS = 1_750_000_000_000L
        const val DAY_MS = 86_400_000L
    }
}
