package sh.amux.design

import android.content.Context
import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.runtime.Immutable
import kotlin.math.pow

/**
 * The colours a terminal is drawn in: the page's own ground behind it, an
 * ink at the weight of the prose around it, and One Dark Pro's sixteen ANSI
 * colours (One Light's in light), the same the app draws code in, so a file
 * reads alike in a terminal and in a review.
 *
 * A terminal names colours by index and each app draws them in its own
 * appearance, so one terminal shown on two devices, one light and one dark,
 * reads well on both. The sixteen are written out because every client draws
 * the same ones and the host answers a program asking for its colours with
 * them (`crates/terminal/src/theme.rs`). The brights stand one step further
 * from the ground.
 * Black is the exception in dark mode: it is the ground's own neighbour, as
 * programs that paint bars in it expect, and [drawn] lifts it when it is
 * written as text. Bright black is the faint ink shells set their grey
 * suggestions in.
 *
 * Colours are 0xRRGGBB, since a screen resolves hundreds of them a frame.
 */
@Immutable
class TerminalPalette private constructor(
    val appearance: Appearance,
    private val ansi: IntArray,
    /** What is drawn under the cells. */
    val background: Int,
    /** A cell's ink when the program names none. */
    val foreground: Int,
    /** The wash over selected cells. */
    val selection: Int,
) {
    /** The colour of one of the 256 palette entries: 0–15 the theme's, the rest xterm's cube and greys. */
    fun indexed(index: Int): Int = when (index) {
        in 0..15 -> ansi[index]
        in 16..231 -> {
            val cube = index - 16
            rgb(CUBE[cube / 36], CUBE[cube / 6 % 6], CUBE[cube % 6])
        }
        in 232..255 -> (8 + 10 * (index - 232)).let { rgb(it, it, it) }
        else -> foreground
    }

    /**
     * [ink] as it is drawn on [on], moved towards black or white just far
     * enough to read when a program picked a colour that would not: light
     * yellow on white, or black on black.
     */
    fun drawn(ink: Int, on: Int): Int {
        if (contrast(ink, on) >= FLOOR) return ink
        val key = (ink.toLong() shl 32) or on.toLong()
        lifted[key]?.let { return it }
        // One of the two always reads at 4.5 or more, whatever is behind it.
        val towards = if (contrast(WHITE, on) >= contrast(BLACK, on)) WHITE else BLACK
        var low = 0f
        var high = 1f
        repeat(LIFT_STEPS) {
            val middle = (low + high) / 2f
            if (contrast(blend(ink, towards, middle), on) >= FLOOR) high = middle else low = middle
        }
        val out = blend(ink, towards, high)
        if (lifted.size > LIFTED_KEPT) lifted.clear()
        lifted[key] = out
        return out
    }

    /** [ink] as a faint run draws it: a little under halfway to what is behind it. */
    fun faint(ink: Int, on: Int): Int = blend(ink, on, 0.45f)

    /** What [drawn] worked out, since a screen asks for the same few pairs each frame; drawing is all on one thread. */
    private val lifted = HashMap<Long, Int>()

    companion object {
        /** The least contrast any character is drawn with against its cell. */
        const val FLOOR: Double = 3.0

        private const val LIFT_STEPS = 12
        private const val LIFTED_KEPT = 4096
        private const val WHITE = 0xFFFFFF
        private const val BLACK = 0x000000

        /** xterm's six levels of each channel of the 216-colour cube. */
        private val CUBE = intArrayOf(0, 95, 135, 175, 215, 255)

        private val App = AmuxDesign.App

        private val Light = TerminalPalette(
            appearance = Appearance.Light,
            ansi = intArrayOf(
                0x1D1C1F, 0xCB3544, 0x2E7D2E, 0x956200, 0x2F62E0, 0xA626A4, 0x0079AD, 0x5E5E66,
                0x8A8A93, 0xA92435, 0x1F6420, 0x764E00, 0x1F4BBD, 0x841C84, 0x005E88, 0x1D1C1F,
            ),
            background = App.ground.light,
            foreground = 0x2E2D31,
            selection = App.accent.light,
        )

        private val Dark = TerminalPalette(
            appearance = Appearance.Dark,
            ansi = intArrayOf(
                0x3F4451, 0xE05561, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF,
                0x6B7280, 0xFF616E, 0xA5E075, 0xFFD68A, 0x4DC4FF, 0xDE73FF, 0x4CD1E0, 0xF5F5F7,
            ),
            background = App.ground.dark,
            foreground = 0xDEDEE2,
            selection = App.accent.dark,
        )

        fun of(appearance: Appearance): TerminalPalette = when (appearance) {
            Appearance.Light -> Light
            Appearance.Dark -> Dark
        }

        fun rgb(r: Int, g: Int, b: Int): Int = (r and 0xFF shl 16) or (g and 0xFF shl 8) or (b and 0xFF)

        /** WCAG 2.1's contrast of two opaque colours, 1 to 21. */
        fun contrast(a: Int, b: Int): Double {
            val one = luminance(a)
            val two = luminance(b)
            return (maxOf(one, two) + 0.05) / (minOf(one, two) + 0.05)
        }

        private fun luminance(rgb: Int): Double =
            0.2126 * linear(rgb shr 16 and 0xFF) +
                0.7152 * linear(rgb shr 8 and 0xFF) +
                0.0722 * linear(rgb and 0xFF)

        private fun linear(channel: Int): Double {
            val c = channel / 255.0
            return if (c <= 0.04045) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
        }

        /** [from] moved the share [t] of the way to [to], channel by channel. */
        fun blend(from: Int, to: Int, t: Float): Int {
            fun mix(shift: Int): Int {
                val a = from shr shift and 0xFF
                val b = to shr shift and 0xFF
                return (a + (b - a) * t + 0.5f).toInt().coerceIn(0, 255) shl shift
            }
            return mix(16) or mix(8) or mix(0)
        }
    }
}

/**
 * JetBrains Mono as Android's own typefaces, for what is drawn straight onto
 * a canvas rather than laid out as text. It is a variable font, so a bold
 * run takes its `wght` axis rather than a synthetic bold. Made once: deriving
 * one at each change of weight would make a typeface per run per frame.
 */
class MonoTypefaces(context: Context) {
    private val upright = context.resources.getFont(R.font.jetbrains_mono)
    private val slanted = context.resources.getFont(R.font.jetbrains_mono_italic)

    val regular: Typeface = weighted(upright, 400)
    private val bold: Typeface = weighted(upright, 700)
    private val italic: Typeface = weighted(slanted, 400)
    private val boldItalic: Typeface = weighted(slanted, 700)

    fun of(bold: Boolean, italic: Boolean): Typeface = when {
        bold && italic -> boldItalic
        bold -> this.bold
        italic -> this.italic
        else -> regular
    }

    private fun weighted(face: Typeface, weight: Int): Typeface = Paint().run {
        typeface = face
        fontVariationSettings = "'wght' $weight"
        typeface
    }
}
