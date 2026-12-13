package sh.amux.core.runtime

import java.net.URI
import java.util.Base64
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import sh.amux.appvalues.PairOthers
import sh.amux.appvalues.PairProgress
import sh.amux.appvalues.PairTarget
import sh.amux.uiview.PairEnd
import sh.amux.wire.ByteKey
import sh.amux.wire.Platform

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

/**
 * One pairing this person started, by pressing Pair on a device or opening
 * the link its code holds, until the two devices trust each other.
 */
data class PairingState(
    /** Null when nothing is being paired. */
    val phase: PairingStore.Phase? = null,
    val target: PairTarget? = null,
    /**
     * The device's name: as this phone knew it when it asked, until the
     * device says its own.
     */
    val name: String? = null,
    /** What the device says it is, once it answers. */
    val platform: Platform? = null,
    /** The person's other devices they said to pair it with too, by name. */
    val introducing: List<String> = emptyList(),
) {
    /** The pairing was opened by a code rather than by pressing Pair. */
    val scanned: Boolean
        get() = target is PairTarget.Link
}

/**
 * Where a pairing stands. Both devices show one number, and each person says
 * the two match; the daemon runs the exchange and stores the trust, and this
 * holds where it is and the person's one answer.
 */
class PairingStore {
    sealed interface Phase {
        /** Reaching the device. */
        data object Connecting : Phase

        /**
         * The person's turn. Both screens show [digits]; a scanned code
         * already proved the device, so it has none. [others] are the
         * person's devices that can pair with it too.
         */
        data class Comparing(val digits: String?, val others: PairOthers) : Phase

        /** They said yes, and the other device's person has not yet. */
        data class Waiting(val digits: String?) : Phase
        data object Paired : Phase
        data class Ended(val end: PairEnd) : Phase
    }

    private val _state = MutableStateFlow(PairingState())
    val state: StateFlow<PairingState> = _state.asStateFlow()

    val snapshot: PairingState
        get() = _state.value

    private var token: ByteKey = ByteKey.EMPTY

    fun ask(target: PairTarget, name: String?) {
        token = ByteKey.EMPTY
        _state.value = PairingState(phase = Phase.Connecting, target = target, name = name?.takeIf { it.isNotEmpty() })
    }

    /** Where the daemon says the pairing stands. */
    fun moved(progress: PairProgress) {
        if (_state.value.phase == null) return
        when (progress) {
            // Where every ask starts already.
            PairProgress.Connecting -> Unit
            is PairProgress.Compare -> {
                token = progress.token
                _state.update { it.copy(phase = Phase.Comparing(progress.digits, progress.others), name = progress.device.name, platform = progress.device.platform) }
            }
            is PairProgress.Paired -> _state.update { it.copy(phase = Phase.Paired, name = progress.v1.name) }
            is PairProgress.Ended -> _state.update { it.copy(phase = Phase.Ended(progress.v1)) }
        }
    }

    /**
     * The person said yes, with [introduce] to pairing it with their other
     * devices too: the token that answers the ask, once.
     */
    fun agree(introduce: Boolean): ByteKey? {
        val comparing = _state.value.phase as? Phase.Comparing ?: return null
        val introducing = if (introduce) comparing.others.names else emptyList()
        _state.update { it.copy(phase = Phase.Waiting(comparing.digits), introducing = introducing) }
        return token
    }

    fun leave() {
        token = ByteKey.EMPTY
        _state.value = PairingState()
    }
}
