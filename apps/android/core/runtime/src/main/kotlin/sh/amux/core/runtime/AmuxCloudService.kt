package sh.amux.core.runtime

import java.net.URI
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import sh.amux.values.AccountAccess
import sh.amux.values.AccountFailure
import sh.amux.values.AccountGrant
import sh.amux.values.AccountReply
import sh.amux.values.AccountRequest
import sh.amux.values.DeletionAnswer
import sh.amux.values.PurchaseSource
import sh.amux.values.PushEnvironment
import sh.amux.values.PushRegistration
import sh.amux.values.PushTransport
import sh.amux.values.StatelessRequest
import sh.amux.values.StorePurchase

/** Where the account service lives, and the pages of it this app opens. */
data class CloudEndpoint(
    val baseUrl: String,
) {
    private val normalizedBase: String = baseUrl.trimEnd('/')

    val host: String
        get() = try {
            URI(normalizedBase).host?.takeIf { it.isNotBlank() } ?: normalizedBase
        } catch (_: Exception) {
            normalizedBase
        }

    val supportUrl: String get() = "$normalizedBase/support"
    val privacyUrl: String get() = "$normalizedBase/privacy-policy/"
    val accountPageUrl: String get() = "$normalizedBase/account"

    companion object {
        val Production: CloudEndpoint = CloudEndpoint(baseUrl = "https://amux.sh")
    }
}

/** How an account call reaches the shared client: through the bridge, or in a test, a script. */
fun interface AccountCalls {
    suspend fun call(request: AccountRequest): Result<AccountReply>
}

/**
 * The shared client, through the bridge. A call blocks until the service
 * answers, so it is made on the IO dispatcher.
 */
object BridgedAccountCalls : AccountCalls {
    override suspend fun call(request: AccountRequest): Result<AccountReply> =
        withContext(Dispatchers.IO) { Bridge.request<AccountReply>(StatelessRequest.Account(request)) }
}

/**
 * The account service as this app calls it.
 *
 * The calls, their answers and the decisions between them are the shared
 * client's ([AccountRequest]), so the Android and iPhone apps cannot drift
 * apart. What is left here is the phone's own part: the browser sign-in, and
 * holding a sign-in's session token in memory until the runtime keeps it.
 */
