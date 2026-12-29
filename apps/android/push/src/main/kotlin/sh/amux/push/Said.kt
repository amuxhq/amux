// The values of `crates/wire/src/said.rs`, as a push carries them. The tests
// here open what the daemon's own tests sealed, so the two can't differ.

package sh.amux.push

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonEncoder
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.serializer

@Serializable(with = SaidSerializer::class)
sealed interface Said {
    /** The head ask. */
    data class Ask(
        val key: String,
        val wants: Wants,
        val why: String,
        val more: Int,
    ) : Said
    /** A turn stopped because the provider isn't signed in. */
    data object SignedOut : Said
    /**
     * A turn stopped at a spent usage window; it resets at the latest reset
     * of the windows that are, when the provider says.
     */
    data class UsageLimit(
        val resetsAtMs: Long? = null,
    ) : Said
    /** The provider's words for why its turn failed. */
    data class Failed(
        val message: String,
    ) : Said
    /**
     * The process ended unexpectedly: pushed, never on a row, which has the
     * exit from the inventory.
     */
    data class Died(
        val detail: String,
    ) : Said
    /**
     * A long command in a terminal of the agent's workspace finished while
     * nobody watched it: pushed, never on a row.
     */
    data class TerminalFinished(
        val terminal: String,
        val command: String,
        val exitCode: Int? = null,
        val durationMs: Long,
    ) : Said
    /**
     * An agent in a sandbox proposes how its repository is set up, or
     * [changes] to that: pushed, never on a row.
     */
    data class SetUpProposed(
        val repository: String,
        val changes: Boolean,
    ) : Said

    /**
     * It asks its person to allow what takes a key, as whoever asks calls it,
     * one to be pasted where it is [new]: to change something at the website
     * [changes], to run [command], or to read where both are empty.
     */
    data class KeyWanted(
        val key: String,
        val new: Boolean,
        val changes: String,
        val command: String,
    ) : Said

    /**
     * Its sandbox can't start until its person does something: pushed, never
     * on a row. [runsOn] is what the sandbox runs on: `boat`.
     */
    data class SandboxStopped(
        val runsOn: String,
        val why: SandboxStop,
    ) : Said
}

/** What only the person can put right about a sandbox. */
@Serializable
enum class SandboxStop {
    /** What it runs on takes the account's key no more. */
    Key,

    /** The account's plan starts no more. */
    Plan,

    /** What it runs on won't have this one, at the size it is. */
    Refused,

    /** It started and never answered. */
    NeverAnswered,

    /** Its machine is there no more. */
    Gone,
}

object SaidSerializer : KSerializer<Said> {
    override val descriptor: SerialDescriptor =
        buildClassSerialDescriptor("sh.amux.push.Said")

