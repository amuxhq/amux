package sh.amux.core.runtime

import java.util.logging.Level
import java.util.logging.Logger
import kotlin.reflect.typeOf
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.decodeFromJsonElement
import sh.amux.values.StatelessRequest

@PublishedApi
internal val bridgeLog: Logger = Logger.getLogger("sh.amux.core.runtime.Bridge")

/** Why the embedded Rust library did not do what it was asked, in its own words. */
class RuntimeFailure(val description: String) : Exception(description) {
    override fun equals(other: Any?): Boolean =
        this === other || (other is RuntimeFailure && description == other.description)

    override fun hashCode(): Int = description.hashCode()

    override fun toString(): String = "RuntimeFailure($description)"
}

val Throwable.failureDescription: String
    get() = (this as? RuntimeFailure)?.description ?: message ?: toString()

/** A moment of the app's life the embedded runtime is told of. */
enum class Lifecycle(val wireValue: String) {
    Foreground("Foreground"),
    Woken("Woken"),
    Background("Background"),
    Suspending("Suspending"),
    NetworkChanged("NetworkChanged"),
}

/**
 * Requests that need no handle, over [NativeBridge], plus the bridge's
 * shared JSON decoding.
 */
object Bridge {
    const val STOPPED_REASON: String = "the runtime has stopped"

    val version: String
        get() = NativeBridge.version()

    /**
     * Asks the library something that needs no handle, a shared rule applied
     * to values the app holds, and answers the case's answer
     * (`StatelessRequest` says each), or why there is none. Callable from
     * any thread.
     */
    inline fun <reified T> request(request: StatelessRequest): Result<T> =
        reply(AmuxJson.json.encodeToString(request)) { NativeBridge.request(it) }

    /**
     * A request's `{"Ok": T}` or `{"Err": reason}`, as [ask] returned it for
     * the request's JSON; a library that answered nothing, or refused the
     * call, answers why.
     */
    @PublishedApi
    internal inline fun <reified T> reply(requestJson: String, ask: (String) -> String?): Result<T> {
        val raw = try {
            ask(requestJson)
        } catch (e: BridgeException) {
            return Result.failure(RuntimeFailure(e.message ?: "the library refused the request"))
        } ?: return Result.failure(RuntimeFailure("the library answered nothing"))
        return decodeAnswer(raw)
    }

    /**
     * Decodes a value the library returned. Only a JSON `null` means none;
     * anything this build cannot read is logged as the bug it is, and the
     * caller draws what it had.
     */
    internal inline fun <reified T> decodeNullable(raw: String): T? {
        val trimmed = raw.trim()
        if (trimmed == "null") return null
        return try {
            AmuxJson.json.decodeFromString<T>(trimmed)
        } catch (e: IllegalArgumentException) {
            unreadable(typeOf<T>().toString(), e)
            null
        }
    }

    @PublishedApi
    internal fun unreadable(type: String, error: IllegalArgumentException) {
        bridgeLog.log(Level.WARNING, "the library returned a $type this build cannot read", error)
    }

    /** Whether an act answered `{"Err": …}`, as every act does once its chat or runtime is gone. */
    internal fun isErrAnswer(raw: String): Boolean = try {
        (AmuxJson.json.parseToJsonElement(raw) as? JsonObject)?.containsKey("Err") == true
    } catch (_: IllegalArgumentException) {
        false
    }

    /**
     * An answer's `{"Ok": T}` or `{"Err": reason}`; for `Unit`, any `Ok`
     * will do.
     */
    @PublishedApi
    internal inline fun <reified T> decodeAnswer(raw: String): Result<T> {
        if (typeOf<T>() == typeOf<Unit>()) {
            @Suppress("UNCHECKED_CAST")
            return decodeUnitAnswer(raw) as Result<T>
        }
        val obj = try {
            AmuxJson.json.parseToJsonElement(raw) as? JsonObject
        } catch (t: Throwable) {
            return Result.failure(RuntimeFailure("unreadable bridge answer: ${t.message}"))
        } ?: return Result.failure(RuntimeFailure("unreadable bridge answer"))

        obj["Err"]?.let { errElement ->
            val reason = (errElement as? JsonPrimitive)?.content ?: errElement.toString()
            return Result.failure(RuntimeFailure(reason))
        }
        if ("Ok" !in obj) {
            return Result.failure(RuntimeFailure("bridge answer carried neither Ok nor Err"))
        }
        val okElement = obj["Ok"]!!
        return try {
            Result.success(AmuxJson.json.decodeFromJsonElement<T>(okElement))
        } catch (t: Throwable) {
            Result.failure(RuntimeFailure("could not decode bridge answer: ${t.message}"))
        }
    }

    internal inline fun <reified T> decodeNullableAnswer(raw: String): Result<T?> {
        val obj = try {
            AmuxJson.json.parseToJsonElement(raw) as? JsonObject
        } catch (t: Throwable) {
            return Result.failure(RuntimeFailure("unreadable bridge answer: ${t.message}"))
        } ?: return Result.failure(RuntimeFailure("unreadable bridge answer"))

        obj["Err"]?.let { errElement ->
            val reason = (errElement as? JsonPrimitive)?.content ?: errElement.toString()
            return Result.failure(RuntimeFailure(reason))
        }
        if ("Ok" !in obj) {
            return Result.failure(RuntimeFailure("bridge answer carried neither Ok nor Err"))
        }
        val okElement = obj["Ok"]!!
        if (okElement is JsonNull) {
            return Result.success(null)
        }
        return try {
            Result.success(AmuxJson.json.decodeFromJsonElement<T>(okElement))
        } catch (t: Throwable) {
            Result.failure(RuntimeFailure("could not decode bridge answer: ${t.message}"))
        }
    }

    @PublishedApi
    internal fun decodeUnitAnswer(raw: String): Result<Unit> {
        val obj = try {
            AmuxJson.json.parseToJsonElement(raw) as? JsonObject
        } catch (t: Throwable) {
            return Result.failure(RuntimeFailure("unreadable bridge answer: ${t.message}"))
        } ?: return Result.failure(RuntimeFailure("unreadable bridge answer"))

        obj["Err"]?.let { errElement ->
            val reason = (errElement as? JsonPrimitive)?.content ?: errElement.toString()
            return Result.failure(RuntimeFailure(reason))
        }
        return if ("Ok" in obj) {
            Result.success(Unit)
        } else {
            Result.failure(RuntimeFailure("bridge answer carried neither Ok nor Err"))
        }
    }
}
