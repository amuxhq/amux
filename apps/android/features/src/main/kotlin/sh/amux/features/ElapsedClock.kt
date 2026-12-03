package sh.amux.features

import androidx.compose.runtime.Stable

/**
 * The time a screen counts its elapsed times to: how long an agent has been
 * working, how long a computer has been offline.
 *
 * Only the leaves that print a time call [nowMs], each where it prints it,
 * so the clock's tick recomposes those leaves and nothing around them.
 */
@Stable
fun interface ElapsedClock {
    fun nowMs(): Long

    companion object {
        /**
         * A clock that reads 0 and never moves, for a screen drawn without
         * one: the activity line shows no time against it.
         */
        val Still: ElapsedClock = ElapsedClock { 0L }
    }
}
