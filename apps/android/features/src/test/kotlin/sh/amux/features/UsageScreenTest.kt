package sh.amux.features

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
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
import sh.amux.appcore.AccountActivity
import sh.amux.appcore.ActivityRange
import sh.amux.appcore.ActivitySummary
import sh.amux.appcore.ActivityView
import sh.amux.appcore.UsageAccount
import sh.amux.appcore.UsageView
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.testsupport.PhoneScreens
import sh.amux.wire.ByteKey
import sh.amux.words.UsagePage
import sh.amux.words.UsageWords

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class UsageScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val actions = mutableListOf<UsageAction>()
    private val redeemed = mutableListOf<String>()
    private val answers = mutableListOf<Boolean>()

    private fun pageOf(screen: String): Pair<UsagePage, ByteKey?> {
        val core = PhoneScreens.phone(screen).shared.pages.usage.value!!
        val open = core.open
        val activity = core.activity?.let { used ->
            val summary = ActivitySummary(
                used = used.used,
                bars = used.bars,
                providers = used.providers,
                models = used.models,
                repositories = used.repositories,
                agents = used.agents.map { it.used },
            )
            ActivityView(
                range = used.range,
                all = summary,
                accounts = open?.let { listOf(AccountActivity(it.account.key, summary)) }.orEmpty(),
                devices = used.devices,
                missing = used.missing,
            )
        }
        val page = UsagePage(
            usage = UsageView(nearest = core.nearest, accounts = core.accounts.map { it.account }, activityMark = 0uL),
            range = core.ranges.firstOrNull { it.picked }?.range ?: ActivityRange.WEEK,
            activity = activity,
            nowMs = System.currentTimeMillis(),
        )
        return page to open?.account?.key
    }

    private fun show(
        page: UsagePage,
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
        val (page, _) = pageOf("usage.overview")
        val codex = page.usage!!.accounts.first { it.provider == "codex" }.key
        show(page)
        composeRule.onNodeWithText("9% left").assertIsDisplayed()
        composeRule.onNodeWithText("1 of 2 devices, not build-box").performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(UsageTags.range(ActivityRange.TODAY)).performScrollTo().performClick()
        composeRule.onNodeWithTag(UsageTags.account("codex")).performScrollTo().performClick()
        assertEquals(
            listOf(UsageAction.Range(ActivityRange.TODAY), UsageAction.OpenAccount(codex)),
            actions,
        )
    }

    @Test
    fun accountsWithoutLimitsExplainWhy() {
        val (page, _) = pageOf("usage.no-limits")
        val label = UsageWords.noLimits(page.usage!!.accounts.first())
        show(page)
        composeRule.onAllNodesWithText(label).onFirst().performScrollTo().assertIsDisplayed()
    }

    @Test
    fun aResetIsAskedToBeRedeemed() {
        val (page, account) = pageOf("usage.account")
        show(page, account = account)
        composeRule.onAllNodesWithTag(UsageTags.REDEEM).onFirst().performScrollTo().performClick()
        assertEquals(listOf("first"), redeemed)
        composeRule.onNodeWithTag(UsageTags.REDEEM_DIALOG).assertDoesNotExist()
    }

    @Test
    fun theRedeemQuestionIsDrawnAndAnswered() {
        val (page, account) = pageOf("usage.account")
        val codex = page.usage!!.accounts.first { it.key == account }
        show(page, account = account, asking = codex)
        composeRule.onNodeWithTag(UsageTags.REDEEM_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(UsageTags.REDEEM_CONFIRM).performClick()
        assertEquals(listOf(true), answers)
    }

    @Test
    fun aResetNoDeviceInReachCanRedeemSaysSo() {
        val (page, account) = pageOf("usage.account")
        val usage = page.usage!!
        val away = usage.accounts.map { it.copy(redeemOn = null) }
        show(page.copy(usage = usage.copy(accounts = away)), account = account)
        composeRule.onAllNodesWithTag(UsageTags.REDEEM).onFirst().assertIsNotEnabled()
        composeRule.onNodeWithText("No device signed in to this account is in reach.").assertExists()
    }

    @Test
    fun aDeletedAgentIsListedWithNowhereToGo() {
        val (page, account) = pageOf("usage.account")
        val deleted = page.activity!!.all.agents.first { it.deleted }
        show(page, account = account)
        composeRule.onNodeWithText(UsageWords.place(deleted)).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(UsageTags.agent(deleted.name)).assertDoesNotExist()
        composeRule.onNodeWithTag(UsageTags.agent("Split the scheduler")).performScrollTo().performClick()
        assertTrue(actions.single() is UsageAction.OpenAgent)
    }
}
