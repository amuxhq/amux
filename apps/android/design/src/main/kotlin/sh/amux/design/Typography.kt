package sh.amux.design

import androidx.compose.material3.Typography
import androidx.compose.runtime.Immutable
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/**
 * The two faces the app is set in, both bundled and open-licensed: Geist for
 * words, a plain grotesk drawn for screens whose open letters stay easy over
 * a long answer, and JetBrains Mono for commands, paths, diffs and code,
 * whose tall lowercase holds up at the small sizes code is set in. The Mac
 * app sets its words in the same two.
 *
 * Each is one variable file per slant. Every weight is asked of its `wght`
 * axis, so Android draws the face's own weights and italics rather than
 * thickening or slanting the regular one.
 */
@OptIn(ExperimentalTextApi::class)
object AmuxFonts {
    private val weights = listOf(FontWeight.Normal, FontWeight.Medium, FontWeight.SemiBold, FontWeight.Bold)

    private fun family(upright: Int, italic: Int): FontFamily = FontFamily(
        weights.flatMap { weight ->
            listOf(
                Font(
                    resId = upright,
                    weight = weight,
                    style = FontStyle.Normal,
                    variationSettings = FontVariation.Settings(FontVariation.weight(weight.weight)),
                ),
                Font(
                    resId = italic,
                    weight = weight,
                    style = FontStyle.Italic,
                    variationSettings = FontVariation.Settings(FontVariation.weight(weight.weight)),
                ),
            )
        },
    )

    val Sans: FontFamily = family(R.font.geist, R.font.geist_italic)

    val Mono: FontFamily = family(R.font.jetbrains_mono, R.font.jetbrains_mono_italic)

    /**
     * Turns off JetBrains Mono's contextual alternates and ligatures, which
     * would draw `!=` and `->` as single symbols: code reads as the
     * characters in the file. Every run set in [Mono] carries it.
     */
    const val MonoFeatures: String = "'calt' 0, 'liga' 0"

    /**
     * How tall each face's lowercase stands, as a share of its size: what
     * sits a mark on the middle of a line's lowercase at any text size.
     * Read from each font's `OS/2` table.
     */
    const val SansXHeight: Float = 0.53f
    const val MonoXHeight: Float = 0.55f

    val bundledFontResources: List<Int> = listOf(
        R.font.geist,
        R.font.geist_italic,
        R.font.jetbrains_mono,
        R.font.jetbrains_mono_italic,
    )
}

/**
 * Typeface family names carried by a design skin.
 */
@Immutable
data class Faces(
    val display: String,
    val body: String,
    val mono: String,
) {
    companion object {
        val Geist = Faces(
            display = "Geist",
            body = "Geist",
            mono = "JetBrains Mono",
        )
    }
}

/**
 * Semantic type roles matching the shared amux design table.
 */
enum class TextRole(val tokenName: String) {
    ScreenTitle("screenTitle"),
    SectionTitle("sectionTitle"),
    Identifier("identifier"),
    Body("body"),
    BodyEmphasis("bodyEmphasis"),
    Detail("detail"),
    Caption("caption"),
    Mono("mono"),
    MonoSmall("monoSmall"),
}

/**
 * A resolved type role specification. All sizes are expressed in scalable
 * pixels (`sp`) so Android system font scaling applies natively.
 */
@Immutable
data class FontSpec(
    val family: String,
    val fontFamily: FontFamily,
    val sizeSp: Float,
    val lineHeightSp: Float,
    val weight: FontWeight,
    val trackingSp: Float = 0f,
) {
    fun toTextStyle(): TextStyle = TextStyle(
        fontFamily = fontFamily,
        fontWeight = weight,
        fontSize = sizeSp.sp,
        lineHeight = lineHeightSp.sp,
        letterSpacing = trackingSp.sp,
        fontFeatureSettings = if (fontFamily == AmuxFonts.Mono) AmuxFonts.MonoFeatures else null,
    )
}

/**
 * Semantic typography styles exposed via [AmuxTheme.typography] and mapped
 * onto Material 3 [Typography].
 */
@Immutable
data class AmuxTypography(
    val screenTitle: TextStyle,
    val sectionTitle: TextStyle,
    val identifier: TextStyle,
    val body: TextStyle,
    val bodyEmphasis: TextStyle,
    val detail: TextStyle,
    val caption: TextStyle,
    val mono: TextStyle,
    val monoSmall: TextStyle,
    val badge: TextStyle,
) {
    /** Alias for [identifier] when styling agent or host list row titles. */
    val rowTitle: TextStyle
        get() = identifier

    /**
     * Maps amux's bundled type scale onto Material 3 [Typography] so standard
     * Material components inherit Geist and never leak system Roboto.
     */
    fun toMaterialTypography(): Typography = Typography(
        displayLarge = screenTitle.copy(fontSize = 34.sp, lineHeight = 40.sp),
        displayMedium = screenTitle.copy(fontSize = 30.sp, lineHeight = 36.sp),
        displaySmall = screenTitle,
        headlineLarge = screenTitle,
        headlineMedium = screenTitle.copy(fontSize = 22.sp, lineHeight = 28.sp),
        headlineSmall = screenTitle.copy(fontSize = 20.sp, lineHeight = 26.sp),
        titleLarge = screenTitle.copy(fontSize = 20.sp, lineHeight = 26.sp),
        titleMedium = identifier,
        titleSmall = bodyEmphasis.copy(fontSize = 14.sp, lineHeight = 20.sp),
        bodyLarge = body,
        bodyMedium = detail,
        bodySmall = caption,
        labelLarge = bodyEmphasis.copy(fontSize = 14.sp, lineHeight = 20.sp),
        labelMedium = sectionTitle,
        labelSmall = badge,
    )
}
