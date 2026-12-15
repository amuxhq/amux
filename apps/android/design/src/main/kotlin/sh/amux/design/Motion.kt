package sh.amux.design

import android.provider.Settings
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.withInfiniteAnimationFrameMillis
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext
import kotlin.math.PI
import kotlin.math.cos
import kotlinx.coroutines.delay

/**
 * Set to `true` during deterministic storybook/golden captures so blinking
 * carets and animated transitions settle immediately into their resting state.
 */
val LocalAmuxPhotographed = staticCompositionLocalOf { false }

/**
 * Whether marks at work breathe. Only a benchmark holds them still, to tell
 * what a breath costs from what the rest of the screen does.
 */
val LocalBreathing = staticCompositionLocalOf { true }

/**
 * Optional override for reduced motion. When `null`, [Motion.isReducedMotion]
 * reads Android's system animator duration scale.
 */
val LocalAmuxReducedMotion = staticCompositionLocalOf<Boolean?> { null }

/**
 * House motion timings and curves.
 *
 * Two speeds cover the app: [StandardDurationMs] for state transitions and
 * [QuickDurationMs] for movement that follows a reader's own scroll or tap.
 * Both collapse to [snap] when reduced motion or capture photography is active.
 */
object Motion {
    const val StandardDurationMs: Int = 280
    const val QuickDurationMs: Int = 180

    val StandardEasing: Easing = FastOutSlowInEasing
    val QuickEasing: Easing = LinearOutSlowInEasing

    fun <T> standardSpec(reducedMotion: Boolean = false): FiniteAnimationSpec<T> =
        if (reducedMotion) {
            snap()
        } else {
            tween(durationMillis = StandardDurationMs, easing = StandardEasing)
        }

    fun <T> quickSpec(reducedMotion: Boolean = false): FiniteAnimationSpec<T> =
        if (reducedMotion) {
            snap()
        } else {
            tween(durationMillis = QuickDurationMs, easing = QuickEasing)
        }

    @Composable
    fun isReducedMotion(): Boolean {
        if (LocalAmuxPhotographed.current) return true
        val override = LocalAmuxReducedMotion.current
        if (override != null) return override
        val resolver = LocalContext.current.contentResolver
        val scale = runCatching {
            Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        }.getOrDefault(1f)
        return scale == 0f
    }

    @Composable
    fun <T> standardAnimationSpec(): FiniteAnimationSpec<T> =
        standardSpec(reducedMotion = isReducedMotion())

    @Composable
    fun <T> quickAnimationSpec(): FiniteAnimationSpec<T> =
        quickSpec(reducedMotion = isReducedMotion())
}

/**
 * The breath of a mark that says something is at work: a level from 0 to 1
 * on a 1.4-second cycle, the Mac's own.
 *
 * Every mark on screen reads one clock, the frame's time, so a list of
 * working rows breathes together rather than out of step. The level moves
 * 15 times a second rather than at the display's rate, and the mark wakes
 * only then: between steps nothing runs, so a breathing mark costs 15
 * frames a second and no more, at 60 Hz or 120.
 *
 * It keeps its own clock rather than running as an animation: Android scales
 * every animation by the animator duration scale, and at 0 (Remove
 * animations) an endless one stands still, which would say nothing is
 * happening. A reader who asked for less motion still sees the mark fade;
 * what it must not do then is move or swell. Only in front of a camera is
 * there no breath, and the mark is drawn still.
 */
object Breath {
    const val CycleMs: Long = 1_400L
    const val StepMs: Long = 1_000L / 15

    /** Where the breath is at [timeMs]: 1 at its fullest, 0 at its faintest. */
    fun level(timeMs: Long): Float {
        val stepped = timeMs - timeMs % StepMs
        val phase = (stepped % CycleMs).toFloat() / CycleMs
        return 0.5f + 0.5f * cos(phase * 2f * PI.toFloat())
    }
}

/**
 * The breath as it moves, to read in a draw block only, so a breathing mark
 * redraws without recomposing what is around it; null in front of a camera,
 * where the mark holds still.
 */
@Composable
fun rememberBreath(): State<Float>? {
    if (LocalAmuxPhotographed.current || !LocalBreathing.current) return null
    val level = remember { mutableFloatStateOf(1f) }
    LaunchedEffect(level) {
        while (true) {
            val frameMs = withInfiniteAnimationFrameMillis { frameMs ->
                level.floatValue = Breath.level(frameMs)
                frameMs
            }
            delay(Breath.StepMs - frameMs % Breath.StepMs)
        }
    }
    return level
}
