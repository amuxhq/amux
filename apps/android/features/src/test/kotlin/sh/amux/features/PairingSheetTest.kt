package sh.amux.features

import sh.amux.wire.ByteKey

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appvalues.PairOthers
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.fixtures.deviceFixture
import sh.amux.appcore.DevicePlace
import sh.amux.appcore.PairEnd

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

    private val others = PairOthers(names = listOf("winvm"), on = true)

    private fun show(state: PairingSheetState, onAction: (PairingAction) -> Unit = {}) {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                PairingSheetContent(state = state, onAction = onAction)
            }
        }
    }

    @Test
    fun comparingShowsTheNumberAndAsksWhetherItMatches() {
        val actions = mutableListOf<PairingAction>()
        show(PairingSheetState(phase = PairingPhaseUi.Comparing("482 913", others), name = "laptop", platform = laptop.platform)) { actions += it }

        composeRule.onNodeWithText("482 913").assertIsDisplayed()
        composeRule.onNodeWithText("Does laptop show the same number? Confirm on both.").assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.PAIR_MATCH).performClick()
        composeRule.onNodeWithTag(TestTags.PAIRING_CLOSE).performClick()
        assertEquals(listOf(PairingAction.Agree(introduce = true), PairingAction.Close), actions)
    }

    @Test
    fun theOthersCanBeLeftOut() {
        val actions = mutableListOf<PairingAction>()
        show(PairingSheetState(phase = PairingPhaseUi.Comparing("482 913", others), name = "laptop")) { actions += it }

        composeRule.onNodeWithText("Also pair it with winvm").assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.PAIR_OTHERS).assertIsOn().performClick().assertIsOff()
        composeRule.onNodeWithTag(TestTags.PAIR_MATCH).performClick()
        assertEquals(listOf(PairingAction.Agree(introduce = false)), actions)
    }

    @Test
    fun aScannedCodeAsksWithoutANumber() {
        show(PairingSheetState(phase = PairingPhaseUi.Comparing(null, others), name = "laptop", scanned = true))

        composeRule.onNodeWithText("Pair with laptop?").assertIsDisplayed()
        composeRule.onNodeWithText("Pair").assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.PAIR_NUMBER).assertDoesNotExist()
    }

    /** Asking again is offered only where it could come out differently. */
    @Test
    fun anEndSaysWhyAndOffersWhatHelps() {
        var state by mutableStateOf(PairingSheetState(phase = PairingPhaseUi.Ended(PairEnd.Unanswered), name = "laptop"))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                PairingSheetContent(state = state, onAction = {})
            }
        }
        composeRule.onNodeWithText("Nobody answered on laptop.").assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.PAIR_AGAIN).assertIsDisplayed()

        val words = "Already paired with laptop. Unpair it first."
        state = state.copy(phase = PairingPhaseUi.Ended(PairEnd.AlreadyPaired(words)))
        composeRule.onNodeWithText(words).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.PAIR_AGAIN).assertDoesNotExist()

        state = state.copy(phase = PairingPhaseUi.Ended(PairEnd.NeedsPro))
        composeRule.onNodeWithTag(TestTags.PAIR_SUBSCRIBE).assertIsDisplayed()

        state = state.copy(phase = PairingPhaseUi.Ended(PairEnd.Unreachable), scanned = true)
        composeRule.onNodeWithTag(TestTags.PAIR_THROUGH_ACCOUNT).assertIsDisplayed()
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
}
