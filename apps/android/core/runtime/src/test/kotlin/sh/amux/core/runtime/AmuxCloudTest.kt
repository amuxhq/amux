package sh.amux.core.runtime

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import sh.amux.appvalues.AccountAccess
import sh.amux.appvalues.AccountFailure
import sh.amux.appvalues.AccountGrant
import sh.amux.appvalues.AccountReply
import sh.amux.appvalues.AccountRequest
import sh.amux.appvalues.DeletionAnswer
import sh.amux.appvalues.IssuedSession
import sh.amux.appvalues.PurchaseSource
import sh.amux.appvalues.PushEnvironment
import sh.amux.appvalues.PushRegistration
import sh.amux.appvalues.PushTransport
import sh.amux.appvalues.SignInPage
import sh.amux.appvalues.StorePurchase

/**
 * The phone's own part of the account service: the sign-in hand-off, which
 * token each call carries, what is let go of when, and how each answer reads
 * here. The requests, the answers' shapes and the decisions between them are
 * the shared client's, tested with it in Rust.
 */
class AmuxCloudTest {
    private val endpoint = CloudEndpoint(baseUrl = "https://amux.test")
    private val page = SignInPage(
        url = "https://amux.test/sign-in/app?state=s1",
        callbackScheme = "amux",
        verifier = "v1",
        state = "s1",
    )
    private val callback = "amux://callback?code=c1&state=s1"
    private val presenter = WebAuthPresenter { _, _ -> callback }
    private val host = HostId.parse("6f1c2a52-6d1f-4a39-9d0e-2b1d3c4e5f60")!!

    /** Signs `ada` in with each of [tokens] in turn, answers everything else with [rest], and keeps every call. */
    private class Script(
        private val page: SignInPage,
        private val tokens: ArrayDeque<String>,
        var rest: (AccountRequest) -> AccountReply,
    ) : AccountCalls {
        val asked = mutableListOf<AccountRequest>()

        override suspend fun call(request: AccountRequest): Result<AccountReply> {
            asked += request
            return Result.success(
                when (request) {
                    is AccountRequest.StartSignIn -> AccountReply.SignInPage(page)
                    is AccountRequest.FinishSignIn -> AccountReply.SignedIn(
                        IssuedSession(
                            token = tokens.removeFirst(),
                            account = "ada",
                            email = "ada@example.com",
                            name = "Ada",
                            picture = null,
                        ),
                    )
                    else -> rest(request)
                },
            )
        }
    }

    private fun script(
        tokens: List<String> = listOf("tok-1"),
        rest: (AccountRequest) -> AccountReply = { AccountReply.Done },
    ) = Script(page, ArrayDeque(tokens), rest)

    private suspend fun expect(expected: CloudError, act: suspend () -> Unit) {
        try {
            act()
            fail("expected $expected")
        } catch (e: CloudException) {
            assertEquals(expected, e.error)
        }
    }

    @Test
    fun signInOpensThePageTheClientMadeAndHandsTheCallbackBack() = runTest {
        val script = script()
        var opened: Pair<String, String>? = null
        val presenter = WebAuthPresenter { url, scheme ->
            opened = url to scheme
            callback
        }
        val returning = SignedInAccount(AccountId("ada"), "ada+phone@example.com")
        val account = AmuxCloudService(endpoint, script).signIn(SignInIntent.Returning(returning), presenter)

        assertEquals(SignedInAccount(AccountId("ada"), "ada@example.com", "Ada", null), account)
        assertEquals(page.url to "amux", opened)
        assertEquals(
            listOf(
                AccountRequest.StartSignIn(cloud = "https://amux.test", loginHint = "ada+phone@example.com"),
                AccountRequest.FinishSignIn(cloud = "https://amux.test", page = page, callback = callback),
            ),
            script.asked,
        )
    }

    @Test
    fun failuresReadInTheAppsWords() = runTest {
        val cases = listOf(
            AccountFailure.Unauthenticated to CloudError.Unauthenticated,
            AccountFailure.Timeout to CloudError.Timeout,
            AccountFailure.Network(message = "offline") to CloudError.Network("offline"),
            AccountFailure.NoSubscription to CloudError.Refused("this account has no subscription"),
            AccountFailure.NotThisAccount to CloudError.Refused("that is not this account’s address"),
            AccountFailure.OtherSignIn to CloudError.Refused("that sign-in answered a different request"),
            AccountFailure.NoSignIn to CloudError.Refused("amux.sh sent no sign-in back"),
            AccountFailure.Unreadable to CloudError.Refused("amux.sh answered in a shape this app does not know"),
            AccountFailure.Refused(reason = "not for you") to CloudError.Refused("not for you"),
            AccountFailure.Refused(reason = null) to CloudError.Refused("amux.sh refused the request"),
        )
        for ((failure, expected) in cases) {
            val cloud = AmuxCloudService(endpoint, script { AccountReply.Failed(failure) })
            val account = cloud.signIn(SignInIntent.Adding, presenter)
            expect(expected) {
                cloud.recordPurchase(account.id, SignedPurchase(id = "GPA.1", productId = "monthly", signed = "tok"))
            }
        }
    }