class AmuxCloudService(
    override val endpoint: CloudEndpoint = CloudEndpoint.Production,
    private val calls: AccountCalls = BridgedAccountCalls,
) : CloudService {
    private data class Session(
        val token: String,
        var handedOver: Boolean = false,
    )

    private val mutex = Mutex()
    private val sessions = mutableMapOf<AccountId, Session>()
    private var lender: (suspend (AccountId) -> String?)? = null
    private val cloud: String get() = endpoint.baseUrl

    override suspend fun handOver(id: AccountId): Handover? = mutex.withLock {
        val session = sessions[id] ?: return null
        if (session.handedOver || session.token.isEmpty()) return null
        session.handedOver = true
        Handover(
            cloudUrl = endpoint.baseUrl,
            sessionToken = session.token,
        )
    }

    override suspend fun forgetSession(id: AccountId) {
        val removed = mutex.withLock { sessions.remove(id) }
        if (removed == null || removed.handedOver || removed.token.isEmpty()) return
        calls.call(AccountRequest.SignOut(cloud = cloud, token = removed.token))
    }

    override suspend fun lend(lender: suspend (AccountId) -> String?) {
        mutex.withLock { this.lender = lender }
    }

    override suspend fun signIn(
        intent: SignInIntent,
        presenter: WebAuthPresenter,
    ): SignedInAccount {
        val hint = (intent as? SignInIntent.Returning)?.account?.email
        val page = (ask(AccountRequest.StartSignIn(cloud = cloud, loginHint = hint)) as? AccountReply.SignInPage)
            ?.value
            ?: throw failure(AccountFailure.Unreadable)
        val callback = presenter.present(page.url, page.callbackScheme)
        val issued = (
            ask(AccountRequest.FinishSignIn(cloud = cloud, page = page, callback = callback))
                as? AccountReply.SignedIn
            )?.value
            ?: throw failure(AccountFailure.Unreadable)
        val id = AccountId(issued.account)
        mutex.withLock { sessions[id] = Session(token = issued.token) }
        return SignedInAccount(
            id = id,
            email = issued.email,
            displayName = issued.name,
            pictureUrl = issued.picture,
        )
    }

    override suspend fun entitlement(id: AccountId): Entitlement {
        val reply = ask(id) { AccountRequest.Access(cloud = cloud, token = it, store = PurchaseSource.PlayStore) }
        val access = (reply as? AccountReply.Access)?.value ?: throw failure(AccountFailure.Unreadable)
        return entitlementOf(access)
    }

    override suspend fun recordPurchase(id: AccountId, purchase: SignedPurchase) {
        val signed = StorePurchase.PlayStore(purchaseToken = purchase.signed, productId = purchase.productId)
        done(id) { AccountRequest.RecordPurchase(cloud = cloud, token = it, purchase = signed) }
    }

    override suspend fun registerDevice(id: AccountId, host: HostId, device: PushDevice) {
        val registration = PushRegistration(
            transport = PushTransport.Fcm,
            environment = when (device.environment) {
                PushDevice.Environment.Sandbox -> PushEnvironment.Sandbox
                PushDevice.Environment.Production -> PushEnvironment.Production
            },
            token = device.token,
        )
        done(id) {
            AccountRequest.RegisterDevice(cloud = cloud, token = it, host = host.toString(), device = registration)
        }
    }

    override suspend fun removeDevice(id: AccountId, host: HostId) {
        done(id) { AccountRequest.RemoveDevice(cloud = cloud, token = it, host = host.toString()) }
    }

    override suspend fun requestDeletion(
        id: AccountId,
        confirmedEmail: String,
    ): DeletionOutcome {
        val reply = ask(id) {
            AccountRequest.DeleteAccount(
                cloud = cloud,
                token = it,
                typedAddress = confirmedEmail,
                store = PurchaseSource.PlayStore,
            )
        }
        return when (val answer = (reply as? AccountReply.Deletion)?.value) {
            DeletionAnswer.Deleted -> {
                mutex.withLock { sessions.remove(id) }
                DeletionOutcome.Deleted
            }
            is DeletionAnswer.Blocked -> DeletionOutcome.BlockedByRenewal(
                source = sourceOf(answer.source),
                manageUrl = answer.manageUrl,
            )
            null -> throw failure(AccountFailure.Unreadable)
        }
    }

    /**
     * A bearer for an account: the opaque session token its sign-in obtained
     * in this launch, or the one borrowed from the runtime's profile.
     */
    private suspend fun bearer(id: AccountId): String {
        val held = mutex.withLock { sessions[id]?.token?.takeIf { it.isNotEmpty() } }
        if (held != null) return held
        val currentLender = mutex.withLock { lender } ?: throw CloudException(CloudError.Unauthenticated)
        return currentLender(id)?.takeIf { it.isNotEmpty() }
            ?: throw CloudException(CloudError.Unauthenticated)
    }

    /**
     * Asks as an account. A token the service no longer takes is let go of,
     * unless a newer sign-in replaced it while the call was out.
     */
    private suspend fun ask(id: AccountId, request: (String) -> AccountRequest): AccountReply {
        val token = bearer(id)
        try {
            return ask(request(token))
        } catch (e: CloudException) {
            if (e.error == CloudError.Unauthenticated) {
                mutex.withLock {
                    if (sessions[id]?.token == token) sessions.remove(id)
                }
            }
            throw e
        }
    }

    private suspend fun done(id: AccountId, request: (String) -> AccountRequest) {
        if (ask(id, request) != AccountReply.Done) throw failure(AccountFailure.Unreadable)
    }

    private suspend fun ask(request: AccountRequest): AccountReply {
        val reply = calls.call(request).getOrElse {
            throw CloudException(CloudError.Refused(it.message ?: it.toString()))
        }
        if (reply is AccountReply.Failed) throw failure(reply.value)
        return reply
    }

    companion object {
        /**
         * What a failure means, in this app's words. `NoSubscription` is not
         * a failure to report but the gate the home screen already draws, so
         * it is said in the words that screen uses.
         */
        internal fun errorOf(failure: AccountFailure): CloudError = when (failure) {
            AccountFailure.Unauthenticated -> CloudError.Unauthenticated
            AccountFailure.Timeout -> CloudError.Timeout
            is AccountFailure.Network -> CloudError.Network(failure.message)
            AccountFailure.NoSubscription -> CloudError.Refused("this account has no subscription")
            AccountFailure.NotThisAccount -> CloudError.Refused("that is not this account’s address")
            AccountFailure.OtherSignIn -> CloudError.Refused("that sign-in answered a different request")
            AccountFailure.NoSignIn -> CloudError.Refused("amux.sh sent no sign-in back")
            AccountFailure.Unreadable -> CloudError.Refused("amux.sh answered in a shape this app does not know")
            is AccountFailure.Refused -> CloudError.Refused(failure.reason ?: "amux.sh refused the request")
        }

        private fun failure(failure: AccountFailure): CloudException = CloudException(errorOf(failure))

        internal fun entitlementOf(access: AccountAccess): Entitlement = when (access) {
            AccountAccess.NotEntitled -> Entitlement.None
            is AccountAccess.Active -> Entitlement.Active(grant = grantOf(access.grant), renewsAtMs = access.renewsAtMs)
            is AccountAccess.Lapsed -> Entitlement.Lapsed(grant = grantOf(access.grant), endedAtMs = access.endedAtMs)
        }

        private fun grantOf(grant: AccountGrant): Grant = when (grant) {
            is AccountGrant.Purchased -> Grant.Purchased(sourceOf(grant.value))
            AccountGrant.Granted -> Grant.Granted
        }

        private fun sourceOf(source: PurchaseSource): EntitlementSource = when (source) {
            PurchaseSource.AppStore -> EntitlementSource.AppStore
            PurchaseSource.PlayStore -> EntitlementSource.PlayStore
            PurchaseSource.Web -> EntitlementSource.Web
        }
    }
}
