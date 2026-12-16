package sh.amux.testsupport

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import sh.amux.appcore.SignInWent
import sh.amux.appcore.SignedIn

/**
 * JSON-serializable script describing how a driven sign-in behaves in
 * journeys (`door.cloud`).
 */
@Serializable
data class CloudScript(
    val signIn: String = "succeeds",
    val account: String = "ada",
    val email: String = "ada@example.com",
    val displayName: String? = "ada",
    val reason: String = "Sign-in refused",
    val entitlement: String = "pro",
    val source: String = "web",
    val token: String? = null,
    val relayHost: String = "127.0.0.1",
    val relayPort: Int = 8080,
    val deletion: String = "deleted",
    val recordPurchase: String = "accepted",
    val purchaseReason: String = "Purchase refused",
    val manageUrl: String = "https://play.google.com/store/account/subscriptions",
    val latencyMillis: Long = 0L,
) {
    companion object {
        private val json = Json { ignoreUnknownKeys = true }

        fun fromJson(text: String): CloudScript =
            fromJsonObject(json.parseToJsonElement(text) as JsonObject)

        fun fromJsonObject(obj: JsonObject): CloudScript {
            fun str(key: String, default: String): String =
                obj[key]?.takeUnless { it is JsonNull }?.let { (it as? JsonPrimitive)?.contentOrNull } ?: default
            fun optStr(key: String): String? =
                obj[key]?.takeUnless { it is JsonNull }?.let { (it as? JsonPrimitive)?.contentOrNull }
            return CloudScript(
                signIn = str("signIn", "succeeds"),
                account = str("account", "ada"),
                email = str("email", "ada@example.com"),
                displayName = if ("displayName" in obj) optStr("displayName") else "ada",
                reason = str("reason", "Sign-in refused"),
                entitlement = str("entitlement", "pro"),
                source = str("source", "web"),
                token = optStr("token"),
                relayHost = str("relayHost", "127.0.0.1"),
                relayPort = obj["relayPort"]?.takeUnless { it is JsonNull }?.jsonPrimitive?.intOrNull ?: 8080,
                deletion = str("deletion", "deleted"),
                recordPurchase = str("recordPurchase", "accepted"),
                purchaseReason = str("purchaseReason", "Purchase refused"),
                manageUrl = str("manageUrl", "https://play.google.com/store/account/subscriptions"),
                latencyMillis = obj["latencyMillis"]?.takeUnless { it is JsonNull }?.jsonPrimitive?.longOrNull ?: 0L,
            )
        }
    }
}

/**
 * In-process scripted sign-in responder for journeys driving `PhoneHost`:
 * records the exact calls made (`signIn select`, `signIn hint <email>`,
 * `handOver <account>`, `forgetSession <account>`) and answers [SignInWent].
 */
class ScriptedSignIn(initial: CloudScript = CloudScript()) {
    private val lock = Any()
    private val recorded = mutableListOf<String>()
    private var current: CloudScript = initial

    var script: CloudScript
        get() = synchronized(lock) { current }
        set(value) {
            synchronized(lock) {
                current = value
                (lock as Object).notifyAll()
            }
        }

    val calls: List<String>
        get() = synchronized(lock) { recorded.toList() }

    /**
     * Simulates browser sign-in for [hint] (null = adding an account).
     * When [hint] names a different email than the scripted account, returns
     * the mismatched subject in [onMismatch] without recording `handOver`.
     */
    fun signIn(hint: String?, onMismatch: (String?) -> Unit): SignInWent {
        val snap = synchronized(lock) {
            recorded += if (hint == null) "signIn select" else "signIn hint $hint"
            val start = System.currentTimeMillis()
            while (current.latencyMillis > 0L) {
                val elapsed = System.currentTimeMillis() - start
                val remaining = current.latencyMillis - elapsed
                if (remaining <= 0L) break
                try {
                    (lock as Object).wait(remaining.coerceAtMost(200L))
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                    break
                }
            }
            current
        }
        return when (snap.signIn.lowercase()) {
            "cancelled" -> SignInWent.Cancelled
            "refused" -> SignInWent.Failed(snap.reason)
            "offline" -> SignInWent.Failed("No network connection")
            else -> {
                val service = "http://${snap.relayHost}:${snap.relayPort}"
                val token = snap.token ?: "amux_session-${snap.account}"
                if (hint != null && !hint.equals(snap.email, ignoreCase = true)) {
                    onMismatch(snap.account)
                } else {
                    onMismatch(null)
                    synchronized(lock) { recorded += "handOver ${snap.account}" }
                }
                SignInWent.SignedIn(
                    SignedIn(
                        service = service,
                        subject = snap.account,
                        email = snap.email,
                        sessionToken = token,
                    ),
                )
            }
        }
    }

    fun forgetSession(account: String) {
        synchronized(lock) { recorded += "forgetSession $account" }
    }
}
