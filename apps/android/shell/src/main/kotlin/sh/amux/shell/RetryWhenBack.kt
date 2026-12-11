package sh.amux.shell

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * A page its device could not be reached for loads again once the device
 * reads as online, as the failure promises. Back from the background the
 * listing can still read a link that has gone as up, so each try waits a
 * little longer than the last, from [FIRST_MS] doubling to [MOST_MS]; a
 * page that loads starts the waits over.
 */
internal class RetryWhenBack(
    private val scope: CoroutineScope,
    private val online: Flow<Boolean>,
    private val stillFailing: () -> Boolean,
    private val reload: () -> Unit,
) {
    private var retry: Job? = null
    private var pause = FIRST_MS

    /** The device could not be reached: try again once it is back. */
    fun unreachable() {
        if (retry?.isActive == true) return
        retry = scope.launch {
            online.first { it }
            delay(pause)
            pause = (pause * 2).coerceAtMost(MOST_MS)
            if (stillFailing()) reload()
        }
    }

    /** A page loaded: the next failure waits the shortest pause again. */
    fun loaded() {
        pause = FIRST_MS
    }

    fun cancel() {
        retry?.cancel()
    }

    companion object {
        const val FIRST_MS: Long = 500
        const val MOST_MS: Long = 8_000
    }
}
