package sh.amux.features

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxTheme

/**
 * The marks of the agent programs the apps carry one for, by the id a host
 * lists the program by, fitted to a 24-unit square with how each is
 * coloured: a copy of the data the Apple clients draw from
 * (`ProviderMarks.swift`). Each mark's source and licence are in
 * `apps/icons/providers/NOTICE.txt`. Any other agent, a person's own among
 * them, is named in its mark's place, never given one made up for it.
 */
object ProviderMarks {
    /** The colour a mark is filled with where its provider is named: Claude's terracotta. */
    fun brand(provider: String): Color? = sources[provider]?.brand

    fun has(provider: String): Boolean = provider in sources

    /**
     * A spot of colour in a mark painted in its own colours, in the mark's
     * own box: its centre, the radius it is solid to, the blur its edge fades
     * over, and its colour.
     */
    class Spot(val x: Float, val y: Float, val radius: Float, val blur: Float, val color: Color)

    /**
     * A mark's drawing: SVG path data in `box` (left, top, width, height),
     * whether it fills by the even-odd rule, and how it is coloured: the
     * colour people know it by, spots of its own colours inside the outline,
     * or a second shape in a lighter ink.
     */
    private class Source(
        val d: String,
        val evenOdd: Boolean,
        val brand: Color? = null,
        val box: FloatArray = floatArrayOf(0f, 0f, 24f, 24f),
        val spots: List<Spot> = emptyList(),
        val second: String? = null,
    )

    /**
     * The shapes of a mark in its own box, built on first use and kept, and
     * how to fit them to the 24-unit square: shift by [dx], [dy], then scale
     * by [scale].
     */
    class Shapes(
        val outline: Path,
        val second: Path?,
        val spots: List<Spot>,
        val brand: Color?,
        val dx: Float,
        val dy: Float,
        val scale: Float,
    )

    fun shapes(provider: String): Shapes? = built.getOrPut(provider) {
        val source = sources[provider] ?: return null
        val (left, top, width, height) = source.box.toList()
        val scale = SIDE / maxOf(width, height)
        fun parse(data: String) = PathParser().parsePathString(data).toPath()
        Shapes(
            outline = parse(source.d).apply { fillType = if (source.evenOdd) PathFillType.EvenOdd else PathFillType.NonZero },
            second = source.second?.let(::parse),
            spots = source.spots,
            brand = source.brand,
            dx = (SIDE - width * scale) / 2 / scale - left,
            dy = (SIDE - height * scale) / 2 / scale - top,
            scale = scale,
        )
    }

    private const val SIDE = 24f

    private val built = mutableMapOf<String, Shapes>()

