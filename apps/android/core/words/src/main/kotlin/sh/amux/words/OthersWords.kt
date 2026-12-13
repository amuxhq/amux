package sh.amux.words

/**
 * What a person can have done for their other devices as they pair or unpair
 * one: the offer, and the line once they took it up. None of the words is for
 * no names.
 */
enum class OthersWords {
    /** Pair it with them too. */
    Pair,

    /** Have them forget it too. */
    Unpair;

    /** "Also pair it with iPhone and winvm". */
    fun offer(names: List<String>): String = when (this) {
        Pair -> "Also pair it with ${listed(names)}"
        Unpair -> "Unpair it from ${listed(names)} too"
    }

    /** "iPhone and winvm will pair with it when they’re next on." */
    fun will(names: List<String>): String {
        val verb = if (this == Pair) "pair with it" else "unpair it too"
        val whenOn = if (names.size == 1) "it’s" else "they’re"
        return "${listed(names)} will $verb when $whenOn next on."
    }

    companion object {
        /** When it happens: each is told once it is connected, which may be now or days away. */
        fun whenNextOn(names: List<String>): String =
            if (names.size == 1) "When ${listed(names)} is next on" else "Each when it’s next on"

        private fun listed(names: List<String>): String {
            val shown = names.map(PlaceNames::host)
            return when (shown.size) {
                0, 1 -> shown.joinToString("")
                2 -> "${shown[0]} and ${shown[1]}"
                else -> "${shown.dropLast(1).joinToString(", ")}, and ${shown.last()}"
            }
        }
    }
}
