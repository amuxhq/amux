package sh.amux.core.runtime

import java.net.URI
import java.util.Base64
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import sh.amux.appvalues.HostView
import sh.amux.appvalues.PairRequest
import sh.amux.appvalues.PendingPair
import sh.amux.wire.ByteKey

/**
 * A validated QR pairing invitation (`https://<cloud>/p#<invitation>`).
 *
 * Parsed only to reject malformed links before presenting a confirmation sheet;
 * the raw [link] is handed whole to the runtime for authentication.
 */
data class PairingInvitation(
    val host: HostId,
    val addrs: List<String>,
    val link: String,
    /** The machine's own name, so a phone that cannot reach it can say which. */
    val name: String = "",
) {
    val needsAnAccount: Boolean
        get() = addrs.isEmpty()

    /** Never leaks the embedded one-shot secret into logs or reports. */
    override fun toString(): String = "invitation from $host"

    companion object {
        const val PAGE_PATH: String = "/p"
        const val VERSION: Byte = 2

        /** Version, host id, secret, port and the name's length byte. */
        private const val HEADER_BYTES: Int = 1 + 16 + 32 + 2 + 1

        fun parse(link: String): PairingInvitation? {
            val uri = try {
                URI(link.trim())
            } catch (_: Exception) {
                return null
            }
            val scheme = uri.scheme?.lowercase()
            if (scheme != "https" && scheme != "http") return null
            if (uri.host.isNullOrEmpty()) return null
            if (uri.rawPath != PAGE_PATH) return null
            val fragment = uri.rawFragment?.takeIf { it.isNotEmpty() } ?: return null
            val bytes = decodeBase64Url(fragment) ?: return null
            return parseBytes(bytes, link.trim())
        }

        internal fun parseBytes(bytes: ByteArray, link: String): PairingInvitation? {
            if (bytes.size < HEADER_BYTES) return null
            if (bytes[0] != VERSION) return null
            val host = HostId.fromByteArray(bytes.copyOfRange(1, 17)) ?: return null
            val port = ((bytes[HEADER_BYTES - 3].toInt() and 0xFF) shl 8) or
                (bytes[HEADER_BYTES - 2].toInt() and 0xFF)
            val nameEnd = HEADER_BYTES + (bytes[HEADER_BYTES - 1].toInt() and 0xFF)
            if (bytes.size < nameEnd || (bytes.size - nameEnd) % 4 != 0) return null
            val name = try {
                Charsets.UTF_8.newDecoder()
                    .decode(java.nio.ByteBuffer.wrap(bytes, HEADER_BYTES, nameEnd - HEADER_BYTES))
                    .toString()
            } catch (_: java.nio.charset.CharacterCodingException) {
                return null
            }
            val addrs = buildList {
                var offset = nameEnd
                while (offset < bytes.size) {
                    val a = bytes[offset].toInt() and 0xFF
                    val b = bytes[offset + 1].toInt() and 0xFF
                    val c = bytes[offset + 2].toInt() and 0xFF
                    val d = bytes[offset + 3].toInt() and 0xFF
                    add("$a.$b.$c.$d:$port")
                    offset += 4
                }
            }
            if (port == 0 && addrs.isNotEmpty()) return null
            return PairingInvitation(host = host, addrs = addrs, link = link, name = name)
        }

        private fun decodeBase64Url(text: String): ByteArray? {
            if (text.any { it == '+' || it == '/' || it == '=' || it.isWhitespace() }) {
                return null
            }
            return try {
                Base64.getUrlDecoder().decode(text)
            } catch (_: IllegalArgumentException) {
                null
            }
        }
    }
}

/** Immutable UI snapshot of an in-progress pairing flow. */
data class PairingState(
    val digits: String = "",
    val phase: PairingStore.Phase = PairingStore.Phase.Entering,
    val machine: HostView? = null,
    val refusal: String? = null,
    val told: String? = null,
    /**
     * The person chose to pair through their account after the device's
     * addresses did not answer: the phone signs in, and the device shows
     * under Devices to pair with its code.
     */
    val throughAccount: Boolean = false,
) {
    val taking: Boolean
        get() = phase == PairingStore.Phase.Entering || phase == PairingStore.Phase.Refused

    /** Builds a PIN [PairRequest] once all six digits have been entered. */
    val request: PairRequest?
        get() = if (digits.length == PairingStore.CODE_LENGTH) {
            PairRequest.Pin(
                pin = digits,
                addrs = machine?.addrs.orEmpty(),
                hostId = machine?.hostId ?: ByteKey.EMPTY,
            )
        } else {
            null
        }
}

/**
 * Observable store driving two-step PIN and QR link pairing, refusal masking,
 * lockout prose pass-through, and stale-attempt cancellation.
 */
