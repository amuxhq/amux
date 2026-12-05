package sh.amux.wire

/**
 * Immutable byte-key value type used for host, agent, input, blob, and token
 * identifiers across the UniFFI bridge.
 *
 * Uses value-based [contentEquals] and [contentHashCode] so UniFFI records
 * carrying [ByteKey] fields have proper structural equality and Compose
 * stability.
 */
class ByteKey(val bytes: ByteArray) {
    val size: Int get() = bytes.size
    fun isEmpty(): Boolean = bytes.isEmpty()
    fun isNotEmpty(): Boolean = bytes.isNotEmpty()
    operator fun get(index: Int): Byte = bytes[index]

    fun toUnsignedList(): List<Int> = List(bytes.size) { i -> bytes[i].toInt() and 0xFF }

    override fun equals(other: Any?): Boolean =
        this === other || (other is ByteKey && bytes.contentEquals(other.bytes))

    override fun hashCode(): Int = bytes.contentHashCode()

    override fun toString(): String = buildString(bytes.size * 2) {
        for (b in bytes) {
            val u = b.toInt() and 0xFF
            append(HEX[(u ushr 4) and 0x0F])
            append(HEX[u and 0x0F])
        }
    }

    companion object {
        val EMPTY: ByteKey = ByteKey(ByteArray(0))
        private const val HEX = "0123456789abcdef"

        fun fromUnsigned(bytes: List<Int>): ByteKey =
            ByteKey(ByteArray(bytes.size) { i -> bytes[i].toByte() })

        fun of(vararg bytes: Int): ByteKey =
            ByteKey(ByteArray(bytes.size) { i -> bytes[i].toByte() })
    }
}
