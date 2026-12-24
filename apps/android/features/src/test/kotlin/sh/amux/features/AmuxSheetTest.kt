package sh.amux.features

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.design.AmuxTheme

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class AmuxSheetTest {
    @get:Rule
    val compose = createComposeRule()

    private var open by mutableStateOf(true)
    private var tall by mutableStateOf(300.dp)
    private var gone = 0

    private fun top() = compose.onNodeWithTag("inside").getUnclippedBoundsInRoot().top

    private fun sheet() {
        compose.setContent {
            AmuxTheme {
                AmuxSheet(onDismissRequest = {}, open = open, onGone = { gone++ }) {
                    Box(Modifier.fillMaxWidth().height(tall).testTag("inside"))
                }
            }
        }
        compose.waitForIdle()
    }

    @Test
    fun oneWantedAgainOnItsWayDownComesBackUp() {
        sheet()
        val up = top()
        compose.mainClock.autoAdvance = false
        compose.runOnUiThread { open = false }
        compose.mainClock.advanceTimeUntil { top() > up }
        assertEquals("it is on its way down", 0, gone)
        compose.runOnUiThread { open = true }
        compose.mainClock.autoAdvance = true
        compose.waitForIdle()
        assertEquals(up, top())
        assertEquals(0, gone)
    }

    @Test
    fun oneThatGrowsTwiceAsItRisesStandsWhereItsWholeHeightDoes() {
        sheet()
        val up = top()
        compose.mainClock.autoAdvance = false
        compose.runOnUiThread { tall = 400.dp }
        compose.mainClock.advanceTimeBy(50L)
        compose.runOnUiThread { tall = 500.dp }
        compose.mainClock.autoAdvance = true
        compose.waitForIdle()
        assertEquals((up - 200.dp).value, top().value, 1f)
    }
}
