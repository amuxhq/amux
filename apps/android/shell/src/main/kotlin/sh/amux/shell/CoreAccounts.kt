package sh.amux.shell

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import sh.amux.appcore.AccountsAct
import sh.amux.appcore.Act
import sh.amux.appcore.AccountView
import sh.amux.appcore.AccountsView
import sh.amux.appcore.Appearance
import sh.amux.appcore.AppearanceView
import sh.amux.appcore.NotificationsView
import sh.amux.appcore.Notifying
import sh.amux.appcore.DeletionFailure
import sh.amux.appcore.ExportView
import sh.amux.appcore.LeavingQuestion
import sh.amux.appcore.Offer
import sh.amux.appcore.ProfileLine
import sh.amux.appcore.Seller
import sh.amux.appcore.SettingsPage
import sh.amux.appcore.Standing
import sh.amux.features.AccountSwitcherContent
import sh.amux.features.DeleteAccountAction
import sh.amux.features.DeleteAccountPhaseUi
import sh.amux.features.DeleteAccountSheet
import sh.amux.features.DeleteAccountSheetState
import sh.amux.features.DiagnosticsExportState
import sh.amux.features.RemoveAccountAction
import sh.amux.features.RemoveAccountDialog
import sh.amux.features.RemoveAccountState
import sh.amux.features.SettingsAccountItem
import sh.amux.features.SettingsAction
import sh.amux.features.SettingsAppearance
import sh.amux.features.SettingsEntitlementBadge
import sh.amux.features.SettingsNotificationStatus
import sh.amux.features.SettingsScreen
import sh.amux.features.SettingsScreenState
import sh.amux.features.act
import sh.amux.features.notTaken
import sh.amux.features.rememberHeldWords
import sh.amux.words.AccountWords

/** What Settings shows that is the phone's own rather than its core's: what it is. */
data class PhoneLocal(
    val appVersion: String = "",
    val diagnostics: DiagnosticsExportState = DiagnosticsExportState.Idle,
)

/** The account a line is of, by the id the old screens keep. */
private val ProfileLine.id: String
    get() = profile.toString()

private val ProfileLine.signedIn: Boolean
    get() = standing != Standing.NO_ACCOUNT && standing != Standing.SIGNED_OUT

/**
 * The phone's Settings: its accounts and its amux's switches from the core,
 * the rest from [local]. What only the app can do goes to [onLocal].
 */
@Composable
internal fun CoreSettings(
    accounts: AccountsView?,
    account: AccountView?,
    settings: SettingsPage?,
    export: ExportView?,
    appearance: AppearanceView?,
    notifications: NotificationsView?,
    local: PhoneLocal,
    press: (Offer) -> Unit,
    back: () -> Unit,
    onLocal: (SettingsAction) -> Unit,
) {
    val lines = accounts?.accounts.orEmpty()
    val named = lines.filter { it.standing != Standing.NO_ACCOUNT }
    val switches = settings?.settings
    val line = { id: String -> lines.firstOrNull { it.id == id } }
    val adding = lines.any { it.standing == Standing.NO_ACCOUNT && it.signingIn } ||
        (account?.signingIn != null && named.none { it.signingIn })
    var fingerprintCopied by remember { mutableStateOf(false) }
    SettingsScreen(
        state = SettingsScreenState(
            accounts = named.map { it.settingsItem() },
            addingAccount = adding,
            appearance = appearance?.wearing?.settings() ?: SettingsAppearance.System,
            notificationStatus = when (notifications?.notifying) {
                Notifying.ALLOWED -> SettingsNotificationStatus.Enabled
                Notifying.DENIED -> SettingsNotificationStatus.Off
                Notifying.NOT_ASKED, null -> SettingsNotificationStatus.NotAsked
            },
            // Only a phone that says whether it may notify has the row.
            pushDeliveryComingSoon = notifications == null,
            shareUsage = switches?.telemetry?.on ?: false,
            autoReports = switches?.autoReports?.on ?: false,
            diagnosticsExport = export?.failed?.let { DiagnosticsExportState.Failed(notTaken(it)) } ?: local.diagnostics,
            deviceName = switches?.name?.words?.text.orEmpty(),
            deviceFingerprint = settings?.deviceFingerprint.orEmpty(),
            fingerprintCopied = fingerprintCopied,
            appVersion = local.appVersion,
        ),
        onAction = { action ->
            when (action) {
                SettingsAction.Back -> back()
                SettingsAction.SignIn ->
                    (lines.firstOrNull { it.inFront } ?: lines.firstOrNull { it.standing == Standing.NO_ACCOUNT })
                        ?.let { press(it.signIn) } ?: accounts?.let { press(it.add) }
                SettingsAction.AddAccount -> accounts?.let { press(it.add) }
                is SettingsAction.SelectAccount -> line(action.accountId)?.let { press(it.switch) }
                is SettingsAction.SignInAgain -> line(action.accountId)?.let { press(it.signIn) }
                is SettingsAction.SignOut -> line(action.accountId)?.let { press(it.signOut) }
                is SettingsAction.ManageSubscription -> line(action.accountId)?.let { press(it.getPro) }
                is SettingsAction.RemoveAccount -> line(action.accountId)?.let { press(it.remove) }
                is SettingsAction.DeleteAccount -> line(action.accountId)?.let { press(it.delete) }
                is SettingsAction.SetShareUsage -> switches?.let { press(it.telemetry.flip) }
                is SettingsAction.SetAutoReports -> switches?.let { press(it.autoReports.flip) }
                is SettingsAction.SetAppearance ->
                    appearance?.choices?.firstOrNull { it.appearance.settings() == action.appearance }?.let { press(it.choose) }
                SettingsAction.EnableNotifications, SettingsAction.OpenNotificationSettings -> notifications?.let { press(it.turnOn) }
                SettingsAction.ExportDiagnostics -> export?.let { press(it.export) } ?: onLocal(action)
                is SettingsAction.CopyFingerprint -> {
                    fingerprintCopied = true
                    onLocal(action)
                }
                else -> onLocal(action)
            }
        },
    )
}