    @Test
    fun purchasesDevicesAndTheAccessReadCarryTheAccountsToken() = runTest {
        val script = script()
        val cloud = AmuxCloudService(endpoint, script)
        val account = cloud.signIn(SignInIntent.Adding, presenter)

        cloud.recordPurchase(account.id, SignedPurchase(id = "GPA.1", productId = "monthly", signed = "purchase-token"))
        cloud.registerDevice(account.id, host, PushDevice("fcm-token", PushDevice.Environment.Production))
        cloud.removeDevice(account.id, host)
        script.rest = {
            AccountReply.Access(
                AccountAccess.Active(grant = AccountGrant.Purchased(PurchaseSource.APP_STORE), renewsAtMs = 42),
            )
        }
        val entitlement = cloud.entitlement(account.id)

        assertEquals(Entitlement.Active(Grant.Purchased(EntitlementSource.AppStore), renewsAtMs = 42), entitlement)
        assertEquals(
            listOf(
                AccountRequest.RecordPurchase(
                    cloud = "https://amux.test",
                    token = "tok-1",
                    purchase = StorePurchase.PlayStore(purchaseToken = "purchase-token", productId = "monthly"),
                ),
                AccountRequest.RegisterDevice(
                    cloud = "https://amux.test",
                    token = "tok-1",
                    host = "6f1c2a52-6d1f-4a39-9d0e-2b1d3c4e5f60",
                    device = PushRegistration(PushTransport.FCM, PushEnvironment.PRODUCTION, "fcm-token"),
                ),
                AccountRequest.RemoveDevice(
                    cloud = "https://amux.test",
                    token = "tok-1",
                    host = "6f1c2a52-6d1f-4a39-9d0e-2b1d3c4e5f60",
                ),
                AccountRequest.Access(cloud = "https://amux.test", token = "tok-1", store = PurchaseSource.PLAY_STORE),
            ),
            script.asked.drop(2),
        )
    }

    @Test
    fun aBearerIsBorrowedFromTheRuntimeWhenNoneIsHeld() = runTest {
        val script = script { AccountReply.Access(AccountAccess.NotEntitled) }
        val cloud = AmuxCloudService(endpoint, script)
        cloud.lend { if (it == AccountId("ada")) "lent-1" else "" }

        assertEquals(Entitlement.None, cloud.entitlement(AccountId("ada")))
        assertEquals(
            AccountRequest.Access(cloud = "https://amux.test", token = "lent-1", store = PurchaseSource.PLAY_STORE),
            script.asked.single(),
        )
        // An empty bearer is no bearer, and nothing is asked without one.
        expect(CloudError.Unauthenticated) { cloud.entitlement(AccountId("bo")) }
        assertEquals(1, script.asked.size)
    }

    @Test
    fun deletionSendsWhatWasTypedAndReadsWhereToStopABlockingSubscription() = runTest {
        val script = script {
            AccountReply.Deletion(DeletionAnswer.Blocked(source = PurchaseSource.WEB, manageUrl = "https://billing.test/1"))
        }
        val cloud = AmuxCloudService(endpoint, script)
        val account = cloud.signIn(SignInIntent.Adding, presenter)

        val blocked = cloud.requestDeletion(account.id, " ada@example.com ")
        assertEquals(DeletionOutcome.BlockedByRenewal(EntitlementSource.Web, "https://billing.test/1"), blocked)
        assertEquals(
            AccountRequest.DeleteAccount(
                cloud = "https://amux.test",
                token = "tok-1",
                typedAddress = " ada@example.com ",
                store = PurchaseSource.PLAY_STORE,
            ),
            script.asked.last(),
        )

        script.rest = { AccountReply.Deletion(DeletionAnswer.Deleted) }
        assertEquals(DeletionOutcome.Deleted, cloud.requestDeletion(account.id, "ada@example.com"))
        assertNull("a deleted account's session is gone", cloud.handOver(account.id))
    }

    @Test
    fun forgetSessionRevokesOnlyBeforeHandOver() = runTest {
        val script = script(listOf("tok-1", "tok-2"))
        val cloud = AmuxCloudService(endpoint, script)

        val unkept = cloud.signIn(SignInIntent.Adding, presenter)
        cloud.forgetSession(unkept.id)
        assertEquals(AccountRequest.SignOut(cloud = "https://amux.test", token = "tok-1"), script.asked.last())

        val kept = cloud.signIn(SignInIntent.Adding, presenter)
        assertEquals(Handover("https://amux.test", "tok-2"), cloud.handOver(kept.id))
        assertNull("handed over once", cloud.handOver(kept.id))
        val asked = script.asked.size
        cloud.forgetSession(kept.id)
        assertEquals("the runtime's own sign-out revokes it", asked, script.asked.size)
    }

    @Test
    fun aStaleUnauthorizedDoesNotEvictANewerSession() = runTest {
        val script = script(listOf("tok-1", "tok-2")) { AccountReply.Failed(AccountFailure.Unauthenticated) }
        val reached = CompletableDeferred<Unit>()
        val release = CompletableDeferred<Unit>()
        val calls = AccountCalls { request ->
            if (request is AccountRequest.Access && request.token == "tok-1") {
                reached.complete(Unit)
                release.await()
            }
            script.call(request)
        }
        val cloud = AmuxCloudService(endpoint, calls)
        val account = cloud.signIn(SignInIntent.Adding, presenter)
        val stale = async { runCatching { cloud.entitlement(account.id) } }
        reached.await()

        cloud.signIn(SignInIntent.Adding, presenter)
        release.complete(Unit)
        assertTrue(stale.await().isFailure)

        assertEquals("tok-2", cloud.handOver(account.id)?.sessionToken)
        // A refusal of the token in use lets it go.
        expect(CloudError.Unauthenticated) { cloud.removeDevice(account.id, host) }
    }

    @Test
    fun theBridgedClientMakesASignInPage() = runTest {
        val reply = BridgedAccountCalls.call(AccountRequest.StartSignIn(cloud = "https://amux.test", loginHint = null))
        val made = (reply.getOrThrow() as AccountReply.SignInPage).v1
        assertTrue(made.url, made.url.startsWith("https://amux.test/sign-in/app?"))
        assertEquals("amux", made.callbackScheme)
        assertTrue(made.verifier.isNotEmpty())
    }
}
