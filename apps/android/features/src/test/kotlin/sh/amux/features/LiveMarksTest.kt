package sh.amux.features

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxFonts
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.design.Breath

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class LiveMarksTest {
    @get:Rule
    val composeRule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun theBreathKeepsItsOwnTimeInSteps() {
        assertEquals(1f, Breath.level(0L), 0.001f)
        assertEquals("faintest halfway through", 0f, Breath.level(Breath.CycleMs / 2), 0.02f)
        assertEquals("back at its fullest a cycle on", 1f, Breath.level(Breath.CycleMs), 0.001f)
        // Fifteen steps a second: within one, it holds.
        assertEquals(Breath.level(0L), Breath.level(60L), 0f)
    }

    @Test
    fun aPulsingStepShowsTheDotWithNoTimeCounted() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                CompositionLocalProvider(LocalPulsingStep provides true) {
                    GridRow(kindTag = "cmd", glyph = Icons.Outlined.Terminal, verb = "Running", subject = "cargo test")
                }
            }
        }
        composeRule.onNodeWithTag(ChatRowTags.LIVE, useUnmergedTree = true).assertExists()
    }

    @Test
    fun theDotSitsOnItsFirstLinesLowercaseAtTheLargestTextSize() {
        lateinit var density: Density
        composeRule.setContent {
            val base = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(base.density, fontScale = 2f)) {
                density = LocalDensity.current
                AmuxTheme(appearance = Appearance.Light, photographed = true) {
                    AmuxGround {
                        Column {
                            CompositionLocalProvider(LocalPulsingStep provides true) {
                                GridRow(
                                    kindTag = "cmd",
                                    glyph = Icons.Outlined.Terminal,
                                    verb = "Running",
                                    subject = "cargo test --workspace --all-features -- --nocapture --test-threads 1",
                                )
                            }
                        }
                    }
                }
            }
        }
        composeRule.waitForIdle()

        val dot = composeRule.onNodeWithTag(ChatRowTags.LIVE, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        val verb = composeRule.onNodeWithText("Running", substring = true, useUnmergedTree = true).fetchSemanticsNode()
        val layouts = mutableListOf<TextLayoutResult>()
        verb.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts)
        val layout = layouts.single()
        val fontPx = with(density) { layout.layoutInput.style.fontSize.toPx() }
        val middle = verb.positionInRoot.y + layout.getLineBaseline(0) - fontPx * AmuxFonts.SansXHeight / 2f

        assertTrue(
            "the dot's centre ${dot.center.y} sits on the first line's lowercase middle $middle",
            abs(dot.center.y - middle) <= 2f,
        )
    }
}
