package sh.amux.features

import sh.amux.design.ThumbTarget
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.window.Dialog
import sh.amux.design.AmuxPanel
import sh.amux.design.AmuxTheme
import sh.amux.design.Space

/** Semantic test tags for account sign-in, removal, and deletion sheets and dialogs. */
object AccountSheetTags {
    const val SIGN_IN_RESULT_BODY: String = "account.sign-in-result.body"
    const val SIGN_IN_RESULT_TRY_AGAIN: String = "account.sign-in-result.try-again"
    const val SIGN_IN_RESULT_KEEP: String = "account.sign-in-result.keep"
    const val SIGN_IN_RESULT_DISMISS: String = "account.sign-in-result.dismiss"
}

// =============================================================================
// Sign-in result dialog (mismatched account OR sign-in failure)
// =============================================================================

/** Outcome requiring user attention after a browser sign-in completes. */
@Immutable
sealed interface SignInResultUi {
    data class Mismatched(
        val expectedEmail: String,
        val signedInEmail: String,
    ) : SignInResultUi

    data class Failed(
        val reason: String,
    ) : SignInResultUi
}

/** What can be done about it. */
sealed interface SignInResultAction {
    data object TryAgain : SignInResultAction
    data object KeepSignedInAccount : SignInResultAction
    data object Dismiss : SignInResultAction
}

/** Modal dialog presenting a browser sign-in mismatch or refusal. */
@Composable
fun SignInResultDialog(
    result: SignInResultUi,
    onAction: (SignInResultAction) -> Unit,
) {
    Dialog(onDismissRequest = { onAction(SignInResultAction.Dismiss) }) {
        SignInResultDialogContent(
            result = result,
            onAction = onAction,
        )
    }
}

/** What [SignInResultDialog] holds. */
@Composable
internal fun SignInResultDialogContent(
    result: SignInResultUi,
    onAction: (SignInResultAction) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    AmuxPanel(
        shape = RoundedCornerShape(AmuxTheme.metrics.floatRadius),
        modifier = modifier
            .fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            when (result) {
                is SignInResultUi.Mismatched -> {
                    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                        Text(
                            text = stringResource(R.string.account_sheet_mismatch_title),
                            style = AmuxTheme.typography.identifier,
                            color = colors.ink,
                        )
                        Text(
                            text = stringResource(
                                R.string.account_sheet_mismatch_detail,
                                result.signedInEmail,
                                result.expectedEmail,
                            ),
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            modifier = Modifier.testTag(AccountSheetTags.SIGN_IN_RESULT_BODY),
                        )
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        AmuxActionButton(
                            label = stringResource(R.string.account_sheet_mismatch_try_again),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { onAction(SignInResultAction.TryAgain) },
                            modifier = Modifier.testTag(AccountSheetTags.SIGN_IN_RESULT_TRY_AGAIN),
                        )
                        AmuxActionButton(
                            label = stringResource(
                                R.string.account_sheet_mismatch_continue,
                                result.signedInEmail,
                            ),
                            kind = ActionButtonKind.Outline,
                            fillWidth = true,
                            onClick = { onAction(SignInResultAction.KeepSignedInAccount) },
                            modifier = Modifier.testTag(AccountSheetTags.SIGN_IN_RESULT_KEEP),
                        )
                        TextButton(
                            onClick = { onAction(SignInResultAction.Dismiss) },
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = ThumbTarget.MinSize)
                                .testTag(AccountSheetTags.SIGN_IN_RESULT_DISMISS),
                        ) {
                            Text(
                                text = stringResource(R.string.action_cancel),
                                style = AmuxTheme.typography.bodyEmphasis,
                                color = colors.inkMuted,
                            )
                        }
                    }
                }
                is SignInResultUi.Failed -> {
                    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                        Text(
                            text = stringResource(R.string.account_sheet_failed_title),
                            style = AmuxTheme.typography.identifier,
                            color = colors.ink,
                        )
                        Text(
                            text = result.reason,
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            modifier = Modifier.testTag(AccountSheetTags.SIGN_IN_RESULT_BODY),
                        )
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        AmuxActionButton(
                            label = stringResource(R.string.account_sheet_failed_try_again),
                            kind = ActionButtonKind.Primary,
                            fillWidth = true,
                            onClick = { onAction(SignInResultAction.TryAgain) },
                            modifier = Modifier.testTag(AccountSheetTags.SIGN_IN_RESULT_TRY_AGAIN),
                        )
                        AmuxActionButton(
                            label = stringResource(R.string.account_sheet_failed_dismiss),
                            kind = ActionButtonKind.Outline,
                            fillWidth = true,
                            onClick = { onAction(SignInResultAction.Dismiss) },
                            modifier = Modifier.testTag(AccountSheetTags.SIGN_IN_RESULT_DISMISS),
                        )
                    }
                }
            }
        }
    }
}