    override fun deserialize(decoder: Decoder): Said {
        val jsonDecoder = decoder as? JsonDecoder
            ?: throw SerializationException("Said requires Json")
        val element = jsonDecoder.decodeJsonElement()
        if (element is JsonPrimitive && element.isString) {
            return when (element.content) {
                "SignedOut" -> Said.SignedOut
                else -> throw SerializationException("no Said is named ${element.content}")
            }
        }
        val obj = element as? JsonObject
            ?: throw SerializationException("Said must be a string or object")
        if (obj.size != 1) {
            throw SerializationException("Said names exactly one variant")
        }
        val (tag, payload) = obj.entries.first()
        val json = jsonDecoder.json
        return when (tag) {
            "Ask" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.Ask payload must be an object")
                Said.Ask(
                    key = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["key"] ?: throw SerializationException("Said.Ask missing field key"),
                    ),
                    wants = json.decodeFromJsonElement(
                        serializer<Wants>(),
                        fields["wants"] ?: throw SerializationException("Said.Ask missing field wants"),
                    ),
                    why = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["why"] ?: throw SerializationException("Said.Ask missing field why"),
                    ),
                    more = json.decodeFromJsonElement(
                        serializer<Int>(),
                        fields["more"] ?: throw SerializationException("Said.Ask missing field more"),
                    ),
                )
            }
            "UsageLimit" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.UsageLimit payload must be an object")
                Said.UsageLimit(
                    resetsAtMs = fields["resets_at_ms"]?.takeUnless { it is JsonNull }?.let {
                        json.decodeFromJsonElement(serializer<Long>(), it)
                    },
                )
            }
            "Failed" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.Failed payload must be an object")
                Said.Failed(
                    message = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["message"] ?: throw SerializationException("Said.Failed missing field message"),
                    ),
                )
            }
            "Died" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.Died payload must be an object")
                Said.Died(
                    detail = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["detail"] ?: throw SerializationException("Said.Died missing field detail"),
                    ),
                )
            }
            "TerminalFinished" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.TerminalFinished payload must be an object")
                fun field(name: String) =
                    fields[name] ?: throw SerializationException("Said.TerminalFinished missing field $name")
                Said.TerminalFinished(
                    terminal = json.decodeFromJsonElement(serializer<String>(), field("terminal")),
                    command = json.decodeFromJsonElement(serializer<String>(), field("command")),
                    exitCode = fields["exit_code"]?.takeIf { it !is JsonNull }
                        ?.let { json.decodeFromJsonElement(serializer<Int>(), it) },
                    durationMs = json.decodeFromJsonElement(serializer<Long>(), field("duration_ms")),
                )
            }
            "SetUpProposed" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.SetUpProposed payload must be an object")
                Said.SetUpProposed(
                    repository = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["repository"]
                            ?: throw SerializationException("Said.SetUpProposed missing field repository"),
                    ),
                    changes = json.decodeFromJsonElement(
                        serializer<Boolean>(),
                        fields["changes"]
                            ?: throw SerializationException("Said.SetUpProposed missing field changes"),
                    ),
                )
            }
            "KeyWanted" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.KeyWanted payload must be an object")
                Said.KeyWanted(
                    key = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["key"]
                            ?: throw SerializationException("Said.KeyWanted missing field key"),
                    ),
                    new = json.decodeFromJsonElement(
                        serializer<Boolean>(),
                        fields["new"]
                            ?: throw SerializationException("Said.KeyWanted missing field new"),
                    ),
                    changes = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["changes"]
                            ?: throw SerializationException("Said.KeyWanted missing field changes"),
                    ),
                    command = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["command"]
                            ?: throw SerializationException("Said.KeyWanted missing field command"),
                    ),
                )
            }
            "SandboxStopped" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Said.SandboxStopped payload must be an object")
                Said.SandboxStopped(
                    runsOn = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["runs_on"]
                            ?: throw SerializationException("Said.SandboxStopped missing field runs_on"),
                    ),
                    why = json.decodeFromJsonElement(
                        serializer<SandboxStop>(),
                        fields["why"]
                            ?: throw SerializationException("Said.SandboxStopped missing field why"),
                    ),
                )
            }
            else -> throw SerializationException("unknown Said variant $tag")
        }
    }

    override fun serialize(encoder: Encoder, value: Said) {
        val jsonEncoder = encoder as? JsonEncoder
            ?: throw SerializationException("Said requires Json")
        val json = jsonEncoder.json
        val element: JsonElement = when (value) {
            is Said.Ask -> JsonObject(
                mapOf(
                    "Ask" to buildJsonObject {
                        put("key", json.encodeToJsonElement(serializer<String>(), value.key))
                        put("wants", json.encodeToJsonElement(serializer<Wants>(), value.wants))
                        put("why", json.encodeToJsonElement(serializer<String>(), value.why))
                        put("more", json.encodeToJsonElement(serializer<Int>(), value.more))
                    },
                ),
            )
            Said.SignedOut -> JsonPrimitive("SignedOut")
            is Said.UsageLimit -> JsonObject(
                mapOf(
                    "UsageLimit" to buildJsonObject {
                        value.resetsAtMs?.let {
                            put("resets_at_ms", json.encodeToJsonElement(serializer<Long>(), it))
                        }
                    },
                ),
            )
            is Said.Failed -> JsonObject(
                mapOf(
                    "Failed" to buildJsonObject {
                        put("message", json.encodeToJsonElement(serializer<String>(), value.message))
                    },
                ),
            )
            is Said.Died -> JsonObject(
                mapOf(
                    "Died" to buildJsonObject {
                        put("detail", json.encodeToJsonElement(serializer<String>(), value.detail))
                    },
                ),
            )
            is Said.TerminalFinished -> JsonObject(
                mapOf(
                    "TerminalFinished" to buildJsonObject {
                        put("terminal", json.encodeToJsonElement(serializer<String>(), value.terminal))
                        put("command", json.encodeToJsonElement(serializer<String>(), value.command))
                        put("exit_code", value.exitCode?.let { JsonPrimitive(it) } ?: JsonNull)
                        put("duration_ms", json.encodeToJsonElement(serializer<Long>(), value.durationMs))
                    },
                ),
            )
            is Said.SetUpProposed -> JsonObject(
                mapOf(
                    "SetUpProposed" to buildJsonObject {
                        put("repository", json.encodeToJsonElement(serializer<String>(), value.repository))
                        put("changes", json.encodeToJsonElement(serializer<Boolean>(), value.changes))
                    },
                ),
            )
            is Said.KeyWanted -> JsonObject(
                mapOf(
                    "KeyWanted" to buildJsonObject {
                        put("key", json.encodeToJsonElement(serializer<String>(), value.key))
                        put("new", json.encodeToJsonElement(serializer<Boolean>(), value.new))
                        put("changes", json.encodeToJsonElement(serializer<String>(), value.changes))
                        put("command", json.encodeToJsonElement(serializer<String>(), value.command))
                    },
                ),
            )
            is Said.SandboxStopped -> JsonObject(
                mapOf(
                    "SandboxStopped" to buildJsonObject {
                        put("runs_on", json.encodeToJsonElement(serializer<String>(), value.runsOn))
                        put("why", json.encodeToJsonElement(serializer<SandboxStop>(), value.why))
                    },
                ),
            )
        }
        jsonEncoder.encodeJsonElement(element)
    }
}

