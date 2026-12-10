package sh.amux.design

import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect

/**
 * One step of an icon's drawing on its 24-unit grid (docs/ICONS.md): a line,
 * a filled shape, a shape filled and outlined, or a cut through what is
 * already drawn, which leaves a gap where two shapes would otherwise touch.
 */
internal sealed interface IconOp {
    val d: String

    class Stroke(override val d: String) : IconOp
    class Fill(override val d: String) : IconOp
    class Solid(override val d: String) : IconOp
    class Erase(override val d: String, val width: Float) : IconOp
    class EraseFill(override val d: String) : IconOp
}

/**
 * One of the app's icons, tinted like text: its outline, or with [solid] its
 * filled form where it has one, for the place you are on.
 */
@Composable
fun Icon(
    icon: AmuxIcon,
    contentDescription: String?,
    modifier: Modifier = Modifier,
    tint: Color = LocalContentColor.current,
    solid: Boolean = false,
) {
    androidx.compose.material3.Icon(
        painter = icon.painter(solid),
        contentDescription = contentDescription,
        modifier = modifier,
        tint = tint,
    )
}

/** The icon as a painter, made once and kept: it holds nothing per draw. */
fun AmuxIcon.painter(solid: Boolean = false): Painter =
    painters.getOrPut(this to (solid && this.solid != null)) { IconPainter(this, solid) }

private val painters = HashMap<Pair<AmuxIcon, Boolean>, Painter>()
private val paths = HashMap<String, Path>()

private fun path(d: String): Path = paths.getOrPut(d) { PathParser().parsePathString(d).toPath() }

private class IconPainter(icon: AmuxIcon, solid: Boolean) : Painter() {
    private val ops: List<IconOp> = (if (solid) icon.solid else null) ?: icon.outline
    private val cuts = ops.any { it is IconOp.Erase || it is IconOp.EraseFill }
    private var filter: ColorFilter? = null
    private var alpha = 1f

    // No size of its own: Material's Icon gives it the standard 24 dp.
    override val intrinsicSize: Size = Size.Unspecified

    override fun applyColorFilter(colorFilter: ColorFilter?): Boolean {
        filter = colorFilter
        return true
    }

    override fun applyAlpha(alpha: Float): Boolean {
        this.alpha = alpha
        return true
    }

    override fun DrawScope.onDraw() {
        val side = minOf(size.width, size.height)
        val line = Stroke(width = AmuxIcon.LINE_WIDTH, cap = StrokeCap.Round, join = StrokeJoin.Round)
        // Cuts clear what is under them, so the icon is drawn on a layer of
        // its own and only then laid on the screen.
        val canvas = drawContext.canvas
        if (cuts) canvas.saveLayer(Rect(Offset.Zero, size), Paint().also { it.alpha = alpha })
        scale(side / AmuxIcon.SIDE, pivot = Offset.Zero) {
            val ink = Color.Black
            val a = if (cuts) 1f else alpha
            for (op in ops) {
                val p = path(op.d)
                when (op) {
                    is IconOp.Stroke -> drawPath(p, ink, a, line, filter)
                    is IconOp.Fill -> drawPath(p, ink, a, Fill, filter)
                    is IconOp.Solid -> {
                        drawPath(p, ink, a, Fill, filter)
                        drawPath(p, ink, a, line, filter)
                    }
                    is IconOp.Erase -> drawPath(
                        p, Color.Black,
                        style = Stroke(width = op.width, cap = StrokeCap.Round, join = StrokeJoin.Round),
                        blendMode = BlendMode.Clear,
                    )
                    is IconOp.EraseFill -> drawPath(p, Color.Black, style = Fill, blendMode = BlendMode.Clear)
                }
            }
        }
        if (cuts) canvas.restore()
    }
}
