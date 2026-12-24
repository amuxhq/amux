package sh.amux.shell

import androidx.compose.material3.Text
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appphone.PhonePage
import sh.amux.appphone.PhonePlace
import sh.amux.appphone.Tab
import sh.amux.design.AmuxTheme

/** What is on screen while one page comes over another, and while it goes. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MovingPagesTest {
    @get:Rule
    val compose = createComposeRule()

    private val foot = At("foot", PhonePlace.Tab(Tab.AGENTS), 0, null)
    private val devices = At("devices", PhonePlace.Tab(Tab.DEVICES), 0, null)
    private val settled = At("1", PhonePlace.Page(PhonePage.Settled), 1, 1u)
    private val settings = At("2", PhonePlace.Page(PhonePage.Settings), 1, 2u)
    private val moves = PageMoves(foot)

    private fun names() = moves.shown.map { it.name }

    private fun goes(to: At) {
        compose.runOnIdle { moves.goes(to, moves = true) }
        compose.waitForIdle()
    }

    @Test
    fun aPageIsKeptUntilItIsOutOfSightAndOnlyTheOneThePersonIsOnIsRead() {
        compose.setContent { AmuxTheme { MovingPages(moves) { at, _ -> Text(at.name) } } }
        compose.mainClock.autoAdvance = false
        fun ends() {
            compose.mainClock.advanceTimeBy(1_000)
            compose.waitForIdle()
        }

        goes(settled)
        assertEquals(listOf("foot", "1"), names())
        compose.mainClock.advanceTimeBy(100)
        compose.onNodeWithText("foot").assertDoesNotExist()
        ends()
        assertEquals(listOf("1"), names())
        compose.onNodeWithText("1").assertIsDisplayed()

        // One in another's place comes over it, as Start does over New Agent.
        goes(settings)
        assertEquals(listOf("1", "2"), names())
        ends()

        // What it goes back to is under it.
        goes(foot)
        assertEquals(listOf("foot", "2"), names())
        compose.mainClock.advanceTimeBy(100)
        compose.onNodeWithText("2").assertDoesNotExist()
        ends()
        assertEquals(listOf("foot"), names())

        // The tabs stand side by side, and neither comes over the other.
        goes(devices)
        assertEquals(listOf("devices"), names())
    }
}
