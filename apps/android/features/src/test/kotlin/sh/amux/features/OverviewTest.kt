package sh.amux.features

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.appcore.LiveWork

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class OverviewTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun aDragSettlesTheWayItWasGoing() {
        fun settles(shown: Float, from: Boolean, inward: Float = 0f) =
            OverviewReveal.settles(shown, wasOpen = from, inward = inward)
        assertFalse(settles(0.3f, from = false))
        assertTrue(settles(0.45f, from = false))
        assertTrue(settles(0.7f, from = true))
        assertFalse(settles(0.55f, from = true))
        assertTrue("a flick inward opens it", settles(0.05f, from = false, inward = 800f))
        assertFalse("a flick outward shuts it", settles(0.95f, from = true, inward = -800f))
    }

    private lateinit var reveal: OverviewReveal
    private var live by mutableStateOf<LiveWork?>(LiveWork.Background(1u))

    private fun layer() {
        composeRule.mainClock.autoAdvance = false
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light) {
                reveal = rememberOverviewReveal()
                OverviewLayer(
                    reveal = reveal, live = live, speaks = false, insets = PaddingValues(), dock = { 100.dp },
                    onOpen = { reveal.open() },
                ) { Box(Modifier.size(300.dp, 400.dp).testTag("card")) }
            }
        }
        composeRule.mainClock.advanceTimeBy(1_000L)
    }

    @Test
    fun openedWhileItLeansInItStaysOpen() {
        layer()
        composeRule.runOnUiThread { reveal.leanIn() }
        // Out at its furthest, about to spring back.
        composeRule.mainClock.advanceTimeBy(540L)
        assertTrue(reveal.showing)
        composeRule.runOnUiThread { reveal.open() }
        composeRule.mainClock.advanceTimeBy(3_000L)
        assertEquals(1f, reveal.shown.value, 0f)
        composeRule.onNodeWithTag("card").assertIsDisplayed()
    }

    @Test
    fun aLeanGoesBackOnceItIsNotToTeach() {
        layer()
        composeRule.runOnUiThread { reveal.leanIn() }
        composeRule.mainClock.advanceTimeBy(300L)
        assertTrue(reveal.showing)
        composeRule.runOnUiThread { reveal.stopLeaning() }
        composeRule.mainClock.advanceTimeBy(500L)
        assertFalse("it leans no second time", reveal.showing)
        composeRule.mainClock.advanceTimeBy(2_000L)
        assertFalse(reveal.showing)
        // Opened, it is no longer the lesson's.
        composeRule.runOnUiThread { reveal.open(); reveal.stopLeaning() }
        composeRule.mainClock.advanceTimeBy(1_000L)
        assertEquals(1f, reveal.shown.value, 0f)
    }

    @Test
    fun aTabComesBackOnlyForWhatIsStillUnderWay() {
        layer()
        composeRule.onNodeWithTag(TestTags.OVERVIEW_TAB).assertIsDisplayed()
        composeRule.runOnUiThread { reveal.open() }
        composeRule.mainClock.advanceTimeBy(1_000L)
        live = null
        composeRule.mainClock.advanceTimeBy(1_000L)
        // Swiped away again: nothing is live, so there is no tab on its edge.
        composeRule.runOnUiThread { reveal.drag(200f) }
        composeRule.mainClock.advanceTimeBy(500L)
        composeRule.onNodeWithTag(TestTags.OVERVIEW_TAB).assertDoesNotExist()
        composeRule.runOnUiThread { reveal.release(5_000f) }
        composeRule.mainClock.advanceTimeBy(1_000L)
        composeRule.onNodeWithTag(TestTags.OVERVIEW_TAB).assertDoesNotExist()
        composeRule.onNodeWithTag("card").assertDoesNotExist()
    }
}
