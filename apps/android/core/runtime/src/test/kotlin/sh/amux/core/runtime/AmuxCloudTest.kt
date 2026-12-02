package sh.amux.core.runtime

import java.net.URI
import java.nio.charset.StandardCharsets
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class AmuxCloudTest {
    private fun jsonResponse(code: Int, body: String): CloudHttpResponse =
        CloudHttpResponse(code, body.toByteArray(StandardCharsets.UTF_8))

    @Test
    fun pkceChallengeAndAuthorizeUrlFollowCloudContract() {
        // RFC 7636 Appendix B test vector.
        val verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
        assertEquals(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
            AmuxCloudService.challenge(verifier),
        )

        val cloud = AmuxCloudService(transport = { error("no network") })
        assertEquals("https://amux.sh/privacy-policy/", CloudEndpoint.Production.privacyUrl)
        assertEquals(
            "https://staging.amux.sh/privacy-policy/",
            CloudEndpoint.Production.copy(baseUrl = "https://staging.amux.sh/").privacyUrl,
        )
        val account = SignedInAccount(AccountId("u1"), "ada+phone@example.com")
        val url = cloud.authorizeUrl(
            verifier = verifier,
            state = "state-123",
            intent = SignInIntent.Returning(account),
        )
        assertTrue(url.startsWith("https://amux.sh/sign-in/app?"))
        assertTrue(url.contains("client=mobile"))
        assertTrue(url.contains("challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"))
        assertTrue(url.contains("state=state-123"))
        assertTrue(url.contains("prompt=select_account"))
        // `+` in email MUST be encoded as `%2B`, never left unencoded.
        assertTrue("expected %2B in login_hint, got $url", url.contains("login_hint=ada%2Bphone%40example.com"))
        // Legacy OAuth/OIDC query parameters are no longer sent.
        assertFalse(url.contains("client_id="))
        assertFalse(url.contains("response_type="))
        assertFalse(url.contains("redirect_uri="))
        assertFalse(url.contains("scope="))
        assertFalse(url.contains("code_challenge_method="))

        // Adding intent omits login_hint.
        val addingUrl = cloud.authorizeUrl(
            verifier = verifier,
            state = "state-456",
            intent = SignInIntent.Adding,
        )
        assertTrue(addingUrl.startsWith("https://amux.sh/sign-in/app?"))
        assertFalse(addingUrl.contains("login_hint="))

        // Callback parsing verifies state and errors.
        assertEquals(
            "abc",
            AmuxCloudService.parseCallbackCode("amux://callback?code=abc&state=state-123", "state-123"),
        )
        try {
            AmuxCloudService.parseCallbackCode("amux://callback?code=abc&state=wrong", "state-123")
            fail("expected state mismatch")
        } catch (e: CloudException) {
            assertTrue(e.error is CloudError.Refused)
        }
        try {
            AmuxCloudService.parseCallbackCode(
                "amux://callback?error=access_denied&error_description=Cancelled+by+user&state=state-123",
                "state-123",
            )
            fail("expected error refusal")
        } catch (e: CloudException) {
            assertEquals(CloudError.Refused("Cancelled by user"), e.error)
        }
    }

    @Test
    fun signInHandOverAndGraphQlAccessParsingCoverPurchasedGrantAndUnknownTypename() = runTest {
        val requests = mutableListOf<CloudHttpRequest>()
        var graphQlBody = ""
        val cloud = AmuxCloudService(
            transport = { req ->
                requests.add(req)
                when {
                    req.url.endsWith("/api/auth/exchange") -> jsonResponse(
                        200,
                        """
                        {
                          "token":"amux_sess_1",
                          "expires_at":"2027-03-01T22:00:00Z",
                          "session_id":"0194-sess",
                          "user":{"id":"acct-1","email":"ada@example.com","name":"Ada","picture":"https://amux.sh/p.png"}
                        }
                        """.trimIndent(),
                    )
                    req.url.endsWith("/api/graphql") -> jsonResponse(200, graphQlBody)
                    req.url.endsWith("/api/purchases") -> jsonResponse(202, "{}")
                    else -> jsonResponse(404, "{}")
                }
            },
        )

        val signedIn = cloud.signIn(SignInIntent.Adding) { authUrl, scheme ->
            assertEquals("amux", scheme)
            assertTrue(authUrl.startsWith("https://amux.sh/sign-in/app?"))
            val state = URI(authUrl).rawQuery.split('&')
                .first { it.startsWith("state=") }
                .substringAfter('=')
            "amux://callback?code=auth-code&state=$state"
        }
        assertEquals(AccountId("acct-1"), signedIn.id)
        assertEquals("ada@example.com", signedIn.email)
        assertEquals("Ada", signedIn.displayName)
        assertEquals("https://amux.sh/p.png", signedIn.pictureUrl)

        // Sign-in performs a single JSON POST /api/auth/exchange (no separate /connect/userinfo).
        assertEquals(1, requests.size)
        val exchangeReq = requests.single()
        assertEquals("POST", exchangeReq.method)
        assertEquals("https://amux.sh/api/auth/exchange", exchangeReq.url)
        assertEquals("application/json", exchangeReq.headers["Accept"])
        assertTrue(exchangeReq.contentType.orEmpty().startsWith("application/json"))
        val exchangeBody = exchangeReq.body?.toString(StandardCharsets.UTF_8).orEmpty()
        assertTrue("expected code in $exchangeBody", exchangeBody.contains(""""code":"auth-code""""))
        assertTrue("expected code_verifier in $exchangeBody", exchangeBody.contains(""""code_verifier":""""))

        // handOver returns opaque session token exactly once.
        val handover = cloud.handOver(signedIn.id)
        assertEquals(Handover("https://amux.sh", "amux_sess_1"), handover)
        assertNull(cloud.handOver(signedIn.id))

        // 1. Purchased via REVENUE_CAT renewing.
        graphQlBody = """
            {"data":{"me":{"access":{
              "pro":true,
              "until":"2026-12-01T00:00:00Z",
              "grant":{"__typename":"Purchased","provider":"REVENUE_CAT","willRenew":true,"entitledUntil":"2026-11-30T00:00:00Z"}
            }}}}
        """.trimIndent()
        val rc = cloud.entitlement(signedIn.id)
        assertEquals(
            "Bearer amux_sess_1",
            requests.last { it.url.endsWith("/api/graphql") }.headers["Authorization"],
        )
        assertEquals(
            Entitlement.Active(
                grant = Grant.Purchased(EntitlementSource.PlayStore),
                renewsAtMs = AmuxCloudService.parseIsoTimestampMs("2026-11-30T00:00:00Z"),
            ),
            rc,
        )

        // 2. Purchased via Stripe with willRenew=false -> renewsAtMs is null.
        graphQlBody = """
            {"data":{"me":{"access":{
              "pro":true,
              "until":"2026-12-01T00:00:00Z",
              "grant":{"__typename":"Purchased","provider":"STRIPE","willRenew":false,"entitledUntil":"2026-12-01T00:00:00Z"}
            }}}}
        """.trimIndent()
        assertEquals(
            Entitlement.Active(grant = Grant.Purchased(EntitlementSource.Web), renewsAtMs = null),
            cloud.entitlement(signedIn.id),
        )

        // A grant naming its store reads as that store.
        for ((provider, source) in listOf(
            "GOOGLE_PLAY" to EntitlementSource.PlayStore,
            "APP_STORE" to EntitlementSource.AppStore,
        )) {
            graphQlBody = """
                {"data":{"me":{"access":{
                  "pro":true,
                  "until":null,
                  "grant":{"__typename":"Purchased","provider":"$provider","willRenew":false}
                }}}}
            """.trimIndent()
            assertEquals(
                Entitlement.Active(grant = Grant.Purchased(source), renewsAtMs = null),
                cloud.entitlement(signedIn.id),
            )
        }

        // 3. Unknown future __typename reads cleanly as Grant.Granted.
        graphQlBody = """
            {"data":{"me":{"access":{
              "pro":true,
              "until":null,
              "grant":{"__typename":"EmployeeGrant"}
            }}}}
        """.trimIndent()
        assertEquals(
            Entitlement.Active(grant = Grant.Granted, renewsAtMs = null),
            cloud.entitlement(signedIn.id),
        )

        // 4. Lapsed subscription when pro=false and until present.
        graphQlBody = """
            {"data":{"me":{"access":{
              "pro":false,
              "until":"2026-01-01T00:00:00Z",
              "grant":{"__typename":"Purchased","provider":"STRIPE","willRenew":false}
            }}}}
        """.trimIndent()
        assertEquals(
            Entitlement.Lapsed(
                grant = Grant.Purchased(EntitlementSource.Web),
                endedAtMs = AmuxCloudService.parseIsoTimestampMs("2026-01-01T00:00:00Z")!!,
            ),
            cloud.entitlement(signedIn.id),
        )

        // 5. Purchase recording posts Google Play purchase_token and product_id and accepts 202.
        cloud.recordPurchase(
            signedIn.id,
            SignedPurchase(id = "GPA.1234", productId = Plan.YEARLY_ID, signed = "play.purchase.token"),
        )
        val purchaseReq = requests.last { it.url.endsWith("/api/purchases") && it.method == "POST" }
        val purchaseBody = purchaseReq.body?.toString(StandardCharsets.UTF_8).orEmpty()
        assertTrue("expected purchase_token in $purchaseBody", purchaseBody.contains(""""purchase_token":"play.purchase.token""""))
        assertTrue("expected product_id in $purchaseBody", purchaseBody.contains(""""product_id":"amux_pro_yearly""""))
    }

    @Test
    fun exchangeRefusalAndUnauthorizedEvictsCachedSession() = runTest {
        var failExchange = true
        var failGraphQlOnce = true
        val seenAuthHeaders = mutableListOf<String?>()
        val cloud = AmuxCloudService(
            transport = { req ->
                when {
                    req.url.endsWith("/api/auth/exchange") -> if (failExchange) {
                        jsonResponse(400, """{"error":"invalid_grant","error_description":"Code expired."}""")
                    } else {
                        jsonResponse(
                            200,
                            """{"token":"amux_old","expires_at":"2027-03-01T22:00:00Z","session_id":"s1","user":{"id":"acct-1","email":"ada@example.com"}}""",
                        )
                    }
                    req.url.endsWith("/api/graphql") -> {
                        seenAuthHeaders += req.headers["Authorization"]
                        if (failGraphQlOnce) {
                            failGraphQlOnce = false
                            jsonResponse(401, """{"error":"unauthorized"}""")
                        } else {
                            jsonResponse(200, """{"data":{"me":{"access":{"pro":false}}}}""")
                        }
                    }
                    else -> jsonResponse(404, "{}")
                }
            },
        )
        cloud.lend { "amux_lent" }

        val presenter = WebAuthPresenter { authUrl, _ ->
            val state = URI(authUrl).rawQuery.split('&').first { it.startsWith("state=") }.substringAfter('=')
            "amux://callback?code=c1&state=$state"
        }

        // 400 error from /api/auth/exchange surfaces error_description.
        try {
            cloud.signIn(SignInIntent.Adding, presenter)
            fail("expected CloudException")
        } catch (e: CloudException) {
            assertEquals(CloudError.Refused("Code expired."), e.error)
        }

        // Succeed sign-in, then 401 evicts cached token so next call falls back to lender.
        failExchange = false
        val account = cloud.signIn(SignInIntent.Adding, presenter)
        try {
            cloud.entitlement(account.id)
            fail("expected Unauthenticated on 401")
        } catch (e: CloudException) {
            assertEquals(CloudError.Unauthenticated, e.error)
        }
        assertEquals(Entitlement.None, cloud.entitlement(account.id))
        assertEquals(listOf("Bearer amux_old", "Bearer amux_lent"), seenAuthHeaders)
    }

    @Test
    fun requestDeletionHandles409RevenueCatStripePortalAndFallback() = runTest {
        var deleteResponse = jsonResponse(409, """{"error":"active_subscription","provider":"revenuecat"}""")
        var portalResponse = jsonResponse(200, """{"url":"https://billing.stripe.com/session/123"}""")
        val meHeaders = mutableListOf<Map<String, String>>()

        val cloud = AmuxCloudService(
            transport = { req ->
                when {
                    req.url.endsWith("/api/me") && req.method == "GET" -> {
                        meHeaders += req.headers
                        jsonResponse(
                            200,
                            """{"sub":"acct-1","email":"ada@example.com","name":"Ada","tier":"pro"}""",
                        )
                    }
                    req.url.endsWith("/api/account") && req.method == "DELETE" -> deleteResponse
                    req.url.endsWith("/api/billing/stripe/portal") -> portalResponse
                    else -> jsonResponse(500, "{}")
                }
            },
        )
        cloud.lend { "lent-bearer" }

        // RevenueCat 409 routes to Google Play subscriptions page on Android.
        val rcBlocked = cloud.requestDeletion(AccountId("acct-1"), "ADA@EXAMPLE.COM")
        assertEquals("Bearer lent-bearer", meHeaders.first()["Authorization"])
        assertEquals(
            DeletionOutcome.BlockedByRenewal(
                EntitlementSource.PlayStore,
                AmuxCloudService.PLAY_STORE_SUBSCRIPTIONS_URL,
            ),
            rcBlocked,
        )

        // A store names itself; each goes to that store's own page.
        deleteResponse = jsonResponse(409, """{"error":"active_subscription","provider":"google_play"}""")
        assertEquals(
            DeletionOutcome.BlockedByRenewal(
                EntitlementSource.PlayStore,
                AmuxCloudService.PLAY_STORE_SUBSCRIPTIONS_URL,
            ),
            cloud.requestDeletion(AccountId("acct-1"), "ada@example.com"),
        )
        deleteResponse = jsonResponse(409, """{"error":"active_subscription","provider":"app_store"}""")
        assertEquals(
            DeletionOutcome.BlockedByRenewal(
                EntitlementSource.AppStore,
                AmuxCloudService.APP_STORE_SUBSCRIPTIONS_URL,
            ),
            cloud.requestDeletion(AccountId("acct-1"), "ada@example.com"),
        )

        // Stripe 409 asks billing portal for a one-time link.
        deleteResponse = jsonResponse(409, """{"error":"active_subscription","provider":"stripe"}""")
        val stripeBlocked = cloud.requestDeletion(AccountId("acct-1"), "ada@example.com")
        assertEquals(
            DeletionOutcome.BlockedByRenewal(
                EntitlementSource.Web,
                "https://billing.stripe.com/session/123",
            ),
            stripeBlocked,
        )

        // Portal failure falls back to amux.sh/account.
        portalResponse = jsonResponse(500, """{"error":"unavailable"}""")
        val fallbackBlocked = cloud.requestDeletion(AccountId("acct-1"), "ada@example.com")
        assertEquals(
            DeletionOutcome.BlockedByRenewal(
                EntitlementSource.Web,
                "https://amux.sh/account",
            ),
            fallbackBlocked,
        )

        // Payment required 403 maps to standard wording.
        assertEquals(
            CloudError.Refused("this account has no subscription"),
            AmuxCloudService.refusal(
                403,
                """{"error":"payment_required"}""".toByteArray(StandardCharsets.UTF_8),
            ),
        )

        // Wrong email refused before DELETE is sent.
        try {
            cloud.requestDeletion(AccountId("acct-1"), "wrong@example.com")
            fail("expected email refusal")
        } catch (e: CloudException) {
            assertNotNull(e.error as? CloudError.Refused)
        }
    }

    @Test
    fun forgetSessionRevokesOnlyBeforeHandOver() = runTest {
        val logoutHeaders = mutableListOf<String?>()
        val cloud = AmuxCloudService(
            transport = { req ->
                when {
                    req.url.endsWith("/api/auth/exchange") -> jsonResponse(
                        200,
                        """{"token":"amux_unkept","expires_at":"2027-03-01T22:00:00Z","session_id":"s1","user":{"id":"acct-1","email":"ada@example.com"}}""",
                    )
                    req.url.endsWith("/api/auth/logout") && req.method == "POST" -> {
                        logoutHeaders += req.headers["Authorization"]
                        jsonResponse(204, "")
                    }
                    else -> jsonResponse(404, "{}")
                }
            },
        )
        val presenter = WebAuthPresenter { authUrl, _ ->
            val state = URI(authUrl).rawQuery.split('&').first { it.startsWith("state=") }.substringAfter('=')
            "amux://callback?code=c1&state=$state"
        }

        // Discarding before handOver revokes the unkept session on /api/auth/logout.
        val unkept = cloud.signIn(SignInIntent.Adding, presenter)
        cloud.forgetSession(unkept.id)
        assertEquals(listOf("Bearer amux_unkept"), logoutHeaders)

        // After handOver, runtime.signOut owns revocation so forgetSession does not post again.
        val kept = cloud.signIn(SignInIntent.Adding, presenter)
        assertNotNull(cloud.handOver(kept.id))
        cloud.forgetSession(kept.id)
        assertEquals(1, logoutHeaders.size)
    }
}