@Serializable(with = WantsSerializer::class)
sealed interface Wants {
    data class Run(
        val command: String,
    ) : Wants
    data class Change(
        val path: String,
        val files: Int,
        val created: Boolean? = null,
    ) : Wants
    data class Use(
        val server: String,
        val tool: String,
    ) : Wants
    data class Question(
        val text: String,
    ) : Wants
    /** The title is empty when the plan has none of its own. */
    data class Plan(
        val title: String,
    ) : Wants
    data class Access(
        val reason: String,
    ) : Wants
    /**
     * A form, a link or an ask this build cannot read: the provider's own
     * sentence, and the server that sent it when one did.
     */
    data class Other(
        val server: String,
        val text: String,
    ) : Wants
}

object WantsSerializer : KSerializer<Wants> {
    override val descriptor: SerialDescriptor =
        buildClassSerialDescriptor("sh.amux.push.Wants")

    override fun deserialize(decoder: Decoder): Wants {
        val jsonDecoder = decoder as? JsonDecoder
            ?: throw SerializationException("Wants requires Json")
        val element = jsonDecoder.decodeJsonElement()
        val obj = element as? JsonObject
            ?: throw SerializationException("Wants must be an object")
        if (obj.size != 1) {
            throw SerializationException("Wants names exactly one variant")
        }
        val (tag, payload) = obj.entries.first()
        val json = jsonDecoder.json
        return when (tag) {
            "Run" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Wants.Run payload must be an object")
                Wants.Run(
                    command = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["command"] ?: throw SerializationException("Wants.Run missing field command"),
                    ),
                )
            }
            "Change" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Wants.Change payload must be an object")
                Wants.Change(
                    path = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["path"] ?: throw SerializationException("Wants.Change missing field path"),
                    ),
                    files = json.decodeFromJsonElement(
                        serializer<Int>(),
                        fields["files"] ?: throw SerializationException("Wants.Change missing field files"),
                    ),
                    created = fields["created"]?.takeUnless { it is JsonNull }?.let {
                        json.decodeFromJsonElement(serializer<Boolean>(), it)
                    },
                )
            }
            "Use" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Wants.Use payload must be an object")
                Wants.Use(
                    server = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["server"] ?: throw SerializationException("Wants.Use missing field server"),
                    ),
                    tool = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["tool"] ?: throw SerializationException("Wants.Use missing field tool"),
                    ),
                )
            }
            "Question" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Wants.Question payload must be an object")
                Wants.Question(
                    text = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["text"] ?: throw SerializationException("Wants.Question missing field text"),
                    ),
                )
            }
            "Plan" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Wants.Plan payload must be an object")
                Wants.Plan(
                    title = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["title"] ?: throw SerializationException("Wants.Plan missing field title"),
                    ),
                )
            }
            "Access" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Wants.Access payload must be an object")
                Wants.Access(
                    reason = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["reason"] ?: throw SerializationException("Wants.Access missing field reason"),
                    ),
                )
            }
            "Other" -> {
                val fields = payload as? JsonObject
                    ?: throw SerializationException("Wants.Other payload must be an object")
                Wants.Other(
                    server = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["server"] ?: throw SerializationException("Wants.Other missing field server"),
                    ),
                    text = json.decodeFromJsonElement(
                        serializer<String>(),
                        fields["text"] ?: throw SerializationException("Wants.Other missing field text"),
                    ),
                )
            }
            else -> throw SerializationException("unknown Wants variant $tag")
        }
    }

    override fun serialize(encoder: Encoder, value: Wants) {
        val jsonEncoder = encoder as? JsonEncoder
            ?: throw SerializationException("Wants requires Json")
        val json = jsonEncoder.json
        val element: JsonElement = when (value) {
            is Wants.Run -> JsonObject(
                mapOf(
                    "Run" to buildJsonObject {
                        put("command", json.encodeToJsonElement(serializer<String>(), value.command))
                    },
                ),
            )
            is Wants.Change -> JsonObject(
                mapOf(
                    "Change" to buildJsonObject {
                        put("path", json.encodeToJsonElement(serializer<String>(), value.path))
                        put("files", json.encodeToJsonElement(serializer<Int>(), value.files))
                        value.created?.let {
                            put("created", json.encodeToJsonElement(serializer<Boolean>(), it))
                        }
                    },
                ),
            )
            is Wants.Use -> JsonObject(
                mapOf(
                    "Use" to buildJsonObject {
                        put("server", json.encodeToJsonElement(serializer<String>(), value.server))
                        put("tool", json.encodeToJsonElement(serializer<String>(), value.tool))
                    },
                ),
            )
            is Wants.Question -> JsonObject(
                mapOf(
                    "Question" to buildJsonObject {
                        put("text", json.encodeToJsonElement(serializer<String>(), value.text))
                    },
                ),
            )
            is Wants.Plan -> JsonObject(
                mapOf(
                    "Plan" to buildJsonObject {
                        put("title", json.encodeToJsonElement(serializer<String>(), value.title))
                    },
                ),
            )
            is Wants.Access -> JsonObject(
                mapOf(
                    "Access" to buildJsonObject {
                        put("reason", json.encodeToJsonElement(serializer<String>(), value.reason))
                    },
                ),
            )
            is Wants.Other -> JsonObject(
                mapOf(
                    "Other" to buildJsonObject {
                        put("server", json.encodeToJsonElement(serializer<String>(), value.server))
                        put("text", json.encodeToJsonElement(serializer<String>(), value.text))
                    },
                ),
            )
        }
        jsonEncoder.encodeJsonElement(element)
    }
}