    private val sources: Map<String, Source> = mapOf(
        // Simple Icons' Claude mark (CC0 1.0), in Claude's terracotta.
        "claude" to Source("m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z", false, brand = Color(0xFFD97757)),
        // Lobe Icons' OpenAI mark (MIT), which Codex is drawn by, in ink.
        "codex" to Source("M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z", true),
        // Lobe Icons' coloured Antigravity mark (MIT): its outline, and its
        // blurred shapes of colour as the spots that stand for them.
        "antigravity" to Source(
            "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z",
            false,
            spots = listOf(
                Spot(6.63f, -3.12f, 7.12f, 1.117f, Color(0xFFFFE432)),
                Spot(23.7f, 5.79f, 8.57f, 5.4f, Color(0xFFFC413D)),
                Spot(-1.41f, 7.67f, 10.19f, 4.591f, Color(0xFF00B95C)),
                Spot(-1.41f, 7.67f, 10.19f, 4.591f, Color(0xFF00B95C)),
                Spot(-0.78f, 8.02f, 9.13f, 4.591f, Color(0xFF00B95C)),
                Spot(17.75f, 25.8f, 8.18f, 4.363f, Color(0xFF3186FF)),
                Spot(11.85f, -4.02f, 9.91f, 3.954f, Color(0xFFFBBC04)),
                Spot(14f, 26f, 12.94f, 3.531f, Color(0xFF3186FF)),
                Spot(23.03f, 12.61f, 5.97f, 3.159f, Color(0xFF749BFF)),
                Spot(22.59f, 2.54f, 10.55f, 2.669f, Color(0xFFFC413D)),
                Spot(2.74f, 4.2f, 5.48f, 3.303f, Color(0xFFFFEE48)),
            ),
        ),
        // OpenCode's own mark, from its repository (MIT): a frame in ink and
        // the lower part of its window in a lighter ink.
        "opencode" to Source(
            "M24 8H8V32H24V8ZM32 40H0V0H32V40Z",
            true,
            box = floatArrayOf(-4f, 0f, 40f, 40f),
            second = "M24 32H8V16H24V32Z",
        ),
        // The ACP registry's Grok icon (Apache-2.0), in ink.
        "grok" to Source("M0.58392448,14.9254204 L0.8326,14.66295 C2.004465,13.42985 3.1678,12.2082 2.45814,10.48105 C1.50813,8.1701 2.061355,5.4619 3.820575,3.70057 C5.6495,1.8709 8.3431,1.40957 10.59295,2.336505 C11.0907,2.52161 11.5245,2.785025 11.86295,3.02993 L9.98425,3.89849 C8.235,3.163775 6.23115,3.66355 5.0081,4.88809 C3.354105,6.5426 3.019895,9.4117 4.95835,11.2656 L-0.335,15.99995 C-0.066496,15.62975 0.2538896,15.275934 0.58392448,14.9254204 Z M14.0391,2.288155 L16.33165,0 L16.20795,0.172288 C14.4658,2.574355 13.6153,3.749045 14.29795,6.6879 C14.76445,8.68415 14.261,10.90255 12.63545,12.53005 C10.5861,14.58325 7.3066,15.0403 4.6059,13.19215 L6.48885,12.3193 C8.2125,12.99705 10.0983,12.69945 11.4536,11.34255 C12.80895,9.9856 13.1133,8.00925 12.4321,6.3647 C12.30265,6.05285 11.9144,5.97455 11.64275,6.1753 L6.102,10.27035 L14.0391,2.288155 Z", false, box = floatArrayOf(0f, 0f, 16f, 16f)),
    )
}

/**
 * A provider's mark at [size], or its name where the apps carry no mark.
 * Claude's keeps its own colour, as people know it, and Antigravity's its own
 * colours; any other is drawn in [ink].
 */
@Composable
fun ProviderMark(provider: String, name: String, modifier: Modifier = Modifier, size: Dp = 13.dp, ink: Color? = null) {
    val shapes = ProviderMarks.shapes(provider)
    val fill = ink ?: AmuxTheme.colors.inkFaint
    if (shapes != null) {
        Canvas(modifier.size(size).semantics { contentDescription = name }) {
            withTransform({
                val k = this@Canvas.size.width / 24f * shapes.scale
                scale(k, k, pivot = Offset.Zero)
                translate(shapes.dx, shapes.dy)
            }) {
                if (shapes.spots.isEmpty()) {
                    drawPath(shapes.outline, shapes.brand ?: fill)
                } else {
                    // Soft spots of colour inside the outline, each solid at
                    // its middle and fading out over twice its blur past its
                    // edge, as the blurred shapes they are taken from do.
                    clipPath(shapes.outline) {
                        for (spot in shapes.spots) {
                            val outer = spot.radius + 2 * spot.blur
                            val centre = Offset(spot.x, spot.y)
                            drawCircle(
                                Brush.radialGradient(
                                    maxOf(0f, spot.radius - 2 * spot.blur) / outer to spot.color,
                                    spot.radius / outer to spot.color.copy(alpha = 0.5f),
                                    1f to spot.color.copy(alpha = 0f),
                                    center = centre,
                                    radius = outer,
                                ),
                                radius = outer,
                                center = centre,
                            )
                        }
                    }
                }
                shapes.second?.let { drawPath(it, fill.copy(alpha = fill.alpha * 0.35f)) }
            }
        }
    } else {
        Text(
            text = name,
            style = AmuxTheme.typography.caption,
            color = fill,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = modifier,
        )
    }
}
