package sh.amux.features

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onFirst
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
import sh.amux.testsupport.UsageFixtures
import sh.amux.appcore.ActivityRange
import sh.amux.appcore.UsageAccount
import sh.amux.wire.ByteKey
import sh.amux.words.UsagePage

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class UsageScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val actions = mutableListOf<UsageAction>()
    private val redeemed = mutableListOf<String>()
    private val answers = mutableListOf<Boolean>()

    private fun show(
        page: UsagePage = UsageFixtures.page(UsageFixtures.nearlyOut, missing = listOf("garage-pi")),
        account: ByteKey? = null,
        asking: UsageAccount? = null,
    ) = composeRule.setContent {
        AmuxTheme(appearance = Appearance.Light, photographed = true) {
            UsageScreen(
                page = page,
                account = account,
                onAction = { actions += it },
                onRedeem = { redeemed += it.id },
                asking = asking,
                onAnswer = { answers += it },
            )
        }
    }

    @Test
    fun theOverviewLeadsWithEachAccountsTightestWindow() {
        show()
        composeRule.onNodeWithText("9% left").assertIsDisplayed()
        composeRule.onNodeWithText("Paid by use, so no limits").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithText("2 of 3 devices, not garage-pi").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(UsageTags.range(ActivityRange.TODAY)).performScrollTo().performClick()
        composeRule.onNodeWithTag(UsageTags.account("codex")).performScrollTo().performClick()
        assertEquals(
            listOf(UsageAction.Range(ActivityRange.TODAY), UsageAction.OpenAccount(UsageFixtures.CODEX)),
            actions,
        )
    }

    @Test
    fun aResetIsAskedToBeRedeemed() {
        show(account = UsageFixtures.CODEX)
        composeRule.onAllNodesWithTag(UsageTags.REDEEM).onFirst().performScrollTo().performClick()
        assertEquals(listOf("first"), redeemed)
        composeRule.onNodeWithTag(UsageTags.REDEEM_DIALOG).assertDoesNotExist()
    }

    @Test
    fun theRedeemQuestionIsDrawnAndAnswered() {
        val codex = UsageFixtures.nearlyOut.accounts.first { it.key == UsageFixtures.CODEX }
        show(account = UsageFixtures.CODEX, asking = codex)
        composeRule.onNodeWithTag(UsageTags.REDEEM_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(UsageTags.REDEEM_CONFIRM).performClick()
        assertEquals(listOf(true), answers)
    }

    @Test
    fun aResetNoDeviceInReachCanRedeemSaysSo() {
        val page = UsageFixtures.page(UsageFixtures.nearlyOut)
        val away = UsageFixtures.nearlyOut.accounts.map { it.copy(redeemOn = null) }
        show(page.copy(usage = UsageFixtures.nearlyOut.copy(accounts = away)), account = UsageFixtures.CODEX)
        composeRule.onAllNodesWithTag(UsageTags.REDEEM).onFirst().assertIsNotEnabled()
        composeRule.onNodeWithText("No device signed in to this account is in reach.").assertExists()
    }

    @Test
    fun aDeletedAgentIsListedWithNowhereToGo() {
        show(account = UsageFixtures.CODEX)
        composeRule.onNodeWithText("infra · build-box · Deleted").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(UsageTags.agent("Rotate the certificates")).assertDoesNotExist()
        composeRule.onNodeWithTag(UsageTags.agent("Split the scheduler")).performScrollTo().performClick()
        assertTrue(actions.single() is UsageAction.OpenAgent)
    }
}