class PairingStore(
    private val clock: () -> Long = System::currentTimeMillis,
) {
    sealed interface Phase {
        data object Entering : Phase
        data object Checking : Phase
        data class Confirming(val pending: PendingPair) : Phase
        data class Trusted(val name: String) : Phase
        data object Refused : Phase
        data object NeedsSubscription : Phase

        /** None of the device's addresses answered: likely another network, or a VPN. */
        data object Unreachable : Phase
    }

    private val _state = MutableStateFlow(PairingState())
    val state: StateFlow<PairingState> = _state.asStateFlow()

    val snapshot: PairingState
        get() = _state.value

    private var attempt: Int = 0

    val nowMs: Long
        get() = clock()

    fun open(machine: HostView? = null) {
        attempt += 1
        _state.value = PairingState(
            digits = "",
            phase = Phase.Entering,
            machine = machine,
            refusal = null,
            told = null,
        )
    }

    fun enter(typed: String) {
        val current = _state.value
        if (!current.taking) return
        val filtered = normalizeDigits(typed)
        _state.update {
            it.copy(
                digits = filtered,
                phase = if (filtered.isNotEmpty()) Phase.Entering else it.phase,
            )
        }
    }

    fun checking(): Int {
        attempt += 1
        val currentAttempt = attempt
        _state.update { it.copy(phase = Phase.Checking, told = null) }
        return currentAttempt
    }

    /**
     * Records the outcome of a [PairRequest] attempt.
     *
     * Returns `true` if [attempt] is still the active attempt, or `false` if a
     * newer attempt or cancellation superseded it.
     */
    fun reached(result: Result<PendingPair>, attempt: Int, relayOnly: Boolean = false): Boolean {
        if (attempt != this.attempt) return false
        result.fold(
            onSuccess = { pending ->
                _state.update { it.copy(phase = Phase.Confirming(pending)) }
            },
            onFailure = { err ->
                val reason = err.failureDescription
                _state.update {
                    it.copy(
                        refusal = reason,
                        told = told(reason),
                        digits = "",
                        phase = when {
                            relayOnly -> Phase.NeedsSubscription
                            unreachable(reason) -> Phase.Unreachable
                            else -> Phase.Refused
                        },
                    )
                }
            },
        )
        return true
    }

    fun paired(result: Result<String>, attempt: Int) {
        if (attempt != this.attempt) return
        result.fold(
            onSuccess = { name ->
                _state.update { it.copy(phase = Phase.Trusted(name)) }
            },
            onFailure = { err ->
                val reason = err.failureDescription
                _state.update {
                    it.copy(
                        refusal = reason,
                        told = told(reason),
                        digits = "",
                        phase = Phase.Refused,
                    )
                }
            },
        )
    }

    /** "Pair Through My Account", after the device could not be reached. */
    fun pairThroughAccount() {
        _state.update { it.copy(throughAccount = true) }
    }

    fun abandoned() {
        attempt += 1
        _state.update {
            it.copy(
                digits = "",
                told = null,
                phase = Phase.Entering,
            )
        }
    }

    fun parseInvitation(link: String): PairingInvitation? = PairingInvitation.parse(link)

    companion object {
        const val CODE_LENGTH: Int = 6
        const val OFFER_WINDOW: String = "5 minutes"

        /**
         * Normalizes any decimal digits (including localized Unicode digits such
         * as Arabic-Indic) to ASCII `'0'..'9'` so the pairing PIN matches what
         * the Rust core validates.
         */
        fun normalizeDigits(typed: String, maxLength: Int = CODE_LENGTH): String {
            val out = StringBuilder(maxLength)
            for (ch in typed) {
                val digit = Character.digit(ch, 10)
                if (digit in 0..9) {
                    out.append(('0'.code + digit).toChar())
                    if (out.length == maxLength) break
                }
            }
            return out.toString()
        }

        /**
         * Returns the core's message verbatim only when the core wrote it as a
         * user-facing sentence (capitalized, followed by lowercase, ending in a
         * period — e.g. lockout or already-paired prose). Codes like
         * `INVALID_PIN` or lowercase fragments return `null` so the UI shows
         * uniform copy that leaks nothing to a guesser.
         */
        /**
         * The sentence the core says when no address or route reached the
         * device (`ChannelError::NoPairingRoute`); the bridge carries refusals
         * as their words.
         */
        const val UNREACHABLE_SAID: String = "Pairing couldn't reach that device."

        /** Whether [reason] says no address or route reached the device. */
        fun unreachable(reason: String): Boolean = reason.trim().startsWith(UNREACHABLE_SAID)

        fun told(reason: String): String? {
            val text = reason.trim()
            if (text.length < 3) return null
            if (!text[0].isUpperCase() || !text[1].isLowerCase() || !text.endsWith('.')) {
                return null
            }
            return text
        }
    }
}
