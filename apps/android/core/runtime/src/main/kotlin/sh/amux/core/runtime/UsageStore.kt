package sh.amux.core.runtime

import java.util.TimeZone
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import sh.amux.uiview.ActivityRange
import sh.amux.uiview.ActivityView
import sh.amux.uiview.ResetRedeemed
import sh.amux.uiview.UsageView
import sh.amux.wire.ByteKey
import sh.amux.words.UsagePage

/** What answers the Usage screen: the profile, or one a test hands in. */
interface UsageSource {
    fun usage(): UsageView?
    suspend fun activity(range: ActivityRange, zone: String): Result<ActivityView>
    suspend fun refreshLimits(): Result<Unit>
    suspend fun redeemReset(account: ByteKey, credit: String): Result<ResetRedeemed>
}

/**
 * How much of each provider account is left, and what the agents used while
 * the Usage screen is open.
 *
 * The limits come with the fleet, so reading them asks nothing of anyone. The
 * activity is asked of every device, so nothing asks while no page shows it.
 */
class UsageStore(
    private val scope: CoroutineScope,
    private val clock: () -> Long,
    private val zone: () -> String = { TimeZone.getDefault().id },
) {
    private val _state = MutableStateFlow(UsagePage(nowMs = clock()))
    val state: StateFlow<UsagePage> = _state.asStateFlow()

    /** The last answer for each range, kept while a newer one is on its way. */
    private val answers = mutableMapOf<ActivityRange, ActivityView>()
    private var source: UsageSource? = null

    /**
     * The pages showing it: one pushed over another is open before the one
     * beneath says it has gone.
     */
    private var pages = 0
    private var asked: Job? = null

    fun attach(source: UsageSource?) {
        this.source = source
        answers.clear()
        _state.value = _state.value.copy(activity = null)
        read()
        if (pages > 0) refresh()
    }

    /**
     * Reads the limits as they stand: when the hosts move, and as the clock
     * ticks, since a window resets with the clock alone.
     */
    fun read() {
        val before = _state.value.usage?.activityMark
        val usage = source?.usage()
        _state.value = _state.value.copy(usage = usage, nowMs = clock())
        if (before != null && before != usage?.activityMark) ask()
    }

    fun choose(range: ActivityRange) {
        if (range == _state.value.range) return
        _state.value = _state.value.copy(range = range, activity = answers[range])
        ask()
    }

    /**
     * The page came on screen: it has every device read its limits again, and
     * asks them what was used.
     */
    fun opened() {
        pages += 1
        if (pages == 1) refresh()
    }

    fun closed() {
        pages -= 1
        if (pages == 0) asked?.cancel()
    }

    private fun refresh() {
        val source = source ?: return
        scope.launch { source.refreshLimits() }
        ask()
    }

    private fun ask() {
        val source = source ?: return
        if (pages == 0) return
        asked?.cancel()
        val range = _state.value.range
        asked = scope.launch {
            source.activity(range, zone()).onSuccess { activity ->
                answers[range] = activity
                if (_state.value.range == range) {
                    _state.value = _state.value.copy(activity = activity)
                }
            }
        }
    }

    /** Redeems a reset, which cannot be undone. Says what came of it. */
    suspend fun redeem(account: ByteKey, credit: String): Result<ResetRedeemed> {
        val source = source
        if (source == null || _state.value.redeeming) {
            return Result.failure(RuntimeFailure(Bridge.STOPPED_REASON))
        }
        _state.value = _state.value.copy(redeeming = true)
        try {
            return source.redeemReset(account, credit)
        } finally {
            _state.value = _state.value.copy(redeeming = false)
        }
    }
}