private fun Appearance.settings(): SettingsAppearance = when (this) {
    Appearance.SYSTEM -> SettingsAppearance.System
    Appearance.LIGHT -> SettingsAppearance.Light
    Appearance.DARK -> SettingsAppearance.Dark
}

private fun ProfileLine.settingsItem() = SettingsAccountItem(
    id = id,
    name = name.ifEmpty { email },
    email = email,
    line = AccountWords.line(signedIn = signedIn, computers = seen?.devices?.toInt(), email = email),
    signedIn = signedIn,
    selected = inFront,
    expired = standing == Standing.SIGN_IN_AGAIN,
    entitlementBadge = if (standing == Standing.PRO || (standing != Standing.FREE && seen?.pro == true)) {
        SettingsEntitlementBadge.Pro
    } else {
        SettingsEntitlementBadge.Free
    },
    signingIn = signingIn,
)

/** The accounts on this phone, switched between in the sheet the core opens. */
@Composable
internal fun CoreAccountsSheet(
    accounts: AccountsView,
    press: (Offer) -> Unit,
    usage: () -> Unit,
    settings: (() -> Unit)?,
) {
    val line = { id: String -> accounts.accounts.firstOrNull { it.id == id } }
    AccountSwitcherContent(
        accounts = accounts.accounts.filter { it.standing != Standing.NO_ACCOUNT }.map(::accountUi),
        onSelectAccount = { id -> line(id)?.let { press(it.switch) } },
        onSignInAgain = { id -> line(id)?.let { press(it.signIn) } },
        onAddAccount = { press(accounts.add) },
        onOpenUsage = usage,
        onOpenSettings = { settings?.invoke() },
    )
}

/** What the core asks before an account leaves this phone. */
@Composable
internal fun LeavingQuestionDialog(question: LeavingQuestion, press: (Offer) -> Unit, act: (Act) -> Unit) {
    when (question) {
        is LeavingQuestion.Remove -> RemoveAccountDialog(
            state = RemoveAccountState(accountId = question.profile.toString(), email = question.email),
            onAction = { action ->
                when (action) {
                    is RemoveAccountAction.Confirm -> press(question.remove)
                    RemoveAccountAction.Cancel -> press(question.cancel)
                }
            },
        )
        is LeavingQuestion.Delete -> {
            val typed = rememberHeldWords(question.typed)
            DeleteAccountSheet(
                state = DeleteAccountSheetState(
                    accountId = question.profile.toString(),
                    email = question.email,
                    typedEmail = question.typed.words.text,
                    phase = when (val failed = question.failed) {
                        null -> DeleteAccountPhaseUi.Asking
                        is DeletionFailure.Refused -> DeleteAccountPhaseUi.Failed(failed.v1)
                        DeletionFailure.CouldNotTell -> DeleteAccountPhaseUi.Failed(stringResource(R.string.shell_delete_could_not_tell))
                        DeletionFailure.Unrecognised -> DeleteAccountPhaseUi.Failed(stringResource(R.string.shell_delete_unrecognised))
                    },
                ),
                onAction = { action ->
                    when (action) {
                        is DeleteAccountAction.TypeEmail ->
                            typed.typed(action.text)?.let { act(Act.Accounts(AccountsAct.EmailTyped(it))) }
                        DeleteAccountAction.ConfirmDelete, DeleteAccountAction.TryAgain -> press(question.delete)
                        is DeleteAccountAction.OpenBillingPortal -> Unit
                        DeleteAccountAction.Cancel -> press(question.cancel)
                    }
                },
            )
        }
        is LeavingQuestion.Renews -> DeleteAccountSheet(
            state = DeleteAccountSheetState(
                accountId = question.profile.toString(),
                email = question.email,
                phase = DeleteAccountPhaseUi.Blocked(
                    providerPlace = if (question.at == Seller.GOOGLE_PLAY) "Google Play" else "the App Store",
                    manageUrl = "",
                ),
            ),
            onAction = { action ->
                when (action) {
                    is DeleteAccountAction.OpenBillingPortal -> press(question.stop)
                    DeleteAccountAction.Cancel -> press(question.cancel)
                    else -> Unit
                }
            },
        )
    }
}
