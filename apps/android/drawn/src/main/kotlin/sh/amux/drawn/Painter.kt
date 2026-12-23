package sh.amux.drawn

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.fonts.Font
import java.io.File
import kotlin.math.tan

/**
 * Replays a page's frame on the system's canvas. `crates/gui-android/src/pack.rs`
 * says how one is written.
 *
 * Fonts and pictures have numbers that are never given to another, so what
 * was made of one is kept by its number until a frame no longer has it.
 */
internal class Painter(private val page: Long) {
    /** A view of the app's: its place, and what of it shows. */
    class Hosted(val number: Long, val at: RectF, val clip: RectF)

    /** Something that breathes, in so many milliseconds, drawn by these steps. */
    class Breath(val at: RectF, val over: Int, val from: Int, val to: Int)

    var ground = 0
        private set
    var hosted: List<Hosted> = emptyList()
        private set
    var breaths: List<Breath> = emptyList()
        private set

    private var steps = IntArray(0)
    private var places = FloatArray(0)
    private var from = 0
    private var to = 0

    private val fonts = Kept<Font>()
    private val pictures = Kept<Picture>()

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val shadow = Paint(Paint.ANTI_ALIAS_FLAG)
    private val drawn = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val glyphs = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        hinting = Paint.HINTING_OFF
    }
    private val box = RectF()
    private val inner = RectF()
    private val radii = FloatArray(4)
    private val corners = FloatArray(8)
    private val path = Path()

    fun take(steps: IntArray, places: FloatArray) {
        this.steps = steps
        this.places = places
        var at = 0
        ground = steps[at++]
        hosted = List(steps[at++]) {
            Hosted(long(at), RectF().at(at + 2), RectF().at(at + 6)).also { at += 10 }
        }
        breaths = List(steps[at++]) {
            Breath(RectF().at(at), steps[at + 4], steps[at + 5], steps[at + 6]).also { at += 7 }
        }
        from = steps[at]
        to = steps[at + 1]
    }

    /** Draws the frame, with [view] and [breath] for each of those in its turn. */
    fun draw(canvas: Canvas, view: (Hosted) -> Unit, breath: (Int) -> Unit) {
        canvas.drawColor(ground)
        replay(canvas, from, to, view, breath)
        fonts.letGo()
        pictures.letGo()
    }

    /** Draws what breathes, from the corner of its place. */
    fun draw(canvas: Canvas, breath: Breath) = replay(canvas, breath.from, breath.to, {}, {})

    private fun replay(canvas: Canvas, from: Int, to: Int, view: (Hosted) -> Unit, breath: (Int) -> Unit) {
        val whole = canvas.save()
        var at = from
        while (at < to) {
            when (steps[at++]) {
                CLIP -> {
                    canvas.restoreToCount(whole)
                    canvas.save()
                    at = round(at)
                    if (isRound()) canvas.clipPath(rounded(box)) else canvas.clipRect(box)
                }
                FILL -> {
                    at = round(at)
                    fill.color = steps[at++]
                    fill(canvas, fill)
                }
                FADE -> {
                    at = round(at)
                    fill.color = OPAQUE
                    fill.shader = LinearGradient(
                        0f, box.top, 0f, box.bottom, steps[at++], steps[at++], Shader.TileMode.CLAMP,
                    )
                    fill(canvas, fill)
                    fill.shader = null
                }
                EDGE -> {
                    at = round(at)
                    val color = steps[at++]
                    edge(canvas, color, float(at++))
                }
                SHADOW -> {
                    at = round(at)
                    shadow.color = steps[at++]
                    shadow.maskFilter = blurs(float(at++))
                    fill(canvas, shadow)
                }
                TEXT -> {
                    val font = long(at)
                    glyphs.textSize = float(at + 2)
                    glyphs.color = steps[at + 3]
                    val many = steps[at + 4]
                    val first = steps[at + 5]
                    at += 6
                    val opened = fonts.get(font) { open(font) }
                    glyphs.textSkewX = lean[font] ?: 0f
                    if (many > 0) canvas.drawGlyphs(steps, at, places, first, many, opened, glyphs)
                    at += many
                }
                PICTURE -> {
                    val number = long(at)
                    at = round(at + 2)
                    val tint = steps[at++]
                    picture(canvas, pictures.get(number) { read(number) }, tint)
                }
                VIEW -> {
                    canvas.restoreToCount(whole)
                    canvas.save()
                    view(hosted[steps[at++]])
                }
                BREATH -> {
                    canvas.restoreToCount(whole)
                    canvas.save()
                    breath(steps[at++])
                }
            }
        }
        canvas.restoreToCount(whole)
    }

    private fun fill(canvas: Canvas, paint: Paint) = when {
        !isRound() -> canvas.drawRect(box, paint)
        isEven() -> canvas.drawRoundRect(box, radii[0], radii[0], paint)
        else -> canvas.drawPath(rounded(box), paint)
    }

    /** The edge stands inside the box, so its middle is half its width in. */
    private fun edge(canvas: Canvas, color: Int, wide: Float) {
        if (isEven()) {
            edge.color = color
            edge.strokeWidth = wide
            box.inset(wide / 2, wide / 2)
            val radius = (radii[0] - wide / 2).coerceAtLeast(0f)
            canvas.drawRoundRect(box, radius, radius, edge)
        } else {
            fill.color = color
            inner.set(box)
            inner.inset(wide, wide)
            spread()
            val within = FloatArray(8) { (corners[it] - wide).coerceAtLeast(0f) }
            canvas.drawDoubleRoundRect(box, corners, inner, within, fill)
        }
    }

    private fun picture(canvas: Canvas, picture: Picture, tint: Int) {
        drawn.color = tint
        if (!isRound()) {
            canvas.drawBitmap(picture.bitmap, null, box, drawn)
            return
        }
        picture.stands.setScale(box.width() / picture.bitmap.width, box.height() / picture.bitmap.height)
        picture.stands.postTranslate(box.left, box.top)
        picture.shader.setLocalMatrix(picture.stands)
        drawn.shader = picture.shader
        fill(canvas, drawn)
        drawn.shader = null
    }

    // What is made once.

    private class Picture(val bitmap: Bitmap) {
        val stands = Matrix()
        val shader by lazy { BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP) }
    }

    private fun read(number: Long): Picture {
        val (width, height, mask) = IntArray(3).also { Native.pixelsSize(page, number, it) }
        val kind = if (mask != 0) Bitmap.Config.ALPHA_8 else Bitmap.Config.ARGB_8888
        val bitmap = Bitmap.createBitmap(width, height, kind)
        bitmap.copyPixelsFromBuffer(Native.pixels(page, number))
        return Picture(bitmap)
    }

    /** How far each font that leans does, as [Paint.setTextSkewX] counts it. */
    private val lean = HashMap<Long, Float>()

    private fun open(number: Long): Font {
        val (face, degrees, axes) = Native.fontWays(page, number).split(';')
        val leans = degrees.toFloat()
        if (leans != 0f) lean[number] = -tan(Math.toRadians(leans.toDouble())).toFloat()
        val path = Native.fontPath(page, number)
        val font = if (path != null) Font.Builder(File(path)) else Font.Builder(Native.fontBytes(page, number))
        return font.setTtcIndex(face.toInt()).setFontVariationSettings(axes).build()
    }

    /** [Font]s and pictures by number, those of the last frame drawn. */
    private class Kept<T : Any> {
        private var had = HashMap<Long, T>()
        private var has = HashMap<Long, T>()

        inline fun get(number: Long, make: () -> T): T =
            has[number] ?: (had[number] ?: make()).also { has[number] = it }

        fun letGo() {
            val old = had
            had = has
            has = old.also { it.clear() }
        }
    }

    /** Blurs by so many pixels of deviation. */
    private fun blurs(deviation: Float): BlurMaskFilter {
        if (deviation != blurred?.first) {
            // The system makes a deviation of what it calls a radius by this.
            val radius = ((deviation - 0.5f) / 0.57735f).coerceAtLeast(0.1f)
            blurred = deviation to BlurMaskFilter(radius, BlurMaskFilter.Blur.NORMAL)
        }
        return blurred!!.second
    }

    private var blurred: Pair<Float, BlurMaskFilter>? = null

    // Reading.

    private fun float(at: Int) = Float.fromBits(steps[at])

    private fun long(at: Int) = (steps[at].toLong() shl 32) or (steps[at + 1].toLong() and 0xFFFFFFFFL)

    private fun RectF.at(at: Int) = apply { set(float(at), float(at + 1), float(at + 2), float(at + 3)) }

    /** Reads a box with its corners, and says where it ends. */
    private fun round(at: Int): Int {
        box.at(at)
        for (corner in 0..3) radii[corner] = float(at + 4 + corner)
        return at + 8
    }

    private fun isRound() = radii[0] > 0 || radii[1] > 0 || radii[2] > 0 || radii[3] > 0

    private fun isEven() = radii[0] == radii[1] && radii[0] == radii[2] && radii[0] == radii[3]

    /** Each corner twice, across and down, as the system takes them. */
    private fun spread() {
        for (at in 0..7) corners[at] = radii[at / 2]
    }

    private fun rounded(box: RectF): Path {
        spread()
        path.rewind()
        path.addRoundRect(box, corners, Path.Direction.CW)
        return path
    }

    private companion object {
        const val CLIP = 0
        const val FILL = 1
        const val FADE = 2
        const val EDGE = 3
        const val SHADOW = 4
        const val TEXT = 5
        const val PICTURE = 6
        const val VIEW = 7
        const val BREATH = 8

        const val OPAQUE = -0x1000000
    }
}
