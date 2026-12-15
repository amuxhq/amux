package sh.amux.features

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appcore.Act
import sh.amux.appcore.AsksAct
import sh.amux.appcore.Change
import sh.amux.appcore.ChatId
import sh.amux.appcore.CrashesView
import sh.amux.appcore.NotDone
import sh.amux.appcore.NotMade
import sh.amux.appcore.Offer
import sh.amux.appcore.OfferFailure
import sh.amux.appcore.OfferView
import sh.amux.appcore.SignInOfferView
import sh.amux.appcore.TroubleView
import sh.amux.appcore.Why
import sh.amux.appcore.WhyNot
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.uistate.AgentKey
import sh.amux.appcore.AskEvent
import sh.amux.wire.ByteKey

/** What the core says over everything: each button presses what the core offers. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class CoreNoticesTest {
    @get:Rule
    val compose = createComposeRule()

    private val agent = AgentKey(host = ByteKey(byteArrayOf(2)), agent = ByteKey(byteArrayOf(3)))
    private val chat = ChatId(profile = ByteKey(byteArrayOf(1)), agent = agent)
    private val pressed = mutableListOf<Offer>()

    /** An offer told apart from the others by its number. */
    private fun offer(n: Int): Offer = OfferView.Ready(Act.Asks(chat, AsksAct.Do("ask", AskEvent.GoToStep(n.toUInt()))))

    private fun notice(crashes: CrashesView? = null, trouble: TroubleView? = null) {
        compose.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                coreNotice(crashes, null, trouble) { pressed += it }?.let { NoticeDialog(it) }
            }
        }
    }

    @Test
    fun crashesComeBeforeAnAgentsTroubleAndEachButtonPressesItsOffer() {
        val trouble = TroubleView(agent, "fix-tests", "studio", Change.RENAME, NotDone.Unreachable, offer(9))
        notice(crashes = CrashesView.MaySend(2u, offer(1), offer(2), offer(3)), trouble = trouble)
        compose.onNodeWithText("amux quit unexpectedly").assertIsDisplayed()
        compose.onNodeWithText("Always Send").performClick()
        compose.onNodeWithText("Send").performClick()
        compose.onNodeWithText("Don’t Send").performClick()
        assertEquals(listOf(offer(2), offer(1), offer(3)), pressed)
    }

    @Test
    fun anAgentsTroubleSaysWhatWasNotDoneAndWhere() {
        notice(trouble = TroubleView(agent, "fix-tests", "studio", Change.RENAME, NotDone.Unreachable, offer(9)))
        compose.onNodeWithText("Not renamed: fix-tests").assertIsDisplayed()
        compose.onNodeWithText("Its device could not be reached. (studio)").assertIsDisplayed()
        compose.onNodeWithText("OK").performClick()
        assertEquals(listOf(offer(9)), pressed)
    }

    @Test
    fun anOfferBeingTakenShowsAsWorkingAndItsFailureIsSaid() {
        val offer = SignInOfferView.Received(
            device = ByteKey(byteArrayOf(2)),
            deviceName = "studio",
            email = "a@example.com",
            accountName = "A",
            failed = OfferFailure.OutOfReach,
            accept = OfferView.Disabled(Why.Working),
            decline = offer(4),
        )
        compose.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                CoreSignInOfferSheet(offer) { pressed += it }
            }
        }
        compose.onNodeWithTag(AccountSheetTags.SIGN_IN_OFFER_WORKING, useUnmergedTree = true).assertIsDisplayed()
        compose.onNodeWithTag(AccountSheetTags.SIGN_IN_OFFER_FAILURE, useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun anAgentNotStartedOpensNewAgentWhereItsMessageWaits() {
        var opened = 0
        val notMade = NotMade(chat = chat, begins = "Fix the", why = WhyNot.OutOfReach(null), onPage = true)
        compose.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                NotMadeBanner(notMade, open = { opened++ })
            }
        }
        compose.onNodeWithText("“Fix the…” wasn’t started").assertIsDisplayed()
        compose.onNodeWithText("It wasn’t started: its device can’t be reached.").assertIsDisplayed()
        compose.onNodeWithTag(NoticeTags.NOT_MADE_OPEN).performClick()
        assertEquals(1, opened)
    }
}
