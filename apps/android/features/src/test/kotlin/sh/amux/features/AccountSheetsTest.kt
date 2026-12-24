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
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AccountSheetsTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun signInResultMismatchedShowsExpectedAndSignedInEmailsAndEmitsActions() {
        val actions = mutableListOf<SignInResultAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, reducedMotion = true) {
                SignInResultDialogContent(
                    result = SignInResultUi.Mismatched(
                        expectedEmail = "ada@example.com",
                        signedInEmail = "other@example.com",
                    ),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_BODY).assertIsDisplayed()
        composeRule.onNodeWithText("You signed in as other@example.com, not ada@example.com.")
            .assertIsDisplayed()

        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_TRY_AGAIN).performClick()
        assertEquals(SignInResultAction.TryAgain, actions.last())

        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_KEEP).performClick()
        assertEquals(SignInResultAction.KeepSignedInAccount, actions.last())

        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_DISMISS).performClick()
        assertEquals(SignInResultAction.Dismiss, actions.last())
    }

    @Test
    fun signInResultFailedDisplaysReasonAndEmitsTryAgainAndDismiss() {
        val actions = mutableListOf<SignInResultAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, reducedMotion = true) {
                SignInResultDialogContent(
                    result = SignInResultUi.Failed(reason = "amux.sh did not answer"),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithText("amux.sh did not answer").assertIsDisplayed()
        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_TRY_AGAIN).performClick()
        assertEquals(SignInResultAction.TryAgain, actions.last())

        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_DISMISS).performClick()
        assertEquals(SignInResultAction.Dismiss, actions.last())
    }
}
